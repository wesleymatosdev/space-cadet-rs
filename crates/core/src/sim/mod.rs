// SPDX-License-Identifier: MIT
//! Runtime simulation: the `pb::frame` / `timed_frame` tick loop, ball
//! motion, the edge-collision grid (`TEdgeManager`), timers, and the
//! runtime state of every table component.
//!
//! This is the P1 port of the reference's gameplay half. It is driven by
//! `crates/trace`'s scenario runner and compared tick-by-tick against the
//! reference's golden traces; every constant, evaluation order and
//! iteration order mirrors the C++ source. Static table construction data
//! (the dump-oriented graph in [`crate::table`]) is rebuilt here with the
//! runtime fields the reference constructors compute (wall values, field
//! circles, flipper control points), because the collision loop reads them.
//!
//! Determinism notes:
//! - all math is `f32` like the reference build (see `maths.rs` for the
//!   FMA-contraction policy);
//! - gameplay randomness goes through [`TestRng`](crate::rand::TestRng),
//!   called exactly where the reference calls `rand()`;
//! - no `std::time`; the tick loop is driven by the caller-supplied `dt`.

use crate::components::ComponentKind;
use crate::dat::DatFile;
use crate::loader::Loader;
use crate::maths::{distance_squared, line_init, LineType, Vec2, Vec3};
use crate::rand::TestRng;

use std::collections::HashMap;

/// `MessageCode` values from the reference (`Message.h`), as plain `i32`
/// (the reference passes codes as ints through timers and state fields).
pub mod codes {
    // TFlipper
    pub const TFLIPPER_NULL: i32 = 0;
    pub const TFLIPPER_EXTEND: i32 = 1;
    pub const TFLIPPER_RETRACT: i32 = 2;
    // TLight
    pub const TLIGHT_TURN_OFF: i32 = 0;
    pub const TLIGHT_TURN_ON: i32 = 1;
    pub const TLIGHT_GET_LIGHT_ON_FLAG: i32 = 2;
    pub const TLIGHT_GET_FLASHER_ON_FLAG: i32 = 3;
    pub const TLIGHT_FLASHER_START: i32 = 4;
    pub const TLIGHT_APPLY_MULT_DELAY: i32 = 5;
    pub const TLIGHT_APPLY_DELAY: i32 = 6;
    pub const TLIGHT_FLASHER_START_TIMED: i32 = 7;
    pub const TLIGHT_TURN_OFF_TIMED: i32 = 8;
    pub const TLIGHT_TURN_ON_TIMED: i32 = 9;
    pub const TLIGHT_SET_ON_STATE_BMP_INDEX: i32 = 11;
    pub const TLIGHT_INC_ON_STATE_BMP_INDEX: i32 = 12;
    pub const TLIGHT_DEC_ON_STATE_BMP_INDEX: i32 = 13;
    pub const TLIGHT_RESET_TIMED: i32 = 14;
    pub const TLIGHT_FLASHER_START_TIMED_THEN_STAY_ON: i32 = 15;
    pub const TLIGHT_FLASHER_START_TIMED_THEN_STAY_OFF: i32 = 16;
    pub const TLIGHT_TOGGLE_VALUE: i32 = 17;
    pub const TLIGHT_RESET_AND_TOGGLE_VALUE: i32 = 18;
    pub const TLIGHT_RESET_AND_TURN_ON: i32 = 19;
    pub const TLIGHT_RESET_AND_TURN_OFF: i32 = 20;
    pub const TLIGHT_TOGGLE: i32 = 21;
    pub const TLIGHT_RESET_AND_TOGGLE: i32 = 22;
    pub const TLIGHT_SET_MESSAGE_FIELD: i32 = 23;
    // TLightGroup
    pub const TLIGHT_GROUP_NULL: i32 = 0;
    pub const TLIGHT_GROUP_STEP_BACKWARD: i32 = 24;
    pub const TLIGHT_GROUP_STEP_FORWARD: i32 = 25;
    pub const TLIGHT_GROUP_ANIMATION_BACKWARD: i32 = 26;
    pub const TLIGHT_GROUP_ANIMATION_FORWARD: i32 = 27;
    pub const TLIGHT_GROUP_LIGHT_SHOW_ANIMATION: i32 = 28;
    pub const TLIGHT_GROUP_GAME_OVER_ANIMATION: i32 = 29;
    pub const TLIGHT_GROUP_RANDOM_ANIMATION_SATURATION: i32 = 30;
    pub const TLIGHT_GROUP_RANDOM_ANIMATION_DESATURATION: i32 = 31;
    pub const TLIGHT_GROUP_OFFSET_ANIMATION_FORWARD: i32 = 32;
    pub const TLIGHT_GROUP_OFFSET_ANIMATION_BACKWARD: i32 = 33;
    pub const TLIGHT_GROUP_RESET: i32 = 34;
    pub const TLIGHT_GROUP_TURN_ON_AT_INDEX: i32 = 35;
    pub const TLIGHT_GROUP_TURN_OFF_AT_INDEX: i32 = 36;
    pub const TLIGHT_GROUP_GET_ON_COUNT: i32 = 37;
    pub const TLIGHT_GROUP_GET_LIGHT_COUNT: i32 = 38;
    pub const TLIGHT_GROUP_GET_MESSAGE_2: i32 = 39;
    pub const TLIGHT_GROUP_GET_ANIMATION_FLAG: i32 = 40;
    pub const TLIGHT_GROUP_RESET_AND_TURN_ON: i32 = 41;
    pub const TLIGHT_GROUP_RESET_AND_TURN_OFF: i32 = 42;
    pub const TLIGHT_GROUP_RESTART_NOTIFY_TIMER: i32 = 43;
    pub const TLIGHT_GROUP_FLASH_WHEN_ON: i32 = 44;
    pub const TLIGHT_GROUP_TOGGLE_SPLIT_INDEX: i32 = 45;
    pub const TLIGHT_GROUP_START_FLASHER: i32 = 46;
    pub const TLIGHT_GROUP_COUNTDOWN_ENDED: i32 = 47;
    // TPopupTarget / TSoloTarget
    pub const TPOPUP_TARGET_DISABLE: i32 = 49;
    pub const TPOPUP_TARGET_ENABLE: i32 = 50;
    // TBlocker
    pub const TBLOCKER_DISABLE: i32 = 51;
    pub const TBLOCKER_ENABLE: i32 = 52;
    pub const TBLOCKER_RESTART_TIMEOUT: i32 = 59;
    // TGate
    pub const TGATE_DISABLE: i32 = 53;
    pub const TGATE_ENABLE: i32 = 54;
    pub const TKICKOUT_RESTART_TIMER: i32 = 55;
    pub const TSINK_RESET_TIMER: i32 = 56;
    // Control
    pub const CONTROL_BALL_CAPTURED: i32 = 57;
    pub const CONTROL_BALL_RELEASED: i32 = 58;
    pub const CONTROL_TIMER_EXPIRED: i32 = 60;
    pub const CONTROL_NOTIFY_TIMER_EXPIRED: i32 = 61;
    pub const CONTROL_SPINNER_LOOP_RESET: i32 = 62;
    pub const CONTROL_COLLISION: i32 = 63;
    pub const CONTROL_ENABLE_MULTIPLIER: i32 = 64;
    pub const CONTROL_DISABLE_MULTIPLIER: i32 = 65;
    pub const CONTROL_MISSION_COMPLETE: i32 = 66;
    pub const CONTROL_MISSION_STARTED: i32 = 67;
    // Public codes
    pub const LEFT_FLIPPER_INPUT_PRESSED: i32 = 1000;
    pub const LEFT_FLIPPER_INPUT_RELEASED: i32 = 1001;
    pub const RIGHT_FLIPPER_INPUT_PRESSED: i32 = 1002;
    pub const RIGHT_FLIPPER_INPUT_RELEASED: i32 = 1003;
    pub const PLUNGER_INPUT_PRESSED: i32 = 1004;
    pub const PLUNGER_INPUT_RELEASED: i32 = 1005;
    pub const PAUSE: i32 = 1008;
    pub const RESUME: i32 = 1009;
    pub const LOOSE_FOCUS: i32 = 1010;
    pub const SET_TILT_LOCK: i32 = 1011;
    pub const CLEAR_TILT_LOCK: i32 = 1012;
    pub const START_GAME_PLAYER1: i32 = 1013;
    pub const NEW_GAME: i32 = 1014;
    pub const PLUNGER_FEED_BALL: i32 = 1015;
    pub const PLUNGER_START_FEED_TIMER: i32 = 1016;
    pub const PLUNGER_LAUNCH_BALL: i32 = 1017;
    pub const PLUNGER_RELAUNCH_BALL: i32 = 1018;
    pub const PLAYER_CHANGED: i32 = 1020;
    pub const SWITCH_TO_NEXT_PLAYER: i32 = 1021;
    pub const GAME_OVER: i32 = 1022;
    pub const RESET: i32 = 1024;
}

