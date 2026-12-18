// SPDX-License-Identifier: MIT
//! Table construction for the runtime simulation, mirroring the reference
//! component constructors (`TPinballTable`, `T*::T*`) including the runtime
//! fields and collision-grid placement the static dump path in
//! [`crate::table`] omits.

use crate::components::ComponentKind;
use crate::loader::{Loader, Visual, LOADER_RESOLUTION};
use crate::maths::{
    cross_z, dot_product, find_closest_edge, normalize_2d, RampPlaneCorner, Vec2, WallPoints,
};
use crate::rand::TestRng;
use crate::sim::*;

use std::collections::HashMap;

type BuildResult<T> = Result<T, crate::table::TableError>;

impl Sim {
    pub(crate) fn empty(rng_seed: u32, sound_durations: Vec<f32>, full_tilt_mode: bool) -> Self {
        Sim {
            rng: TestRng::new(rng_seed),
            full_tilt_mode,
            comps: Vec::new(),
            name_index: HashMap::new(),
            balls: Vec::new(),
            flippers: Vec::new(),
            plunger: 0,
            drain: 0,
            demo: 0,
            light_group: 0,
            info_text_box: 0,
            miss_text_box: 0,
            edges: Vec::new(),
            edge_manager: EdgeManager::new(0.0, 0.0, 1.0, 1.0),
            timers: TimerSystem::new(),
            time_ticks: 0,
            time_ticks_remainder: 0.0,
            time_now: 0.0,
            time_next: 0.0,
            ball_max_speed: 0.0,
            ball_half_radius: 0.0,
            ball_to_ball_collision_distance: 0.0,
            collision_comp_offset: 0.0,
            gravity_dir_vect_mult: 0.0,
            gravity_dir_x: 0.0,
            gravity_dir_y: 0.0,
            gravity_mult: 0.0,
            fields: Vec::new(),
            cur_score: 0,
            cur_score_e9: 0,
            ball_count: 0,
            max_ball_count: 3,
            player_count: 0,
            current_player: 0,
            multiball_count: 0,
            ball_in_drain_flag: 0,
            tilt_lock_flag: 0,
            bonus_score: 0,
            bonus_score_flag: false,
            jackpot_score: 0,
            jackpot_score_flag: false,
            score_multiplier: 0,
            score_added: 0,
            reflex_shot_score: 0,
            extra_balls: 0,
            unknown_p78: 0,
            end_game_timeout_timer: 0,
            light_show_timer: 0,
            replay_timer: 0,
            replay_active_flag: 0,
            tilt_timeout_timer: 0,
            multiball_flag: false,
            cheats_used: 0,
            table_sound_index1: 0,
            table_sound_index2: 0,
            table_sound_index3: 0,
            plunger_position: Vec2::default(),
            table_unlimited_balls: false,
            easy_mode: false,
            waiting_deployment_flag: 0,
            extraball_light_flag: 0,
            ball_locked_counter: 0,
            nudged_left: 0,
            nudged_right: 0,
            nudged_up: 0,
            nudge_timer: 0,
            nudge_count: 0.0,
            game_mode_in_game: false,
            ball_edge_target: None,
            sound_durations,
            tick_sounds: Vec::new(),
            text_boxes: HashMap::new(),
            lite198: usize::MAX,
        }
    }

    /// `control::make_links` — resolve the name-keyed control mapping.
    pub(crate) fn make_links(&mut self) {
        for comp in self.comps.iter_mut() {
            if comp.name.is_empty() {
                continue;
            }
            if let Some(entry) = SCORE_COMPONENTS.iter().find(|e| e.name == comp.name) {
                comp.control = Some((entry.func, entry.scores));
            }
        }
        // find_component-style name index (first match wins, like the
        // reference scanning ComponentList in order).
        self.name_index.clear();
        for (idx, comp) in self.comps.iter().enumerate() {
            if !comp.name.is_empty() {
                self.name_index
                    .entry(hash_name(comp.name.as_bytes()))
                    .or_insert(idx);
            }
        }
    }

    /// `TPinballTable::find_component(name)`.
    pub fn find_component(&self, name: &str) -> Option<usize> {
        self.name_index.get(&hash_name(name.as_bytes())).copied()
    }

    /// Convenience: component index by name, or panic (the reference
    /// message-boxes; the table data guarantees presence).
    pub(crate) fn comp_by_name(&self, name: &str) -> usize {
        self.find_component(name)
            .unwrap_or_else(|| panic!("table can't find component {name}"))
    }

    /// `loader::play_sound` — record for the trace and return the wave
    /// duration (timers use it).
    pub fn play_sound(&mut self, sound_index: i32) -> f32 {
        if sound_index <= 0 {
            return 0.0;
        }
        self.tick_sounds.push(sound_index);
        self.sound_durations
            .get(sound_index as usize)
            .copied()
            .unwrap_or(0.0)
    }
}

