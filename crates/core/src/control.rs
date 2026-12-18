// SPDX-License-Identifier: MIT
//! Rules engine — port of `control.cpp`: the per-component control
//! functions (`control::handler` dispatch), the `table_set_*` helpers,
//! `MissionControl` and the mission controllers the P1 traces exercise.

use crate::components::ComponentKind;
use crate::sim::*;

/// `Msg` ids used by the P1-visible strings; the reference reads them from
/// the resource table (English entries of `translations.cpp`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum StrId {
    String101,
    String102,
    String104,
    String105,
    String106,
    String107,
    String110,
    String111,
    String116,
    String117,
    String122,
    String125,
    String126,
    String127,
    String135,
    String136,
    String145,
    String146,
    String150,
    String151,
    String152,
    String153,
    String157,
    String158,
    String159,
    String160,
    String161,
    String162,
    String163,
    String164,
    String165,
    String166,
    String167,
    String168,
    String169,
    String170,
    String171,
    String172,
    String173,
    String174,
    String175,
    String176,
    String177,
    String178,
    String181,
    String182,
    String183,
    String184,
    String194,
    String195,
    String196,
    String197,
    String198,
    String205,
    String206,
    String207,
    String210,
    String217,
    String277,
}

/// English resource strings (`get_rc_string`).
pub fn rc_string(id: StrId) -> &'static str {
    match id {
        StrId::String101 => "Replay Awarded",
        StrId::String102 => "Ball Locked",
        StrId::String104 => "Bonus Awarded\n%ld",
        StrId::String105 => "Bonus Activated",
        StrId::String106 => "Weapons Upgraded",
        StrId::String107 => "Engine Upgraded",
        StrId::String110 => "Extra Ball",
        StrId::String111 => "Reflex Shot Award\n%ld",
        StrId::String116 => "Jackpot Activated",
        StrId::String117 => "Multiball",
        StrId::String122 => "Skill Shot\n%ld",
        StrId::String125 => "F2 Starts New Game",
        StrId::String126 => "Careful...",
        StrId::String127 => "Player 1",
        StrId::String135 => "Game Over",
        StrId::String136 => "TILT!",
        StrId::String145 => "Ship Re-Fueled",
        StrId::String146 => "Gravity Well",
        StrId::String150 => "Wormhole",
        StrId::String151 => "Awaiting Deployment",
        StrId::String152 => "Flags Upgraded",
        StrId::String153 => "Bonus Hold",
        StrId::String157 => "Field Multiplier 2x",
        StrId::String158 => "Field Multiplier 3x",
        StrId::String159 => "Field Multiplier 5x",
        StrId::String160 => "Field Multiplier 10x",
        StrId::String161 => "Launch Training",
        StrId::String162 => "Reentry Training",
        StrId::String163 => "Launch Training",
        StrId::String164 => "Reentry Training",
        StrId::String165 => "Science Mission",
        StrId::String166 => "Stray Comet",
        StrId::String167 => "Black Hole Threat",
        StrId::String168 => "Space Radiation",
        StrId::String169 => "Bug Hunt",
        StrId::String170 => "Alien Menace",
        StrId::String171 => "Rescue Mission",
        StrId::String172 => "Satellite",
        StrId::String173 => "Reconnaissance",
        StrId::String174 => "Doomsday Machine",
        StrId::String175 => "Cosmic Plague",
        StrId::String176 => "Secret Mission",
        StrId::String177 => "Time Warp",
        StrId::String178 => "Mission Accepted\n%ld",
        StrId::String181 => "Black Hole\n%ld",
        StrId::String182 => "Gravity Normalized\n%ld",
        StrId::String183 => "Gravity Well\n%ld",
        StrId::String184 => "Promotion to %s",
        StrId::String194 => "Wormhole Opened",
        StrId::String195 => "Crash Bonus\n%ld",
        StrId::String196 => "Replay Ball",
        StrId::String197 => "Re-Deploy",
        StrId::String198 => "Player 1 Shoot Again",
        StrId::String205 => "Hit Mission Targets To Select Mission",
        StrId::String206 => "Re-Fuel Ship",
        StrId::String207 => "Launch Ramp To Accept %s Mission",
        StrId::String210 => "Mission Aborted",
        StrId::String217 => "Warning -- Low Fuel",
        StrId::String277 => "HIGH SCORE",
    }
}

/// `control::mission_select_scores` — payout per accepted mission
/// (indexed by `lite56.MessageField - 2`).
#[rustfmt::skip]
const MISSION_SELECT_SCORES: [i32; 17] = [
    10000, 10000, 10000, 10000,
    20000, 20000, 20000, 20000, 20000, 20000, 20000, 20000, 20000,
    30000, 30000, 30000, 30000,
];

impl Sim {
    /// `TPinballComponent::get_scoring`.
    fn get_scoring(&self, comp: usize, index: usize) -> i32 {
        match self.comps[comp].control {
            None => 0,
            Some((_, scores)) => scores.get(index).copied().unwrap_or(0),
        }
    }

    /// `control::handler`.
    pub fn control_handler(&mut self, code: i32, comp: usize) {
        let control = self.comps[comp].control.map(|(f, _)| f);
        if let Some(f) = control {
            self.run_control_fn(f, code, comp);
        }
        self.mission_control(code, comp);
    }

    /// `control::table_control_handler`.
    pub fn table_control_handler(&mut self, code: i32) {
        if code == codes::SET_TILT_LOCK {
            self.table_unlimited_balls = false;
            let lite77 = self.comp_by_name("lite77");
            self.comp_message(lite77, codes::TLIGHT_FLASHER_START_TIMED, 0.0);
        }
    }

    /// `control::SpecialAddScore`.
    pub fn special_add_score(&mut self, score: i32) -> i32 {
        let bonus = self.bonus_score_flag;
        let jackpot = self.jackpot_score_flag;
        let score_mult = self.score_multiplier;

        self.bonus_score_flag = false;
        self.jackpot_score_flag = false;
        self.score_multiplier = 0;
        let added = self.add_score(score);
        self.bonus_score_flag = bonus;
        self.jackpot_score_flag = jackpot;
        self.score_multiplier = score_mult;
        added
    }

    /// `control::table_add_extra_ball`.
    fn table_add_extra_ball(&mut self, count: f32) {
        self.extra_balls += 1;
        let soundwave28 = self.comp_by_name("soundwave28");
        self.play_sound(self.comps[soundwave28].sound_index);
        let text = rc_string(StrId::String110);
        self.info_text_display(text, count);
    }

    fn table_set_bonus_hold(&mut self) {
        let lite58 = self.comp_by_name("lite58");
        self.comp_message(lite58, codes::TLIGHT_RESET_AND_TURN_ON, 0.0);
        let text = rc_string(StrId::String153);
        self.info_text_display(text, 2.0);
    }

    fn table_set_bonus(&mut self) {
        self.bonus_score_flag = true;
        let lite59 = self.comp_by_name("lite59");
        self.comp_message(lite59, codes::TLIGHT_TURN_ON_TIMED, 60.0);
        let text = rc_string(StrId::String105);
        self.info_text_display(text, 2.0);
    }

    fn table_set_jackpot(&mut self) {
        self.jackpot_score_flag = true;
        let lite60 = self.comp_by_name("lite60");
        self.comp_message(lite60, codes::TLIGHT_TURN_ON_TIMED, 60.0);
        let text = rc_string(StrId::String116);
        self.info_text_display(text, 2.0);
    }

    fn table_set_flag_lights(&mut self) {
        for name in ["lite20", "lite19", "lite61"] {
            let c = self.comp_by_name(name);
            self.comp_message(c, codes::TLIGHT_TURN_ON_TIMED, 60.0);
        }
        let text = rc_string(StrId::String152);
        self.info_text_display(text, 2.0);
    }

    /// `control::AdvanceWormHoleDestination`.
    fn advance_worm_hole_destination(&mut self, flag: i32) {
        let lite198 = self.lite198;
        let lite198_msg = self.comps[lite198].message_field;
        if lite198_msg != 16 && lite198_msg != 22 && lite198_msg != 23 {
            let lite4 = self.comp_by_name("lite4");
            let lite4_msg = self.comps[lite4].message_field;
            if flag != 0 || lite4_msg != 0 {
                let mut val1 = lite4_msg + 1;
                let mut val2 = val1;
                if val1 == 4 {
                    val1 = 1;
                    val2 = 1;
                }
                let bsink = self.comp_by_name("bsink_arrow_lights");
                self.light_group_message(bsink, codes::TLIGHT_SET_MESSAGE_FIELD, val2 as f32);
                self.light_group_message(
                    bsink,
                    codes::TLIGHT_SET_ON_STATE_BMP_INDEX,
                    (3 - val1) as f32,
                );
                if !self.light_is_on(lite4) {
                    let worm_hole_lights = self.comp_by_name("worm_hole_lights");
                    self.light_group_message(
                        worm_hole_lights,
                        codes::TLIGHT_RESET_AND_TURN_ON,
                        0.0,
                    );
                    self.light_group_message(bsink, codes::TLIGHT_RESET_AND_TURN_ON, 0.0);
                }
            }
        }
    }