// ---------------------------------------------------------------------------
// Static control mapping (`control::score_components`)
// ---------------------------------------------------------------------------

/// Control function identifier, port of the `component_control` entries in
/// `control.cpp`. `scores` mirrors each entry's score array.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlFn {
    Bumper,
    ReentryLanesRollover,
    LaunchLanesRollover,
    BumperGroup,
    FlipperRebounder1,
    FlipperRebounder2,
    Rebounder,
    LeftKicker,
    RightKicker,
    LeftKickerGate,
    RightKickerGate,
    DeploymentChuteToEscapeChuteOneWay,
    DeploymentChuteToTableOneWay,
    DrainBallBlocker,
    LaunchRamp,
    LaunchRampHole,
    OutLaneRollover,
    ExtraBallLight,
    ReturnLaneRollover,
    BonusLaneRollover,
    FuelRollover1,
    FuelRollover2,
    FuelRollover3,
    FuelRollover4,
    FuelRollover5,
    FuelRollover6,
    Flag,
    HyperspaceKickOut,
    HyperspaceLightGroup,
    WormHole,
    LeftFlipper,
    RightFlipper,
    Plunger,
    BoosterTarget,
    JackpotLight,
    BonusLight,
    MedalTarget,
    MedalLightGroup,
    MultiplierTarget,
    MultiplierLightGroup,
    FuelSpotTarget,
    MissionSpotTarget,
    LeftHazardSpotTarget,
    RightHazardSpotTarget,
    WormHoleDestination,
    SpaceWarpRollover,
    BlackHoleKickout,
    GravityWellKickout,
    BallDrain,
    SkillShotGate1,
    SkillShotGate2,
    SkillShotGate3,
    SkillShotGate4,
    SkillShotGate5,
    SkillShotGate6,
    ShootAgainLight,
    EscapeChuteSink,
}

struct ControlEntry {
    name: &'static str,
    func: ControlFn,
    scores: &'static [i32],
}