pub(crate) fn hash_name(name: &[u8]) -> u64 {
    // FNV-1a 64 over the DAT group name bytes.
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in name {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

impl Sim {
    /// `TPinballTable::Message` — the public message dispatch.
    pub fn table_message(&mut self, code: i32, value: f32) {
        match code {
            codes::LEFT_FLIPPER_INPUT_PRESSED => {
                if self.tilt_lock_flag == 0 {
                    let f = self.flippers[0];
                    self.comp_message(f, codes::TFLIPPER_EXTEND, value);
                }
            }
            codes::LEFT_FLIPPER_INPUT_RELEASED => {
                if self.tilt_lock_flag == 0 {
                    let f = self.flippers[0];
                    self.comp_message(f, codes::TFLIPPER_RETRACT, value);
                }
            }
            codes::RIGHT_FLIPPER_INPUT_PRESSED => {
                if self.tilt_lock_flag == 0 {
                    let f = self.flippers[1];
                    self.comp_message(f, codes::TFLIPPER_EXTEND, value);
                }
            }
            codes::RIGHT_FLIPPER_INPUT_RELEASED => {
                if self.tilt_lock_flag == 0 {
                    let f = self.flippers[1];
                    self.comp_message(f, codes::TFLIPPER_RETRACT, value);
                }
            }
            codes::PLUNGER_INPUT_PRESSED | codes::PLUNGER_INPUT_RELEASED => {
                let p = self.plunger;
                self.comp_message(p, code, value);
            }
            codes::PAUSE | codes::RESUME | codes::LOOSE_FOCUS => {
                let n = self.comps.len();
                for i in 0..n {
                    self.comp_message(i, code, value);
                }
            }
            codes::CLEAR_TILT_LOCK => {
                let lg = self.light_group;
                // TPinballTable.cpp:361: TLightResetTimed (code 14).
                self.light_group_message(lg, codes::TLIGHT_RESET_TIMED, 0.0);
                if self.tilt_lock_flag != 0 {
                    self.tilt_lock_flag = 0;
                    if self.tilt_timeout_timer != 0 {
                        self.timers.kill_id(self.tilt_timeout_timer);
                    }
                    self.tilt_timeout_timer = 0;
                }
            }
            codes::START_GAME_PLAYER1 => {
                let lg = self.light_group;
                self.light_group_message(lg, codes::TLIGHT_GROUP_RESET, 0.0);
                self.light_group_message(lg, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
                let p = self.plunger;
                self.comp_message(p, codes::PLUNGER_START_FEED_TIMER, 0.0);
                let text = crate::control::rc_string(crate::control::StrId::String127);
                self.info_text_display(text, -1.0);
                let d = self.demo;
                self.comp_message(d, codes::NEW_GAME, 0.0);
            }
            codes::NEW_GAME => {
                if self.end_game_timeout_timer != 0 {
                    self.timers.kill_id(self.end_game_timeout_timer);
                    self.end_game_timeout_timer = 0;
                    self.end_game_timeout();
                    self.game_mode_in_game = true;
                }
                if self.light_show_timer != 0 {
                    self.timers.kill_id(self.light_show_timer);
                    self.light_show_timer = 0;
                    self.table_message(codes::START_GAME_PLAYER1, 0.0);
                } else {
                    self.cheats_used = 0;
                    self.table_message(codes::RESET, 0.0);
                    let ball = 0;
                    self.balls[ball].position.y = 0.0;
                    self.balls[ball].position.x = 0.0;
                    self.balls[ball].position.z = -0.8;

                    let player_count = value.floor() as i32;
                    self.player_count = if player_count >= 1 {
                        player_count.min(4)
                    } else {
                        1
                    };

                    self.current_player = 0;
                    self.cur_score = 0;
                    self.cur_score_e9 = 0;
                    self.score_multiplier = 0;

                    self.ball_count = self.max_ball_count;
                    self.change_ball_count(self.ball_count);

                    self.jackpot_score_flag = false;
                    self.bonus_score_flag = false;
                    self.unknown_p78 = 0;
                    self.info_text_clear(false);
                    self.miss_text_clear(false);
                    let lg = self.light_group;
                    self.light_group_message(lg, codes::TLIGHT_GROUP_LIGHT_SHOW_ANIMATION, 0.2);
                    let t = self.play_sound(self.table_sound_index1);
                    let time = if t < 0.0 { 5.0 } else { t };
                    self.light_show_timer =
                        self.timers
                            .set(time, TimerCallback::TableLightShow, self.time_ticks);
                }

                if self.full_tilt_mode {
                    self.multiball_flag = true;
                    self.jackpot_score = 500000;
                }
            }
            codes::PLUNGER_RELAUNCH_BALL => {
                if self.replay_timer != 0 {
                    self.timers.kill_id(self.replay_timer);
                }
                self.replay_timer =
                    self.timers
                        .set(value.floor(), TimerCallback::TableReplay, self.time_ticks);
                self.replay_active_flag = 1;
            }
            codes::SWITCH_TO_NEXT_PLAYER => {
                if self.player_count <= 1 {
                    let text = crate::control::rc_string(crate::control::StrId::String127);
                    self.info_text_display(text, -1.0);
                }
                // Multi-player paths are out of P1 scope (single player).
            }
            codes::GAME_OVER => {
                self.play_sound(self.table_sound_index2);
                self.miss_text_clear(false);
                let text = crate::control::rc_string(crate::control::StrId::String135);
                self.info_text_display(text, -1.0);
                self.end_game_timeout_timer =
                    self.timers
                        .set(3.0, TimerCallback::TableEndGame, self.time_ticks);
            }
            codes::RESET => {
                let n = self.comps.len();
                for i in 0..n {
                    self.comp_message(i, codes::RESET, 0.0);
                }
                if self.replay_timer != 0 {
                    self.timers.kill_id(self.replay_timer);
                }
                self.replay_timer = 0;
                if self.light_show_timer != 0 {
                    self.timers.kill_id(self.light_show_timer);
                    let lg = self.light_group;
                    self.light_group_message(lg, codes::TLIGHT_GROUP_RESET, 0.0);
                }
                self.light_show_timer = 0;
                self.score_multiplier = 0;
                self.score_added = 0;
                self.reflex_shot_score = 0;
                self.bonus_score = 10000;
                self.bonus_score_flag = false;
                self.jackpot_score = 20000;
                self.jackpot_score_flag = false;
                self.unknown_p78 = 0;
                self.extra_balls = 0;
                self.multiball_count = 0;
                self.ball_locked_counter = 0;
                self.multiball_flag = false;
                self.replay_active_flag = 0;
                self.replay_timer = 0;
                self.tilt_lock_flag = 0;
            }
            _ => {}
        }

        self.table_control_handler(code);
    }

    /// `TPinballTable::ChangeBallCount`.
    pub(crate) fn change_ball_count(&mut self, count: i32) {
        self.ball_count = count;
        // score displays are render-only
        let _ = count;
    }

    /// `TPinballTable::EndGame_timeout`.
    pub(crate) fn end_game_timeout(&mut self) {
        self.end_game_timeout_timer = 0;
        // pb::end_game(): high-score dialogs — not observable headlessly.
        let n = self.comps.len();
        for i in 0..n {
            self.comp_message(i, codes::GAME_OVER, 0.0);
        }
        let d = self.demo;
        self.comp_message(d, codes::GAME_OVER, 0.0);
        self.mission_control(codes::CONTROL_MISSION_STARTED, self.miss_text_box);
        let text = crate::control::rc_string(crate::control::StrId::String125);
        self.info_text_display(text, -1.0);
    }

    /// `TPinballTable::LightShow_timeout` (timer callback).
    pub(crate) fn light_show_timeout(&mut self) {
        self.light_show_timer = 0;
        self.table_message(codes::START_GAME_PLAYER1, 0.0);
    }

    /// `TPinballTable::tilt`.
    pub fn tilt(&mut self, _time: f32) {
        if self.tilt_lock_flag == 0 && self.ball_in_drain_flag == 0 {
            self.info_text_clear(false);
            self.miss_text_clear(false);
            let text = crate::control::rc_string(crate::control::StrId::String136);
            self.info_text_display(text, -1.0);
            self.play_sound(self.table_sound_index3);
            self.tilt_timeout_timer =
                self.timers
                    .set(30.0, TimerCallback::TableTiltTimeout, self.time_ticks);

            let n = self.comps.len();
            for i in 0..n {
                self.comp_message(i, codes::SET_TILT_LOCK, 0.0);
            }
            let lg = self.light_group;
            // TPinballTable.cpp:303: TLightTurnOffTimed (code 8).
            self.light_group_message(lg, codes::TLIGHT_TURN_OFF_TIMED, 0.0);
            self.tilt_lock_flag = 1;
            self.table_control_handler(codes::SET_TILT_LOCK);
        }
    }

    /// `nudge::_nudge`: kick every free ball by (xDiff, yDiff)/2.
    pub(crate) fn nudge_apply(&mut self, x_diff: f32, y_diff: f32) {
        let accel = Vec2::new(x_diff * 0.5, y_diff * 0.5);
        for b in &mut self.balls {
            if b.active_flag && b.collision_comp.is_none() {
                b.direction.x *= b.speed;
                b.direction.y *= b.speed;
                b.direction.x += accel.x;
                b.direction.y += accel.y;
                b.speed = normalize_2d(&mut b.direction);
            }
        }
    }

    /// `nudge::nudge_left` (guarded by `pb::InputDown`'s tilt check).
    pub fn nudge_left(&mut self) {
        if self.tilt_lock_flag != 0 {
            return;
        }
        self.nudge_apply(-2.0, 1.0);
        if self.nudge_timer != 0 {
            self.timers.kill_id(self.nudge_timer);
        }
        self.nudge_timer = self.timers.set(
            0.4,
            TimerCallback::NudgeUnNudge(NudgeDirection::Left),
            self.time_ticks,
        );
        self.nudged_left = 1;
    }

    /// `nudge::nudge_right`.
    pub fn nudge_right(&mut self) {
        if self.tilt_lock_flag != 0 {
            return;
        }
        self.nudge_apply(2.0, 1.0);
        if self.nudge_timer != 0 {
            self.timers.kill_id(self.nudge_timer);
        }
        self.nudge_timer = self.timers.set(
            0.4,
            TimerCallback::NudgeUnNudge(NudgeDirection::Right),
            self.time_ticks,
        );
        self.nudged_right = 1;
    }

    /// `nudge::nudge_up`.
    pub fn nudge_up(&mut self) {
        if self.tilt_lock_flag != 0 {
            return;
        }
        self.nudge_apply(0.0, 1.0);
        if self.nudge_timer != 0 {
            self.timers.kill_id(self.nudge_timer);
        }
        self.nudge_timer = self.timers.set(
            0.4,
            TimerCallback::NudgeUnNudge(NudgeDirection::Up),
            self.time_ticks,
        );
        self.nudged_up = 1;
    }

    /// `nudge::un_nudge_right` (via `pb::InputUp`): apply the release
    /// impulse when still active, clear the flag. The 0.4s timer is left
    /// running — its callback no-ops on a cleared flag, as in the
    /// reference.
    pub fn un_nudge_right(&mut self) {
        if self.nudged_right != 0 {
            self.nudge_apply(-2.0, -1.0);
        }
        self.nudged_right = 0;
    }

    pub fn un_nudge_left(&mut self) {
        if self.nudged_left != 0 {
            self.nudge_apply(2.0, -1.0);
        }
        self.nudged_left = 0;
    }

    pub fn un_nudge_up(&mut self) {
        if self.nudged_up != 0 {
            self.nudge_apply(0.0, -1.0);
        }
        self.nudged_up = 0;
    }

    /// `pb::tilt_no_more`.
    pub fn tilt_no_more(&mut self) {
        if self.tilt_lock_flag != 0 {
            self.info_text_clear(false);
        }
        self.tilt_lock_flag = 0;
        self.nudge_count = -2.0;
    }

    /// `TPinballTable::AddScore`.
    pub fn add_score(&mut self, score: i32) -> i32 {
        const SCORE_MULTIPLIERS: [i32; 5] = [1, 2, 3, 5, 10];
        if self.jackpot_score_flag {
            self.jackpot_score += score;
            let jackpot_limit = if !self.full_tilt_mode {
                5000000
            } else {
                10000000
            };
            if self.jackpot_score > jackpot_limit {
                self.jackpot_score = jackpot_limit;
            }
        }
        if self.bonus_score_flag {
            self.bonus_score += score;
            if self.bonus_score > 5000000 {
                self.bonus_score = 5000000;
            }
        }
        let added = self.score_added + score * SCORE_MULTIPLIERS[self.score_multiplier as usize];
        self.cur_score += added;
        if self.cur_score > 1000000000 {
            self.cur_score_e9 += 1;
            self.cur_score -= 1000000000;
        }
        added
    }

    /// `TPinballTable::AddBall` — returns the ball list index.
    pub(crate) fn add_ball(&mut self, position: Vec2) -> usize {
        let mut ball_idx = None;
        for (i, ball) in self.balls.iter().enumerate() {
            if !ball.active_flag {
                ball_idx = Some(i);
                break;
            }
        }
        let idx = match ball_idx {
            Some(i) => {
                let ball = &mut self.balls[i];
                ball.active_flag = true;
                ball.position.z = ball.radius;
                ball.direction = Vec2::default();
                ball.speed = 0.0;
                ball.time_delta = 0.0;
                ball.edge_collision_count = 0;
                ball.collision_flag = 0;
                ball.collision_mask = 1;
                ball.collision_comp = None;
                i
            }
            None => {
                // BallList cap 20; new balls reuse comp 0's settings in the
                // reference (`new TBall(this, -1)`); P1 keeps one ball.
                self.balls.push(Ball {
                    position: Vec3::default(),
                    prev_position: Vec3::default(),
                    direction: Vec2::default(),
                    speed: 0.0,
                    ray_max_distance: 0.0,
                    time_delta: 0.0,
                    ramp_field_force: Vec2::default(),
                    collision_comp: None,
                    collision_mask: 1,
                    collisions: [usize::MAX; 16],
                    edge_collision_count: 0,
                    edge_collision_reset_flag: false,
                    collision_offset: Vec3::default(),
                    collision_flag: 0,
                    radius: self.balls[0].radius,
                    has_group_flag: false,
                    active_flag: true,
                    stuck_counter: 0,
                    last_active_time: 0,
                    collision_disabled_flag: false,
                    direction_z: 0.0,
                    comp: 0,
                });
                self.balls.len() - 1
            }
        };
        let ball = &mut self.balls[idx];
        ball.position.x = position.x;
        ball.position.y = position.y;
        ball.prev_position = ball.position;
        ball.stuck_counter = 0;
        ball.last_active_time = self.time_ticks;
        idx
    }

    /// `TBall::throw_ball`.
    pub fn throw_ball(
        &mut self,
        idx: usize,
        direction: Vec2,
        angle_mult: f32,
        speed_mult1: f32,
        speed_mult2: f32,
    ) {
        let rnd = self.rng.rand_float_f32();
        let angle = (1.0 - (rnd + rnd)) * angle_mult;
        let mut dir = direction;
        // maths::RotateVector's original (buggy) "figure eight": X is
        // assigned first and Y is computed from the NEW x. Reachable at
        // nonzero angles (UnstuckBall throws at 90°), so replicate the
        // exact assignment order.
        let (s, c) = crate::maths::sin_cos(angle);
        dir.x = c * dir.x - s * dir.y;
        dir.y = s * dir.x + c * dir.y;

        let rnd = self.rng.rand_float_f32();
        let speed = (1.0 - (rnd + rnd)) * (speed_mult1 * speed_mult2) + speed_mult1;
        let ball = &mut self.balls[idx];
        ball.collision_comp = None;
        ball.direction = dir;
        ball.speed = speed;
    }

    /// Text box helpers (`TTextBox`).
    pub fn info_text_display(&mut self, text: &str, time: f32) {
        let idx = self.info_text_box;
        self.text_display(idx, text, time);
    }

    pub fn miss_text_display(&mut self, text: &str, time: f32) {
        let idx = self.miss_text_box;
        self.text_display(idx, text, time);
    }

    pub fn info_text_clear(&mut self, low_priority_only: bool) {
        let idx = self.info_text_box;
        self.text_clear(idx, low_priority_only);
    }

    pub fn miss_text_clear(&mut self, low_priority_only: bool) {
        let idx = self.miss_text_box;
        self.text_clear(idx, low_priority_only);
    }

    pub(crate) fn text_state(&mut self, idx: usize) -> &mut TextBoxState {
        self.text_boxes.entry(idx).or_default()
    }

    /// `TTextBox::Display`.
    pub fn text_display(&mut self, idx: usize, text: &str, time: f32) {
        let (same_as_previous, has_messages, timer, prev_matches_head) = {
            let state = self.text_state(idx);
            let same = state
                .previous
                .as_ref()
                .map(|prev| prev.text == text)
                .unwrap_or(false);
            let prev_matches_head = state
                .previous
                .as_ref()
                .zip(state.messages.first())
                .map(|(p, m)| p.text == m.text && p.end_ticks == m.end_ticks)
                .unwrap_or(false);
            (
                same,
                !state.messages.is_empty(),
                state.timer,
                prev_matches_head,
            )
        };
        if has_messages && same_as_previous {
            // Refresh the previous message.
            let end = self.time_ticks + (time * 1000.0) as i32;
            {
                let state = self.text_state(idx);
                if let Some(prev) = state.previous.as_mut() {
                    prev.time = time;
                    prev.end_ticks = end;
                }
            }
            if prev_matches_head {
                if timer != 0 && timer != -1 {
                    self.timers.kill_id(timer);
                }
                let new_timer = if time == -1.0 {
                    -1
                } else {
                    self.timers
                        .set(time, TimerCallback::TextBoxTimer(idx), self.time_ticks)
                };
                self.text_state(idx).timer = new_timer;
            }
        } else {
            if timer == -1 {
                self.text_clear(idx, false);
            }
            let message = TextBoxMessage {
                text: text.to_owned(),
                time,
                end_ticks: self.time_ticks + (time * 1000.0) as i32,
            };
            {
                let state = self.text_state(idx);
                state.messages.push(message.clone());
                state.previous = Some(message);
            }
            // Draw() schedules the timer when no timer is pending.
            if self.text_state(idx).timer == 0 {
                self.text_draw(idx);
            }
        }
    }

    /// `TTextBox::Draw` — queue pruning + timer scheduling.
    pub(crate) fn text_draw(&mut self, idx: usize) {
        loop {
            let head = self.text_state(idx).messages.first().cloned();
            let Some(message) = head else { break };
            if message.time == -1.0 {
                // Parks forever when last in the queue.
                let has_next = self.text_state(idx).messages.len() > 1;
                if !has_next {
                    self.text_state(idx).timer = -1;
                    break;
                }
            } else {
                let time_left = (message.end_ticks - self.time_ticks) as f32 * 0.001;
                if time_left >= -2.0 {
                    let t = time_left.max(0.25);
                    self.text_state(idx).timer =
                        self.timers
                            .set(t, TimerCallback::TextBoxTimer(idx), self.time_ticks);
                    break;
                }
            }
            self.text_state(idx).messages.remove(0);
        }
    }

    /// `TTextBox::Clear`.
    pub fn text_clear(&mut self, idx: usize, low_priority_only: bool) {
        let timer = self.text_state(idx).timer;
        if timer != 0 {
            if timer != -1 {
                self.timers.kill_id(timer);
            }
            self.text_state(idx).timer = 0;
        }
        // Low-priority messages are not produced by any P1 path.
        let _ = low_priority_only;
        self.text_state(idx).messages.clear();
    }

    /// `TTextBox::TimerExpired`.
    pub(crate) fn text_timer_expired(&mut self, idx: usize) {
        let had = !self.text_state(idx).messages.is_empty();
        self.text_state(idx).timer = 0;
        if had {
            self.text_state(idx).messages.remove(0);
            // The reference pops, then Draw()s (scheduling the new head's
            // timer), then notifies control.
            self.text_draw(idx);
            self.control_handler(codes::CONTROL_TIMER_EXPIRED, idx);
        }
    }

    /// Current text of a text box (for the trace).
    pub fn text_box_text(&self, idx: usize) -> &str {
        self.text_boxes
            .get(&idx)
            .and_then(|s| s.messages.first())
            .map(|m| m.text.as_str())
            .unwrap_or("")
    }

    /// `timer::check` — fire due timers (called at the end of `frame`).
    pub(crate) fn timers_check(&mut self) {
        // The reference has two passes: one unbounded pass limited to 2
        // firings, then a pass for entries overdue by >= 100 ms. Port both
        // exactly.
        let mut index = 0;
        if !self.timers.is_empty() {
            // First pass: fires up to two due timers (the reference's odd
            // early-exit structure is kept verbatim).
            while let Some(front) = self.timers.active.first() {
                if self.time_ticks < front.target_time {
                    break;
                }
                let entry = self.timers.active.remove(0);
                self.fire_timer(entry.callback);
                index += 1;
                if index > 1 {
                    break;
                }
                if self.timers.active.is_empty() {
                    return;
                }
            }
            // Second pass: entries overdue by >= 100 ms.
            while let Some(front) = self.timers.active.first() {
                if self.time_ticks < front.target_time + 100 {
                    break;
                }
                let entry = self.timers.active.remove(0);
                self.fire_timer(entry.callback);
                index += 1;
            }
        }
        let _ = index;
    }

    /// Timer callback dispatch — each `timer_struct` callback body.
    pub(crate) fn fire_timer(&mut self, callback: TimerCallback) {
        match callback {
            TimerCallback::PlungerBallFeed(idx) => {
                self.comp_message(idx, codes::PLUNGER_FEED_BALL, 0.0);
            }
            TimerCallback::PlungerPullback(idx) => {
                // TPlunger::PullbackTimer
                let increment = self.comps[idx].st.pullback_increment;
                let max_pullback = self.comps[idx].st.max_pullback;
                let some_counter = self.comps[idx].st.some_counter;
                let pullback_delay = self.comps[idx].st.pullback_delay;
                self.comps[idx].st.plunger_boost += increment;
                let boost = self.comps[idx].st.plunger_boost;
                let next = if boost <= max_pullback {
                    let t = if some_counter != 0 {
                        pullback_delay / 4.0
                    } else {
                        pullback_delay
                    };
                    self.timers
                        .set(t, TimerCallback::PlungerPullback(idx), self.time_ticks)
                } else {
                    self.comps[idx].st.plunger_boost = max_pullback;
                    0
                };
                self.comps[idx].st.pullback_timer = next;
                let index = ((self.comps[idx].sprite_count as f32 - 1.0) * (boost / max_pullback))
                    .floor() as i32;
                let _ = index; // SpriteSet: render-only
            }
            TimerCallback::PlungerReleased(idx) => {
                let st = &mut self.comps[idx].st;
                st.threshold = 1_000_000_000.0;
                st.plunger_boost = 0.0;
            }
            TimerCallback::Drain(idx) => {
                self.control_handler(codes::CONTROL_TIMER_EXPIRED, idx);
            }
            TimerCallback::LightTimeout(idx) => self.light_timer_expired(idx),
            TimerCallback::LightFlasher(idx) => self.light_flasher_callback(idx),
            TimerCallback::LightUndoOverride(idx) => {
                self.comp_message(idx, -26, 0.0); // TLightFtResetOverride
            }
            TimerCallback::LightGroupAnim(idx) => {
                self.light_group_timer_expired(idx);
            }
            TimerCallback::LightGroupNotify(idx) => {
                self.comps[idx].st.notify_timer = 0;
                self.control_handler(codes::CONTROL_NOTIFY_TIMER_EXPIRED, idx);
            }
            TimerCallback::Bargraph(idx) => self.bargraph_timer_expired(idx),
            TimerCallback::TextBoxTimer(idx) => self.text_timer_expired(idx),
            TimerCallback::WallTimer(idx) => {
                // TWall::TimerExpired
                let c = &mut self.comps[idx];
                c.st.wall_timer = 0;
                c.message_field = 0;
            }
            TimerCallback::PopupTargetTimer(idx) => {
                // TPopupTarget::TimerExpired
                let (timer_id, soft) = {
                    let c = &self.comps[idx];
                    (c.st.target_timer, c.st.soft_hit_sound_id)
                };
                let c = &mut self.comps[idx];
                c.st.target_timer = 0;
                c.active_flag = true;
                if timer_id != 0 && soft > 0 {
                    self.play_sound(soft);
                }
            }
            TimerCallback::SoloTargetTimer(idx) => {
                self.comp_message(idx, codes::TPOPUP_TARGET_ENABLE, 0.0);
                self.comps[idx].st.target_timer = 0;
            }
            TimerCallback::KickbackTimer(idx) => self.kickback_timer_expired(idx),
            TimerCallback::BumperTimer(idx) => {
                // TBumper::TimerExpired
                let st = &mut self.comps[idx].st;
                let bmp = st.bmp_index;
                let original = st.original_threshold;
                st.bumper_timer = 0;
                st.threshold = original;
                let _ = bmp; // SpriteSet: render-only
            }
            TimerCallback::RolloverTimer(idx) => {
                // TRollover::TimerExpired
                self.comps[idx].active_flag = true;
            }
            TimerCallback::BlockerTimer(idx) => {
                self.comps[idx].st.blocker_timer = 0;
                self.control_handler(codes::CONTROL_TIMER_EXPIRED, idx);
            }
            TimerCallback::KickoutTimer(idx) => self.kickout_timer_expired(idx),
            TimerCallback::KickoutResetTimer(idx) => {
                // TKickout::ResetTimerExpired
                let not_some_flag = self.comps[idx].st.not_some_flag;
                if !not_some_flag {
                    self.comps[idx].active_flag = true;
                }
                self.comps[idx].st.kickout_reset_timer = 0;
            }
            TimerCallback::SpinnerSpin(idx) => {
                self.comps[idx].st.spinner_timer = 0;
                self.spinner_next_frame(idx);
            }
            TimerCallback::HoleTimer(idx) => {
                self.comps[idx].st.hole_timer = 0;
                self.comps[idx].st.ball_captured_second_stage = true;
            }
            TimerCallback::SinkTimer(idx) => {
                // TSink::TimerExpired: score + throw the captured ball.
                self.sink_timer_expired(idx);
            }
            TimerCallback::TableEndGame => self.end_game_timeout(),
            TimerCallback::TableLightShow => self.light_show_timeout(),
            TimerCallback::TableTiltTimeout => self.tilt_timeout(),
            TimerCallback::TableReplay => {
                self.replay_active_flag = 0;
                self.replay_timer = 0;
            }
            TimerCallback::DemoNewGameRestart(idx) => {
                // TDemo::NewGameRestartTimer
                self.comps[idx].st.demo_restart_timer = 0;
                // pb::replay_level(true) + Message(NewGame, PlayerCount):
                // demo mode restarts are out of P1 scope; the demo is
                // inactive in these scenarios.
            }
            TimerCallback::DemoFlipLeft(idx) => self.demo_flip_left(idx),
            TimerCallback::DemoFlipRight(idx) => self.demo_flip_right(idx),
            TimerCallback::DemoUnFlipLeft(idx) => self.demo_unflip_left(idx),
            TimerCallback::DemoUnFlipRight(idx) => self.demo_unflip_right(idx),
            TimerCallback::DemoPlungerRelease(idx) => {
                let d = &mut self.comps[idx].st;
                d.demo_plunger_flag = 0;
                self.table_message(codes::PLUNGER_INPUT_RELEASED, self.time_next);
            }
            TimerCallback::LightRolloverFlagReset(idx) => {
                // TRollover::TimerExpired
                self.comps[idx].active_flag = true;
            }
            TimerCallback::LightRolloverDelayExpired(idx) => {
                // TLightRollover::delay_expired
                self.comps[idx].st.target_timer = 0;
            }
            TimerCallback::ControlTimer(idx) => {
                self.comps[idx].st.wall_timer = 0;
                self.control_handler(codes::CONTROL_TIMER_EXPIRED, idx);
            }
            TimerCallback::NudgeUnNudge(dir) => {
                // nudge::un_nudge_*: apply the release impulse when the
                // nudge is still active, then clear the flag.
                match dir {
                    NudgeDirection::Right => {
                        if self.nudged_right != 0 {
                            self.nudge_apply(-2.0, -1.0);
                        }
                        self.nudged_right = 0;
                    }
                    NudgeDirection::Left => {
                        if self.nudged_left != 0 {
                            self.nudge_apply(2.0, -1.0);
                        }
                        self.nudged_left = 0;
                    }
                    NudgeDirection::Up => {
                        if self.nudged_up != 0 {
                            self.nudge_apply(0.0, -1.0);
                        }
                        self.nudged_up = 0;
                    }
                }
            }
        }
    }

    /// `TPinballTable::tilt_timeout`.
    pub(crate) fn tilt_timeout(&mut self) {
        self.tilt_timeout_timer = 0;
        if self.tilt_lock_flag != 0 {
            let drain = self.drain;
            let n = self.balls.len();
            for b in 0..n {
                let vec = Vec2::default();
                self.drain_collision(drain, b, vec, vec, 0.0, usize::MAX);
            }
        }
    }
}

impl CompState {
    // Per-kind timer expiries that need no external context live with the
    // frame module; this block intentionally stays small.
}

// ---------------------------------------------------------------------------
// Table construction (`TPinballTable::TPinballTable` + component ctors)
// ---------------------------------------------------------------------------

impl<'a> SimBuilder<'a> {
    pub(crate) fn build(self, rng_seed: u32, sound_durations: Vec<f32>) -> BuildResult<Sim> {
        let mut sim = Sim::empty(rng_seed, sound_durations, self.full_tilt_mode);
        let mut b = Ctor {
            loader: self.loader(),
            full_tilt: self.full_tilt_mode,
            sim: &mut sim,
        };

        // TPinballTable ctor: AddBall({0,0}) + Disable()
        b.build_ball()?;
        b.build_table_layer()?;
        let light_group = b.new_component(ComponentKind::LightGroup, 0, false)?;
        b.sim.light_group = light_group;
        // score::create("score1") etc. are not components.

        let group_index_objects = b.loader.query_handle(b"table_objects");
        if group_index_objects < 0 {
            return Err(crate::table::TableError::MissingGroup(b"table_objects"));
        }
        let objects = b.loader.query_iattribute(group_index_objects, 1025)?;
        for pair in objects.as_chunks::<2>().0 {
            let object_type = pair[0];
            let group_index = i32::from(pair[1]);
            match object_type {
                1000 | 1010 => {
                    b.collision_component(ComponentKind::Wall, group_index, true)?;
                }
                1001 => {
                    b.build_plunger(group_index)?;
                }
                1002 => {
                    b.build_light(group_index)?;
                    // TPinballTable ctor: every light joins the main
                    // LightGroup's list.
                    let light = b.sim.comps.len() - 1;
                    b.sim.comps[b.sim.light_group].st.light_list.push(light);
                }
                1003 | 1004 => {
                    b.build_flipper(group_index)?;
                }
                1005 => {
                    b.build_bumper(group_index)?;
                }
                1006 => {
                    b.build_popup_target(group_index)?;
                }
                1007 => {
                    b.build_drain(group_index)?;
                }
                1011 => {
                    b.build_blocker(group_index)?;
                }
                1012 => {
                    b.build_kickout(group_index, true)?;
                }
                1013 => {
                    b.build_gate(group_index)?;
                }
                1014 => {
                    b.build_kickback(group_index)?;
                }
                1015 => {
                    b.build_rollover(group_index)?;
                }
                1016 => {
                    b.build_oneway(group_index)?;
                }
                1017 => {
                    b.build_sink(group_index)?;
                }
                1018 => {
                    b.build_flag_spinner(group_index)?;
                }
                1019 => {
                    b.build_solo_target(group_index)?;
                }
                1020 => {
                    b.build_light_rollover(group_index)?;
                }
                1021 => {
                    b.build_ramp(group_index)?;
                }
                1022 => {
                    b.build_hole(group_index)?;
                }
                1023 => {
                    b.build_demo(group_index)?;
                }
                1024 => {
                    b.collision_component(ComponentKind::Tripwire, group_index, true)?;
                    // TTripwire : TRollover(table, groupIndex, true):
                    // TCollisionComponent(table, groupIndex, true) installs
                    // no wall here (createWall=true installs the 600 wall;
                    // TRollover's ctor builds walls only in the second
                    // overload) — see TRollover ctor pair.
                    let idx = b.sim.comps.len() - 1;
                    b.tripwire_build_walls(group_index, idx);
                }
                1026 => {
                    b.build_light_group(group_index)?;
                }
                1028 => {
                    b.build_component_group(group_index)?;
                }
                1029 => {
                    b.build_kickout(group_index, false)?;
                }
                1030 => {
                    b.build_bargraph(group_index)?;
                }
                1031 => {
                    b.build_sound(group_index)?;
                }
                1032 => {
                    b.new_component(ComponentKind::Timer, group_index, true)?;
                }
                1033 => {
                    b.new_component(ComponentKind::TextBox, group_index, true)?;
                }
                _ => continue,
            }
        }

        drop(b);
        // render::build_occlude_list: render-only.
        sim.make_links();
        sim.info_text_box = sim.comp_by_name("info_text_box");
        sim.miss_text_box = sim.comp_by_name("mission_text_box");
        sim.lite198 = sim.comp_by_name("lite198");

        // pb::init ball constants
        let radius = sim.balls[0].radius;
        sim.ball_max_speed = radius * 200.0;
        sim.ball_half_radius = radius * 0.5;
        sim.ball_to_ball_collision_distance = (radius + radius * 0.5) * 2.0;
        sim.collision_comp_offset = radius;
        Ok(sim)
    }
}

struct Ctor<'a, 's> {
    loader: Loader<'a>,
    full_tilt: bool,
    sim: &'s mut Sim,
}

impl<'a, 's> Ctor<'a, 's> {
    /// `TPinballComponent` constructor.
    pub(crate) fn new_component(
        &mut self,
        kind: ComponentKind,
        group_index: i32,
        load_visuals: bool,
    ) -> BuildResult<usize> {
        let name = if group_index >= 0 {
            String::from_utf8_lossy(&self.loader.query_name(group_index)?).into_owned()
        } else {
            String::new()
        };
        let mut sprite_count = 0;
        if load_visuals && group_index >= 0 {
            let visual_count = self.loader.query_visual_states(group_index)?;
            for index in 0..i32::from(visual_count) {
                let mut visual = Visual::default_vsi();
                self.loader.query_visual(group_index, index, &mut visual)?;
                if visual.bmp.is_some() {
                    sprite_count += 1;
                }
            }
        }
        self.sim.comps.push(Comp {
            kind,
            group_index,
            name,
            message_field: 0,
            active_flag: false,
            control: None,
            edges: Vec::new(),
            sprite_count,
            st: CompState::default(),
            ramp_planes: Vec::new(),
            sound_index: 0,
        });
        Ok(self.sim.comps.len() - 1)
    }

    pub(crate) fn add_edge(&mut self, edge: Edge) -> usize {
        self.sim.edges.push(edge);
        self.sim.edges.len() - 1
    }

    /// `TCollisionComponent` constructor (visual + optional wall install).
    pub(crate) fn collision_component(
        &mut self,
        kind: ComponentKind,
        group_index: i32,
        create_wall: bool,
    ) -> BuildResult<usize> {
        let idx = self.new_component(kind, group_index, true)?;
        self.sim.comps[idx].active_flag = true;
        let mut visual = if group_index <= 0 {
            Visual::default_vsi()
        } else {
            let mut v = Visual::default_vsi();
            self.loader.query_visual(group_index, 0, &mut v)?;
            if create_wall {
                let float_arr = self.loader.query_float_attribute(group_index, 0, 600)?;
                let offset = self.sim.collision_comp_offset;
                self.install_wall(
                    &float_arr,
                    idx,
                    FlagSrc::Active(idx),
                    v.collision_group,
                    offset,
                    0,
                );
            }
            v
        };
        if group_index <= 0 {
            visual = Visual::default_vsi();
        }
        {
            let st = &mut self.sim.comps[idx].st;
            st.threshold = visual.kicker.threshold;
            st.elasticity = visual.elasticity;
            st.smoothness = visual.smoothness;
            st.boost = visual.kicker.boost;
            st.hard_hit_sound_id = visual.kicker.hard_hit_sound_id;
            st.soft_hit_sound_id = visual.soft_hit_sound_id;
        }
        Ok(idx)
    }

    /// `TEdgeSegment::install_wall` — returns the last edge index.
    pub(crate) fn install_wall(
        &mut self,
        float_arr: &[f32],
        comp: usize,
        flag: FlagSrc,
        collision_group: u32,
        offset: f32,
        wall_value: u32,
    ) -> usize {
        let wall_type = float_arr[0].floor() as i32 - 1;
        let mut last = usize::MAX;
        match wall_type {
            0 => {
                let center = Vec2::new(float_arr[1], float_arr[2]);
                let radius = offset + float_arr[3];
                let idx = self.add_edge(Edge {
                    comp,
                    flag_active: matches!(flag, FlagSrc::Active(_)),
                    flag_is_rollover: false,
                    collision_group,
                    processed_flag: false,
                    wall_value,
                    kind: EdgeKind::Circle {
                        center,
                        radius_sq: radius * radius,
                    },
                });
                self.place_circle_in_grid(idx, comp);
                self.sim.comps[comp].edges.push(idx);
                last = idx;
            }
            1 => {
                let (x0, y0, x1, y1) = (float_arr[1], float_arr[2], float_arr[3], float_arr[4]);
                let idx =
                    self.make_line_edge(x0, y0, x1, y1, comp, flag, collision_group, wall_value);
                self.edge_offset(idx, offset);
                self.place_line_in_grid(idx, comp);
                self.sim.comps[comp].edges.push(idx);
                last = idx;
            }
            _ => {
                let wall_type_i = wall_type;
                let mut prev_center = Vec2::new(
                    float_arr[2 * wall_type_i as usize - 1],
                    float_arr[2 * wall_type_i as usize],
                );
                for index in 0..wall_type_i as usize {
                    let base = 1 + 2 * index;
                    let (center_x2, center_y2) = if index as i32 >= wall_type_i - 1 {
                        (float_arr[1], float_arr[2])
                    } else {
                        (float_arr[base + 2], float_arr[base + 3])
                    };
                    let center = Vec2::new(float_arr[base], float_arr[base + 1]);
                    if offset != 0.0 {
                        let vec1 = Vec2::new(center.x - prev_center.x, center.y - prev_center.y);
                        let vec2 = Vec2::new(center_x2 - center.x, center_y2 - center.y);
                        let cross = cross_z(vec1, vec2);
                        if (cross > 0.0 && offset > 0.0) || (cross < 0.0 && offset < 0.0) {
                            let radius = offset * 1.001;
                            let idx = self.add_edge(Edge {
                                comp,
                                flag_active: matches!(flag, FlagSrc::Active(_)),
                                flag_is_rollover: false,
                                collision_group,
                                processed_flag: false,
                                wall_value,
                                kind: EdgeKind::Circle {
                                    center,
                                    radius_sq: radius * radius,
                                },
                            });
                            self.place_circle_in_grid(idx, comp);
                            self.sim.comps[comp].edges.push(idx);
                        }
                    }

                    let idx = self.make_line_edge(
                        float_arr[base],
                        float_arr[base + 1],
                        float_arr[base + 2],
                        float_arr[base + 3],
                        comp,
                        flag,
                        collision_group,
                        wall_value,
                    );
                    self.edge_offset(idx, offset);
                    self.place_line_in_grid(idx, comp);
                    self.sim.comps[comp].edges.push(idx);
                    last = idx;
                    prev_center = center;
                }
            }
        }
        last
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn make_line_edge(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        comp: usize,
        flag: FlagSrc,
        collision_group: u32,
        wall_value: u32,
    ) -> usize {
        let mut line = FullLine::default();
        line.init(x0, y0, x1, y1);
        self.add_edge(Edge {
            comp,
            flag_active: matches!(flag, FlagSrc::Active(_)),
            flag_is_rollover: matches!(flag, FlagSrc::Rollover(_)),
            collision_group,
            processed_flag: false,
            wall_value,
            kind: EdgeKind::Line {
                x0,
                y0,
                x1,
                y1,
                line,
            },
        })
    }

    /// `TLine::Offset`.
    pub(crate) fn edge_offset(&mut self, edge_idx: usize, offset: f32) {
        if offset == 0.0 {
            return;
        }
        let EdgeKind::Line {
            x0,
            y0,
            x1,
            y1,
            line,
        } = &mut self.sim.edges[edge_idx].kind
        else {
            return;
        };
        let off_x = offset * line.perpendicular_c.x;
        let off_y = offset * line.perpendicular_c.y;
        *x0 += off_x;
        *y0 += off_y;
        *x1 += off_x;
        *y1 += off_y;
        line.init(*x0, *y0, *x1, *y1);
    }

    /// `TLine::place_in_grid`.
    pub(crate) fn place_line_in_grid(&mut self, edge_idx: usize, comp: usize) {
        let EdgeKind::Line { x0, y0, x1, y1, .. } = self.sim.edges[edge_idx].kind else {
            return;
        };
        self.sim.comps[comp].st.aabb.merge(RectF {
            x_max: x0.max(x1),
            y_max: y0.max(y1),
            x_min: x0.min(x1),
            y_min: y0.min(y1),
        });

        let em = &self.sim.edge_manager;
        let mut x_box0 = em.box_x(x0);
        let y_box0 = em.box_y(y0);
        let x_box1 = em.box_x(x1);
        let y_box1 = em.box_y(y1);

        let dir_x = if x0 >= x1 { -1 } else { 1 };
        let dir_y = if y0 >= y1 { -1 } else { 1 };

        if y_box0 == y_box1 {
            if dir_x == 1 {
                while x_box0 <= x_box1 {
                    self.sim
                        .edge_manager
                        .add_edge_to_box(x_box0, y_box0, edge_idx);
                    x_box0 += 1;
                }
            } else {
                while x_box0 >= x_box1 {
                    self.sim
                        .edge_manager
                        .add_edge_to_box(x_box0, y_box0, edge_idx);
                    x_box0 -= 1;
                }
            }
        } else if x_box0 == x_box1 {
            let mut y_box0 = y_box0;
            if dir_y == 1 {
                while y_box0 <= y_box1 {
                    self.sim
                        .edge_manager
                        .add_edge_to_box(x_box0, y_box0, edge_idx);
                    y_box0 += 1;
                }
            } else {
                while y_box0 >= y_box1 {
                    self.sim
                        .edge_manager
                        .add_edge_to_box(x_box0, y_box0, edge_idx);
                    y_box0 -= 1;
                }
            }
        } else {
            let em = &self.sim.edge_manager;
            let advance_x = em.advance_x;
            let advance_y = em.advance_y;
            let min_x = em.min_x;
            let min_y = em.min_y;
            self.sim
                .edge_manager
                .add_edge_to_box(x_box0, y_box0, edge_idx);
            let dy_dx = (y0 - y1) / (x0 - x1);
            let precomp = -x0 * dy_dx + y0;
            let x_bias = if dir_x == 1 { 1 } else { 0 };
            let y_bias = if dir_y == 1 { 1 } else { 0 };
            let mut index_x = x_box0;
            let mut index_y = y_box0;
            while index_x != x_box1 || index_y != y_box1 {
                let y_discrete = (index_y + y_bias) as f32 * advance_y + min_y;
                let y_linear = ((index_x + x_bias) as f32 * advance_x + min_x) * dy_dx + precomp;
                if if dir_y == 1 {
                    y_linear >= y_discrete
                } else {
                    y_linear <= y_discrete
                } {
                    index_y += dir_y;
                    if y_linear == y_discrete {
                        index_x += dir_x;
                    }
                } else {
                    index_x += dir_x;
                }
                self.sim
                    .edge_manager
                    .add_edge_to_box(index_x, index_y, edge_idx);
            }
        }
    }

    /// `TCircle::place_in_grid`.
    pub(crate) fn place_circle_in_grid(&mut self, edge_idx: usize, comp: usize) {
        let EdgeKind::Circle { center, radius_sq } = self.sim.edges[edge_idx].kind else {
            return;
        };
        let radius = radius_sq.sqrt();
        self.sim.comps[comp].st.aabb.merge(RectF {
            x_max: center.x + radius,
            y_max: center.y + radius,
            x_min: center.x - radius,
            y_min: center.y - radius,
        });
        let circle = Circle { center, radius_sq };
        self.edges_insert_circle(&circle, Some(edge_idx), None);
    }

    /// `TTableLayer::edges_insert_square`.
    pub(crate) fn edges_insert_square(
        &mut self,
        y0: f32,
        x0: f32,
        y1: f32,
        x1: f32,
        edge: Option<usize>,
        field: Option<usize>,
    ) {
        let em = &self.sim.edge_manager;
        let width_m = (em.advance_x * 0.001) as i32 as f32;
        let height_m = (em.advance_y * 0.001) as i32 as f32;
        let x_min = x0 - width_m;
        let x_max = x1 + width_m;
        let y_min = y0 - height_m;
        let y_max = y1 + height_m;

        let x_min_box = em.box_x(x_min);
        let y_min_box = em.box_y(y_min);
        let x_max_box = em.box_x(x_max);
        let y_max_box = em.box_y(y_max);

        let advance_x = em.advance_x;
        let advance_y = em.advance_y;
        let em_min_x = em.min_x;
        let em_min_y = em.min_y;

        let mut box_x = x_min_box as f32 * advance_x + em_min_x;
        for index_x in x_min_box..=x_max_box {
            let mut box_y = y_min_box as f32 * advance_y + em_min_y;
            for index_y in y_min_box..=y_max_box {
                if x_max >= box_x
                    && x_min <= box_x + advance_x
                    && y_max >= box_y
                    && y_min <= box_y + advance_y
                {
                    if let Some(edge) = edge {
                        self.sim
                            .edge_manager
                            .add_edge_to_box(index_x, index_y, edge);
                    }
                    if let Some(field) = field {
                        self.sim
                            .edge_manager
                            .add_field_to_box(index_x, index_y, field);
                    }
                }
                box_y += advance_y;
            }
            box_x += advance_x;
        }
    }

    /// `TTableLayer::edges_insert_circle`.
    pub(crate) fn edges_insert_circle(
        &mut self,
        circle: &Circle,
        edge: Option<usize>,
        field: Option<usize>,
    ) {
        let (advance_x, advance_y, em_min_x, em_min_y) = {
            let em = &self.sim.edge_manager;
            (em.advance_x, em.advance_y, em.min_x, em.min_y)
        };
        let box_x = |v: f32| self.sim.edge_manager.box_x(v);
        let box_y = |v: f32| self.sim.edge_manager.box_y(v);
        let radius_m = circle.radius_sq.sqrt() + advance_x * 0.001;
        let radius_m_sq = radius_m * radius_m;

        let x_min = circle.center.x - radius_m;
        let y_min = circle.center.y - radius_m;
        let x_max = radius_m + circle.center.x;
        let y_max = radius_m + circle.center.y;

        let x_min_box = box_x(x_min);
        let y_min_box = box_y(y_min);
        let mut x_max_box = box_x(x_max);
        let mut y_max_box = box_y(y_max);

        let dir_x = if x_min_box - 1 <= 0 { 0 } else { x_min_box - 1 };
        let dir_y = if y_min_box - 1 <= 0 { 0 } else { y_min_box - 1 };

        x_max_box = self.sim.edge_manager.increment_box_x(x_max_box);
        y_max_box = self.sim.edge_manager.increment_box_y(y_max_box);

        let mut vec1 = Vec2::new(dir_x as f32 * advance_x + em_min_x, 0.0);
        let mut index_x = dir_x;
        while index_x <= x_max_box {
            vec1.y = dir_y as f32 * advance_y + em_min_y;
            let mut index_y = dir_y;
            while index_y <= y_max_box {
                let vec1_x_adv = vec1.x + advance_x;
                let vec1_y_adv = vec1.y + advance_y;
                if x_max >= vec1.x && x_min <= vec1_x_adv && y_max >= vec1.y && y_min <= vec1_y_adv
                {
                    // Port of the do-while(false) collision test.
                    let mut collision = true;
                    let mut vec2;
                    let mut ray;
                    'check: {
                        if circle.center.x <= vec1_x_adv
                            && circle.center.x >= vec1.x
                            && circle.center.y <= vec1_y_adv
                            && circle.center.y >= vec1.y
                        {
                            break 'check;
                        }
                        vec2 = vec1;
                        if distance_squared(vec2, circle.center) <= radius_m_sq {
                            break 'check;
                        }
                        vec2 = Vec2::new(vec2.x + advance_x, vec2.y);
                        if distance_squared(vec2, circle.center) <= radius_m_sq {
                            break 'check;
                        }
                        vec2 = Vec2::new(vec2.x, vec2.y + advance_y);
                        if distance_squared(vec2, circle.center) <= radius_m_sq {
                            break 'check;
                        }
                        vec2 = Vec2::new(vec2.x - advance_x, vec2.y);
                        if distance_squared(vec2, circle.center) <= radius_m_sq {
                            break 'check;
                        }

                        ray = Ray {
                            origin: vec1,
                            direction: Vec2::new(1.0, 0.0),
                            max_distance: advance_x,
                            min_distance: 0.0,
                            collision_mask: 0,
                        };
                        if ray_intersect_circle(&ray, circle) < 1_000_000_000.0 {
                            break 'check;
                        }
                        ray.direction = Vec2::new(-1.0, 0.0);
                        ray.origin.x += advance_x;
                        if ray_intersect_circle(&ray, circle) < 1_000_000_000.0 {
                            break 'check;
                        }
                        ray.direction = Vec2::new(0.0, 1.0);
                        ray.max_distance = advance_y;
                        if ray_intersect_circle(&ray, circle) < 1_000_000_000.0 {
                            break 'check;
                        }
                        ray.direction = Vec2::new(0.0, -1.0);
                        ray.origin.y += advance_y;
                        if ray_intersect_circle(&ray, circle) < 1_000_000_000.0 {
                            break 'check;
                        }
                        ray.direction = Vec2::new(-1.0, 0.0);
                        ray.max_distance = advance_x;
                        if ray_intersect_circle(&ray, circle) < 1_000_000_000.0 {
                            break 'check;
                        }
                        ray.direction = Vec2::new(1.0, 0.0);
                        ray.origin.x -= advance_x;
                        if ray_intersect_circle(&ray, circle) < 1_000_000_000.0 {
                            break 'check;
                        }
                        ray.direction = Vec2::new(0.0, -1.0);
                        ray.max_distance = advance_y;
                        if ray_intersect_circle(&ray, circle) < 1_000_000_000.0 {
                            break 'check;
                        }
                        ray.direction = Vec2::new(0.0, 1.0);
                        ray.origin.y -= advance_y;
                        if ray_intersect_circle(&ray, circle) < 1_000_000_000.0 {
                            break 'check;
                        }
                        collision = false;
                    }
                    if collision {
                        if let Some(edge) = edge {
                            self.sim
                                .edge_manager
                                .add_edge_to_box(index_x, index_y, edge);
                        }
                        if let Some(field) = field {
                            self.sim
                                .edge_manager
                                .add_field_to_box(index_x, index_y, field);
                        }
                    }
                }
                vec1.y += advance_y;
                index_y += 1;
            }
            vec1.x += advance_x;
            index_x += 1;
        }
    }

    // ------------------------------------------------------------------
    // Component constructors
    // ------------------------------------------------------------------

    /// `TBall` constructor + `AddBall` + `Disable`.
    pub(crate) fn build_ball(&mut self) -> BuildResult<()> {
        let idx = self.new_component(ComponentKind::Ball, -1, false)?;
        self.sim.comps[idx].active_flag = true;

        let mut group_index = self.loader.query_handle(b"ball");
        if group_index < 0 {
            let name = format!("ball{LOADER_RESOLUTION}");
            group_index = self.loader.query_handle(name.as_bytes());
        }
        if group_index < 0 {
            return Err(crate::table::TableError::MissingGroup(b"ball"));
        }
        let radius = self.loader.query_float_attribute(group_index, 0, 500)?[0];

        let visual_count = self.loader.query_visual_states(group_index)?;
        let mut sprite_count = 0;
        for index in 0..i32::from(visual_count) {
            let mut visual = Visual::default_vsi();
            self.loader.query_visual(group_index, index, &mut visual)?;
            if visual.bmp.is_some() {
                sprite_count += 1;
            }
        }
        {
            let c = &mut self.sim.comps[idx];
            c.group_index = group_index;
            c.sprite_count = sprite_count;
            c.st.threshold = 9.0e10;
            c.st.elasticity = 0.6;
            c.st.smoothness = 0.95;
            c.st.boost = 0.0;
            c.st.hard_hit_sound_id = 0;
            c.st.soft_hit_sound_id = 0;
        }
        self.sim.collision_comp_offset = radius;
        // AddBall({0,0}) reuses the fresh ball: active stays 1, position
        // (0,0), Z = Radius, then Disable().
        self.sim.balls.push(Ball {
            position: Vec3::new(0.0, 0.0, radius),
            prev_position: Vec3::new(0.0, 0.0, radius),
            direction: Vec2::default(),
            speed: 0.0,
            ray_max_distance: 0.0,
            time_delta: 0.0,
            ramp_field_force: Vec2::default(),
            collision_comp: None,
            collision_mask: 1,
            collisions: [usize::MAX; 16],
            edge_collision_count: 0,
            edge_collision_reset_flag: false,
            collision_offset: Vec3::default(),
            collision_flag: 0,
            radius,
            has_group_flag: false,
            active_flag: true,
            stuck_counter: 0,
            last_active_time: 0,
            collision_disabled_flag: true, // Disable()
            direction_z: 0.0,
            comp: idx,
        });
        self.sim.comps[idx].active_flag = false;
        Ok(())
    }

    /// `TTableLayer` constructor.
    pub(crate) fn build_table_layer(&mut self) -> BuildResult<()> {
        let idx = self.new_component(ComponentKind::TableLayer, -1, false)?;
        self.sim.comps[idx].active_flag = true;

        let group_index = self.loader.query_handle(b"table");
        if group_index < 0 {
            return Err(crate::table::TableError::MissingGroup(b"table"));
        }
        let mut visual = Visual::default_vsi();
        self.loader.query_visual(group_index, 0, &mut visual)?;

        let table_angle_arr = self.loader.query_float_attribute(group_index, 0, 305);
        let table_angle_arr = table_angle_arr.ok().filter(|arr| arr.len() >= 3);
        if let Some(arr) = table_angle_arr {
            self.sim.gravity_dir_vect_mult = arr[0];
            let st = &mut self.sim.comps[idx].st;
            st.gravity_angle_x = arr[1];
            st.gravity_angle_y = arr[2];
        } else {
            self.sim.gravity_dir_vect_mult = 25.0;
            let st = &mut self.sim.comps[idx].st;
            st.gravity_angle_x = 0.5;
            // f32 1.570796f from the reference source
            st.gravity_angle_y = f32::from_bits(0x3fc9_0fd8);
        }
        let (ax, ay, m) = {
            let st = &self.sim.comps[idx].st;
            (
                st.gravity_angle_x,
                st.gravity_angle_y,
                self.sim.gravity_dir_vect_mult,
            )
        };
        self.sim.gravity_dir_x = ay.cos() * ax.sin() * m;
        self.sim.gravity_dir_y = ay.sin() * ax.sin() * m;

        if !self.full_tilt {
            self.sim.gravity_mult = self.loader.query_float_attribute(group_index, 0, 701)?[0];
        } else {
            self.sim.gravity_mult = 0.2;
        }

        self.sim.table_sound_index1 = visual.sound_index4;
        self.sim.table_sound_index2 = visual.sound_index3;
        self.sim.table_sound_index3 = visual.kicker.hard_hit_sound_id;

        let collision_group = visual.collision_group;
        let threshold = visual.kicker.threshold;
        let edge_points = visual.float_arr.clone();
        let count = visual.float_arr_count;
        {
            let st = &mut self.sim.comps[idx].st;
            st.threshold = threshold;
            st.elasticity = 0.6;
            st.smoothness = 0.95;
            st.boost = 15.0;
        }

        // XMin/YMin/XMax/YMax over the first three points.
        let px = |i: usize| Vec2::new(edge_points[2 * i], edge_points[2 * i + 1]);
        let p0 = px(0);
        let p1 = px(1);
        let p2 = px(2);
        let x_min = p0.x.min(p1.x.min(p2.x));
        let y_min = p0.y.min(p1.y.min(p2.y));
        let x_max = p0.x.max(p1.x.max(p2.x));
        let y_max = p0.y.max(p1.y.max(p2.y));

        self.sim.edge_manager = EdgeManager::new(x_min, y_min, x_max - x_min, y_max - y_min);

        for i in 0..count as usize {
            let (x0, y0) = (edge_points[2 * (i + 1)], edge_points[2 * (i + 1) + 1]);
            let (x1, y1) = (edge_points[2 * i], edge_points[2 * i + 1]);
            let edge_idx = self.make_line_edge(
                x0,
                y0,
                x1,
                y1,
                idx,
                FlagSrc::Active(idx),
                collision_group,
                0,
            );
            self.place_line_in_grid(edge_idx, idx);
            self.sim.comps[idx].edges.push(edge_idx);
        }

        // Field over the whole table.
        let field_idx = FieldEffect {
            comp: idx,
            collision_group: -1,
        };
        self.sim.fields.push(field_idx);
        let field = self.sim.fields.len() - 1;
        self.edges_insert_square(y_min, x_min, y_max, x_max, None, Some(field));
        Ok(())
    }

    /// `TLight` constructor.
    pub(crate) fn build_light(&mut self, group_index: i32) -> BuildResult<()> {
        let idx = self.new_component(ComponentKind::Light, group_index, true)?;
        // TLight ctor: Reset() then the 900/901 delays.
        let f1 = self.loader.query_float_attribute(group_index, 0, 900)?[0];
        let f2 = self.loader.query_float_attribute(group_index, 0, 901)?[0];
        let st = &mut self.sim.comps[idx].st;
        // Reset()
        st.timeout_timer = 0;
        st.undo_override_timer = 0;
        st.flash_timer = 0;
        st.light_on_flag = false;
        st.light_on_bmp_index = 0;
        st.toggled_off_flag = false;
        st.toggled_on_flag = false;
        st.flasher_on_flag = false;
        st.temporary_override_flag = false;
        st.turn_off_after_flashing_fg = false;
        st.previous_bitmap = -1;
        st.bmp_arr = [-1, 0];
        st.flash_delay = [f1, f2];
        st.source_delay = [f1, f2];
        Ok(())
    }

    /// `TLightGroup` constructor.
    pub(crate) fn build_light_group(&mut self, group_index: i32) -> BuildResult<()> {
        let idx = self.new_component(ComponentKind::LightGroup, group_index, false)?;
        self.reset_light_group_state(idx);
        if group_index > 0 {
            let timer1_default = self.loader.query_float_attribute(group_index, 0, 903)?[0];
            self.sim.comps[idx].st.timer1_time_default = timer1_default;
            self.sim.comps[idx].st.timer1_time = timer1_default;
            let group_ind = self.loader.query_iattribute(group_index, 1027)?;
            for gi in group_ind {
                let ci = i32::from(gi);
                if let Some(c) = self.find_by_group(ci) {
                    if self.sim.comps[c].kind == ComponentKind::Light {
                        self.sim.comps[idx].st.light_list.push(c);
                    }
                }
            }
        }
        Ok(())
    }

    /// `TLightGroup::Reset` state (construction time: no timers yet).
    fn reset_light_group_state(&mut self, idx: usize) {
        let st = &mut self.sim.comps[idx].st;
        st.anim_timer = 0;
        st.notify_timer = 0;
        st.message_field2 = crate::sim::codes::TLIGHT_GROUP_NULL;
        st.animation_flag = 0;
        st.timer1_time = st.timer1_time_default;
    }

    pub(crate) fn find_by_group(&self, group_index: i32) -> Option<usize> {
        self.sim
            .comps
            .iter()
            .position(|c| c.group_index == group_index)
    }

    /// `TLightBargraph` constructor.
    pub(crate) fn build_bargraph(&mut self, group_index: i32) -> BuildResult<()> {
        self.build_light_group(group_index)?;
        let idx = self.sim.comps.len() - 1;
        self.sim.comps[idx].kind = ComponentKind::LightBargraph;
        // TLightBargraph::Reset()
        self.reset_light_group_state(idx);
        let st = &mut self.sim.comps[idx].st;
        st.bargraph_timer = 0;
        st.time_index = 0;
        if group_index > 0 {
            let float_arr = self.loader.query_float_attribute(group_index, 0, 904)?;
            let count = 2 * st.light_list.len();
            st.bargraph_timer_times = float_arr[..count.min(float_arr.len())].to_vec();
        }
        Ok(())
    }

    /// `TComponentGroup` constructor.
    pub(crate) fn build_component_group(&mut self, group_index: i32) -> BuildResult<()> {
        let idx = self.new_component(ComponentKind::ComponentGroup, group_index, false)?;
        if group_index > 0 {
            let members = self.loader.query_iattribute(group_index, 1027)?;
            for gi in members {
                if let Some(c) = self.find_by_group(i32::from(gi)) {
                    self.sim.comps[idx].st.light_list.push(c); // reused as member list
                }
            }
        }
        Ok(())
    }

    /// `TPlunger` constructor.
    pub(crate) fn build_plunger(&mut self, group_index: i32) -> BuildResult<()> {
        let idx = self.collision_component(ComponentKind::Plunger, group_index, true)?;
        let sprite_count = self.sim.comps[idx].sprite_count;
        let mut visual = Visual::default_vsi();
        self.loader.query_visual(group_index, 0, &mut visual)?;
        {
            let st = &mut self.sim.comps[idx].st;
            st.sound_index_p1 = visual.sound_index4;
            st.sound_index_p2 = visual.sound_index3;
            st.hard_hit_sound_id = visual.kicker.hard_hit_sound_id;
        }
        {
            let st = &mut self.sim.comps[idx].st;
            st.boost = 0.0;
            st.threshold = 1_000_000_000.0;
            st.ball_feed_timer = 0;
            st.pullback_timer = 0;
            // SoundIndexP1/P2 come from the visual query above.
            // FT: MaxPullback = 50 with an unfloored increment; 3DPB:
            // MaxPullback = 100 with a floored increment (TPlunger.cpp:31-40).
            if self.full_tilt {
                st.max_pullback = 50.0;
                st.pullback_increment = st.max_pullback / (sprite_count as f32 * 8.0);
            } else {
                st.max_pullback = 100.0;
                st.pullback_increment = (st.max_pullback / (sprite_count as f32 * 8.0)).floor();
            }
            st.elasticity = 0.5;
            st.smoothness = 0.5;
            st.pullback_delay = 0.025;
        }
        let plunger_pos = self.loader.query_float_attribute(group_index, 0, 601)?;
        self.sim.plunger_position = Vec2::new(plunger_pos[0], plunger_pos[1]);
        self.sim.plunger = idx;
        Ok(())
    }

    /// `TFlipper` + `TFlipperEdge` constructors.
    pub(crate) fn build_flipper(&mut self, group_index: i32) -> BuildResult<()> {
        let idx = self.collision_component(ComponentKind::Flipper, group_index, false)?;
        let mut visual = Visual::default_vsi();
        self.loader.query_visual(group_index, 0, &mut visual)?;

        let coll_mult = self.loader.query_float_attribute(group_index, 0, 803)?[0];
        let retract_time = self.loader.query_float_attribute(group_index, 0, 805)?[0];
        let extend_time = self.loader.query_float_attribute(group_index, 0, 804)?[0];
        let vec_t2 = self.loader.query_float_attribute(group_index, 0, 802)?;
        let vec_t1 = self.loader.query_float_attribute(group_index, 0, 801)?;
        let origin_v = self.loader.query_float_attribute(group_index, 0, 800)?;
        let origin = Vec2::new(origin_v[0], origin_v[1]);

        {
            let st = &mut self.sim.comps[idx].st;
            st.hard_hit_sound_id = visual.sound_index4;
            st.soft_hit_sound_id = visual.sound_index3;
            st.elasticity = visual.elasticity;
            st.smoothness = visual.smoothness;
        }

        let elasticity = visual.elasticity;
        let smoothness = visual.smoothness;
        let collision_group = visual.collision_group;
        let offset = self.sim.collision_comp_offset;

        let circlebase_radius = origin_v[2] + offset;
        let circle_t1_radius = vec_t1[2] + offset;

        let mut vec_origin_t1 = Vec2::new(vec_t1[0] - origin.x, vec_t1[1] - origin.y);
        normalize_2d(&mut vec_origin_t1);
        let mut vec_origin_t2 = Vec2::new(vec_t2[0] - origin.x, vec_t2[1] - origin.y);
        normalize_2d(&mut vec_origin_t2);

        let mut angle_max = dot_product(vec_origin_t1, vec_origin_t2).acos();
        if cross_z(vec_origin_t1, vec_origin_t2) < 0.0 {
            angle_max = -angle_max;
        }

        let mut extend_speed = extend_time;
        let mut retract_speed = retract_time;
        if !self.full_tilt {
            let angle_abs = angle_max.abs();
            retract_speed = angle_abs / retract_speed;
            extend_speed = angle_abs / extend_speed;
        }

        let perp_origin_t1_cc = Vec2::new(-vec_origin_t1.y, vec_origin_t1.x);
        // Single-statement `mul * radius + base` sites are FMA-contracted in
        // the reference build.
        let mut a1_src = Vec2::new(
            perp_origin_t1_cc.x.mul_add(circle_t1_radius, vec_t1[0]),
            perp_origin_t1_cc.y.mul_add(circle_t1_radius, vec_t1[1]),
        );
        let mut a2_src = Vec2::new(
            perp_origin_t1_cc.x.mul_add(circlebase_radius, origin.x),
            perp_origin_t1_cc.y.mul_add(circlebase_radius, origin.y),
        );
        let perp_origin_t1_c = Vec2::new(vec_origin_t1.y, -vec_origin_t1.x);
        let mut b1_src = Vec2::new(
            perp_origin_t1_c.x.mul_add(circlebase_radius, origin.x),
            perp_origin_t1_c.y.mul_add(circlebase_radius, origin.y),
        );
        let mut b2_src = Vec2::new(
            perp_origin_t1_c.x.mul_add(circle_t1_radius, vec_t1[0]),
            perp_origin_t1_c.y.mul_add(circle_t1_radius, vec_t1[1]),
        );

        if angle_max < 0.0 {
            std::mem::swap(&mut a1_src, &mut b1_src);
            std::mem::swap(&mut a2_src, &mut b2_src);
        }

        let dx = vec_t1[0] - origin.x;
        let dy = vec_t1[1] - origin.y;
        let distance1 = (dy * dy + dx * dx).sqrt() + offset + vec_t1[2];
        let inv_t1_radius = 1.0 / circle_t1_radius * 1.5;

        if angle_max <= 0.0 {
            extend_speed = -extend_speed;
        } else {
            retract_speed = -retract_speed;
        }

        let mut edge = FlipperEdge {
            elasticity,
            smoothness,
            collision_mult: coll_mult,
            t1_src: Vec2::new(vec_t1[0], vec_t1[1]),
            t2_src: Vec2::new(vec_t2[0], vec_t2[1]),
            rot_origin: origin,
            circlebase_radius,
            circlebase_radius_msq: circlebase_radius * 1.01 * (circlebase_radius * 1.01),
            circlebase_radius_sq: circlebase_radius * circlebase_radius,
            circle_t1_radius,
            circle_t1_radius_msq: circle_t1_radius * 1.01 * (circle_t1_radius * 1.01),
            circle_t1_radius_sq: circle_t1_radius * circle_t1_radius,
            a1_src,
            a2_src,
            b1_src,
            b2_src,
            angle_max,
            angle_dst: 0.0,
            angle_remainder: 0.0,
            extend_speed,
            retract_speed,
            move_speed: 0.0,
            flipper_flag: codes::TFLIPPER_NULL,
            current_angle: 0.0,
            distance_div: distance1,
            distance_div_sq: distance1 * distance1,
            inv_t1_radius,
            control_point_dirty_flag: false,
            a1: Vec2::default(),
            a2: Vec2::default(),
            b1: Vec2::default(),
            b2: Vec2::default(),
            t1: Vec2::default(),
            line_a: FullLine::default(),
            line_b: FullLine::default(),
            circlebase: Circle::default(),
            circle_t1: Circle::default(),
            next_ball_position: Vec2::default(),
            collision_direction: Vec2::default(),
            collision_line_perp: Vec2::default(),
            x_min: 0.0,
            y_min: 0.0,
            x_max: 0.0,
            y_max: 0.0,
        };
        flipper_set_control_points(&mut edge, 0.0);

        let edge_idx = self.add_edge(Edge {
            comp: idx,
            flag_active: true,
            flag_is_rollover: false,
            collision_group,
            processed_flag: false,
            wall_value: 0,
            kind: EdgeKind::Flipper(Box::new(edge)),
        });
        self.place_flipper_in_grid(edge_idx, idx);
        self.sim.comps[idx].edges.push(edge_idx);
        {
            let st = &mut self.sim.comps[idx].st;
            st.flipper_bmp_index = 0;
        }
        self.sim.flippers.push(idx);
        Ok(())
    }

    /// `TFlipperEdge::place_in_grid`.
    pub(crate) fn place_flipper_in_grid(&mut self, edge_idx: usize, comp: usize) {
        let EdgeKind::Flipper(fe) = &mut self.sim.edges[edge_idx].kind else {
            return;
        };
        let x_max = (fe.t2_src.x + fe.circle_t1_radius)
            .max(fe.t1_src.x + fe.circle_t1_radius)
            .max(fe.rot_origin.x + fe.circlebase_radius);
        let y_max = (fe.t2_src.y + fe.circle_t1_radius)
            .max(fe.t1_src.y + fe.circle_t1_radius)
            .max(fe.rot_origin.y + fe.circlebase_radius);
        let x_min = (fe.t2_src.x - fe.circle_t1_radius)
            .min(fe.t1_src.x - fe.circle_t1_radius)
            .min(fe.rot_origin.x - fe.circlebase_radius);
        let y_min = (fe.t2_src.y - fe.circle_t1_radius)
            .min(fe.t1_src.y - fe.circle_t1_radius)
            .min(fe.rot_origin.y - fe.circlebase_radius);

        let offset = 1.0 / fe.inv_t1_radius + self.sim.ball_half_radius;
        fe.x_min = x_min - offset;
        fe.y_min = y_min - offset;
        fe.x_max = x_max + offset;
        fe.y_max = y_max + offset;

        self.sim.comps[comp].st.aabb.merge(RectF {
            x_max,
            y_max,
            x_min,
            y_min,
        });
        self.edges_insert_square(y_min, x_min, y_max, x_max, Some(edge_idx), None);
    }

    /// `TBumper` constructor.
    pub(crate) fn build_bumper(&mut self, group_index: i32) -> BuildResult<()> {
        let idx = self.collision_component(ComponentKind::Bumper, group_index, true)?;
        let timer_time = self.loader.query_float_attribute(group_index, 0, 407)?[0];
        let mut visual = Visual::default_vsi();
        self.loader.query_visual(group_index, 0, &mut visual)?;
        let st = &mut self.sim.comps[idx].st;
        st.bmp_index = 0;
        st.bumper_timer = 0;
        st.bumper_timer_time = timer_time;
        st.sound_index4 = visual.sound_index4;
        st.sound_index3 = visual.sound_index3;
        st.original_threshold = st.threshold;
        Ok(())
    }

    /// `TPopupTarget` constructor.
    pub(crate) fn build_popup_target(&mut self, group_index: i32) -> BuildResult<()> {
        let idx = self.collision_component(ComponentKind::PopupTarget, group_index, true)?;
        let timer_time = self.loader.query_float_attribute(group_index, 0, 407)?[0];
        let st = &mut self.sim.comps[idx].st;
        st.target_timer = 0;
        st.target_timer_time = timer_time;
        Ok(())
    }

    /// `TDrain` constructor.
    pub(crate) fn build_drain(&mut self, group_index: i32) -> BuildResult<()> {
        let idx = self.collision_component(ComponentKind::Drain, group_index, true)?;
        let timer_time = self.loader.query_float_attribute(group_index, 0, 407)?[0];
        let st = &mut self.sim.comps[idx].st;
        st.drain_timer = 0;
        st.drain_timer_time = timer_time;
        self.sim.drain = idx;
        Ok(())
    }

    /// `TBlocker` constructor.
    pub(crate) fn build_blocker(&mut self, group_index: i32) -> BuildResult<()> {
        let idx = self.collision_component(ComponentKind::Blocker, group_index, true)?;
        let mut visual = Visual::default_vsi();
        self.loader.query_visual(group_index, 0, &mut visual)?;
        let c = &mut self.sim.comps[idx];
        c.st.sound_index4 = visual.sound_index4;
        c.st.sound_index3 = visual.sound_index3;
        c.st.blocker_initial_duration = 55;
        c.st.blocker_extended_duration = 5;
        c.st.threshold = 1_000_000_000.0;
        c.st.blocker_timer = 0;
        c.message_field = 0;
        c.active_flag = false;
        Ok(())
    }

    /// `TKickout` constructor.
    pub(crate) fn build_kickout(&mut self, group_index: i32, some_flag: bool) -> BuildResult<()> {
        let idx = self.collision_component(ComponentKind::Kickout, group_index, false)?;
        let mut visual = Visual::default_vsi();
        self.loader.query_visual(group_index, 0, &mut visual)?;
        let field_mult = self.loader.query_float_attribute(group_index, 0, 305)?[0];
        let radius_sq_attr = self.loader.query_float_attribute(group_index, 0, 306)?[0];
        let z_attr = self.loader.query_float_attribute(group_index, 0, 408)?;

        let center = Vec2::new(visual.float_arr[0], visual.float_arr[1]);
        let mut circle_radius_sq = radius_sq_attr * visual.float_arr[2];
        if circle_radius_sq == 0.0 {
            circle_radius_sq = 0.001;
        }
        // The reference passes `Circle.RadiusSq` into TCircle's *radius*
        // parameter, which squares it again (decompiled-code quirk).
        let edge_radius_sq = circle_radius_sq * circle_radius_sq;
        let edge_idx = self.add_edge(Edge {
            comp: idx,
            flag_active: true,
            flag_is_rollover: false,
            collision_group: visual.collision_group,
            processed_flag: false,
            wall_value: 0,
            kind: EdgeKind::Circle {
                center,
                radius_sq: edge_radius_sq,
            },
        });
        self.place_circle_in_grid(edge_idx, idx);
        self.sim.comps[idx].edges.push(edge_idx);

        let collision_ball_set_z = if self.full_tilt { z_attr[3] } else { z_attr[2] };
        if !some_flag {
            self.sim.comps[idx].active_flag = false;
        }
        let st = &mut self.sim.comps[idx].st;
        st.not_some_flag = !some_flag;
        st.kickout_timer_time1 = 1.5;
        st.kickout_timer_time2 = 0.05;
        // (MessageField already 0)
        st.ball_captured_flag = 0;
        st.kickout_timer = 0;
        st.field_mult = field_mult;
        st.soft_hit_sound_id = visual.soft_hit_sound_id;
        st.hard_hit_sound_id = visual.kicker.hard_hit_sound_id;
        st.collision_ball_set_z = collision_ball_set_z;
        st.throw_speed_mult2 = visual.kicker.throw_ball_mult * 0.01;
        st.ball_throw_direction = Vec2::new(
            visual.kicker.throw_ball_direction[0],
            visual.kicker.throw_ball_direction[1],
        );
        st.throw_angle_mult = visual.kicker.throw_ball_angle_mult;
        st.throw_speed_mult1 = visual.kicker.boost;
        // Field circle: radius = visual.FloatArr[2]
        st.field_circle = Circle {
            center,
            radius_sq: visual.float_arr[2] * visual.float_arr[2],
        };
        let field = FieldEffect {
            comp: idx,
            collision_group: visual.collision_group as i32,
        };
        self.sim.fields.push(field);
        let field_ix = self.sim.fields.len() - 1;
        let field_circle = Circle {
            center,
            radius_sq: visual.float_arr[2] * visual.float_arr[2],
        };
        self.edges_insert_circle(&field_circle, None, Some(field_ix));
        Ok(())
    }

    /// `TGate` constructor.
    pub(crate) fn build_gate(&mut self, group_index: i32) -> BuildResult<()> {
        let idx = self.collision_component(ComponentKind::Gate, group_index, true)?;
        let mut visual = Visual::default_vsi();
        self.loader.query_visual(group_index, 0, &mut visual)?;
        let st = &mut self.sim.comps[idx].st;
        st.sound_index4 = visual.sound_index4;
        st.sound_index3 = visual.sound_index3;
        self.sim.comps[idx].active_flag = true;
        // SpriteSet(0): render-only. control::handler(Reset) at
        // construction is a no-op (links not made yet).
        Ok(())
    }

    /// `TKickback` constructor.
    pub(crate) fn build_kickback(&mut self, group_index: i32) -> BuildResult<()> {
        let idx = self.collision_component(ComponentKind::Kickback, group_index, true)?;
        let st = &mut self.sim.comps[idx].st;
        st.kick_timer_time = 0.7;
        st.kick_timer_time2 = 0.1;
        st.threshold = 1_000_000_000.0;
        Ok(())
    }

    /// `TRollover` constructor (second overload: walls from 600/603).
    pub(crate) fn build_rollover(&mut self, group_index: i32) -> BuildResult<()> {
        let idx = self.collision_component(ComponentKind::Rollover, group_index, false)?;
        self.rollover_build_walls(group_index, idx);
        Ok(())
    }

    pub(crate) fn rollover_build_walls(&mut self, group_index: i32, idx: usize) {
        let mut visual = Visual::default_vsi();
        self.loader
            .query_visual(group_index, 0, &mut visual)
            .expect("rollover visual");
        let collision_group = visual.collision_group;
        let arr1 = self
            .loader
            .query_float_attribute(group_index, 0, 600)
            .expect("600");
        self.install_wall(&arr1, idx, FlagSrc::Active(idx), collision_group, 0.0, 600);
        let arr2 = self
            .loader
            .query_float_attribute(group_index, 0, 603)
            .expect("603");
        self.install_wall(
            &arr2,
            idx,
            FlagSrc::Rollover(idx),
            collision_group,
            0.0,
            603,
        );
    }

    /// `TTripwire` — TRollover(table, groupIndex, true): no walls in the
    /// base ctor chain (TCollisionComponent(table, groupIndex, true)
    /// *does* install a 600 wall — TRollover's first overload passes
    /// createWall through), then TTripwire has no extra walls.
    pub(crate) fn tripwire_build_walls(&mut self, _group_index: i32, _idx: usize) {
        // TTripwire derives from TRollover(table, groupIndex, true); that
        // TCollisionComponent ctor already installed the 600 wall above.
        // TRollover's build_walls is NOT called for tripwires.
    }

    /// `TOneway` constructor.
    pub(crate) fn build_oneway(&mut self, group_index: i32) -> BuildResult<()> {
        let idx = self.collision_component(ComponentKind::Oneway, group_index, false)?;
        let mut visual = Visual::default_vsi();
        self.loader.query_visual(group_index, 0, &mut visual)?;
        let offset = self.sim.collision_comp_offset;
        if visual.float_arr_count == 2 {
            let line_pt2 = Vec2::new(visual.float_arr[0], visual.float_arr[1]);
            let line_pt1 = Vec2::new(visual.float_arr[2], visual.float_arr[3]);

            let e1 = self.make_line_edge(
                line_pt2.x,
                line_pt2.y,
                line_pt1.x,
                line_pt1.y,
                idx,
                FlagSrc::Active(idx),
                visual.collision_group,
                0,
            );
            self.edge_offset(e1, offset);
            self.place_line_in_grid(e1, idx);
            self.sim.comps[idx].edges.push(e1);

            // Second line is `TOneway::Line` (pass-through): wall_value 1.
            let e2 = self.make_line_edge(
                line_pt1.x,
                line_pt1.y,
                line_pt2.x,
                line_pt2.y,
                idx,
                FlagSrc::Active(idx),
                visual.collision_group,
                1,
            );
            self.edge_offset(e2, -offset * 0.8);
            self.place_line_in_grid(e2, idx);
            self.sim.comps[idx].edges.push(e2);
        }
        Ok(())
    }

    /// `TSink` constructor.
    pub(crate) fn build_sink(&mut self, group_index: i32) -> BuildResult<()> {
        let idx = self.collision_component(ComponentKind::Sink, group_index, true)?;
        let mut visual = Visual::default_vsi();
        self.loader.query_visual(group_index, 0, &mut visual)?;
        let ball_pos = self.loader.query_float_attribute(group_index, 0, 601)?;
        let timer_time = self.loader.query_float_attribute(group_index, 0, 407)?[0];
        let st = &mut self.sim.comps[idx].st;
        st.sink_throw_direction = Vec2::new(
            visual.kicker.throw_ball_direction[0],
            visual.kicker.throw_ball_direction[1],
        );
        st.sink_throw_angle_mult = visual.kicker.throw_ball_angle_mult;
        st.sink_throw_speed_mult1 = visual.kicker.boost;
        st.sink_throw_speed_mult2 = visual.kicker.throw_ball_mult * 0.01;
        st.sound_index4 = visual.sound_index4;
        st.sound_index3 = visual.sound_index3;
        st.sink_ball_position = Vec2::new(ball_pos[0], ball_pos[1]);
        st.sink_timer_time = timer_time;
        Ok(())
    }

    /// `TFlagSpinner` constructor.
    pub(crate) fn build_flag_spinner(&mut self, group_index: i32) -> BuildResult<()> {
        let idx = self.collision_component(ComponentKind::FlagSpinner, group_index, false)?;
        let mut visual = Visual::default_vsi();
        self.loader.query_visual(group_index, 0, &mut visual)?;
        let end = Vec2::new(visual.float_arr[0], visual.float_arr[1]);
        let start = Vec2::new(visual.float_arr[2], visual.float_arr[3]);
        let cg = visual.collision_group;
        let e1 = self.make_line_edge(
            start.x,
            start.y,
            end.x,
            end.y,
            idx,
            FlagSrc::Active(idx),
            cg,
            0,
        );
        self.place_line_in_grid(e1, idx);
        self.sim.comps[idx].edges.push(e1);
        let e2 = self.make_line_edge(
            end.x,
            end.y,
            start.x,
            start.y,
            idx,
            FlagSrc::Active(idx),
            cg,
            0,
        );
        self.place_line_in_grid(e2, idx);
        self.sim.comps[idx].edges.push(e2);
        {
            let st = &mut self.sim.comps[idx].st;
            st.spinner_timer = 0;
            st.prev_collider_edge = Some(e2);
            // f32 0.64999998f from the reference source
            st.spinner_speed_decrement = 0.65;
            st.spinner_max_speed = 50000.0;
            st.spinner_min_speed = 5.0;
            if let Ok(arr) = self.loader.query_float_attribute(group_index, 0, 1202) {
                st.spinner_speed_decrement = arr[0];
            }
            if let Ok(arr) = self.loader.query_float_attribute(group_index, 0, 1200) {
                st.spinner_max_speed = arr[0];
            }
            if let Ok(arr) = self.loader.query_float_attribute(group_index, 0, 1201) {
                st.spinner_min_speed = arr[0];
            }
        }
        Ok(())
    }

    /// `TSoloTarget` constructor.
    pub(crate) fn build_solo_target(&mut self, group_index: i32) -> BuildResult<()> {
        let idx = self.collision_component(ComponentKind::SoloTarget, group_index, true)?;
        let mut visual = Visual::default_vsi();
        self.loader.query_visual(group_index, 0, &mut visual)?;
        {
            let st = &mut self.sim.comps[idx].st;
            st.target_timer = 0;
            st.target_timer_time = 0.1;
            st.sound_index4 = visual.sound_index4;
        }
        // TSoloTarget::Message(TSoloTargetEnable) at construction.
        let c = &mut self.sim.comps[idx];
        c.active_flag = true;
        Ok(())
    }

    /// `TLightRollover` constructor.
    pub(crate) fn build_light_rollover(&mut self, group_index: i32) -> BuildResult<()> {
        let idx = self.collision_component(ComponentKind::LightRollover, group_index, false)?;
        {
            let st = &mut self.sim.comps[idx].st;
            st.rollover_flag = false;
            st.rollover_timer = 0;
        }
        self.rollover_build_walls(group_index, idx);
        let float_arr = self.loader.query_float_attribute(group_index, 0, 407)?;
        self.sim.comps[idx].st.light_rollover_float_arr = float_arr[0];
        Ok(())
    }

    /// `TRamp` constructor.
    pub(crate) fn build_ramp(&mut self, group_index: i32) -> BuildResult<()> {
        let idx = self.collision_component(ComponentKind::Ramp, group_index, false)?;
        let mut visual = Visual::default_vsi();
        self.loader.query_visual(group_index, 0, &mut visual)?;
        let ramp_collision_group = visual.collision_group;

        let ball_field_mult = self
            .loader
            .query_float_attribute_or(group_index, 0, 701, 0.2)?;
        let ball_z_offset_flag =
            self.loader
                .query_float_attribute_or(group_index, 0, 1305, 0.0)? as i32;

        let planes_arr = self.loader.query_float_attribute(group_index, 0, 1300)?;
        let plane_count = planes_arr[0].floor() as usize;

        // ramp_plane_type layout in the 1300 array (after the [0] count
        // tag): 13 floats per plane, base = 1 + p*13.
        let mut planes: Vec<RampPlaneData> = Vec::with_capacity(plane_count);
        #[allow(clippy::needless_range_loop)]
        for p in 0..plane_count {
            let base = 1 + p * 13;
            planes.push(RampPlaneData {
                ball_collision_offset: Vec3::new(
                    planes_arr[base],
                    planes_arr[base + 1],
                    planes_arr[base + 2],
                ),
                v1: Vec2::new(planes_arr[base + 3], planes_arr[base + 4]),
                v2: Vec2::new(planes_arr[base + 5], planes_arr[base + 6]),
                v3: Vec2::new(planes_arr[base + 7], planes_arr[base + 8]),
                field_force: Vec2::default(),
            });
        }
        let corners: Vec<RampPlaneCorner> = planes
            .iter()
            .map(|p| RampPlaneCorner {
                v1: p.v1,
                v2: p.v2,
                v3: p.v3,
            })
            .collect();

        // Wall 0 (1303): [0] group bits; [2..6] points.
        let wall0_arr = self.loader.query_float_attribute(group_index, 0, 1303)?;
        let wall0_collision_group = 1u32.wrapping_shl(wall0_arr[0].floor() as u32);
        let wall0_pts = WallPoints {
            pt0: Vec2::new(wall0_arr[2], wall0_arr[3]),
            pt1: Vec2::new(wall0_arr[4], wall0_arr[5]),
        };
        let line1 = self.make_line_edge(
            wall0_pts.pt1.x,
            wall0_pts.pt1.y,
            wall0_pts.pt0.x,
            wall0_pts.pt0.y,
            idx,
            FlagSrc::Active(idx),
            wall0_collision_group,
            1, // Line1
        );
        self.place_line_in_grid(line1, idx);
        self.sim.comps[idx].edges.push(line1);

        // Walls 1/2 (1301/1302).
        let mut wall_ends = [Vec2::default(); 2];
        let mut wall_starts = [Vec2::default(); 2];
        let mut wall_groups = [0u32; 2];
        let mut wall_ball_offsets = [0.0f32; 2];
        let mut wall_enabled = [false; 2];
        for (w, tag) in [1301, 1302].into_iter().enumerate() {
            let arr = self.loader.query_float_attribute(group_index, 0, tag)?;
            wall_groups[w] = 1u32.wrapping_shl(arr[0].floor() as u32);
            wall_enabled[w] = arr[1].floor() as i32 != 0;
            wall_ball_offsets[w] = arr[7];
            let pts = WallPoints {
                pt0: Vec2::new(arr[3], arr[4]),
                pt1: Vec2::new(arr[5], arr[6]),
            };
            let mut wall_end = Vec2::default();
            let mut wall_start = Vec2::default();
            find_closest_edge(&corners, &pts, &mut wall_end, &mut wall_start);
            wall_ends[w] = wall_end;
            wall_starts[w] = wall_start;
            let line = self.make_line_edge(
                wall_start.x,
                wall_start.y,
                wall_end.x,
                wall_end.y,
                idx,
                FlagSrc::Active(idx),
                ramp_collision_group,
                if w == 0 { 2 } else { 3 }, // Line2 / Line3
            );
            self.place_line_in_grid(line, idx);
            self.sim.comps[idx].edges.push(line);
        }

        // Plane edges.
        let mut x_min = 1_000_000_000.0f32;
        let mut y_min = 1_000_000_000.0f32;
        let mut y_max = -1_000_000_000.0f32;
        let mut x_max = -1_000_000_000.0f32;
        // Indexed like the reference (planes[p] twice per iteration).
        #[allow(clippy::needless_range_loop)]
        for p in 0..plane_count {
            let corners = [planes[p].v1, planes[p].v2, planes[p].v3];
            let order = [corners[0], corners[1], corners[2], corners[0]];
            // The reference's buggy min/max bookkeeping (sic): only xMin
            // accumulates. yMin/xMax/yMax are REASSIGNED each plane from the
            // current plane's corners against the running xMin — the
            // previous values are discarded, so only the last plane
            // contributes to them.
            x_min = x_min.min(corners[2].x.min(corners[0].x).min(corners[1].x));
            y_min = corners[2].y.min(corners[0].y).min(corners[1].y).min(x_min);
            x_max = corners[2].x.max(corners[0].x).max(corners[1].x).max(x_min);
            y_max = corners[2].y.max(corners[0].y).max(corners[1].y).max(x_min);

            for pt in 0..3 {
                let point1 = order[pt];
                let point2 = order[pt + 1];
                let mut collision_group = 0u32;
                if point1 == wall_ends[0] && point2 == wall_starts[0] {
                    if wall_enabled[0] {
                        collision_group = wall_groups[0];
                    }
                } else if point1 == wall_ends[1] && point2 == wall_starts[1] {
                    if wall_enabled[1] {
                        collision_group = wall_groups[1];
                    }
                } else {
                    collision_group = ramp_collision_group;
                }
                if collision_group != 0 {
                    let line = self.make_line_edge(
                        point1.x,
                        point1.y,
                        point2.x,
                        point2.y,
                        idx,
                        FlagSrc::Active(idx),
                        collision_group,
                        10 + p as u32, // plane pointer
                    );
                    self.place_line_in_grid(line, idx);
                    self.sim.comps[idx].edges.push(line);
                }
            }

            // plane.FieldForce = f(GravityAngle1/2, GravityDirVectMult).
            let base = 1 + p * 13;
            let angle1 = planes_arr[base + 9];
            let angle2 = planes_arr[base + 10];
            planes[p].field_force = Vec2::new(
                angle2.cos() * angle1.sin() * self.sim.gravity_dir_vect_mult,
                angle2.sin() * angle1.sin() * self.sim.gravity_dir_vect_mult,
            );
        }
        self.sim.comps[idx].ramp_planes = planes;
        {
            let st = &mut self.sim.comps[idx].st;
            st.ramp_ball_field_mult = ball_field_mult;
            st.ramp_ball_z_offset_flag = ball_z_offset_flag;
            st.ramp_wall_ball_offsets = wall_ball_offsets;
            st.ramp_wall_groups = [wall_groups[0], wall_groups[1]];
            st.ramp_collision_group = ramp_collision_group;
            st.ramp_line1_edge = line1;
        }

        // Field square over the (sic) plane bounds.
        let field = FieldEffect {
            comp: idx,
            collision_group: ramp_collision_group as i32,
        };
        self.sim.fields.push(field);
        let field_ix = self.sim.fields.len() - 1;
        self.edges_insert_square(y_min, x_min, y_max, x_max, None, Some(field_ix));
        Ok(())
    }

    /// `THole` constructor.
    pub(crate) fn build_hole(&mut self, group_index: i32) -> BuildResult<()> {
        let idx = self.collision_component(ComponentKind::Hole, group_index, false)?;
        let mut visual = Visual::default_vsi();
        self.loader.query_visual(group_index, 0, &mut visual)?;
        let unknown3 = self
            .loader
            .query_float_attribute_or(group_index, 0, 407, 0.25)?;
        let gravity_mult = self
            .loader
            .query_float_attribute_or(group_index, 0, 701, 0.2)?;
        let gravity_pull = self.loader.query_float_attribute(group_index, 0, 305)?[0];
        let center = Vec2::new(visual.float_arr[0], visual.float_arr[1]);
        let mut circle_radius_sq =
            self.loader.query_float_attribute(group_index, 0, 306)?[0] * visual.float_arr[2];
        if circle_radius_sq == 0.0 {
            circle_radius_sq = 0.001;
        }
        // THole: same TCircle double-squaring quirk as TKickout.
        let edge_radius_sq = circle_radius_sq * circle_radius_sq;
        let edge_idx = self.add_edge(Edge {
            comp: idx,
            flag_active: true,
            flag_is_rollover: false,
            collision_group: visual.collision_group,
            processed_flag: false,
            wall_value: 0,
            kind: EdgeKind::Circle {
                center,
                radius_sq: edge_radius_sq,
            },
        });
        self.place_circle_in_grid(edge_idx, idx);
        self.sim.comps[idx].edges.push(edge_idx);

        let z_attr = self.loader.query_float_attribute(group_index, 0, 408)?;
        let mut collision_mask =
            self.loader.query_float_attribute(group_index, 0, 1304)?[0].floor() as i32;
        if self.full_tilt {
            collision_mask = 1 << collision_mask;
        }

        let st = &mut self.sim.comps[idx].st;
        st.hole_unknown3 = unknown3;
        // (MessageField already 0)
        st.hole_timer = 0;
        st.ball_captured_flag = 0;
        st.hole_gravity_mult = gravity_mult;
        st.hole_gravity_pull = gravity_pull;
        st.hole_z_set_value = z_attr[2];
        st.hole_collision_mask = collision_mask;
        st.hole_circle = Circle {
            center,
            radius_sq: visual.float_arr[2] * visual.float_arr[2],
        };

        let field = FieldEffect {
            comp: idx,
            collision_group: visual.collision_group as i32,
        };
        self.sim.fields.push(field);
        let field_ix = self.sim.fields.len() - 1;
        let field_circle = Circle {
            center,
            radius_sq: visual.float_arr[2] * visual.float_arr[2],
        };
        self.edges_insert_circle(&field_circle, None, Some(field_ix));
        Ok(())
    }

    /// `TDemo` constructor.
    pub(crate) fn build_demo(&mut self, group_index: i32) -> BuildResult<()> {
        let idx = self.collision_component(ComponentKind::Demo, group_index, false)?;
        let mut visual = Visual::default_vsi();
        self.loader.query_visual(group_index, 0, &mut visual)?;
        let float_arr1 = self.loader.query_float_attribute(group_index, 0, 407);
        {
            let st = &mut self.sim.comps[idx].st;
            match float_arr1 {
                Ok(arr) if arr.len() >= 4 => {
                    st.demo_flip_timer_time1 = arr[0];
                    st.demo_flip_timer_time2 = arr[1];
                    st.demo_unflip_timer_time1 = arr[2];
                    st.demo_unflip_timer_time2 = arr[3];
                }
                _ => {
                    st.demo_flip_timer_time1 = 0.2;
                    st.demo_flip_timer_time2 = 0.1;
                    st.demo_unflip_timer_time1 = 0.2;
                    st.demo_unflip_timer_time2 = 0.1;
                }
            }
        }
        self.sim.comps[idx].active_flag = false;
        let collision_group = visual.collision_group;
        let offset = self.sim.collision_comp_offset;
        for tag in [1400u32, 1401, 1402, 1403] {
            let arr = self
                .loader
                .query_float_attribute(group_index, 0, tag as i16)?;
            self.install_wall(&arr, idx, FlagSrc::Active(idx), collision_group, 0.0, tag);
        }
        let arr = self.loader.query_float_attribute(group_index, 0, 1404)?;
        self.install_wall(
            &arr,
            idx,
            FlagSrc::Active(idx),
            collision_group,
            offset,
            1404,
        );
        self.sim.demo = idx;
        Ok(())
    }

    /// `TSound` constructor.
    pub(crate) fn build_sound(&mut self, group_index: i32) -> BuildResult<()> {
        let idx = self.new_component(ComponentKind::Sound, group_index, true)?;
        let mut visual = Visual::default_vsi();
        self.loader.query_visual(group_index, 0, &mut visual)?;
        self.sim.comps[idx].sound_index = visual.sound_index4;
        Ok(())
    }
}

/// Activation-flag source for an edge (`TEdgeSegment::ActiveFlagPtr`);
/// the payload identifies the owning component for readability.
#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
pub enum FlagSrc {
    Active(usize),
    Rollover(usize),
}

/// `maths::ray_intersect_circle` (full port; `sim_frame` uses it too).
pub fn ray_intersect_circle(ray: &Ray, circle: &Circle) -> f32 {
    let l = Vec2::new(
        circle.center.x - ray.origin.x,
        circle.center.y - ray.origin.y,
    );
    let tca = crate::maths::dot_product(l, ray.direction);
    if tca < 0.0 {
        return 1_000_000_000.0;
    }
    let l_mag_sq = crate::maths::dot_product(l, l);
    // `R - L + T*T` fuses the T*T multiply in the reference build.
    let thc_sq = (tca).mul_add(tca, circle.radius_sq - l_mag_sq);
    if l_mag_sq < circle.radius_sq {
        return tca - thc_sq.sqrt();
    }
    if thc_sq < 0.0 {
        return 1_000_000_000.0;
    }
    let t0 = tca - thc_sq.sqrt();
    if t0 < 0.0 || t0 > ray.max_distance {
        return 1_000_000_000.0;
    }
    t0
}

/// `TFlipperEdge::set_control_points`.
pub fn flipper_set_control_points(fe: &mut FlipperEdge, angle: f32) {
    // maths::SinCos computes in double.
    let (sin, cos) = crate::maths::sin_cos(angle);
    fe.a1 = fe.a1_src;
    fe.a2 = fe.a2_src;
    fe.b1 = fe.b1_src;
    fe.b2 = fe.b2_src;
    fe.t1 = fe.t1_src;
    rotate_pt(&mut fe.a1, sin, cos, fe.rot_origin);
    rotate_pt(&mut fe.a2, sin, cos, fe.rot_origin);
    rotate_pt(&mut fe.t1, sin, cos, fe.rot_origin);
    rotate_pt(&mut fe.b1, sin, cos, fe.rot_origin);
    rotate_pt(&mut fe.b2, sin, cos, fe.rot_origin);
    fe.line_a.init(fe.a1.x, fe.a1.y, fe.a2.x, fe.a2.y);
    fe.line_b.init(fe.b1.x, fe.b1.y, fe.b2.x, fe.b2.y);
    fe.circlebase = Circle {
        center: fe.rot_origin,
        radius_sq: fe.circlebase_radius_sq,
    };
    fe.circle_t1 = Circle {
        center: fe.t1,
        radius_sq: fe.circle_t1_radius_sq,
    };
    fe.control_point_dirty_flag = false;
}

/// `maths::RotatePt`.
pub fn rotate_pt(point: &mut Vec2, sin: f32, cos: f32, origin: Vec2) {
    let x_offset = point.x - origin.x;
    let y_offset = point.y - origin.y;
    // The reference build fuses each line's first multiply into the add
    // (`-ffp-contract=on`): X as fma(xOffset, cos, -(yOffset*sin)) +
    // origin.X, Y as fma(xOffset, sin, yOffset*cos) + origin.Y — solved
    // empirically at nonzero angles (P1's angle-0 traces couldn't
    // distinguish the contractions).
    point.x = x_offset.mul_add(cos, -(y_offset * sin)) + origin.x;
    point.y = x_offset.mul_add(sin, y_offset * cos) + origin.y;
}