    /// Per-control-function dispatch (`component_control::ControlFunc`).
    fn run_control_fn(&mut self, f: ControlFn, code: i32, comp: usize) {
        match f {
            ControlFn::Bumper => {
                if code == codes::CONTROL_COLLISION {
                    let bmp = self.comps[comp].st.bmp_index;
                    let score = self.get_scoring(comp, bmp.max(0) as usize);
                    self.add_score(score);
                }
            }
            ControlFn::FlipperRebounder1 => {
                if code == codes::CONTROL_COLLISION {
                    let lite84 = self.comp_by_name("lite84");
                    self.comp_message(lite84, codes::TLIGHT_TURN_ON_TIMED, 0.1);
                    let score = self.get_scoring(comp, 0);
                    self.add_score(score);
                }
            }
            ControlFn::FlipperRebounder2 => {
                if code == codes::CONTROL_COLLISION {
                    let lite85 = self.comp_by_name("lite85");
                    self.comp_message(lite85, codes::TLIGHT_TURN_ON_TIMED, 0.1);
                    let score = self.get_scoring(comp, 0);
                    self.add_score(score);
                }
            }
            ControlFn::Rebounder => {
                if code == codes::CONTROL_COLLISION {
                    let score = self.get_scoring(comp, 0);
                    self.add_score(score);
                }
            }
            ControlFn::LeftKicker => {
                if code == codes::CONTROL_TIMER_EXPIRED && !self.easy_mode {
                    let gate1 = self.comp_by_name("v_gate1");
                    self.comp_message(gate1, codes::TGATE_ENABLE, 0.0);
                }
            }
            ControlFn::RightKicker => {
                if code == codes::CONTROL_TIMER_EXPIRED && !self.easy_mode {
                    let gate2 = self.comp_by_name("v_gate2");
                    self.comp_message(gate2, codes::TGATE_ENABLE, 0.0);
                }
            }
            ControlFn::LeftKickerGate => {
                if code == codes::TGATE_DISABLE {
                    let lite30 = self.comp_by_name("lite30");
                    self.comp_message(lite30, codes::TLIGHT_FLASHER_START_TIMED_THEN_STAY_ON, 5.0);
                    let lite196 = self.comp_by_name("lite196");
                    self.comp_message(lite196, codes::TLIGHT_FLASHER_START_TIMED, 5.0);
                } else if code == codes::TGATE_ENABLE {
                    let lite30 = self.comp_by_name("lite30");
                    self.comp_message(lite30, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
                    let lite196 = self.comp_by_name("lite196");
                    self.comp_message(lite196, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
                }
            }
            ControlFn::RightKickerGate => {
                if code == codes::TGATE_DISABLE {
                    let lite29 = self.comp_by_name("lite29");
                    self.comp_message(lite29, codes::TLIGHT_FLASHER_START_TIMED_THEN_STAY_ON, 5.0);
                    let lite195 = self.comp_by_name("lite195");
                    self.comp_message(lite195, codes::TLIGHT_FLASHER_START_TIMED, 5.0);
                } else if code == codes::TGATE_ENABLE {
                    let lite29 = self.comp_by_name("lite29");
                    self.comp_message(lite29, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
                    let lite195 = self.comp_by_name("lite195");
                    self.comp_message(lite195, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
                }
            }
            ControlFn::DeploymentChuteToEscapeChuteOneWay => {
                if code == codes::CONTROL_COLLISION {
                    let skill = self.comp_by_name("skill_shot_lights");
                    let count = self.light_group_on_count(skill);
                    if count != 0 {
                        let soundwave3 = self.comp_by_name("soundwave3");
                        self.play_sound(self.comps[soundwave3].sound_index);
                        let score = self.get_scoring(comp, (count - 1) as usize);
                        let added = self.add_score(score);
                        // STRING122 = "Skill Shot\n%ld"
                        let text = format!("Skill Shot\n{added}");
                        self.info_text_display(&text, 2.0);
                        let lite56 = self.comp_by_name("lite56");
                        if !self.light_is_on(lite56) {
                            for name in ["l_trek_lights", "r_trek_lights"] {
                                let c = self.comp_by_name(name);
                                self.light_group_message(c, codes::TLIGHT_GROUP_RESET, 0.0);
                                self.light_group_message(c, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
                            }
                        }
                        self.light_group_message(skill, codes::TLIGHT_GROUP_FLASH_WHEN_ON, 1.0);
                    }
                }
            }
            ControlFn::DeploymentChuteToTableOneWay => {
                if code == codes::CONTROL_COLLISION {
                    let skill = self.comp_by_name("skill_shot_lights");
                    self.light_group_message(skill, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
                }
            }
            ControlFn::DrainBallBlocker => self.drain_ball_blocker_control(code, comp),
            ControlFn::LaunchRamp => self.launch_ramp_control(code, comp),
            ControlFn::LaunchRampHole => {
                if code == codes::CONTROL_BALL_RELEASED {
                    let lite54 = self.comp_by_name("lite54");
                    self.comp_message(lite54, codes::TLIGHT_FLASHER_START_TIMED, 5.0);
                }
            }
            ControlFn::ReentryLanesRollover => self.reentry_lanes_rollover_control(code, comp),
            ControlFn::LaunchLanesRollover => self.launch_lanes_rollover_control(code, comp),
            ControlFn::BumperGroup => {
                if code == codes::CONTROL_NOTIFY_TIMER_EXPIRED {
                    self.comp_message(comp, codes::TLIGHT_GROUP_RESTART_NOTIFY_TIMER, 60.0);
                    self.comp_message(comp, codes::TLIGHT_DEC_ON_STATE_BMP_INDEX, 0.0);
                }
            }
            ControlFn::OutLaneRollover => self.out_lane_rollover_control(code, comp),
            ControlFn::ExtraBallLight => self.extra_ball_light_control(code),
            ControlFn::ReturnLaneRollover => self.return_lane_rollover_control(code, comp),
            ControlFn::BonusLaneRollover => self.bonus_lane_rollover_control(code, comp),
            ControlFn::FuelRollover1
            | ControlFn::FuelRollover2
            | ControlFn::FuelRollover3
            | ControlFn::FuelRollover4
            | ControlFn::FuelRollover5
            | ControlFn::FuelRollover6 => {
                self.fuel_rollover_control(code, comp, f);
            }
            ControlFn::Flag => self.flag_control(code, comp),
            ControlFn::HyperspaceKickOut => {}
            ControlFn::HyperspaceLightGroup => {
                self.hyperspace_light_group_control(code, comp);
            }
            ControlFn::WormHole => self.worm_hole_control(code, comp),
            // TFlipperExtend == TLightTurnOn (code 1): each flip steps the
            // "bumper increment" lane lights one position (control.cpp
            // LeftFlipperControl/RightFlipperControl).
            ControlFn::LeftFlipper => {
                if code == codes::TLIGHT_TURN_ON {
                    let bmpr = self.comp_by_name("bmpr_inc_lights");
                    self.light_group_message(bmpr, codes::TLIGHT_GROUP_STEP_BACKWARD, 0.0);
                    let ramp_bmpr = self.comp_by_name("ramp_bmpr_inc_lights");
                    self.light_group_message(ramp_bmpr, codes::TLIGHT_GROUP_STEP_BACKWARD, 0.0);
                }
            }
            ControlFn::RightFlipper => {
                if code == codes::TLIGHT_TURN_ON {
                    let bmpr = self.comp_by_name("bmpr_inc_lights");
                    self.light_group_message(bmpr, codes::TLIGHT_GROUP_STEP_FORWARD, 0.0);
                    let ramp_bmpr = self.comp_by_name("ramp_bmpr_inc_lights");
                    self.light_group_message(ramp_bmpr, codes::TLIGHT_GROUP_STEP_FORWARD, 0.0);
                }
            }
            ControlFn::Plunger => self.plunger_control(code),
            ControlFn::BoosterTarget => self.booster_target_control(code, comp),
            ControlFn::JackpotLight => {
                // The lite60 60s TurnOnTimed expiry clears the jackpot flag
                // (control.cpp:1848-1852).
                if code == codes::CONTROL_TIMER_EXPIRED {
                    self.jackpot_score_flag = false;
                }
            }
            ControlFn::BonusLight => {
                if code == codes::CONTROL_TIMER_EXPIRED {
                    self.bonus_score_flag = false;
                }
            }
            ControlFn::MedalTarget => self.medal_target_control(code, comp),
            ControlFn::MedalLightGroup => {
                self.medal_light_group_control(code, comp);
            }
            ControlFn::MultiplierTarget => self.multiplier_target_control(code, comp),
            ControlFn::MultiplierLightGroup => {
                self.multiplier_light_group_control(code, comp);
            }
            ControlFn::FuelSpotTarget => self.fuel_spot_target_control(code, comp),
            ControlFn::MissionSpotTarget => self.mission_spot_target_control(code, comp),
            ControlFn::LeftHazardSpotTarget | ControlFn::RightHazardSpotTarget => {
                self.hazard_spot_target_control(code, comp, f);
            }
            ControlFn::WormHoleDestination => {
                if code == codes::CONTROL_COLLISION {
                    let lite110 = self.comp_by_name("lite110");
                    if !self.light_is_on(lite110) {
                        self.comp_message(
                            lite110,
                            codes::TLIGHT_FLASHER_START_TIMED_THEN_STAY_ON,
                            3.0,
                        );
                        let text = rc_string(StrId::String194);
                        self.info_text_display(text, 2.0);
                    }
                    let score = self.get_scoring(comp, 0);
                    self.add_score(score);
                    self.advance_worm_hole_destination(1);
                }
            }
            ControlFn::SpaceWarpRollover => {
                if code == codes::CONTROL_COLLISION {
                    for name in ["lite27", "lite28"] {
                        let c = self.comp_by_name(name);
                        self.comp_message(c, codes::TLIGHT_RESET_AND_TURN_ON, 0.0);
                    }
                }
            }
            ControlFn::BlackHoleKickout => {
                if code == codes::CONTROL_COLLISION {
                    let added = self.add_score(self.get_scoring(comp, 0));
                    let text = format!("Black Hole\n{added}");
                    self.info_text_display(&text, 2.0);
                    self.kickout_restart_timer(comp, -1.0);
                }
            }
            ControlFn::GravityWellKickout => self.gravity_well_kickout_control(code, comp),
            ControlFn::BallDrain => self.ball_drain_control(code),
            ControlFn::SkillShotGate1 => self.skill_shot_gate_control(code, 1),
            ControlFn::SkillShotGate2 => self.skill_shot_gate_control(code, 2),
            ControlFn::SkillShotGate3 => self.skill_shot_gate_control(code, 3),
            ControlFn::SkillShotGate4 => self.skill_shot_gate_control(code, 4),
            ControlFn::SkillShotGate5 => self.skill_shot_gate_control(code, 5),
            ControlFn::SkillShotGate6 => self.skill_shot_gate_control(code, 6),
            ControlFn::ShootAgainLight => {
                if code == codes::CONTROL_TIMER_EXPIRED {
                    let mf = self.comps[comp].message_field;
                    if mf != 0 {
                        self.comps[comp].message_field = 0;
                    } else {
                        self.comp_message(
                            comp,
                            codes::TLIGHT_FLASHER_START_TIMED_THEN_STAY_OFF,
                            5.0,
                        );
                        self.comps[comp].message_field = 1;
                    }
                }
            }
            ControlFn::EscapeChuteSink => {
                if code == codes::CONTROL_COLLISION {
                    self.comp_message(comp, codes::TSINK_RESET_TIMER, -1.0);
                }
            }
        }
    }

    /// Light on test (`TLight::light_on`): on || toggled on || flasher on.
    pub fn light_is_on(&self, comp: usize) -> bool {
        let st = &self.comps[comp].st;
        st.light_on_flag || st.toggled_on_flag || st.flasher_on_flag
    }

    /// Light-group on count (`TLightGroupGetOnCount`); the bargraph
    /// returns its TimeIndex instead.
    pub fn light_group_on_count(&self, comp: usize) -> i32 {
        if self.comps[comp].kind == ComponentKind::LightBargraph {
            return self.comps[comp].st.time_index;
        }
        self.comps[comp]
            .st
            .light_list
            .iter()
            .filter(|&&l| self.comps[l].st.light_on_flag)
            .count() as i32
    }

    /// Light-group light count (`TLightGroupGetLightCount`).
    fn light_group_light_count(&self, comp: usize) -> i32 {
        self.comps[comp].st.light_list.len() as i32
    }

    /// Light-group message field 2 (`TLightGroupGetMessage2`).
    fn light_group_message2(&self, comp: usize) -> i32 {
        self.comps[comp].st.message_field2
    }

    /// Sound component play (`TSound::Play`).
    fn play_sound_comp(&mut self, comp: usize) -> f32 {
        let index = self.comps[comp].sound_index;
        self.play_sound(index)
    }

    // ------------------------------------------------------------------
    // Control function bodies
    // ------------------------------------------------------------------

    /// `control::ReentryLanesRolloverControl`.
    fn reentry_lanes_rollover_control(&mut self, code: i32, comp: usize) {
        if code != codes::CONTROL_COLLISION {
            return;
        }
        let lite56 = self.comp_by_name("lite56");
        let l_trek = self.comp_by_name("l_trek_lights");
        let r_trek = self.comp_by_name("r_trek_lights");
        if !self.light_is_on(lite56) && self.light_group_message2(l_trek) != 0 {
            self.light_group_message(l_trek, codes::TLIGHT_GROUP_RESET, 0.0);
            self.light_group_message(l_trek, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
            self.light_group_message(r_trek, codes::TLIGHT_GROUP_RESET, 0.0);
            self.light_group_message(r_trek, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
        }

        let roll3 = self.comp_by_name("a_roll3");
        let roll2 = self.comp_by_name("a_roll2");
        let litename = if comp == roll3 {
            "lite8"
        } else if comp == roll2 {
            "lite9"
        } else {
            "lite10"
        };
        let light = self.comp_by_name(litename);
        if !self.comps[light].st.flasher_on_flag {
            if self.comps[light].st.light_on_flag {
                if !self.full_tilt_mode {
                    self.comp_message(light, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
                }
            } else {
                self.comp_message(light, codes::TLIGHT_RESET_AND_TURN_ON, 0.0);
                let bmpr_inc_lights = self.comp_by_name("bmpr_inc_lights");
                let active_count = self.light_group_on_count(bmpr_inc_lights);
                if active_count == self.light_group_light_count(bmpr_inc_lights) {
                    self.light_group_message(
                        bmpr_inc_lights,
                        codes::TLIGHT_FLASHER_START_TIMED,
                        5.0,
                    );
                    self.light_group_message(bmpr_inc_lights, codes::TLIGHT_TURN_OFF, 0.0);
                    let bump1 = self.comp_by_name("a_bump1");
                    if self.comps[bump1].st.bmp_index < 3 {
                        let attack_bump = self.comp_by_name("attack_bumpers");
                        self.component_group_message(
                            attack_bump,
                            codes::TLIGHT_INC_ON_STATE_BMP_INDEX,
                            0.0,
                        );
                        let text = rc_string(StrId::String106);
                        self.info_text_display(text, 2.0);
                    }
                    let attack_bump = self.comp_by_name("attack_bumpers");
                    self.component_group_message(
                        attack_bump,
                        codes::TLIGHT_GROUP_RESTART_NOTIFY_TIMER,
                        60.0,
                    );
                }
            }
        }
        let score = self.get_scoring(comp, 0);
        self.add_score(score);
    }

    /// `control::LaunchLanesRolloverControl`.
    fn launch_lanes_rollover_control(&mut self, code: i32, comp: usize) {
        if code != codes::CONTROL_COLLISION {
            return;
        }
        let roll112 = self.comp_by_name("a_roll112");
        let roll111 = self.comp_by_name("a_roll111");
        let litename = if comp == roll112 {
            "lite171"
        } else if comp == roll111 {
            "lite170"
        } else {
            "lite169"
        };
        let light = self.comp_by_name(litename);
        if !self.comps[light].st.flasher_on_flag {
            if self.comps[light].st.light_on_flag {
                if !self.full_tilt_mode {
                    self.comp_message(light, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
                }
            } else {
                self.comp_message(light, codes::TLIGHT_RESET_AND_TURN_ON, 0.0);
                let ramp_bmpr_inc_lights = self.comp_by_name("ramp_bmpr_inc_lights");
                let on_count = self.light_group_on_count(ramp_bmpr_inc_lights);
                if on_count == self.light_group_light_count(ramp_bmpr_inc_lights) {
                    self.light_group_message(
                        ramp_bmpr_inc_lights,
                        codes::TLIGHT_FLASHER_START_TIMED,
                        5.0,
                    );
                    self.light_group_message(ramp_bmpr_inc_lights, codes::TLIGHT_TURN_OFF, 0.0);
                    let bump5 = self.comp_by_name("a_bump5");
                    if self.comps[bump5].st.bmp_index < 3 {
                        let launch_bump = self.comp_by_name("launch_bumpers");
                        self.component_group_message(
                            launch_bump,
                            codes::TLIGHT_INC_ON_STATE_BMP_INDEX,
                            0.0,
                        );
                        let text = rc_string(StrId::String107);
                        self.info_text_display(text, 2.0);
                    }
                    let launch_bump = self.comp_by_name("launch_bumpers");
                    self.component_group_message(
                        launch_bump,
                        codes::TLIGHT_GROUP_RESTART_NOTIFY_TIMER,
                        60.0,
                    );
                }
            }
        }
        let score = self.get_scoring(comp, 0);
        self.add_score(score);
    }

    /// `control::OutLaneRolloverControl`.
    fn out_lane_rollover_control(&mut self, code: i32, comp: usize) {
        if code != codes::CONTROL_COLLISION {
            return;
        }
        let lite17 = self.comp_by_name("lite17");
        let lite18 = self.comp_by_name("lite18");
        if self.light_is_on(lite17) || self.light_is_on(lite18) {
            self.table_add_extra_ball(2.0);
            self.comp_message(lite17, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
            self.comp_message(lite18, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
        } else {
            let soundwave26 = self.comp_by_name("soundwave26");
            self.play_sound_comp(soundwave26);
        }
        let roll4 = self.comp_by_name("a_roll4");
        let lite30 = self.comp_by_name("lite30");
        if comp == roll4 {
            if self.light_is_on(lite30) {
                self.comp_message(lite30, codes::TLIGHT_FLASHER_START, 0.0);
                let lite196 = self.comp_by_name("lite196");
                self.comp_message(lite196, codes::TLIGHT_FLASHER_START, 0.0);
            }
        } else {
            let lite29 = self.comp_by_name("lite29");
            if self.light_is_on(lite29) {
                self.comp_message(lite29, codes::TLIGHT_FLASHER_START, 0.0);
                let lite195 = self.comp_by_name("lite195");
                self.comp_message(lite195, codes::TLIGHT_FLASHER_START, 0.0);
            }
        }
        let score = self.get_scoring(comp, 0);
        self.add_score(score);
    }

    /// `control::ExtraBallLightControl`.
    fn extra_ball_light_control(&mut self, code: i32) {
        if code == codes::TLIGHT_RESET_AND_TURN_ON {
            let lite17 = self.comp_by_name("lite17");
            self.comp_message(lite17, codes::TLIGHT_TURN_ON_TIMED, 55.0);
            let lite18 = self.comp_by_name("lite18");
            self.comp_message(lite18, codes::TLIGHT_TURN_ON_TIMED, 55.0);
            self.extraball_light_flag = 1;
        } else if code == codes::CONTROL_TIMER_EXPIRED && self.extraball_light_flag != 0 {
            let lite17 = self.comp_by_name("lite17");
            self.comp_message(lite17, codes::TLIGHT_FLASHER_START_TIMED, 5.0);
            let lite18 = self.comp_by_name("lite18");
            self.comp_message(lite18, codes::TLIGHT_FLASHER_START_TIMED, 5.0);
            self.extraball_light_flag = 0;
        }
    }

    /// `control::ReturnLaneRolloverControl`.
    fn return_lane_rollover_control(&mut self, code: i32, comp: usize) {
        if code != codes::CONTROL_COLLISION {
            return;
        }
        let roll6 = self.comp_by_name("a_roll6");
        let roll7 = self.comp_by_name("a_roll7");
        if comp == roll6 || comp == roll7 {
            let litename = if comp == roll6 { "lite27" } else { "lite28" };
            let lite = self.comp_by_name(litename);
            if self.light_is_on(lite) {
                let lite59 = self.comp_by_name("lite59");
                self.comp_message(lite59, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
                self.comp_message(lite, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
                let score = self.get_scoring(comp, 1);
                self.add_score(score);
            } else {
                let score = self.get_scoring(comp, 0);
                self.add_score(score);
            }
        }
    }

    /// `control::BonusLaneRolloverControl`.
    fn bonus_lane_rollover_control(&mut self, code: i32, comp: usize) {
        if code != codes::CONTROL_COLLISION {
            return;
        }
        let lite16 = self.comp_by_name("lite16");
        if self.light_is_on(lite16) {
            let bonus = self.bonus_score;
            let added = self.special_add_score(bonus);
            let text = format!("Bonus Awarded\n{added}");
            self.info_text_display(&text, 2.0);
            self.comp_message(lite16, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
            let soundwave50_1 = self.comp_by_name("soundwave50");
            self.play_sound_comp(soundwave50_1);
        } else {
            let score = self.get_scoring(comp, 0);
            self.add_score(score);
            let soundwave25 = self.comp_by_name("soundwave25");
            self.play_sound_comp(soundwave25);
            let text = rc_string(StrId::String145);
            self.info_text_display(text, 2.0);
        }
        let bargraph = self.comp_by_name("fuel_bargraph");
        self.bargraph_message(bargraph, codes::TLIGHT_GROUP_TOGGLE_SPLIT_INDEX, 11.0);
    }

    /// `control::FuelRollover1Control` and siblings.
    fn fuel_rollover_control(&mut self, code: i32, comp: usize, f: ControlFn) {
        if code != codes::CONTROL_COLLISION {
            return;
        }
        let bargraph = self.comp_by_name("fuel_bargraph");
        let (threshold, litename, split) = match f {
            ControlFn::FuelRollover1 => (1, "literoll179", 1.0),
            ControlFn::FuelRollover2 => (3, "literoll180", 3.0),
            ControlFn::FuelRollover3 => (5, "literoll181", 5.0),
            ControlFn::FuelRollover4 => (7, "literoll182", 7.0),
            ControlFn::FuelRollover5 => (9, "literoll183", 9.0),
            _ => (11, "literoll184", 11.0),
        };
        let on_count = self.bargraph_on_count(bargraph);
        if on_count > threshold {
            let lite = self.comp_by_name(litename);
            self.comp_message(lite, codes::TLIGHT_TURN_OFF_TIMED, 0.05);
        } else {
            self.bargraph_message(bargraph, codes::TLIGHT_GROUP_TOGGLE_SPLIT_INDEX, split);
            let text = rc_string(StrId::String145);
            self.info_text_display(text, 2.0);
        }
        let score = self.get_scoring(comp, 0);
        self.add_score(score);
    }

    /// `control::FlagControl`.
    fn flag_control(&mut self, code: i32, comp: usize) {
        if code == codes::CONTROL_SPINNER_LOOP_RESET {
            self.advance_worm_hole_destination(0);
        } else if code == codes::CONTROL_COLLISION {
            let lite20 = self.comp_by_name("lite20");
            let index = usize::from(self.light_is_on(lite20));
            let score = self.get_scoring(comp, index);
            self.add_score(score);
        }
    }

    /// `control::HyperspaceLightGroupControl`.
    fn hyperspace_light_group_control(&mut self, code: i32, comp: usize) {
        match code {
            codes::TLIGHT_GROUP_NULL => {
                self.comp_message(comp, codes::TLIGHT_TURN_OFF, 0.0);
            }
            codes::TLIGHT_GROUP_RESET_AND_TURN_ON => {
                self.light_group_message(comp, codes::TLIGHT_GROUP_RESET_AND_TURN_ON, 2.0);
                self.light_group_message(comp, codes::TLIGHT_GROUP_RESTART_NOTIFY_TIMER, 60.0);
            }
            codes::CONTROL_NOTIFY_TIMER_EXPIRED => {
                self.light_group_message(comp, codes::TLIGHT_GROUP_OFFSET_ANIMATION_BACKWARD, 0.0);
                if self.light_group_on_count(comp) != 0 {
                    self.light_group_message(comp, codes::TLIGHT_GROUP_RESTART_NOTIFY_TIMER, 60.0);
                }
            }
            _ => {}
        }
    }

    /// `control::WormHoleControl`.
    fn worm_hole_control(&mut self, code: i32, comp: usize) {
        if code != codes::CONTROL_COLLISION {
            return;
        }
        let sink1 = self.comp_by_name("v_sink1");
        let sink2 = self.comp_by_name("v_sink2");
        let sink_flag = if comp != sink1 {
            (i32::from(comp != sink2)) + 1
        } else {
            0
        };
        let lite4 = self.comp_by_name("lite4");
        let lite4_msg = self.comps[lite4].message_field;
        if lite4_msg != 0 {
            self.comps[lite4].message_field = 0;
            for name in ["worm_hole_lights", "bsink_arrow_lights"] {
                let c = self.comp_by_name(name);
                self.light_group_message(c, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
            }
            let lite110 = self.comp_by_name("lite110");
            self.comp_message(lite110, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
            if lite4_msg == sink_flag + 1 {
                if self.multiball_flag {
                    if self.multiball_count == 1 {
                        self.table_bump_ball_sink_lock();
                        self.add_score(10000);
                        return;
                    }
                    self.table_set_replay(4.0);
                    self.add_score(50000);
                } else {
                    self.table_set_replay(4.0);
                    let score = self.get_scoring(comp, 1);
                    self.add_score(score);
                }
                let text = rc_string(StrId::String150);
                self.info_text_display(text, 2.0);
                let timer_time = self.comps[comp].st.sink_timer_time;
                let (light1, light2, sink) = wormhole_arrays(sink_flag as usize);
                let l1 = self.comp_by_name(light1);
                self.comp_message(
                    l1,
                    codes::TLIGHT_FLASHER_START_TIMED_THEN_STAY_OFF,
                    timer_time,
                );
                let l2 = self.comp_by_name(light2);
                self.comp_message(
                    l2,
                    codes::TLIGHT_SET_ON_STATE_BMP_INDEX,
                    (2 - sink_flag) as f32,
                );
                self.comp_message(
                    l2,
                    codes::TLIGHT_FLASHER_START_TIMED_THEN_STAY_OFF,
                    timer_time,
                );
                let s = self.comp_by_name(sink);
                self.comp_message(s, codes::TSINK_RESET_TIMER, timer_time);
                return;
            }
            let score = self.get_scoring(comp, 2);
            self.add_score(score);
            let sink_flag2 = (lite4_msg - 1) as usize;
            self.wormhole_retarget(comp, sink_flag2);
        } else {
            let score = self.get_scoring(comp, 0);
            self.add_score(score);
            self.wormhole_retarget(comp, sink_flag as usize);
        }
    }

    fn wormhole_retarget(&mut self, sink_comp: usize, sink_flag2: usize) {
        let timer_time = self.comps[sink_comp].st.sink_timer_time;
        let (light1, light2, sink) = wormhole_arrays(sink_flag2);
        let l1 = self.comp_by_name(light1);
        self.comp_message(
            l1,
            codes::TLIGHT_FLASHER_START_TIMED_THEN_STAY_OFF,
            timer_time,
        );
        let l2 = self.comp_by_name(light2);
        self.comp_message(
            l2,
            codes::TLIGHT_SET_ON_STATE_BMP_INDEX,
            (2 - sink_flag2 as i32) as f32,
        );
        self.comp_message(
            l2,
            codes::TLIGHT_FLASHER_START_TIMED_THEN_STAY_OFF,
            timer_time,
        );
        let s = self.comp_by_name(sink);
        self.comp_message(s, codes::TSINK_RESET_TIMER, timer_time);
        let text = rc_string(StrId::String150);
        self.info_text_display(text, 2.0);
    }

    fn table_set_replay(&mut self, value: f32) {
        let lite199 = self.comp_by_name("lite199");
        self.comp_message(lite199, codes::TLIGHT_RESET_AND_TURN_ON, 0.0);
        let text = rc_string(StrId::String101);
        self.info_text_display(text, value);
    }

    fn table_bump_ball_sink_lock(&mut self) {
        if self.multiball_count <= 1 {
            self.multiball_count -= 1;
            if self.ball_locked_counter == 2 {
                let soundwave41 = self.comp_by_name("soundwave41");
                self.play_sound_comp(soundwave41);
                self.table_set_multiball(2.0);
                self.ball_locked_counter = 0;
            } else {
                self.ball_locked_counter += 1;
                let soundwave44 = self.comp_by_name("soundwave44");
                self.play_sound_comp(soundwave44);
                let text = rc_string(StrId::String102);
                self.info_text_display(text, 2.0);
                let plunger = self.plunger;
                self.comp_message(plunger, codes::PLUNGER_RELAUNCH_BALL, 2.0);
            }
        }
    }

    fn table_set_multiball(&mut self, time: f32) {
        if self.multiball_count <= 1 {
            self.multiball_count += 3;
            for name in ["v_sink1", "v_sink2", "v_sink3"] {
                let c = self.comp_by_name(name);
                self.comp_message(c, codes::TSINK_RESET_TIMER, time);
            }
            for name in ["lite38", "lite39", "lite40"] {
                let c = self.comp_by_name(name);
                self.comp_message(c, codes::TLIGHT_FLASHER_START_TIMED, -1.0);
            }
            let text = rc_string(StrId::String117);
            self.info_text_display(text, 2.0);
        }
    }

    /// `control::LaunchRampControl`.
    fn launch_ramp_control(&mut self, code: i32, comp: usize) {
        if code != codes::CONTROL_COLLISION {
            return;
        }
        let mut some_flag = 0;
        let lite54 = self.comp_by_name("lite54");
        let lite55 = self.comp_by_name("lite55");
        let lite56 = self.comp_by_name("lite56");
        if self.light_is_on(lite54) {
            some_flag = 1;
            let reflex = self.reflex_shot_score;
            let added = self.special_add_score(reflex);
            let text = format!("Reflex Shot Award\n{added}");
            self.info_text_display(&text, 2.0);
        }
        if self.light_is_on(lite55) {
            some_flag |= 2;
        }
        if self.light_is_on(lite56) {
            some_flag |= 4;
        }
        if some_flag != 0 {
            let sound_comp = if some_flag == 1 {
                self.comp_by_name("soundwave21")
            } else if !(1..=3).contains(&some_flag) {
                self.comp_by_name("soundwave24")
            } else {
                self.comp_by_name("soundwave23")
            };
            self.play_sound_comp(sound_comp);
        } else {
            let score = self.get_scoring(comp, 0);
            self.add_score(score);
            let soundwave30 = self.comp_by_name("soundwave30");
            self.play_sound_comp(soundwave30);
        }
    }

    /// `control::PlungerControl`.
    fn plunger_control(&mut self, code: i32) {
        if code == codes::PLUNGER_FEED_BALL {
            self.mission_control(codes::CONTROL_MISSION_STARTED, usize::MAX);
            let block1 = self.comp_by_name("v_bloc1");
            if self.easy_mode && !self.comps[block1].active_flag {
                self.drain_ball_blocker_control(codes::TBLOCKER_ENABLE, block1);
            }
        } else if code == codes::PLUNGER_START_FEED_TIMER {
            self.table_unlimited_balls = false;
            let middle_circle = self.comp_by_name("middle_circle");
            if self.light_group_on_count(middle_circle) == 0 {
                self.light_group_message(
                    middle_circle,
                    codes::TLIGHT_GROUP_OFFSET_ANIMATION_FORWARD,
                    0.0,
                );
            }
            let lite200 = self.comp_by_name("lite200");
            if !self.light_is_on(lite200) {
                let skill = self.comp_by_name("skill_shot_lights");
                self.light_group_message(skill, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
                let lite67 = self.comp_by_name("lite67");
                self.comp_message(lite67, codes::TLIGHT_RESET_AND_TURN_ON, 0.0);
                self.light_group_message(skill, codes::TLIGHT_GROUP_ANIMATION_BACKWARD, 0.25);
                let l_trek = self.comp_by_name("l_trek_lights");
                self.light_group_message(l_trek, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
                self.light_group_message(l_trek, codes::TLIGHT_GROUP_OFFSET_ANIMATION_FORWARD, 0.2);
                self.light_group_message(l_trek, codes::TLIGHT_GROUP_ANIMATION_BACKWARD, 0.2);
                let r_trek = self.comp_by_name("r_trek_lights");
                self.light_group_message(r_trek, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
                self.light_group_message(r_trek, codes::TLIGHT_GROUP_OFFSET_ANIMATION_FORWARD, 0.2);
                self.light_group_message(r_trek, codes::TLIGHT_GROUP_ANIMATION_BACKWARD, 0.2);
                self.reflex_shot_score = 25000;
                let top_target_lights = self.comp_by_name("top_target_lights");
                self.multiplier_light_group_control(
                    codes::CONTROL_DISABLE_MULTIPLIER,
                    top_target_lights,
                );
                let bargraph = self.comp_by_name("fuel_bargraph");
                self.bargraph_message(bargraph, codes::TLIGHT_RESET_AND_TURN_ON, 0.0);
                self.comp_message(lite200, codes::TLIGHT_RESET_AND_TURN_ON, 0.0);
                let gate1 = self.comp_by_name("v_gate1");
                self.comp_message(gate1, codes::TGATE_DISABLE, 0.0);
                let gate2 = self.comp_by_name("v_gate2");
                self.comp_message(gate2, codes::TGATE_DISABLE, 0.0);
            }
            let lite200 = self.comp_by_name("lite200");
            self.comps[lite200].message_field = 0;
        }
    }

    /// `control::BoosterTargetControl`.
    fn booster_target_control(&mut self, code: i32, comp: usize) {
        if code != codes::CONTROL_COLLISION || self.comps[comp].message_field != 0 {
            return;
        }
        self.comps[comp].message_field = 1;
        let t1 = self.comp_by_name("a_targ1");
        let t2 = self.comp_by_name("a_targ2");
        let t3 = self.comp_by_name("a_targ3");
        let sum = self.comps[t1].message_field
            + self.comps[t2].message_field
            + self.comps[t3].message_field;
        if sum != 3 {
            let score = self.get_scoring(comp, 0);
            self.add_score(score);
            return;
        }
        let lite61 = self.comp_by_name("lite61");
        let mut sound: Option<&'static str> = None;
        if self.light_is_on(lite61) {
            let lite60 = self.comp_by_name("lite60");
            if self.light_is_on(lite60) {
                let lite59 = self.comp_by_name("lite59");
                if self.light_is_on(lite59) {
                    let lite58 = self.comp_by_name("lite58");
                    if self.light_is_on(lite58) {
                        let score = self.get_scoring(comp, 1);
                        self.add_score(score);
                    } else {
                        self.table_set_bonus_hold();
                    }
                    sound = Some("soundwave48");
                } else {
                    self.table_set_bonus();
                    sound = Some("soundwave46");
                }
            } else {
                self.table_set_jackpot();
                sound = Some("soundwave45");
            }
        } else {
            let lite198 = self.lite198;
            let msg = self.comps[lite198].message_field;
            if msg != 15 && msg != 29 {
                self.table_set_flag_lights();
                sound = Some("soundwave47");
            }
        }
        if let Some(s) = sound {
            let sc = self.comp_by_name(s);
            self.play_sound_comp(sc);
        }
        for t in [t1, t2, t3] {
            self.comps[t].message_field = 0;
            self.comp_message(t, codes::TPOPUP_TARGET_ENABLE, 0.0);
        }
        let score = self.get_scoring(comp, 1);
        self.add_score(score);
    }

    /// `control::MedalTargetControl`.
    fn medal_target_control(&mut self, code: i32, comp: usize) {
        if code != codes::CONTROL_COLLISION || self.comps[comp].message_field != 0 {
            return;
        }
        self.comps[comp].message_field = 1;
        let t6 = self.comp_by_name("a_targ6");
        let t5 = self.comp_by_name("a_targ5");
        let t4 = self.comp_by_name("a_targ4");
        let sum = self.comps[t6].message_field
            + self.comps[t5].message_field
            + self.comps[t4].message_field;
        if sum == 3 {
            let bumper_target_lights = self.comp_by_name("bumper_target_lights");
            self.medal_light_group_control(
                codes::TLIGHT_GROUP_RESET_AND_TURN_ON,
                bumper_target_lights,
            );
            let active = self.light_group_on_count(bumper_target_lights) - 1;
            match active {
                0 => {
                    let score = self.get_scoring(comp, 1);
                    self.add_score(score);
                }
                1 => {
                    let score = self.get_scoring(comp, 2);
                    self.add_score(score);
                }
                _ => {
                    self.table_add_extra_ball(4.0);
                }
            }
            for t in [t6, t5, t4] {
                self.comps[t].message_field = 0;
                self.comp_message(t, codes::TPOPUP_TARGET_ENABLE, 0.0);
            }
            return;
        }
        let score = self.get_scoring(comp, 0);
        self.add_score(score);
    }

    /// `control::MedalLightGroupControl`.
    fn medal_light_group_control(&mut self, code: i32, comp: usize) {
        match code {
            codes::TLIGHT_GROUP_NULL => {
                self.comp_message(comp, codes::TLIGHT_TURN_OFF, 0.0);
            }
            codes::TLIGHT_GROUP_RESET_AND_TURN_ON => {
                self.light_group_message(comp, codes::TLIGHT_GROUP_RESET_AND_TURN_ON, 2.0);
                self.light_group_message(comp, codes::TLIGHT_GROUP_RESTART_NOTIFY_TIMER, 30.0);
            }
            codes::CONTROL_NOTIFY_TIMER_EXPIRED => {
                self.light_group_message(comp, codes::TLIGHT_GROUP_OFFSET_ANIMATION_BACKWARD, 0.0);
                if self.light_group_on_count(comp) != 0 {
                    self.light_group_message(comp, codes::TLIGHT_GROUP_RESTART_NOTIFY_TIMER, 30.0);
                }
            }
            _ => {}
        }
    }

    /// `control::MultiplierTargetControl`.
    fn multiplier_target_control(&mut self, code: i32, comp: usize) {
        if code != codes::CONTROL_COLLISION || self.comps[comp].message_field != 0 {
            return;
        }
        self.comps[comp].message_field = 1;
        let t9 = self.comp_by_name("a_targ9");
        let t8 = self.comp_by_name("a_targ8");
        let t7 = self.comp_by_name("a_targ7");
        let sum = self.comps[t9].message_field
            + self.comps[t8].message_field
            + self.comps[t7].message_field;
        if sum == 3 {
            let score = self.get_scoring(comp, 1);
            self.add_score(score);
            let top_target_lights = self.comp_by_name("top_target_lights");
            // control.cpp:2673: the control fn sends the group message with
            // 2.0 and arms the 30s notify timer.
            self.multiplier_light_group_control(
                codes::TLIGHT_GROUP_RESET_AND_TURN_ON,
                top_target_lights,
            );
            let active = self.light_group_on_count(top_target_lights);
            let (multiplier, text) = match active {
                1 => (1, StrId::String157),
                2 => (2, StrId::String158),
                3 => (3, StrId::String159),
                _ => (4, StrId::String160),
            };
            self.score_multiplier = multiplier;
            let text = rc_string(text);
            self.info_text_display(text, 2.0);
            for t in [t9, t8, t7] {
                self.comps[t].message_field = 0;
                self.comp_message(t, codes::TPOPUP_TARGET_ENABLE, 0.0);
            }
        } else {
            let score = self.get_scoring(comp, 0);
            self.add_score(score);
        }
    }

    /// `control::MultiplierLightGroupControl`.
    fn multiplier_light_group_control(&mut self, code: i32, comp: usize) {
        match code {
            codes::TLIGHT_GROUP_NULL => {
                self.comp_message(comp, codes::TLIGHT_TURN_OFF, 0.0);
            }
            codes::TLIGHT_GROUP_RESET_AND_TURN_ON => {
                self.light_group_message(comp, codes::TLIGHT_GROUP_RESET_AND_TURN_ON, 2.0);
                self.light_group_message(comp, codes::TLIGHT_GROUP_RESTART_NOTIFY_TIMER, 30.0);
            }
            codes::CONTROL_NOTIFY_TIMER_EXPIRED => {
                if self.score_multiplier != 0 {
                    self.score_multiplier -= 1;
                }
                self.light_group_message(comp, codes::TLIGHT_GROUP_OFFSET_ANIMATION_BACKWARD, 0.0);
                if self.light_group_on_count(comp) != 0 {
                    self.light_group_message(comp, codes::TLIGHT_GROUP_RESTART_NOTIFY_TIMER, 30.0);
                }
            }
            codes::CONTROL_ENABLE_MULTIPLIER => {
                self.score_multiplier = 4;
                self.comp_message(comp, codes::TLIGHT_RESET_AND_TURN_ON, 0.0);
                self.light_group_message(comp, codes::TLIGHT_GROUP_RESTART_NOTIFY_TIMER, 30.0);
                let text = rc_string(StrId::String160);
                self.info_text_display(text, 2.0);
            }
            codes::CONTROL_DISABLE_MULTIPLIER => {
                self.score_multiplier = 0;
                self.comp_message(comp, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
                self.light_group_message(comp, codes::TLIGHT_GROUP_RESTART_NOTIFY_TIMER, -1.0);
            }
            _ => {}
        }
    }

    /// `control::FuelSpotTargetControl`.
    fn fuel_spot_target_control(&mut self, code: i32, comp: usize) {
        if code != codes::CONTROL_COLLISION {
            return;
        }
        let t10 = self.comp_by_name("a_targ10");
        let t11 = self.comp_by_name("a_targ11");
        let litename = if comp == t10 {
            "lite70"
        } else if comp == t11 {
            "lite71"
        } else {
            "lite72"
        };
        let lite = self.comp_by_name(litename);
        self.comp_message(lite, codes::TLIGHT_FLASHER_START_TIMED_THEN_STAY_ON, 2.0);
        let score = self.get_scoring(comp, 0);
        self.add_score(score);
        let top_circle_tgt_lights = self.comp_by_name("top_circle_tgt_lights");
        if self.light_group_on_count(top_circle_tgt_lights) == 3 {
            self.light_group_message(
                top_circle_tgt_lights,
                codes::TLIGHT_FLASHER_START_TIMED_THEN_STAY_OFF,
                2.0,
            );
            let bargraph = self.comp_by_name("fuel_bargraph");
            self.bargraph_message(bargraph, codes::TLIGHT_GROUP_TOGGLE_SPLIT_INDEX, 11.0);
            let soundwave25 = self.comp_by_name("soundwave25");
            self.play_sound_comp(soundwave25);
            let text = rc_string(StrId::String145);
            self.info_text_display(text, 2.0);
        } else {
            let soundwave49d = self.comp_by_name("soundwave49D");
            self.play_sound_comp(soundwave49d);
        }
    }

    /// `control::MissionSpotTargetControl`.
    fn mission_spot_target_control(&mut self, code: i32, comp: usize) {
        if code != codes::CONTROL_COLLISION {
            return;
        }
        let t13 = self.comp_by_name("a_targ13");
        let t14 = self.comp_by_name("a_targ14");
        let lite101 = self.comp_by_name("lite101");
        let litename = if comp == t13 {
            self.comps[lite101].message_field |= 1;
            "lite101"
        } else if comp == t14 {
            self.comps[lite101].message_field |= 2;
            "lite102"
        } else {
            self.comps[lite101].message_field |= 4;
            "lite103"
        };
        let lite = self.comp_by_name(litename);
        self.comp_message(lite, codes::TLIGHT_FLASHER_START_TIMED_THEN_STAY_ON, 2.0);

        let lite198 = self.lite198;
        let sound = if !self.light_is_on(lite198) || self.comps[lite198].st.flasher_on_flag {
            "soundwave52"
        } else {
            "soundwave49D"
        };
        let sc = self.comp_by_name(sound);
        self.play_sound_comp(sc);
        let score = self.get_scoring(comp, 0);
        self.add_score(score);
        let ramp_tgt_lights = self.comp_by_name("ramp_tgt_lights");
        if self.light_group_on_count(ramp_tgt_lights) == 3 {
            self.light_group_message(
                ramp_tgt_lights,
                codes::TLIGHT_FLASHER_START_TIMED_THEN_STAY_OFF,
                2.0,
            );
        }
    }

    /// `control::LeftHazardSpotTargetControl` /
    /// `RightHazardSpotTargetControl`.
    fn hazard_spot_target_control(&mut self, code: i32, comp: usize, f: ControlFn) {
        if code != codes::CONTROL_COLLISION {
            return;
        }
        let left = f == ControlFn::LeftHazardSpotTarget;
        let (t_first, t_second, light_group, gate) = if left {
            ("a_targ16", "a_targ17", "lchute_tgt_lights", "v_gate1")
        } else {
            ("a_targ19", "a_targ20", "bpr_solotgt_lights", "v_gate2")
        };
        let t1 = self.comp_by_name(t_first);
        let t2 = self.comp_by_name(t_second);
        let base_light = if left { "lite104" } else { "lite107" };
        let group_base = self.comp_by_name(base_light);
        let litename = if comp == t1 {
            self.comps[group_base].message_field |= 1;
            if left {
                "lite104"
            } else {
                "lite107"
            }
        } else if comp == t2 {
            self.comps[group_base].message_field |= 2;
            if left {
                "lite105"
            } else {
                "lite108"
            }
        } else {
            self.comps[group_base].message_field |= 4;
            if left {
                "lite106"
            } else {
                "lite109"
            }
        };
        let lite = self.comp_by_name(litename);
        self.comp_message(lite, codes::TLIGHT_FLASHER_START_TIMED_THEN_STAY_ON, 2.0);
        let score = self.get_scoring(comp, 0);
        self.add_score(score);
        let group = self.comp_by_name(light_group);
        if self.light_group_on_count(group) == 3 {
            let soundwave14_1 = self.comp_by_name("soundwave14");
            self.play_sound_comp(soundwave14_1);
            let gate = self.comp_by_name(gate);
            self.comp_message(gate, codes::TGATE_DISABLE, 0.0);
            self.light_group_message(group, codes::TLIGHT_FLASHER_START_TIMED_THEN_STAY_OFF, 2.0);
        } else {
            let soundwave49d = self.comp_by_name("soundwave49D");
            self.play_sound_comp(soundwave49d);
        }
    }

    /// `control::GravityWellKickoutControl`.
    fn gravity_well_kickout_control(&mut self, code: i32, comp: usize) {
        match code {
            codes::CONTROL_COLLISION => {
                let added = self.add_score(self.get_scoring(comp, 0));
                let text = format!("Gravity Normalized\n{added}");
                self.info_text_display(&text, 2.0);
                let lite62 = self.comp_by_name("lite62");
                self.comp_message(lite62, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
                self.comps[comp].active_flag = false;
                let soundwave7 = self.comp_by_name("soundwave7");
                let duration = self.play_sound_comp(soundwave7);
                self.kickout_restart_timer(comp, duration);
            }
            codes::CONTROL_ENABLE_MULTIPLIER => {
                // The reference encodes the reflex score in `caller`; the
                // no-score call sites display plain "Gravity Well".
                let text = rc_string(StrId::String146).to_owned();
                self.info_text_display(&text, 2.0);
                let lite62 = self.comp_by_name("lite62");
                self.comp_message(lite62, codes::TLIGHT_FLASHER_START, 0.0);
                let kickout1 = self.comp_by_name("a_kout1");
                self.comps[kickout1].active_flag = true;
            }
            codes::RESET => {
                let kickout1 = self.comp_by_name("a_kout1");
                self.comps[kickout1].active_flag = false;
            }
            _ => {}
        }
    }

    /// `control::BallDrainControl`.
    fn ball_drain_control(&mut self, code: i32) {
        let drain = self.drain;
        if code == codes::CONTROL_TIMER_EXPIRED {
            let lite199 = self.comp_by_name("lite199");
            if self.comps[lite199].message_field != 0 {
                self.table_message(codes::GAME_OVER, 0.0);
                // pb::chk_highscore: dialogs are not observable headlessly.
            } else {
                let plunger = self.plunger;
                self.comp_message(plunger, codes::PLUNGER_START_FEED_TIMER, 0.0);
            }
        } else if code == codes::CONTROL_COLLISION {
            if self.table_unlimited_balls {
                self.comp_message(drain, codes::RESET, 0.0);
                let sink3 = self.comp_by_name("v_sink3");
                self.comp_message(sink3, codes::TSINK_RESET_TIMER, 0.0);
            } else {
                let lite200 = self.comp_by_name("lite200");
                let lite199 = self.comp_by_name("lite199");
                if self.tilt_lock_flag != 0 {
                    self.comp_message(lite200, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
                    self.comp_message(lite199, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
                }
                if self.light_is_on(lite200) {
                    let soundwave27 = self.comp_by_name("soundwave27");
                    self.play_sound_comp(soundwave27);
                    self.comp_message(lite200, codes::TLIGHT_RESET_AND_TURN_ON, 0.0);
                    let text = rc_string(StrId::String197);
                    self.info_text_display(text, -1.0);
                    let soundwave59 = self.comp_by_name("soundwave59");
                    self.play_sound_comp(soundwave59);
                } else if self.light_is_on(lite199) {
                    let soundwave27 = self.comp_by_name("soundwave27");
                    self.play_sound_comp(soundwave27);
                    self.comp_message(lite199, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
                    self.comp_message(lite200, codes::TLIGHT_RESET_AND_TURN_ON, 0.0);
                    let text = rc_string(StrId::String196);
                    self.info_text_display(text, 2.0);
                    let soundwave59 = self.comp_by_name("soundwave59");
                    self.play_sound_comp(soundwave59);
                    self.unknown_p78 -= 1;
                } else if self.multiball_count != 0 {
                    if self.multiball_count == 1 {
                        for name in ["lite38", "lite39"] {
                            let c = self.comp_by_name(name);
                            self.comp_message(c, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
                        }
                    } else if self.multiball_count == 2 {
                        let lite40 = self.comp_by_name("lite40");
                        self.comp_message(lite40, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
                    }
                } else {
                    if self.tilt_lock_flag == 0 {
                        let bonus = self.bonus_score;
                        let time = self.special_add_score(bonus);
                        let text = format!("Crash Bonus\n{time}");
                        self.info_text_display(&text, 2.0);
                    }
                    if self.extra_balls != 0 {
                        self.extra_balls -= 1;
                        let soundwave59 = self.comp_by_name("soundwave59");
                        self.play_sound_comp(soundwave59);
                        let text = rc_string(StrId::String198);
                        self.info_text_display(text, -1.0);
                    } else {
                        self.change_ball_count_pub(self.ball_count - 1);
                        if self.current_player + 1 != self.player_count || self.ball_count != 0 {
                            self.table_message(codes::SWITCH_TO_NEXT_PLAYER, 0.0);
                            self.comps[lite199].message_field = 0;
                        } else {
                            self.comps[lite199].message_field = 1;
                        }
                        let soundwave27 = self.comp_by_name("soundwave27");
                        self.play_sound_comp(soundwave27);
                    }

                    // Light reset sweep on drain.
                    self.drain_light_reset_sweep();

                    let kickout1 = self.comp_by_name("a_kout1");
                    self.gravity_well_kickout_control(codes::RESET, kickout1);
                    // control.cpp:2864: the gravity-well light goes out
                    // right after the kickout reset.
                    let lite62 = self.comp_by_name("lite62");
                    self.comp_message(lite62, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);

                    let lite4 = self.comp_by_name("lite4");
                    self.comps[lite4].message_field = 0;
                    for name in ["lite101", "lite102", "lite103", "ramp_tgt_lights"] {
                        let c = self.comp_by_name(name);
                        self.comps[c].message_field = 0;
                    }
                    for name in ["outer_circle", "middle_circle"] {
                        let c = self.comp_by_name(name);
                        self.light_group_message(c, codes::TLIGHT_GROUP_RESET, 0.0);
                    }
                    for name in ["attack_bumpers", "launch_bumpers"] {
                        let c = self.comp_by_name(name);
                        self.component_group_message(c, codes::RESET, 0.0);
                    }
                    for name in ["v_gate1", "v_gate2", "v_bloc1"] {
                        let c = self.comp_by_name(name);
                        self.comp_message(c, codes::RESET, 0.0);
                    }
                    for name in [
                        "a_targ1", "a_targ2", "a_targ3", "a_targ6", "a_targ5", "a_targ4",
                        "a_targ9", "a_targ8", "a_targ7",
                    ] {
                        let c = self.comp_by_name(name);
                        self.comp_message(c, codes::RESET, 0.0);
                    }
                    // control.cpp:2860-2863 reads LITE199's field to pick
                    // lite198's next value.
                    let lite199 = self.comp_by_name("lite199");
                    let next = if self.comps[lite199].message_field != 0 {
                        32
                    } else {
                        0
                    };
                    let lite198c = self.comp_by_name("lite198");
                    self.comps[lite198c].message_field = next;
                    self.mission_control(codes::CONTROL_MISSION_COMPLETE, usize::MAX);
                    self.table_message(codes::CLEAR_TILT_LOCK, 0.0);
                    let lite58 = self.comp_by_name("lite58");
                    if self.light_is_on(lite58) {
                        self.comp_message(lite58, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
                    } else {
                        self.bonus_score = 25000;
                    }
                }
            }
        }
    }

    /// `TPinballTable::ChangeBallCount` (public path from control code).
    fn change_ball_count_pub(&mut self, count: i32) {
        self.ball_count = count;
    }

    /// The long `TLightResetAndTurnOff` sweep in `BallDrainControl`.
    fn drain_light_reset_sweep(&mut self) {
        for name in [
            "bmpr_inc_lights",
            "ramp_bmpr_inc_lights",
            "lite30",
            "lite29",
            "lite1",
            "lite54",
            "lite55",
            "lite56",
            "lite17",
            "lite18",
            "lite27",
            "lite28",
            "lite16",
            "lite20",
            "hyperspace_lights",
            "lite25",
            "lite26",
            "lite130",
            "lite19",
            "worm_hole_lights",
            "bsink_arrow_lights",
            "l_trek_lights",
            "r_trek_lights",
            "lite60",
            "lite59",
            "lite61",
            "bumper_target_lights",
            "top_target_lights",
            "top_circle_tgt_lights",
            "ramp_tgt_lights",
            "lchute_tgt_lights",
            "bpr_solotgt_lights",
            "lite110",
            "skill_shot_lights",
            "lite77",
            "lite198",
            "lite196",
            "lite195",
        ] {
            let c = self.comp_by_name(name);
            match self.comps[c].kind {
                // Groups forward the code to their members; standalone
                // lights handle it themselves (virtual Message dispatch).
                ComponentKind::LightGroup | ComponentKind::LightBargraph => {
                    self.light_group_message(c, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
                }
                _ => {
                    self.comp_message(c, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
                }
            }
        }
        // control.cpp:2858-2859: the bargraph first gets ResetAndTurnOff
        // (forwarded to its fuel-rolover members), then Reset.
        let bargraph = self.comp_by_name("fuel_bargraph");
        self.bargraph_message(bargraph, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
        self.comp_message(bargraph, codes::RESET, 0.0);
    }

    /// `control::DrainBallBlockerControl`.
    fn drain_ball_blocker_control(&mut self, code: i32, comp: usize) {
        match code {
            codes::TBLOCKER_ENABLE => {
                let blocker_duration = if !self.easy_mode {
                    self.comps[comp].st.blocker_initial_duration as f32
                } else {
                    -1.0
                };
                self.comps[comp].message_field = 1;
                self.comp_message(comp, codes::TBLOCKER_ENABLE, blocker_duration);
                let lite1 = self.comp_by_name("lite1");
                self.comp_message(lite1, codes::TLIGHT_TURN_ON_TIMED, blocker_duration);
            }
            codes::CONTROL_TIMER_EXPIRED => {
                let mf = self.comps[comp].message_field;
                if mf == 1 {
                    self.comps[comp].message_field = 2;
                    let duration = self.comps[comp].st.blocker_extended_duration as f32;
                    self.comp_message(comp, codes::TBLOCKER_RESTART_TIMEOUT, duration);
                    let lite1 = self.comp_by_name("lite1");
                    self.comp_message(lite1, codes::TLIGHT_FLASHER_START_TIMED, duration);
                } else {
                    self.comps[comp].message_field = 0;
                    self.comp_message(comp, codes::TBLOCKER_DISABLE, 0.0);
                }
            }
            _ => {}
        }
    }

    /// `control::SkillShotGate1Control` and siblings.
    fn skill_shot_gate_control(&mut self, code: i32, gate: u8) {
        if code != codes::CONTROL_COLLISION {
            return;
        }
        let lite200 = self.comp_by_name("lite200");
        if gate == 1 {
            self.comp_message(lite200, codes::TLIGHT_TURN_ON_TIMED, 5.0);
        }
        let lite67 = self.comp_by_name("lite67");
        if self.light_is_on(lite67) {
            if gate == 1 {
                let skill = self.comp_by_name("skill_shot_lights");
                self.light_group_message(skill, codes::TLIGHT_GROUP_RESET, 0.0);
                self.light_group_message(skill, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
                self.comp_message(lite67, codes::TLIGHT_RESET_AND_TURN_ON, 0.0);
                let lite54 = self.comp_by_name("lite54");
                self.comp_message(lite54, codes::TLIGHT_FLASHER_START_TIMED, 5.0);
                let lite25 = self.comp_by_name("lite25");
                self.comp_message(lite25, codes::TLIGHT_FLASHER_START_TIMED, 5.0);
                let bargraph = self.comp_by_name("fuel_bargraph");
                self.bargraph_message(bargraph, codes::TLIGHT_GROUP_TOGGLE_SPLIT_INDEX, 11.0);
            } else {
                let litename = match gate {
                    2 => "lite68",
                    3 => "lite69",
                    4 => "lite131",
                    5 => "lite132",
                    _ => "lite133",
                };
                let lite = self.comp_by_name(litename);
                self.comp_message(lite, codes::TLIGHT_RESET_AND_TURN_ON, 0.0);
            }
            let soundwave14 = self.comp_by_name("soundwave14");
            self.play_sound_comp(soundwave14);
        }
    }

    /// `control::MissionControl`.
    pub fn mission_control(&mut self, code: i32, caller: usize) {
        let lite198 = self.lite198;
        if lite198 == usize::MAX {
            return;
        }
        let mut code = code;
        let lite198_msg = self.comps[lite198].message_field;
        let fuel_bargraph = self.comp_by_name("fuel_bargraph");
        let mission_text_box = self.miss_text_box;

        match code {
            codes::TLIGHT_GROUP_COUNTDOWN_ENDED => {
                if caller == fuel_bargraph && lite198_msg > 1 {
                    for name in ["l_trek_lights", "r_trek_lights"] {
                        let c = self.comp_by_name(name);
                        self.light_group_message(c, codes::TLIGHT_GROUP_RESET, 0.0);
                        self.light_group_message(c, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
                    }
                    let text = rc_string(StrId::String210);
                    self.miss_text_display(text, 4.0);
                    let lite198c = self.comp_by_name("lite198");
                    self.comps[lite198c].message_field = 1;
                    self.mission_control(codes::CONTROL_MISSION_COMPLETE, usize::MAX);
                }
            }
            codes::CONTROL_TIMER_EXPIRED => {
                if caller == fuel_bargraph && lite198_msg != 0 {
                    if self.bargraph_on_count(fuel_bargraph) == 1 {
                        let text = rc_string(StrId::String217);
                        self.miss_text_display(text, 4.0);
                    }
                    return;
                }
                if caller == mission_text_box {
                    code = codes::CONTROL_MISSION_STARTED;
                }
            }
            codes::RESUME => {
                code = codes::CONTROL_MISSION_STARTED;
            }
            _ => {}
        }

        match lite198_msg {
            0 => self.waiting_deployment_controller(code, caller),
            1 => self.select_mission_controller(code, caller),
            _ => self.unselect_mission_controller(code, caller),
        }
    }

    /// `control::WaitingDeploymentController`.
    fn waiting_deployment_controller(&mut self, code: i32, caller: usize) {
        match code {
            codes::CONTROL_COLLISION => {
                let oneway4 = self.comp_by_name("s_onewy4");
                let oneway10 = self.comp_by_name("s_onewy10");
                if caller == oneway4 || caller == oneway10 {
                    let lite198c = self.comp_by_name("lite198");
                    self.comps[lite198c].message_field = 1;
                    self.mission_control(codes::CONTROL_MISSION_COMPLETE, usize::MAX);
                }
            }
            codes::CONTROL_MISSION_COMPLETE => {
                self.miss_text_clear(false);
                self.waiting_deployment_flag = 0;
            }
            codes::CONTROL_MISSION_STARTED => {
                let text = rc_string(StrId::String151);
                self.miss_text_display(text, -1.0);
            }
            _ => {}
        }
    }

    /// `control::SelectMissionController`.
    fn select_mission_controller(&mut self, code: i32, caller: usize) {
        let fuel_bargraph = self.comp_by_name("fuel_bargraph");
        match code {
            codes::TLIGHT_GROUP_TOGGLE_SPLIT_INDEX | codes::TLIGHT_GROUP_COUNTDOWN_ENDED => {
                if caller != fuel_bargraph {
                    return;
                }
                self.mission_control(codes::CONTROL_MISSION_STARTED, caller);
                return;
            }
            codes::CONTROL_COLLISION => {
                let mut mission_level = 0;
                let t13 = self.comp_by_name("a_targ13");
                let t14 = self.comp_by_name("a_targ14");
                let t15 = self.comp_by_name("a_targ15");
                if caller == t13 {
                    mission_level = 1;
                }
                if caller == t14 {
                    mission_level = 2;
                }
                if caller == t15 {
                    mission_level = 3;
                }
                if mission_level == 0 {
                    let ramp = self.comp_by_name("ramp");
                    let lite56 = self.comp_by_name("lite56");
                    let lite198c = self.comp_by_name("lite198");
                    if caller == ramp
                        && self.light_is_on(lite56)
                        && self.bargraph_on_count(fuel_bargraph) != 0
                    {
                        self.comp_message(lite56, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
                        self.comp_message(lite198c, codes::TLIGHT_RESET_AND_TURN_ON, 0.0);
                        let outer_circle = self.comp_by_name("outer_circle");
                        self.light_group_message(
                            outer_circle,
                            codes::TLIGHT_GROUP_ANIMATION_BACKWARD,
                            -1.0,
                        );
                        for name in ["lite317", "lite318", "lite319"] {
                            let c = self.comp_by_name(name);
                            if self.light_is_on(c) {
                                self.comp_message(c, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
                            }
                        }
                        let lite56_mf = self.comps[lite56].message_field;
                        self.comps[lite198c].message_field = lite56_mf;
                        let score_id = (lite56_mf - 2).max(0) as usize;
                        self.mission_control(codes::CONTROL_MISSION_COMPLETE, usize::MAX);
                        // scoreId must be read before the MissionComplete
                        // handler above zeroes lite56's field.
                        let score = if self.full_tilt_mode {
                            100000
                        } else {
                            MISSION_SELECT_SCORES[score_id.min(MISSION_SELECT_SCORES.len() - 1)]
                        };
                        let added = self.special_add_score(score);
                        let text = format!("Mission Accepted\n{added}");
                        self.miss_text_display(&text, 4.0);
                        // midi::play_track(Track2): no audio output in the
                        // headless runner, nothing observable.
                    }
                    return;
                }
                let lite101 = self.comp_by_name("lite101");
                if self.comps[lite101].message_field == 7 {
                    self.comps[lite101].message_field = 0;
                    mission_level = 4;
                }
                let middle_circle = self.comp_by_name("middle_circle");
                let active_count = self.light_group_on_count(middle_circle);
                let mission_id = match active_count {
                    1 => match mission_level {
                        1 => 3,
                        2 => 4,
                        3 => 2,
                        _ => 5,
                    },
                    2 | 3 => match mission_level {
                        1 => 9,
                        2 => 11,
                        3 => 10,
                        _ => 16,
                    },
                    4 | 5 => match mission_level {
                        1 => 6,
                        2 => 8,
                        3 => 7,
                        _ => 15,
                    },
                    6 | 7 => match mission_level {
                        1 => 12,
                        2 => 13,
                        3 => 14,
                        _ => 17,
                    },
                    8 | 9 => match mission_level {
                        1 => 15,
                        2 => 16,
                        3 => 17,
                        _ => 18,
                    },
                    _ => return,
                };
                let lite56 = self.comp_by_name("lite56");
                self.comps[lite56].message_field = mission_id;
                self.comp_message(lite56, codes::TLIGHT_FLASHER_START_TIMED_THEN_STAY_ON, 2.0);
                let lite198c = self.comp_by_name("lite198");
                self.comp_message(lite198c, codes::TLIGHT_FLASHER_START, 0.0);
                self.mission_control(codes::CONTROL_MISSION_STARTED, caller);
                return;
            }
            codes::CONTROL_MISSION_COMPLETE => {
                let lite198c = self.comp_by_name("lite198");
                self.comp_message(lite198c, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
                let outer_circle = self.comp_by_name("outer_circle");
                self.light_group_message(outer_circle, codes::TLIGHT_GROUP_RESET, 0.0);
                let ramp_tgt_lights = self.comp_by_name("ramp_tgt_lights");
                self.light_group_message(ramp_tgt_lights, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
                let lite56 = self.comp_by_name("lite56");
                self.comps[lite56].message_field = 0;
                let lite101 = self.comp_by_name("lite101");
                self.comps[lite101].message_field = 0;
                for name in ["l_trek_lights", "r_trek_lights"] {
                    let c = self.comp_by_name(name);
                    self.light_group_message(c, codes::TLIGHT_GROUP_RESET, 0.0);
                    self.light_group_message(c, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
                }
                for name in ["goal_lights", "worm_hole_lights", "bsink_arrow_lights"] {
                    let c = self.comp_by_name(name);
                    self.light_group_message(c, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
                }
            }
            codes::CONTROL_MISSION_STARTED => {}
            _ => return,
        }

        // Bottom block (mission status display).
        if self.bargraph_on_count(fuel_bargraph) != 0 {
            let lite56 = self.comp_by_name("lite56");
            let lite56_mf = self.comps[lite56].message_field;
            if self.light_is_on(lite56) && lite56_mf >= 2 {
                let mission_text = mission_rc_string(lite56_mf - 2);
                let text = format!("Launch Ramp To Accept {mission_text} Mission");
                self.miss_text_display(&text, -1.0);
                self.flash_mission_status_light("lite318", "lite319", "lite317");
            } else {
                let text = rc_string(StrId::String205);
                self.miss_text_display(text, -1.0);
                self.flash_mission_status_light("lite317", "lite318", "lite319");
            }
        } else {
            let text = rc_string(StrId::String206);
            self.miss_text_display(text, -1.0);
            self.flash_mission_status_light("lite317", "lite319", "lite318");
        }
    }

    /// The lite317/318/319 flasher pattern at the end of
    /// SelectMissionController: turn `off_a` and `off_b` off when on, flash
    /// `flash` when off.
    fn flash_mission_status_light(&mut self, off_a: &str, off_b: &str, flash: &str) {
        for name in [off_a, off_b] {
            let c = self.comp_by_name(name);
            if self.light_is_on(c) {
                self.comp_message(c, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
            }
        }
        let c = self.comp_by_name(flash);
        if !self.light_is_on(c) {
            self.comp_message(c, codes::TLIGHT_FLASHER_START_TIMED, 0.0);
        }
    }

    /// `control::UnselectMissionController` — passthrough no-op for the
    /// mission levels P1 does not reach.
    fn unselect_mission_controller(&mut self, _code: i32, _caller: usize) {}
}

/// `WormholeLightArray1/2` and `WormholeSinkArray` entries by sink index.
fn wormhole_arrays(index: usize) -> (&'static str, &'static str, &'static str) {
    match index {
        0 => ("lite5", "lite4", "v_sink1"),
        1 => ("lite6", "lite2", "v_sink2"),
        _ => ("lite7", "lite3", "v_sink3"),
    }
}

/// `MissionRcArray[mission - 2]` — STRING161..177 English entries
/// (translations.cpp:1724-2195, including the duplicated Training pair).
fn mission_rc_string(index: i32) -> &'static str {
    match index {
        0 => "Target Practice",
        1 => "Launch Training",
        2 => "Re-Entry Training",
        3 => "Science",
        4 => "Stray Comet",
        5 => "Black Hole",
        6 => "Space Radiation",
        7 => "Bug Hunt",
        8 => "Alien Menace",
        9 => "Rescue",
        10 => "Satellite Retrieval",
        11 => "Recon",
        12 => "Doomsday Machine",
        13 => "Cosmic Plague",
        14 => "Secret",
        15 => "Time Warp",
        16 => "Maelstrom",
        _ => "Mission",
    }
}