/// Port of `control::score_components` — the name-keyed control mapping
/// (`make_links` resolves these against `GroupName`).
const SCORE_COMPONENTS: &[ControlEntry] = &[
    ControlEntry {
        name: "a_bump1",
        func: ControlFn::Bumper,
        scores: &[500, 1000, 1500, 2000],
    },
    ControlEntry {
        name: "a_bump2",
        func: ControlFn::Bumper,
        scores: &[500, 1000, 1500, 2000],
    },
    ControlEntry {
        name: "a_bump3",
        func: ControlFn::Bumper,
        scores: &[500, 1000, 1500, 2000],
    },
    ControlEntry {
        name: "a_bump4",
        func: ControlFn::Bumper,
        scores: &[500, 1000, 1500, 2000],
    },
    ControlEntry {
        name: "a_roll3",
        func: ControlFn::ReentryLanesRollover,
        scores: &[2000],
    },
    ControlEntry {
        name: "a_roll2",
        func: ControlFn::ReentryLanesRollover,
        scores: &[2000],
    },
    ControlEntry {
        name: "a_roll1",
        func: ControlFn::ReentryLanesRollover,
        scores: &[2000],
    },
    ControlEntry {
        name: "attack_bumpers",
        func: ControlFn::BumperGroup,
        scores: &[],
    },
    ControlEntry {
        name: "a_bump5",
        func: ControlFn::Bumper,
        scores: &[1500, 2500, 3500, 4500],
    },
    ControlEntry {
        name: "a_bump6",
        func: ControlFn::Bumper,
        scores: &[1500, 2500, 3500, 4500],
    },
    ControlEntry {
        name: "a_bump7",
        func: ControlFn::Bumper,
        scores: &[1500, 2500, 3500, 4500],
    },
    ControlEntry {
        name: "a_roll112",
        func: ControlFn::LaunchLanesRollover,
        scores: &[500],
    },
    ControlEntry {
        name: "a_roll111",
        func: ControlFn::LaunchLanesRollover,
        scores: &[500],
    },
    ControlEntry {
        name: "a_roll110",
        func: ControlFn::LaunchLanesRollover,
        scores: &[500],
    },
    ControlEntry {
        name: "launch_bumpers",
        func: ControlFn::BumperGroup,
        scores: &[],
    },
    ControlEntry {
        name: "v_rebo1",
        func: ControlFn::FlipperRebounder1,
        scores: &[500],
    },
    ControlEntry {
        name: "v_rebo2",
        func: ControlFn::FlipperRebounder2,
        scores: &[500],
    },
    ControlEntry {
        name: "v_rebo3",
        func: ControlFn::Rebounder,
        scores: &[500],
    },
    ControlEntry {
        name: "v_rebo4",
        func: ControlFn::Rebounder,
        scores: &[500],
    },
    ControlEntry {
        name: "a_kick1",
        func: ControlFn::LeftKicker,
        scores: &[],
    },
    ControlEntry {
        name: "a_kick2",
        func: ControlFn::RightKicker,
        scores: &[],
    },
    ControlEntry {
        name: "v_gate1",
        func: ControlFn::LeftKickerGate,
        scores: &[],
    },
    ControlEntry {
        name: "v_gate2",
        func: ControlFn::RightKickerGate,
        scores: &[],
    },
    ControlEntry {
        name: "s_onewy4",
        func: ControlFn::DeploymentChuteToEscapeChuteOneWay,
        scores: &[15000, 30000, 75000, 30000, 15000, 7500],
    },
    ControlEntry {
        name: "s_onewy10",
        func: ControlFn::DeploymentChuteToTableOneWay,
        scores: &[],
    },
    ControlEntry {
        name: "v_bloc1",
        func: ControlFn::DrainBallBlocker,
        scores: &[],
    },
    ControlEntry {
        name: "ramp",
        func: ControlFn::LaunchRamp,
        scores: &[5000],
    },
    ControlEntry {
        name: "ramp_hole",
        func: ControlFn::LaunchRampHole,
        scores: &[],
    },
    ControlEntry {
        name: "a_roll4",
        func: ControlFn::OutLaneRollover,
        scores: &[20000],
    },
    ControlEntry {
        name: "a_roll8",
        func: ControlFn::OutLaneRollover,
        scores: &[20000],
    },
    ControlEntry {
        name: "lite17",
        func: ControlFn::ExtraBallLight,
        scores: &[],
    },
    ControlEntry {
        name: "a_roll6",
        func: ControlFn::ReturnLaneRollover,
        scores: &[5000, 25000],
    },
    ControlEntry {
        name: "a_roll7",
        func: ControlFn::ReturnLaneRollover,
        scores: &[5000, 25000],
    },
    ControlEntry {
        name: "a_roll5",
        func: ControlFn::BonusLaneRollover,
        scores: &[10000],
    },
    ControlEntry {
        name: "a_roll179",
        func: ControlFn::FuelRollover1,
        scores: &[500],
    },
    ControlEntry {
        name: "a_roll180",
        func: ControlFn::FuelRollover2,
        scores: &[500],
    },
    ControlEntry {
        name: "a_roll181",
        func: ControlFn::FuelRollover3,
        scores: &[500],
    },
    ControlEntry {
        name: "a_roll182",
        func: ControlFn::FuelRollover4,
        scores: &[500],
    },
    ControlEntry {
        name: "a_roll183",
        func: ControlFn::FuelRollover5,
        scores: &[500],
    },
    ControlEntry {
        name: "a_roll184",
        func: ControlFn::FuelRollover6,
        scores: &[500],
    },
    ControlEntry {
        name: "a_flag1",
        func: ControlFn::Flag,
        scores: &[500, 2500],
    },
    ControlEntry {
        name: "a_kout2",
        func: ControlFn::HyperspaceKickOut,
        scores: &[10000, 0, 20000, 50000, 150000],
    },
    ControlEntry {
        name: "hyperspace_lights",
        func: ControlFn::HyperspaceLightGroup,
        scores: &[],
    },
    ControlEntry {
        name: "a_flag2",
        func: ControlFn::Flag,
        scores: &[500, 2500],
    },
    ControlEntry {
        name: "v_sink1",
        func: ControlFn::WormHole,
        scores: &[2500, 5000, 7500],
    },
    ControlEntry {
        name: "v_sink2",
        func: ControlFn::WormHole,
        scores: &[2500, 5000, 7500],
    },
    ControlEntry {
        name: "v_sink3",
        func: ControlFn::WormHole,
        scores: &[2500, 5000, 7500],
    },
    ControlEntry {
        name: "a_flip1",
        func: ControlFn::LeftFlipper,
        scores: &[],
    },
    ControlEntry {
        name: "a_flip2",
        func: ControlFn::RightFlipper,
        scores: &[],
    },
    ControlEntry {
        name: "plunger",
        func: ControlFn::Plunger,
        scores: &[],
    },
    ControlEntry {
        name: "a_targ1",
        func: ControlFn::BoosterTarget,
        scores: &[500, 5000],
    },
    ControlEntry {
        name: "a_targ2",
        func: ControlFn::BoosterTarget,
        scores: &[500, 5000],
    },
    ControlEntry {
        name: "a_targ3",
        func: ControlFn::BoosterTarget,
        scores: &[500, 5000],
    },
    ControlEntry {
        name: "lite60",
        func: ControlFn::JackpotLight,
        scores: &[],
    },
    ControlEntry {
        name: "lite59",
        func: ControlFn::BonusLight,
        scores: &[],
    },
    ControlEntry {
        name: "a_targ6",
        func: ControlFn::MedalTarget,
        scores: &[1500, 10000, 50000],
    },
    ControlEntry {
        name: "a_targ5",
        func: ControlFn::MedalTarget,
        scores: &[1500, 10000, 50000],
    },
    ControlEntry {
        name: "a_targ4",
        func: ControlFn::MedalTarget,
        scores: &[1500, 10000, 50000],
    },
    ControlEntry {
        name: "bumper_target_lights",
        func: ControlFn::MedalLightGroup,
        scores: &[],
    },
    ControlEntry {
        name: "a_targ9",
        func: ControlFn::MultiplierTarget,
        scores: &[500, 1500],
    },
    ControlEntry {
        name: "a_targ8",
        func: ControlFn::MultiplierTarget,
        scores: &[500, 1500],
    },
    ControlEntry {
        name: "a_targ7",
        func: ControlFn::MultiplierTarget,
        scores: &[500, 1500],
    },
    ControlEntry {
        name: "top_target_lights",
        func: ControlFn::MultiplierLightGroup,
        scores: &[],
    },
    ControlEntry {
        name: "a_targ10",
        func: ControlFn::FuelSpotTarget,
        scores: &[750],
    },
    ControlEntry {
        name: "a_targ11",
        func: ControlFn::FuelSpotTarget,
        scores: &[750],
    },
    ControlEntry {
        name: "a_targ12",
        func: ControlFn::FuelSpotTarget,
        scores: &[750],
    },
    ControlEntry {
        name: "a_targ13",
        func: ControlFn::MissionSpotTarget,
        scores: &[1000],
    },
    ControlEntry {
        name: "a_targ14",
        func: ControlFn::MissionSpotTarget,
        scores: &[1000],
    },
    ControlEntry {
        name: "a_targ15",
        func: ControlFn::MissionSpotTarget,
        scores: &[1000],
    },
    ControlEntry {
        name: "a_targ16",
        func: ControlFn::LeftHazardSpotTarget,
        scores: &[750],
    },
    ControlEntry {
        name: "a_targ17",
        func: ControlFn::LeftHazardSpotTarget,
        scores: &[750],
    },
    ControlEntry {
        name: "a_targ18",
        func: ControlFn::LeftHazardSpotTarget,
        scores: &[750],
    },
    ControlEntry {
        name: "a_targ19",
        func: ControlFn::RightHazardSpotTarget,
        scores: &[750],
    },
    ControlEntry {
        name: "a_targ20",
        func: ControlFn::RightHazardSpotTarget,
        scores: &[750],
    },
    ControlEntry {
        name: "a_targ21",
        func: ControlFn::RightHazardSpotTarget,
        scores: &[750],
    },
    ControlEntry {
        name: "a_targ22",
        func: ControlFn::WormHoleDestination,
        scores: &[750],
    },
    ControlEntry {
        name: "a_roll9",
        func: ControlFn::SpaceWarpRollover,
        scores: &[10000],
    },
    ControlEntry {
        name: "a_kout3",
        func: ControlFn::BlackHoleKickout,
        scores: &[20000],
    },
    ControlEntry {
        name: "a_kout1",
        func: ControlFn::GravityWellKickout,
        scores: &[50000],
    },
    ControlEntry {
        name: "drain",
        func: ControlFn::BallDrain,
        scores: &[],
    },
    ControlEntry {
        name: "s_onewy1",
        func: ControlFn::SkillShotGate1,
        scores: &[],
    },
    ControlEntry {
        name: "s_trip1",
        func: ControlFn::SkillShotGate2,
        scores: &[],
    },
    ControlEntry {
        name: "s_trip2",
        func: ControlFn::SkillShotGate3,
        scores: &[],
    },
    ControlEntry {
        name: "s_trip3",
        func: ControlFn::SkillShotGate4,
        scores: &[],
    },
    ControlEntry {
        name: "s_trip4",
        func: ControlFn::SkillShotGate5,
        scores: &[],
    },
    ControlEntry {
        name: "s_trip5",
        func: ControlFn::SkillShotGate6,
        scores: &[],
    },
    ControlEntry {
        name: "lite200",
        func: ControlFn::ShootAgainLight,
        scores: &[],
    },
    ControlEntry {
        name: "v_sink7",
        func: ControlFn::EscapeChuteSink,
        scores: &[],
    },
];

// ---------------------------------------------------------------------------
// Component runtime state
// ---------------------------------------------------------------------------

/// Per-player saved state for lights/groups/targets (port of the
/// `PlayerData` arrays). Only observable through `PlayerChanged`, which the
/// one-player scenarios never send, but kept for fidelity.
#[derive(Debug, Clone, Copy, Default)]
pub struct PlayerSnap {
    pub message_field: i32,
    pub message_field2: i32,
    pub timer1_time: f32,
    pub flasher_on_flag: bool,
    pub light_on_bmp_index: i32,
    pub light_on_flag: bool,
    pub bmp_index: i32,
}

/// Flat runtime state for one component. Fields are grouped per reference
/// class; unused ones stay at their defaults. This deliberately mirrors the
/// C++ member sets rather than Rust enums: the message handlers read/write
/// these exactly like the reference, including cross-class inheritance
/// (TLightBargraph extends TLightGroup, TTripwire extends TRollover).
#[derive(Debug, Clone)]
pub struct CompState {
    // --- TPinballComponent
    // (message_field/active_flag live on Comp)
    // --- TCollisionComponent
    pub threshold: f32,
    pub elasticity: f32,
    pub smoothness: f32,
    pub boost: f32,
    pub hard_hit_sound_id: i32,
    pub soft_hit_sound_id: i32,
    pub sound_index3: i32,
    pub sound_index4: i32,
    pub aabb: RectF,
    // --- TLight
    pub light_on_flag: bool,
    pub flasher_on_flag: bool,
    pub light_on_bmp_index: i32,
    pub toggled_on_flag: bool,
    pub toggled_off_flag: bool,
    pub flash_light_on_flag: bool,
    pub turn_off_after_flashing_fg: bool,
    pub temporary_override_flag: bool,
    pub previous_bitmap: i32,
    pub bmp_arr: [i32; 2],
    pub flash_delay: [f32; 2],
    pub source_delay: [f32; 2],
    pub timeout_timer: i32,
    pub flash_timer: i32,
    pub undo_override_timer: i32,
    pub light_player: [PlayerSnap; 4],
    // --- TLightGroup / TLightBargraph
    pub message_field2: i32,
    pub animation_flag: i32,
    pub timer1_time: f32,
    pub timer1_time_default: f32,
    pub anim_timer: i32,
    pub notify_timer: i32,
    pub bargraph_timer: i32,
    pub time_index: i32,
    pub bargraph_timer_times: Vec<f32>,
    pub light_list: Vec<usize>,
    pub group_player: [PlayerSnap; 4],
    // --- TPlunger
    pub pullback_started_flag: bool,
    pub plunger_boost: f32,
    pub some_counter: i32,
    pub ball_feed_timer: i32,
    pub pullback_timer: i32,
    pub released_timer: i32,
    pub max_pullback: f32,
    pub pullback_increment: f32,
    pub pullback_delay: f32,
    pub sound_index_p1: i32,
    pub sound_index_p2: i32,
    // --- TDrain
    pub drain_timer_time: f32,
    pub drain_timer: i32,
    // --- TFlipper
    pub flipper_bmp_index: i32,
    // --- TGate
    pub gate_active: bool,
    // --- TBlocker
    pub blocker_initial_duration: i32,
    pub blocker_extended_duration: i32,
    pub blocker_timer: i32,
    // --- TKickback
    pub kick_active_flag: i32,
    pub kick_timer: i32,
    pub kick_timer_time: f32,
    pub kick_timer_time2: f32,
    // --- TBumper
    pub bmp_index: i32,
    pub bumper_timer: i32,
    pub bumper_timer_time: f32,
    pub original_threshold: f32,
    pub bumper_player: [PlayerSnap; 4],
    // --- TPopupTarget / TSoloTarget / TSink
    pub target_timer: i32,
    pub target_timer_time: f32,
    pub target_player: [i32; 4],
    // --- TKickout
    pub ball_captured_flag: i32,
    pub kickout_timer: i32,
    pub kickout_timer_time1: f32,
    pub kickout_timer_time2: f32,
    pub not_some_flag: bool,
    pub field_mult: f32,
    pub field_circle: Circle,
    pub collision_ball_set_z: f32,
    pub throw_angle_mult: f32,
    pub throw_speed_mult1: f32,
    pub throw_speed_mult2: f32,
    pub ball_throw_direction: Vec2,
    pub captured_ball: Option<usize>,
    pub original_ball_z: f32,
    pub kickout_reset_timer: i32,
    // --- THole
    pub ball_captured_second_stage: bool,
    pub hole_timer: i32,
    pub hole_z_set_value: f32,
    pub hole_collision_mask: i32,
    pub hole_gravity_mult: f32,
    pub hole_gravity_pull: f32,
    pub hole_unknown3: f32,
    pub hole_circle: Circle,
    // --- TRollover / TTripwire
    pub rollover_flag: bool,
    pub rollover_timer: i32,
    // --- TFlagSpinner
    pub spin_direction: i32,
    pub spinner_speed: f32,
    pub spinner_speed_decrement: f32,
    pub spinner_max_speed: f32,
    pub spinner_min_speed: f32,
    pub spinner_timer: i32,
    pub prev_collider_edge: Option<usize>,
    // --- TSink
    pub sink_timer: i32,
    pub sink_timer_time: f32,
    pub sink_ball_position: Vec2,
    pub sink_throw_direction: Vec2,
    pub sink_throw_angle_mult: f32,
    pub sink_throw_speed_mult1: f32,
    pub sink_throw_speed_mult2: f32,
    // --- TDemo
    pub demo_restart_timer: i32,
    pub demo_flip_left_timer: i32,
    pub demo_flip_right_timer: i32,
    pub demo_plunger_flag: i32,
    pub demo_flip_left_flag: i32,
    pub demo_flip_right_flag: i32,
    pub demo_flip_timer_time1: f32,
    pub demo_flip_timer_time2: f32,
    pub demo_unflip_timer_time1: f32,
    pub demo_unflip_timer_time2: f32,
    // --- TWall
    pub wall_timer: i32,
    // --- TTableLayer
    pub gravity_angle_x: f32,
    pub gravity_angle_y: f32,
    // --- TLightRollover
    pub light_rollover_float_arr: f32,
    // --- TRamp
    pub ramp_ball_field_mult: f32,
    pub ramp_ball_z_offset_flag: i32,
    pub ramp_wall_ball_offsets: [f32; 2],
    pub ramp_wall_groups: [u32; 2],
    pub ramp_collision_group: u32,
    pub ramp_line1_edge: usize,
}

impl Default for CompState {
    fn default() -> Self {
        Self {
            threshold: 0.0,
            elasticity: 0.0,
            smoothness: 0.0,
            boost: 0.0,
            hard_hit_sound_id: 0,
            soft_hit_sound_id: 0,
            sound_index3: 0,
            sound_index4: 0,
            aabb: RectF::WIDE,
            light_on_flag: false,
            flasher_on_flag: false,
            light_on_bmp_index: 0,
            toggled_on_flag: false,
            toggled_off_flag: false,
            flash_light_on_flag: false,
            turn_off_after_flashing_fg: false,
            temporary_override_flag: false,
            previous_bitmap: -1,
            bmp_arr: [-1, 0],
            flash_delay: [0.0; 2],
            source_delay: [0.0; 2],
            timeout_timer: 0,
            flash_timer: 0,
            undo_override_timer: 0,
            light_player: [PlayerSnap::default(); 4],
            message_field2: 0,
            animation_flag: 0,
            timer1_time: 0.0,
            timer1_time_default: 0.0,
            anim_timer: 0,
            notify_timer: 0,
            bargraph_timer: 0,
            time_index: 0,
            bargraph_timer_times: Vec::new(),
            light_list: Vec::new(),
            group_player: [PlayerSnap::default(); 4],
            pullback_started_flag: false,
            plunger_boost: 0.0,
            some_counter: 0,
            ball_feed_timer: 0,
            pullback_timer: 0,
            released_timer: 0,
            max_pullback: 0.0,
            pullback_increment: 0.0,
            pullback_delay: 0.025,
            sound_index_p1: 0,
            sound_index_p2: 0,
            drain_timer_time: 0.0,
            drain_timer: 0,
            flipper_bmp_index: 0,
            gate_active: false,
            blocker_initial_duration: 55,
            blocker_extended_duration: 5,
            blocker_timer: 0,
            kick_active_flag: 0,
            kick_timer: 0,
            kick_timer_time: 0.7,
            kick_timer_time2: 0.1,
            bmp_index: 0,
            bumper_timer: 0,
            bumper_timer_time: 0.0,
            original_threshold: 0.0,
            bumper_player: [PlayerSnap::default(); 4],
            target_timer: 0,
            target_timer_time: 0.0,
            target_player: [0; 4],
            ball_captured_flag: 0,
            kickout_timer: 0,
            kickout_timer_time1: 1.5,
            kickout_timer_time2: 0.05,
            not_some_flag: false,
            field_mult: 0.0,
            field_circle: Circle::default(),
            collision_ball_set_z: 0.0,
            throw_angle_mult: 0.0,
            throw_speed_mult1: 0.0,
            throw_speed_mult2: 0.0,
            ball_throw_direction: Vec2::default(),
            captured_ball: None,
            original_ball_z: 0.0,
            kickout_reset_timer: 0,
            ball_captured_second_stage: false,
            hole_timer: 0,
            hole_z_set_value: 0.0,
            hole_collision_mask: 0,
            hole_gravity_mult: 0.0,
            hole_gravity_pull: 0.0,
            hole_unknown3: 0.0,
            hole_circle: Circle::default(),
            rollover_flag: false,
            rollover_timer: 0,
            spin_direction: 0,
            spinner_speed: 0.0,
            spinner_speed_decrement: 0.0,
            spinner_max_speed: 0.0,
            spinner_min_speed: 0.0,
            spinner_timer: 0,
            prev_collider_edge: None,
            sink_timer: 0,
            sink_timer_time: 0.0,
            sink_ball_position: Vec2::default(),
            sink_throw_direction: Vec2::default(),
            sink_throw_angle_mult: 0.0,
            sink_throw_speed_mult1: 0.0,
            sink_throw_speed_mult2: 0.0,
            demo_restart_timer: 0,
            demo_flip_left_timer: 0,
            demo_flip_right_timer: 0,
            demo_plunger_flag: 0,
            demo_flip_left_flag: 0,
            demo_flip_right_flag: 0,
            demo_flip_timer_time1: 0.0,
            demo_flip_timer_time2: 0.0,
            demo_unflip_timer_time1: 0.0,
            demo_unflip_timer_time2: 0.0,
            wall_timer: 0,
            gravity_angle_x: 0.0,
            gravity_angle_y: 0.0,
            light_rollover_float_arr: 0.0,
            ramp_ball_field_mult: 0.0,
            ramp_ball_z_offset_flag: 0,
            ramp_wall_ball_offsets: [0.0; 2],
            ramp_wall_groups: [0; 2],
            ramp_collision_group: 0,
            ramp_line1_edge: usize::MAX,
        }
    }
}

/// `RectF` (float AABB with XMax/YMax/XMin/YMin layout in the reference).
#[derive(Debug, Clone, Copy)]
pub struct RectF {
    pub x_max: f32,
    pub y_max: f32,
    pub x_min: f32,
    pub y_min: f32,
}

impl RectF {
    /// `TCollisionComponent`'s constructor default: `{XMax, YMax, XMin,
    /// YMin} = {-10000, -10000, 10000, 10000}` — an *inverted* empty box
    /// that the `place_in_grid` merges grow into the real bounds.
    pub const WIDE: RectF = RectF {
        x_max: -10000.0,
        y_max: -10000.0,
        x_min: 10000.0,
        y_min: 10000.0,
    };

    pub fn merge(&mut self, other: RectF) {
        self.x_max = self.x_max.max(other.x_max);
        self.y_max = self.y_max.max(other.y_max);
        self.x_min = self.x_min.min(other.x_min);
        self.y_min = self.y_min.min(other.y_min);
    }
}

/// `circle_type`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Circle {
    pub center: Vec2,
    pub radius_sq: f32,
}

/// `ray_type`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Ray {
    pub origin: Vec2,
    pub direction: Vec2,
    pub max_distance: f32,
    pub min_distance: f32,
    pub collision_mask: i32,
}

/// A collision edge, port of `TEdgeSegment` subclasses with the runtime
/// fields the collision loop reads.
#[derive(Debug, Clone)]
pub struct Edge {
    /// Owning component (`CollisionComponent`).
    pub comp: usize,
    /// Which flag activates the edge (`ActiveFlagPtr`): the owner's
    /// `active_flag`, or a rollover's second flag.
    pub flag_active: bool,
    /// `true` when `flag_active` reads `Comp::rollover_flag`.
    pub flag_is_rollover: bool,
    pub collision_group: u32,
    pub processed_flag: bool,
    /// `WallValue`: for `TOneway`, `1` marks the pass-through line; for
    /// `TRamp`, `1` marks `Line1`, `2`/`3` mark `Line2`/`Line3`, `10 +
    /// plane` marks a plane line; for `TDemo`, the wall tag (1400-1404).
    pub wall_value: u32,
    pub kind: EdgeKind,
}

#[derive(Debug, Clone)]
pub enum EdgeKind {
    Line {
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        line: FullLine,
    },
    Circle {
        center: Vec2,
        radius_sq: f32,
    },
    /// `TFlipperEdge` — state kept inline (control points, lines, circles).
    Flipper(Box<FlipperEdge>),
}

/// `line_type` including the runtime `RayIntersect` output field.
#[derive(Debug, Clone, Copy, Default)]
pub struct FullLine {
    pub perpendicular_c: Vec2,
    pub direction: Vec2,
    pub origin: Vec2,
    pub end: Vec2,
    pub min_coord: f32,
    pub max_coord: f32,
    pub ray_intersect: Vec2,
}

impl FullLine {
    pub fn init(&mut self, x0: f32, y0: f32, x1: f32, y1: f32) {
        let mut line = LineType::default();
        line_init(&mut line, x0, y0, x1, y1);
        self.perpendicular_c = line.perpendicular_c;
        self.direction = line.direction;
        self.origin = line.origin;
        self.end = line.end;
        self.min_coord = line.min_coord;
        self.max_coord = line.max_coord;
        self.ray_intersect = Vec2::default();
    }
}

/// `TFlipperEdge` runtime state.
#[derive(Debug, Clone)]
pub struct FlipperEdge {
    pub elasticity: f32,
    pub smoothness: f32,
    pub collision_mult: f32,
    pub t1_src: Vec2,
    pub t2_src: Vec2,
    pub rot_origin: Vec2,
    pub circlebase_radius: f32,
    pub circlebase_radius_msq: f32,
    pub circlebase_radius_sq: f32,
    pub circle_t1_radius: f32,
    pub circle_t1_radius_msq: f32,
    pub circle_t1_radius_sq: f32,
    pub a1_src: Vec2,
    pub a2_src: Vec2,
    pub b1_src: Vec2,
    pub b2_src: Vec2,
    pub angle_max: f32,
    pub angle_dst: f32,
    pub angle_remainder: f32,
    pub extend_speed: f32,
    pub retract_speed: f32,
    pub move_speed: f32,
    pub flipper_flag: i32,
    pub current_angle: f32,
    pub distance_div: f32,
    pub distance_div_sq: f32,
    pub inv_t1_radius: f32,
    pub control_point_dirty_flag: bool,
    // Derived control points (`set_control_points` output)
    pub a1: Vec2,
    pub a2: Vec2,
    pub b1: Vec2,
    pub b2: Vec2,
    pub t1: Vec2,
    pub line_a: FullLine,
    pub line_b: FullLine,
    pub circlebase: Circle,
    pub circle_t1: Circle,
    pub next_ball_position: Vec2,
    pub collision_direction: Vec2,
    pub collision_line_perp: Vec2,
    // `place_in_grid` margin box
    pub x_min: f32,
    pub y_min: f32,
    pub x_max: f32,
    pub y_max: f32,
}

/// One ball (`TBall`), in `BallList` order.
#[derive(Debug, Clone)]
pub struct Ball {
    pub position: Vec3,
    pub prev_position: Vec3,
    pub direction: Vec2,
    pub speed: f32,
    pub ray_max_distance: f32,
    pub time_delta: f32,
    pub ramp_field_force: Vec2,
    pub collision_comp: Option<usize>,
    pub collision_mask: i32,
    /// Indices into `Sim::edges` (`Collisions[16]`).
    pub collisions: [usize; 16],
    pub edge_collision_count: usize,
    pub edge_collision_reset_flag: bool,
    pub collision_offset: Vec3,
    pub collision_flag: i32,
    pub radius: f32,
    pub has_group_flag: bool,
    pub active_flag: bool,
    pub stuck_counter: i32,
    pub last_active_time: i32,
    pub collision_disabled_flag: bool,
    /// `Direction.Z` (used by hole capture descent).
    pub direction_z: f32,
    /// Ball component index (the `TBall` TEdgeSegment for ball-ball hits).
    pub comp: usize,
}

// ---------------------------------------------------------------------------
// Timers (`timer.cpp`)
// ---------------------------------------------------------------------------

/// Which nudge release timer a callback belongs to (`nudge::un_nudge_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NudgeDirection {
    Left,
    Right,
    Up,
}

/// Timer callback identity, port of the `(callback, caller)` pairs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimerCallback {
    PlungerBallFeed(usize),
    PlungerPullback(usize),
    PlungerReleased(usize),
    Drain(usize),
    LightTimeout(usize),
    LightFlasher(usize),
    LightUndoOverride(usize),
    LightGroupAnim(usize),
    LightGroupNotify(usize),
    Bargraph(usize),
    TextBoxTimer(usize),
    WallTimer(usize),
    PopupTargetTimer(usize),
    SoloTargetTimer(usize),
    KickbackTimer(usize),
    BumperTimer(usize),
    RolloverTimer(usize),
    BlockerTimer(usize),
    KickoutTimer(usize),
    KickoutResetTimer(usize),
    SpinnerSpin(usize),
    HoleTimer(usize),
    SinkTimer(usize),
    TableEndGame,
    TableLightShow,
    TableTiltTimeout,
    TableReplay,
    DemoNewGameRestart(usize),
    DemoFlipLeft(usize),
    DemoFlipRight(usize),
    DemoUnFlipLeft(usize),
    DemoUnFlipRight(usize),
    DemoPlungerRelease(usize),
    LightRolloverFlagReset(usize),
    LightRolloverDelayExpired(usize),
    /// `nudge::un_nudge_*` — direction encodes which release timer fired.
    NudgeUnNudge(NudgeDirection),
    /// TTimer component (not constructed by this table, kept for parity).
    ControlTimer(usize),
}

#[derive(Debug, Clone)]
struct TimerEntry {
    id: i32,
    target_time: i32,
    callback: TimerCallback,
}

/// Port of the `timer` linked-list system (150 slots in the reference; the
/// Vec here is only the storage).
#[derive(Debug, Default)]
pub struct TimerSystem {
    active: Vec<TimerEntry>,
    next_id: i32,
}

impl Sim {
    /// Kill a timer id captured while a component-state borrow was live.
    pub(crate) fn timers_kill_cached(&mut self, id: i32) {
        self.timers.kill_id(id);
    }
}

impl TimerSystem {
    fn new() -> Self {
        Self {
            active: Vec::new(),
            next_id: 1,
        }
    }

    /// `timer::set` — inserts keeping the active list ordered by target
    /// time, new entries after equal targets.
    fn set(&mut self, time_s: f32, callback: TimerCallback, now: i32) -> i32 {
        let target = now + (time_s * 1000.0) as i32;
        // Index of the first entry with target > new target (insert before
        // it). The C++ scan walks prev/current while target >= current,
        // which lands the insertion exactly here.
        let pos = self.active.partition_point(|e| target >= e.target_time);
        let id = self.next_id;
        self.next_id += 1;
        if self.next_id <= 0 {
            self.next_id = 1;
        }
        self.active.insert(
            pos,
            TimerEntry {
                id,
                target_time: target,
                callback,
            },
        );
        id
    }

    /// `timer::kill(id)` — returns whether the timer was found.
    fn kill_id(&mut self, id: i32) -> bool {
        if let Some(pos) = self.active.iter().position(|e| e.id == id) {
            self.active.remove(pos);
            true
        } else {
            false
        }
    }

    /// `timer::kill(callback)` — removes every entry with this callback
    /// identity, preserving relative order. Unused in P1 scenarios (the
    /// `kill(id)` form covers every current call site) but part of the
    /// `timer.cpp` port.
    #[allow(dead_code)]
    pub(crate) fn kill_callback(&mut self, callback: &TimerCallback) -> usize {
        let before = self.active.len();
        self.active.retain(|e| &e.callback != callback);
        before - self.active.len()
    }

    fn is_empty(&self) -> bool {
        self.active.is_empty()
    }
}

// ---------------------------------------------------------------------------
// Edge manager (`TEdgeManager`)
// ---------------------------------------------------------------------------

/// One `TEdgeBox`: edges and fields in insertion order.
#[derive(Debug, Default, Clone)]
struct EdgeBox {
    edges: Vec<usize>,
    fields: Vec<usize>,
}

/// A registered field (`field_effect_type`); liveness reads the owner
/// component's `ActiveFlag` (the reference stores `ActiveFlagPtr`).
#[derive(Debug, Clone)]
pub(crate) struct FieldEffect {
    comp: usize,
    collision_group: i32,
}

/// Port of `TEdgeManager` — the 10x15 spatial grid. `max_x`/`max_y`/
/// `width`/`height` mirror the reference fields (used by later phases and
/// the dump); kept for parity.
#[derive(Debug)]
#[allow(dead_code)]
pub struct EdgeManager {
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
    width: f32,
    height: f32,
    max_box_x: i32,
    max_box_y: i32,
    advance_x: f32,
    advance_y: f32,
    boxes: Vec<EdgeBox>,
    fields: Vec<FieldEffect>,
}

impl EdgeManager {
    fn new(x_min: f32, y_min: f32, width: f32, height: f32) -> Self {
        let max_box_x = 10;
        let max_box_y = 15;
        Self {
            min_x: x_min,
            min_y: y_min,
            max_x: x_min + width,
            max_y: y_min + height,
            width,
            height,
            max_box_x,
            max_box_y,
            advance_x: width / max_box_x as f32,
            advance_y: height / max_box_y as f32,
            boxes: vec![EdgeBox::default(); (max_box_x * max_box_y) as usize],
            fields: Vec::new(),
        }
    }

    fn box_x(&self, x: f32) -> i32 {
        ((floorf((x - self.min_x) / self.advance_x)) as i32).clamp(0, self.max_box_x - 1)
    }

    fn box_y(&self, y: f32) -> i32 {
        ((floorf((y - self.min_y) / self.advance_y)) as i32).clamp(0, self.max_box_y - 1)
    }

    fn increment_box_x(&self, x: i32) -> i32 {
        (x + 1).min(self.max_box_x - 1)
    }

    fn increment_box_y(&self, y: i32) -> i32 {
        (y + 1).min(self.max_box_y - 1)
    }

    fn add_edge_to_box(&mut self, x: i32, y: i32, edge: usize) {
        let idx = (x + y * self.max_box_x) as usize;
        self.boxes[idx].edges.push(edge);
    }

    fn add_field_to_box(&mut self, x: i32, y: i32, field: usize) {
        let idx = (x + y * self.max_box_x) as usize;
        self.boxes[idx].fields.push(field);
    }
}

/// `floorf` (the reference uses C `floor` on floats).
fn floorf(v: f32) -> f32 {
    v.floor()
}

// ---------------------------------------------------------------------------
// Sim
// ---------------------------------------------------------------------------

/// One component: static identity + runtime state.
#[derive(Debug, Clone)]
pub struct Comp {
    pub kind: ComponentKind,
    pub group_index: i32,
    pub name: String,
    pub message_field: i32,
    pub active_flag: bool,
    pub control: Option<(ControlFn, &'static [i32])>,
    pub edges: Vec<usize>,
    /// `ListBitmap->size()` (bounds clamps read it).
    pub sprite_count: usize,
    /// Dump-visible collision fields (kept in sync with `st` threshold etc.
    /// for the runtime copies that mutate `Threshold`).
    pub st: CompState,
    /// Ramp plane data (`ramp_plane_type` runtime view) for `TRamp`.
    pub ramp_planes: Vec<RampPlaneData>,
    /// `TSound::SoundIndex`.
    pub sound_index: i32,
}

/// Runtime ramp plane (`ramp_plane_type`).
#[derive(Debug, Clone, Copy)]
pub struct RampPlaneData {
    pub ball_collision_offset: Vec3,
    pub v1: Vec2,
    pub v2: Vec2,
    pub v3: Vec2,
    pub field_force: Vec2,
}

/// Grouped per-kind message dispatch (`TPinballComponent::Message`).
impl Comp {}

/// The running simulation: the port of `pb::MainTable` plus the `pb`
/// globals the tick loop drives.
pub struct Sim {
    pub rng: TestRng,
    pub full_tilt_mode: bool,
    /// Components in construction order (`ComponentList`).
    pub comps: Vec<Comp>,
    /// Name -> component index (`find_component`); built once from
    /// `comps`, lookup-only.
    pub(crate) name_index: HashMap<u64, usize>,
    /// `BallList` order.
    pub balls: Vec<Ball>,
    /// `FlipperList` order (component indices).
    pub flippers: Vec<usize>,
    pub plunger: usize,
    pub drain: usize,
    pub demo: usize,
    pub light_group: usize,
    pub info_text_box: usize,
    pub miss_text_box: usize,
    /// All edges, flat (`Sim::edges[edge_ix]`).
    pub edges: Vec<Edge>,
    pub edge_manager: EdgeManager,
    pub(crate) timers: TimerSystem,
    // pb:: globals
    pub time_ticks: i32,
    pub time_ticks_remainder: f32,
    pub time_now: f32,
    pub time_next: f32,
    pub(crate) ball_max_speed: f32,
    pub(crate) ball_half_radius: f32,
    pub(crate) ball_to_ball_collision_distance: f32,
    pub(crate) collision_comp_offset: f32,
    pub(crate) gravity_dir_vect_mult: f32,
    pub(crate) gravity_dir_x: f32,
    pub(crate) gravity_dir_y: f32,
    /// `TTableLayer::GraityMult` (sic).
    pub(crate) gravity_mult: f32,
    /// Registered `field_effect_type`s (flat; boxes reference indices).
    pub(crate) fields: Vec<FieldEffect>,
    // TPinballTable state
    pub cur_score: i32,
    cur_score_e9: i32,
    pub ball_count: i32,
    pub max_ball_count: i32,
    pub(crate) player_count: i32,
    pub(crate) current_player: i32,
    pub multiball_count: i32,
    pub(crate) ball_in_drain_flag: i32,
    pub(crate) tilt_lock_flag: i32,
    pub(crate) bonus_score: i32,
    pub(crate) bonus_score_flag: bool,
    pub(crate) jackpot_score: i32,
    pub(crate) jackpot_score_flag: bool,
    pub(crate) score_multiplier: i32,
    pub(crate) score_added: i32,
    pub(crate) reflex_shot_score: i32,
    pub extra_balls: i32,
    pub(crate) unknown_p78: i32,
    pub(crate) end_game_timeout_timer: i32,
    pub(crate) light_show_timer: i32,
    pub(crate) replay_timer: i32,
    pub(crate) replay_active_flag: i32,
    pub(crate) tilt_timeout_timer: i32,
    pub(crate) multiball_flag: bool,
    pub(crate) cheats_used: i32,
    table_sound_index1: i32,
    table_sound_index2: i32,
    table_sound_index3: i32,
    pub(crate) plunger_position: Vec2,
    // plunger component's table link (PlungerPosition)
    // control globals
    pub(crate) table_unlimited_balls: bool,
    pub(crate) easy_mode: bool,
    pub(crate) waiting_deployment_flag: i32,
    pub(crate) extraball_light_flag: i32,
    pub(crate) ball_locked_counter: i32,
    pub nudge_count: f32,
    pub(crate) nudged_left: i32,
    pub(crate) nudged_right: i32,
    pub(crate) nudged_up: i32,
    pub(crate) nudge_timer: i32,
    pub(crate) game_mode_in_game: bool,
    /// Set while `ball_to_ball_collision` selects another ball as the
    /// collision edge (the `TBall` TEdgeSegment).
    pub(crate) ball_edge_target: Option<usize>,
    // sound plumbing
    pub sound_durations: Vec<f32>,
    /// Sounds recorded since the last tick dump (`trace_hook::OnSound`).
    pub tick_sounds: Vec<i32>,
    /// Text box message queues (index = component index).
    pub(crate) text_boxes: HashMap<usize, TextBoxState>,
    /// Whether the main light group exists (`MissionControl`'s lite198
    /// null-check).
    pub lite198: usize,
}

/// `TTextBoxMessage`.
#[derive(Debug, Clone)]
pub(crate) struct TextBoxMessage {
    text: String,
    /// `Time` — `-1.0` parks the message until cleared.
    time: f32,
    end_ticks: i32,
}

/// `TTextBox` message queue state.
#[derive(Debug, Default)]
pub(crate) struct TextBoxState {
    /// Queue head first; `CurrentMessage` is front.
    messages: Vec<TextBoxMessage>,
    /// `PreviousMessage` (last displayed).
    previous: Option<TextBoxMessage>,
    timer: i32,
}

/// Scenario-runner-facing constructor entry: builds the table the way
/// `TPinballTable`'s constructor (via `pb::init`) does.
pub fn build_sim(
    dat: &DatFile,
    full_tilt_mode: bool,
    rng_seed: u32,
    sound_durations: Vec<f32>,
) -> Result<Sim, crate::table::TableError> {
    let b = SimBuilder {
        dat,
        full_tilt_mode,
    };
    b.build(rng_seed, sound_durations)
}

struct SimBuilder<'a> {
    dat: &'a DatFile,
    full_tilt_mode: bool,
}

impl<'a> SimBuilder<'a> {
    fn loader(&self) -> Loader<'a> {
        Loader::new(self.dat)
    }
}

// Re-export maths pieces used by the runner crate.
pub use crate::maths as sim_maths;

// Construction (`TPinballTable` + component constructors) in `build.rs`;
// the tick loop, collisions and message handlers in `frame.rs` /
// `messages.rs`; the rules engine in `control.rs`.
mod build;
mod frame;
mod messages;
