// SPDX-License-Identifier: MIT
//! Per-component `Message` handlers (`T*::Message` ports) and the light
//! machinery shared by `TLight` / `TLightGroup` / `TLightBargraph`.

use crate::sim::*;

use super::build::flipper_set_control_points;

impl Sim {
    /// Virtual `Message` dispatch for component `idx`.
    pub fn comp_message(&mut self, idx: usize, code: i32, value: f32) {
        let kind = self.comps[idx].kind;
        match kind {
            ComponentKind::Ball => {
                if code == codes::RESET {
                    // TBall::Message(Reset)
                    let radius = self.balls[0].radius;
                    let b = &mut self.balls[0];
                    b.position = Vec3::new(0.0, 0.0, radius);
                    b.collision_comp = None;
                    b.active_flag = false;
                    b.collision_flag = 0;
                    b.collision_mask = 1;
                    b.direction = Vec2::default();
                    b.speed = 0.0;
                    b.ray_max_distance = 0.0;
                }
            }
            // Base `TPinballComponent::Message`: MessageField = code
            // (0 for Reset). Kinds without a Message override.
            ComponentKind::TableLayer
            | ComponentKind::Oneway
            | ComponentKind::Ramp
            | ComponentKind::Sound
            | ComponentKind::PinballTable
            | ComponentKind::PinballComponent => {
                self.comps[idx].message_field = if code == codes::RESET { 0 } else { code };
            }
            ComponentKind::TextBox => {
                // TTextBox::Message returns 0, touches nothing.
            }
            ComponentKind::Light => self.light_message(idx, code, value),
            ComponentKind::LightGroup => self.light_group_message(idx, code, value),
            ComponentKind::LightBargraph => self.bargraph_message(idx, code, value),
            ComponentKind::Flipper => self.flipper_message(idx, code, value),
            ComponentKind::Plunger => self.plunger_message(idx, code, value),
            ComponentKind::Wall => {
                if code == codes::RESET && self.comps[idx].st.wall_timer != 0 {
                    self.timers.kill_id(self.comps[idx].st.wall_timer);
                    // TWall::TimerExpired
                    let c = &mut self.comps[idx];
                    c.st.wall_timer = 0;
                    c.message_field = 0;
                }
            }
            ComponentKind::Drain => {
                if code == codes::RESET {
                    if self.comps[idx].st.drain_timer != 0 {
                        self.timers.kill_id(self.comps[idx].st.drain_timer);
                        self.comps[idx].st.drain_timer = 0;
                    }
                    self.ball_in_drain_flag = 0;
                }
            }
            ComponentKind::Bumper => self.bumper_message(idx, code, value),
            ComponentKind::PopupTarget => self.popup_target_message(idx, code, value),
            ComponentKind::SoloTarget => self.solo_target_message(idx, code, value),
            ComponentKind::Gate => self.gate_message(idx, code, value),
            ComponentKind::Blocker => self.blocker_message(idx, code, value),
            ComponentKind::Kickback => {
                if (code == codes::SET_TILT_LOCK || code == codes::RESET)
                    && self.comps[idx].st.kick_timer != 0
                {
                    self.timers.kill_id(self.comps[idx].st.kick_timer);
                    let st = &mut self.comps[idx].st;
                    st.kick_timer = 0;
                    st.kick_active_flag = 0;
                    st.threshold = 1_000_000_000.0;
                }
            }
            ComponentKind::Kickout => self.kickout_message(idx, code, value),
            ComponentKind::Hole => {
                if code == codes::RESET && self.comps[idx].st.ball_captured_flag != 0 {
                    if self.comps[idx].st.hole_timer != 0 {
                        self.timers.kill_id(self.comps[idx].st.hole_timer);
                    }
                    self.comps[idx].st.hole_timer = 0;
                    self.comps[idx].st.ball_captured_second_stage = true;
                }
            }
            ComponentKind::Sink => self.sink_message(idx, code, value),
            ComponentKind::Rollover | ComponentKind::Tripwire => {
                if code == codes::RESET {
                    let c = &mut self.comps[idx];
                    c.active_flag = true;
                    c.st.rollover_flag = false;
                }
            }
            ComponentKind::LightRollover => {
                if code == codes::RESET {
                    let c = &mut self.comps[idx];
                    c.active_flag = true;
                    c.st.rollover_flag = false;
                    if c.st.target_timer != 0 {
                        self.timers.kill_id(c.st.target_timer);
                    }
                    c.st.target_timer = 0;
                }
            }
            ComponentKind::FlagSpinner => {
                if code == codes::RESET {
                    let c = &mut self.comps[idx];
                    if c.st.spinner_timer != 0 {
                        self.timers.kill_id(c.st.spinner_timer);
                        c.st.spinner_timer = 0;
                    }
                    c.st.bmp_index = 0;
                }
            }
            ComponentKind::Demo => self.demo_message(idx, code, value),
            ComponentKind::ComponentGroup => self.component_group_message(idx, code, value),
            ComponentKind::Timer => {
                match code {
                    codes::TBLOCKER_RESTART_TIMEOUT => {
                        // TTimerResetTimer shares code 59.
                        let c = &mut self.comps[idx];
                        if c.st.wall_timer != 0 {
                            self.timers.kill_id(c.st.wall_timer);
                        }
                        c.st.wall_timer = self.timers.set(
                            value,
                            TimerCallback::ControlTimer(idx),
                            self.time_ticks,
                        );
                    }
                    codes::SET_TILT_LOCK | codes::GAME_OVER | codes::RESET => {
                        let c = &mut self.comps[idx];
                        if c.st.wall_timer != 0 {
                            self.timers.kill_id(c.st.wall_timer);
                            c.st.wall_timer = 0;
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// `TLight::Message`.
    pub(crate) fn light_message(&mut self, idx: usize, code: i32, value: f32) {
        match code {
            codes::RESET => {
                self.light_reset(idx);
                let player_count = self.player_count;
                let (flasher, lbi, on, mf) = {
                    let st = &self.comps[idx].st;
                    (
                        st.flasher_on_flag,
                        st.light_on_bmp_index,
                        st.light_on_flag,
                        self.comps[idx].message_field,
                    )
                };
                for p in 0..player_count as usize {
                    let st = &mut self.comps[idx].st;
                    st.light_player[p] = PlayerSnap {
                        flasher_on_flag: flasher,
                        light_on_bmp_index: lbi,
                        light_on_flag: on,
                        message_field: mf,
                        ..PlayerSnap::default()
                    };
                }
            }
            codes::PLAYER_CHANGED => {
                // Multi-player only; P1 scenarios never reach it.
            }
            codes::TLIGHT_TURN_OFF => {
                let st = &mut self.comps[idx].st;
                st.light_on_flag = false;
            }
            codes::TLIGHT_TURN_ON => {
                let st = &mut self.comps[idx].st;
                st.light_on_flag = true;
            }
            codes::TLIGHT_FLASHER_START => {
                self.light_schedule_timeout(idx, 0.0);
                let skip = {
                    let st = &self.comps[idx].st;
                    st.flasher_on_flag && st.flash_timer != 0
                };
                if !skip {
                    let on = self.comps[idx].st.light_on_flag;
                    {
                        let st = &mut self.comps[idx].st;
                        st.flasher_on_flag = true;
                        st.toggled_on_flag = false;
                        st.toggled_off_flag = false;
                        st.turn_off_after_flashing_fg = false;
                    }
                    self.light_flasher_start(idx, on);
                }
            }
            codes::TLIGHT_APPLY_MULT_DELAY => {
                let st = &mut self.comps[idx].st;
                st.flash_delay[0] = value * st.source_delay[0];
                st.flash_delay[1] = value * st.source_delay[1];
            }
            codes::TLIGHT_APPLY_DELAY => {
                let st = &mut self.comps[idx].st;
                st.flash_delay[0] = st.source_delay[0];
                st.flash_delay[1] = st.source_delay[1];
            }
            codes::TLIGHT_FLASHER_START_TIMED => {
                let was_flashing = {
                    let st = &self.comps[idx].st;
                    st.flasher_on_flag
                };
                if !was_flashing {
                    let on = self.comps[idx].st.light_on_flag;
                    self.light_flasher_start(idx, on);
                }
                {
                    let st = &mut self.comps[idx].st;
                    st.flasher_on_flag = true;
                    st.toggled_on_flag = false;
                    st.turn_off_after_flashing_fg = false;
                    st.toggled_off_flag = false;
                }
                self.light_schedule_timeout(idx, value);
            }
            codes::TLIGHT_TURN_OFF_TIMED => {
                let toggled_off = {
                    let st = &self.comps[idx].st;
                    st.toggled_off_flag
                };
                if !toggled_off {
                    let was_flashing = {
                        let st = &mut self.comps[idx].st;
                        let f = st.flasher_on_flag;
                        st.toggled_off_flag = true;
                        st.toggled_on_flag = false;
                        if f {
                            st.flasher_on_flag = false;
                        }
                        f
                    };
                    if was_flashing {
                        self.light_flasher_stop(idx, 0);
                    }
                }
                self.light_schedule_timeout(idx, value);
            }
            codes::TLIGHT_TURN_ON_TIMED => {
                let toggled_on = {
                    let st = &self.comps[idx].st;
                    st.toggled_on_flag
                };
                if !toggled_on {
                    let was_flashing = {
                        let st = &mut self.comps[idx].st;
                        let f = st.flasher_on_flag;
                        st.toggled_on_flag = true;
                        st.toggled_off_flag = false;
                        if f {
                            st.flasher_on_flag = false;
                        }
                        f
                    };
                    if was_flashing {
                        self.light_flasher_stop(idx, 1);
                    }
                }
                self.light_schedule_timeout(idx, value);
            }
            codes::TLIGHT_SET_ON_STATE_BMP_INDEX => {
                let sprite_count = self.comps[idx].sprite_count;
                let lbi = (value.floor() as i32).clamp(0, sprite_count as i32 - 1);
                let st = &mut self.comps[idx].st;
                st.light_on_bmp_index = lbi;
                st.bmp_arr[0] = -1;
                st.bmp_arr[1] = lbi;
                // SetSpriteBmp: render-only (bitmap choice depends on the
                // flags; no observable state changes).
            }
            codes::TLIGHT_RESET_TIMED => {
                let (timeout, flasher, flash_timer) = {
                    let st = &self.comps[idx].st;
                    (st.timeout_timer, st.flasher_on_flag, st.flash_timer)
                };
                if timeout != 0 {
                    self.timers.kill_id(timeout);
                }
                if flasher {
                    self.light_flasher_stop(idx, -1);
                } else if flash_timer != 0 {
                    // flasher_stop(-1) kills the flash timer even when the
                    // flasher already stopped via the flag path.
                }
                let st = &mut self.comps[idx].st;
                st.timeout_timer = 0;
                st.flash_timer = 0;
                st.flasher_on_flag = false;
                st.toggled_off_flag = false;
                st.toggled_on_flag = false;
            }
            codes::TLIGHT_FLASHER_START_TIMED_THEN_STAY_ON => {
                {
                    let st = &mut self.comps[idx].st;
                    st.turn_off_after_flashing_fg = false;
                    if st.undo_override_timer != 0 {
                        let t = st.undo_override_timer;
                        st.undo_override_timer = 0;
                        self.timers_kill_cached(t);
                    }
                }
                self.comp_message(idx, codes::TLIGHT_TURN_ON, 0.0);
                self.comp_message(idx, codes::TLIGHT_FLASHER_START_TIMED, value);
            }
            codes::TLIGHT_FLASHER_START_TIMED_THEN_STAY_OFF => {
                {
                    let st = &mut self.comps[idx].st;
                    if st.undo_override_timer != 0 {
                        let t = st.undo_override_timer;
                        st.undo_override_timer = 0;
                        self.timers_kill_cached(t);
                    }
                }
                self.comp_message(idx, codes::TLIGHT_FLASHER_START_TIMED, value);
                let st = &mut self.comps[idx].st;
                st.turn_off_after_flashing_fg = true;
            }
            codes::TLIGHT_TOGGLE_VALUE => {
                self.comp_message(
                    idx,
                    if value.floor() as i32 != 0 {
                        codes::TLIGHT_TURN_ON
                    } else {
                        codes::TLIGHT_TURN_OFF
                    },
                    0.0,
                );
            }
            codes::TLIGHT_RESET_AND_TOGGLE_VALUE => {
                self.comp_message(idx, codes::TLIGHT_TOGGLE_VALUE, value);
                self.comp_message(idx, codes::TLIGHT_RESET_TIMED, 0.0);
            }
            codes::TLIGHT_RESET_AND_TURN_ON => {
                self.comp_message(idx, codes::TLIGHT_TURN_ON, 0.0);
                self.comp_message(idx, codes::TLIGHT_RESET_TIMED, 0.0);
            }
            codes::TLIGHT_RESET_AND_TURN_OFF => {
                self.comp_message(idx, codes::TLIGHT_TURN_OFF, 0.0);
                self.comp_message(idx, codes::TLIGHT_RESET_TIMED, 0.0);
            }
            codes::TLIGHT_TOGGLE => {
                let on = self.comps[idx].st.light_on_flag;
                self.comp_message(
                    idx,
                    codes::TLIGHT_RESET_AND_TOGGLE_VALUE,
                    i32::from(!on) as f32,
                );
            }
            codes::TLIGHT_RESET_AND_TOGGLE => {
                let on = self.comps[idx].st.light_on_flag;
                self.comp_message(
                    idx,
                    codes::TLIGHT_RESET_AND_TOGGLE_VALUE,
                    i32::from(!on) as f32,
                );
            }
            codes::TLIGHT_SET_MESSAGE_FIELD => {
                self.comps[idx].message_field = value.floor() as i32;
            }
            _ => {}
        }
    }

    /// `TLight::Reset`.
    pub(crate) fn light_reset(&mut self, idx: usize) {
        let (timeout, undo, flasher) = {
            let st = &self.comps[idx].st;
            (st.timeout_timer, st.undo_override_timer, st.flasher_on_flag)
        };
        if timeout != 0 {
            self.timers.kill_id(timeout);
        }
        if undo != 0 {
            self.timers.kill_id(undo);
        }
        if flasher {
            self.light_flasher_stop(idx, -1);
        }
        let st = &mut self.comps[idx].st;
        st.timeout_timer = 0;
        st.undo_override_timer = 0;
        st.light_on_flag = false;
        st.light_on_bmp_index = 0;
        st.toggled_off_flag = false;
        st.toggled_on_flag = false;
        st.flasher_on_flag = false;
        st.temporary_override_flag = false;
        st.turn_off_after_flashing_fg = false;
        st.previous_bitmap = -1;
        st.bmp_arr = [-1, 0];
        self.comps[idx].message_field = 0;
    }

    /// `TLight::schedule_timeout`.
    pub(crate) fn light_schedule_timeout(&mut self, idx: usize, time: f32) {
        let (d0, d1) = {
            let st = &self.comps[idx].st;
            (st.source_delay[0], st.source_delay[1])
        };
        let st = &mut self.comps[idx].st;
        st.flash_delay[0] = d0;
        st.flash_delay[1] = d1;
        if st.timeout_timer != 0 {
            self.timers.kill_id(st.timeout_timer);
        }
        st.timeout_timer = 0;
        if time > 0.0 {
            st.timeout_timer =
                self.timers
                    .set(time, TimerCallback::LightTimeout(idx), self.time_ticks);
        }
    }

    /// `TLight::flasher_stop`.
    pub(crate) fn light_flasher_stop(&mut self, idx: usize, bmp_index: i32) {
        let st = &mut self.comps[idx].st;
        if st.flash_timer != 0 {
            self.timers.kill_id(st.flash_timer);
        }
        st.flash_timer = 0;
        if bmp_index >= 0 {
            st.flash_light_on_flag = bmp_index != 0;
        }
    }

    /// `TLight::flasher_start`.
    pub(crate) fn light_flasher_start(&mut self, idx: usize, bmp_index: bool) {
        self.comps[idx].st.flash_light_on_flag = bmp_index;
        self.light_flasher_callback(idx);
    }

    /// `TLight::flasher_callback`.
    pub(crate) fn light_flasher_callback(&mut self, idx: usize) {
        let flip = !self.comps[idx].st.flash_light_on_flag;
        self.comps[idx].st.flash_light_on_flag = flip;
        let delay = self.comps[idx].st.flash_delay[usize::from(flip)];
        let t = self
            .timers
            .set(delay, TimerCallback::LightFlasher(idx), self.time_ticks);
        self.comps[idx].st.flash_timer = t;
    }

    /// `TLight::TimerExpired`.
    pub(crate) fn light_timer_expired(&mut self, idx: usize) {
        if self.comps[idx].st.flasher_on_flag {
            self.light_flasher_stop(idx, -1);
        }
        let st = &mut self.comps[idx].st;
        st.toggled_off_flag = false;
        st.toggled_on_flag = false;
        st.flasher_on_flag = false;
        st.timeout_timer = 0;
        let turn_off_after = st.turn_off_after_flashing_fg;
        if turn_off_after {
            st.turn_off_after_flashing_fg = false;
        }
        if turn_off_after {
            self.comp_message(idx, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
        }
        let has_control = self.comps[idx].control.is_some();
        if has_control {
            self.control_handler(codes::CONTROL_TIMER_EXPIRED, idx);
        }
    }

    /// `TLightGroup::Message` (also serves TLightBargraph via
    /// `bargraph_message` pre-processing).
    pub fn light_group_message(&mut self, idx: usize, code: i32, value: f32) {
        let count = self.comps[idx].st.light_list.len() as i32;
        match code {
            codes::SET_TILT_LOCK | codes::GAME_OVER => {}
            codes::PLAYER_CHANGED => {
                // Multi-player only.
            }
            codes::RESET => {
                self.light_group_reset(idx);
                let player_count = self.player_count;
                for p in 0..player_count as usize {
                    let (mf, mf2, t1) = {
                        let st = &self.comps[idx].st;
                        (
                            self.comps[idx].message_field,
                            st.message_field2,
                            st.timer1_time,
                        )
                    };
                    let st = &mut self.comps[idx].st;
                    st.group_player[p] = PlayerSnap {
                        message_field: mf,
                        message_field2: mf2,
                        timer1_time: t1,
                        ..PlayerSnap::default()
                    };
                }
            }
            codes::TLIGHT_GROUP_STEP_BACKWARD => {
                let last = self.comps[idx].st.light_list[(count - 1) as usize];
                let blocked = {
                    let st = &self.comps[last].st;
                    st.flasher_on_flag || st.toggled_on_flag || st.toggled_off_flag
                };
                if blocked {
                    return;
                }
                if self.comps[idx].st.message_field2 != codes::TLIGHT_GROUP_NULL {
                    self.light_group_message(idx, codes::TLIGHT_GROUP_RESET, 0.0);
                }
                self.comps[idx].st.animation_flag = 1;
                self.comps[idx].st.message_field2 = code;
                let (last_message, last_status) = {
                    let st = &self.comps[last].st;
                    (self.comps[last].message_field, st.light_on_flag)
                };
                for i in (1..count as usize).rev() {
                    let cur = self.comps[idx].st.light_list[i];
                    let prev = self.comps[idx].st.light_list[i - 1];
                    let prev_on = self.comps[prev].st.light_on_flag;
                    let prev_mf = self.comps[prev].message_field;
                    self.comp_message(
                        cur,
                        if prev_on {
                            codes::TLIGHT_TURN_ON
                        } else {
                            codes::TLIGHT_TURN_OFF
                        },
                        0.0,
                    );
                    self.comps[cur].message_field = prev_mf;
                }
                let first = self.comps[idx].st.light_list[0];
                self.comp_message(
                    first,
                    if last_status {
                        codes::TLIGHT_TURN_ON
                    } else {
                        codes::TLIGHT_TURN_OFF
                    },
                    0.0,
                );
                self.comps[first].message_field = last_message;
                self.light_group_reschedule_animation(idx, value);
            }
            codes::TLIGHT_GROUP_STEP_FORWARD => {
                let last = self.comps[idx].st.light_list[(count - 1) as usize];
                let blocked = {
                    let st = &self.comps[last].st;
                    st.flasher_on_flag || st.toggled_on_flag || st.toggled_off_flag
                };
                if blocked {
                    return;
                }
                if self.comps[idx].st.message_field2 != codes::TLIGHT_GROUP_NULL {
                    self.light_group_message(idx, codes::TLIGHT_GROUP_RESET, 0.0);
                }
                let first = self.comps[idx].st.light_list[0];
                self.comps[idx].st.animation_flag = 1;
                self.comps[idx].st.message_field2 = code;
                let (first_message, first_status) = {
                    let st = &self.comps[first].st;
                    (self.comps[first].message_field, st.light_on_flag)
                };
                for i in 0..(count - 1) as usize {
                    let cur = self.comps[idx].st.light_list[i];
                    let next = self.comps[idx].st.light_list[i + 1];
                    let next_on = self.comps[next].st.light_on_flag;
                    let next_mf = self.comps[next].message_field;
                    self.comp_message(
                        cur,
                        if next_on {
                            codes::TLIGHT_TURN_ON
                        } else {
                            codes::TLIGHT_TURN_OFF
                        },
                        0.0,
                    );
                    self.comps[cur].message_field = next_mf;
                }
                self.comp_message(
                    last,
                    if first_status {
                        codes::TLIGHT_TURN_ON
                    } else {
                        codes::TLIGHT_TURN_OFF
                    },
                    0.0,
                );
                self.comps[last].message_field = first_message;
                self.light_group_reschedule_animation(idx, value);
            }
            codes::TLIGHT_GROUP_ANIMATION_BACKWARD => {
                let (anim, mf2) = {
                    let st = &self.comps[idx].st;
                    (st.animation_flag, st.message_field2)
                };
                if anim != 0 || mf2 == codes::TLIGHT_GROUP_NULL {
                    self.light_group_start_animation(idx);
                }
                self.comps[idx].st.message_field2 = code;
                self.comps[idx].st.animation_flag = 0;
                let last = self.comps[idx].st.light_list[(count - 1) as usize];
                let last_status = self.comps[last].st.toggled_on_flag;
                for i in (1..count as usize).rev() {
                    let cur = self.comps[idx].st.light_list[i];
                    let prev = self.comps[idx].st.light_list[i - 1];
                    let prev_toggled_on = self.comps[prev].st.toggled_on_flag;
                    self.comp_message(
                        cur,
                        if prev_toggled_on {
                            codes::TLIGHT_TURN_ON_TIMED
                        } else {
                            codes::TLIGHT_TURN_OFF_TIMED
                        },
                        0.0,
                    );
                }
                let first = self.comps[idx].st.light_list[0];
                self.comp_message(
                    first,
                    if last_status {
                        codes::TLIGHT_TURN_ON_TIMED
                    } else {
                        codes::TLIGHT_TURN_OFF_TIMED
                    },
                    0.0,
                );
                self.light_group_reschedule_animation(idx, value);
            }
            codes::TLIGHT_GROUP_ANIMATION_FORWARD => {
                let (anim, mf2) = {
                    let st = &self.comps[idx].st;
                    (st.animation_flag, st.message_field2)
                };
                if anim != 0 || mf2 == codes::TLIGHT_GROUP_NULL {
                    self.light_group_start_animation(idx);
                }
                self.comps[idx].st.message_field2 = code;
                self.comps[idx].st.animation_flag = 0;
                let first = self.comps[idx].st.light_list[0];
                let first_status = self.comps[first].st.toggled_on_flag;
                for i in 0..(count - 1) as usize {
                    let cur = self.comps[idx].st.light_list[i];
                    let next = self.comps[idx].st.light_list[i + 1];
                    let next_toggled_on = self.comps[next].st.toggled_on_flag;
                    self.comp_message(
                        cur,
                        if next_toggled_on {
                            codes::TLIGHT_TURN_ON_TIMED
                        } else {
                            codes::TLIGHT_TURN_OFF_TIMED
                        },
                        0.0,
                    );
                }
                let last = self.comps[idx].st.light_list[(count - 1) as usize];
                self.comp_message(
                    last,
                    if first_status {
                        codes::TLIGHT_TURN_ON_TIMED
                    } else {
                        codes::TLIGHT_TURN_OFF_TIMED
                    },
                    0.0,
                );
                self.light_group_reschedule_animation(idx, value);
            }
            codes::TLIGHT_GROUP_LIGHT_SHOW_ANIMATION => {
                let (anim, mf2) = {
                    let st = &self.comps[idx].st;
                    (st.animation_flag, st.message_field2)
                };
                if anim != 0 || mf2 == codes::TLIGHT_GROUP_NULL {
                    self.light_group_start_animation(idx);
                }
                self.comps[idx].st.message_field2 = code;
                self.comps[idx].st.animation_flag = 0;
                let lights = self.comps[idx].st.light_list.clone();
                for light in lights {
                    if self.rng.rand() % 100 > 70 {
                        // RandFloat() returns float in the patched oracle,
                        // so the whole expression rounds at f32 steps.
                        let rand_val = self.rng.rand_float_f32() * value * 3.0 + 0.1;
                        self.comp_message(light, codes::TLIGHT_TURN_ON_TIMED, rand_val);
                    }
                }
                self.light_group_reschedule_animation(idx, value);
            }
            codes::TLIGHT_GROUP_GAME_OVER_ANIMATION => {
                let (anim, mf2) = {
                    let st = &self.comps[idx].st;
                    (st.animation_flag, st.message_field2)
                };
                if anim != 0 || mf2 == codes::TLIGHT_GROUP_NULL {
                    self.light_group_start_animation(idx);
                }
                self.comps[idx].st.message_field2 = code;
                self.comps[idx].st.animation_flag = 0;
                let lights = self.comps[idx].st.light_list.clone();
                for light in lights {
                    let rand_val = ((self.rng.rand() % 100 > 70) as i32) as f32;
                    self.comp_message(light, codes::TLIGHT_RESET_AND_TOGGLE_VALUE, rand_val);
                }
                self.light_group_reschedule_animation(idx, value);
            }
            codes::TLIGHT_GROUP_RANDOM_ANIMATION_SATURATION => {
                let mut no_bmp_ind1_count = 0;
                let lights = self.comps[idx].st.light_list.clone();
                for &light in &lights {
                    if !self.comps[light].st.light_on_flag {
                        no_bmp_ind1_count += 1;
                    }
                }
                if no_bmp_ind1_count == 0 {
                    return;
                }
                let mut rand_mod_count = (self.rng.rand() % no_bmp_ind1_count as u32) as i32;
                for &light in lights.iter().rev() {
                    if !self.comps[light].st.light_on_flag {
                        // `randModCount-- == 0` evaluates the comparison
                        // first, then decrements for every candidate.
                        let hit = rand_mod_count == 0;
                        rand_mod_count -= 1;
                        if hit {
                            self.comp_message(light, codes::TLIGHT_TURN_ON, 0.0);
                            break;
                        }
                    }
                }
                if self.comps[idx].st.message_field2 != codes::TLIGHT_GROUP_NULL {
                    self.light_group_start_animation(idx);
                }
            }
            codes::TLIGHT_GROUP_RANDOM_ANIMATION_DESATURATION => {
                let mut bmp_ind1_count = 0;
                let lights = self.comps[idx].st.light_list.clone();
                for &light in &lights {
                    if self.comps[light].st.light_on_flag {
                        bmp_ind1_count += 1;
                    }
                }
                if bmp_ind1_count == 0 {
                    return;
                }
                let mut rand_mod_count = (self.rng.rand() % bmp_ind1_count as u32) as i32;
                for &light in lights.iter().rev() {
                    if self.comps[light].st.light_on_flag {
                        let hit = rand_mod_count == 0;
                        rand_mod_count -= 1;
                        if hit {
                            self.comp_message(light, codes::TLIGHT_TURN_OFF, 0.0);
                            break;
                        }
                    }
                }
                if self.comps[idx].st.message_field2 != codes::TLIGHT_GROUP_NULL {
                    self.light_group_start_animation(idx);
                }
            }
            codes::TLIGHT_GROUP_OFFSET_ANIMATION_FORWARD => {
                let index = self.light_group_next_light_up(idx);
                if index < 0 {
                    return;
                }
                let light = self.comps[idx].st.light_list[index as usize];
                self.comp_message(light, codes::TLIGHT_TURN_ON, 0.0);
                if self.comps[idx].st.message_field2 != codes::TLIGHT_GROUP_NULL {
                    self.light_group_start_animation(idx);
                }
            }
            codes::TLIGHT_GROUP_OFFSET_ANIMATION_BACKWARD => {
                let index = self.light_group_next_light_down(idx);
                if index < 0 {
                    return;
                }
                let light = self.comps[idx].st.light_list[index as usize];
                self.comp_message(light, codes::TLIGHT_TURN_OFF, 0.0);
                if self.comps[idx].st.message_field2 != codes::TLIGHT_GROUP_NULL {
                    self.light_group_start_animation(idx);
                }
            }
            codes::TLIGHT_GROUP_RESET => {
                if self.comps[idx].st.anim_timer != 0 {
                    self.timers.kill_id(self.comps[idx].st.anim_timer);
                }
                self.comps[idx].st.anim_timer = 0;
                let mf2 = self.comps[idx].st.message_field2;
                if mf2 == codes::TLIGHT_GROUP_ANIMATION_BACKWARD
                    || mf2 == codes::TLIGHT_GROUP_ANIMATION_FORWARD
                    || mf2 == codes::TLIGHT_GROUP_LIGHT_SHOW_ANIMATION
                {
                    self.light_group_message(idx, codes::TLIGHT_RESET_TIMED, 0.0);
                }
                self.comps[idx].st.message_field2 = codes::TLIGHT_GROUP_NULL;
                self.comps[idx].st.animation_flag = 0;
            }
            codes::TLIGHT_GROUP_TURN_ON_AT_INDEX => {
                let index = value.floor() as i32;
                if index >= count || index < 0 {
                    return;
                }
                let light = self.comps[idx].st.light_list[index as usize];
                self.comp_message(light, codes::TLIGHT_TURN_ON, 0.0);
                if self.comps[idx].st.message_field2 != codes::TLIGHT_GROUP_NULL {
                    self.light_group_start_animation(idx);
                }
            }
            codes::TLIGHT_GROUP_TURN_OFF_AT_INDEX => {
                let index = value.floor() as i32;
                if index >= count || index < 0 {
                    return;
                }
                let light = self.comps[idx].st.light_list[index as usize];
                self.comp_message(light, codes::TLIGHT_TURN_OFF, 0.0);
                if self.comps[idx].st.message_field2 != codes::TLIGHT_GROUP_NULL {
                    self.light_group_start_animation(idx);
                }
            }
            codes::TLIGHT_GROUP_RESET_AND_TURN_ON => {
                let index = self.light_group_next_light_up(idx);
                if index < 0 {
                    return;
                }
                let (mf2, anim) = {
                    let st = &self.comps[idx].st;
                    (st.message_field2, st.animation_flag)
                };
                if mf2 != codes::TLIGHT_GROUP_NULL || anim != 0 {
                    self.light_group_message(idx, codes::TLIGHT_GROUP_RESET, 0.0);
                }
                let light = self.comps[idx].st.light_list[index as usize];
                self.comp_message(light, codes::TLIGHT_FLASHER_START_TIMED_THEN_STAY_ON, value);
            }
            codes::TLIGHT_GROUP_RESET_AND_TURN_OFF => {
                let index = self.light_group_next_light_down(idx);
                if index < 0 {
                    return;
                }
                let (mf2, anim) = {
                    let st = &self.comps[idx].st;
                    (st.message_field2, st.animation_flag)
                };
                if mf2 != codes::TLIGHT_GROUP_NULL || anim != 0 {
                    self.light_group_message(idx, codes::TLIGHT_GROUP_RESET, 0.0);
                }
                let light = self.comps[idx].st.light_list[index as usize];
                self.comp_message(
                    light,
                    codes::TLIGHT_FLASHER_START_TIMED_THEN_STAY_OFF,
                    value,
                );
            }
            codes::TLIGHT_GROUP_RESTART_NOTIFY_TIMER => {
                let st = &mut self.comps[idx].st;
                if st.notify_timer != 0 {
                    self.timers.kill_id(st.notify_timer);
                }
                st.notify_timer = 0;
                if value > 0.0 {
                    st.notify_timer = self.timers.set(
                        value,
                        TimerCallback::LightGroupNotify(idx),
                        self.time_ticks,
                    );
                }
            }
            codes::TLIGHT_GROUP_FLASH_WHEN_ON => {
                let lights = self.comps[idx].st.light_list.clone();
                for &light in lights.iter().rev() {
                    if self.comps[light].st.light_on_flag {
                        self.comp_message(light, codes::TLIGHT_TURN_OFF, 0.0);
                        self.comp_message(
                            light,
                            codes::TLIGHT_FLASHER_START_TIMED_THEN_STAY_OFF,
                            value,
                        );
                    }
                }
            }
            codes::TLIGHT_GROUP_TOGGLE_SPLIT_INDEX => {
                self.control_handler(code, idx);
                let index = value.floor() as i32;
                if (0..count).contains(&index) {
                    for i in ((index + 1) as usize..count as usize).rev() {
                        let light = self.comps[idx].st.light_list[i];
                        self.comp_message(light, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
                    }
                    for i in (0..=(index as usize)).rev() {
                        let light = self.comps[idx].st.light_list[i];
                        self.comp_message(light, codes::TLIGHT_RESET_AND_TURN_ON, 0.0);
                    }
                }
            }
            codes::TLIGHT_GROUP_START_FLASHER => {
                let index = self.light_group_next_light_down(idx);
                if index >= 0 {
                    let light = self.comps[idx].st.light_list[index as usize];
                    self.comp_message(light, codes::TLIGHT_FLASHER_START, 0.0);
                }
            }
            _ => {
                // Default: forward to all lights, last to first.
                let lights = self.comps[idx].st.light_list.clone();
                for &light in lights.iter().rev() {
                    self.comp_message(light, code, value);
                }
            }
        }
    }

    /// `TLightGroup::Reset`.
    pub(crate) fn light_group_reset(&mut self, idx: usize) {
        let st = &mut self.comps[idx].st;
        if st.anim_timer != 0 {
            self.timers.kill_id(st.anim_timer);
        }
        st.anim_timer = 0;
        if st.notify_timer != 0 {
            self.timers.kill_id(st.notify_timer);
        }
        st.notify_timer = 0;
        st.message_field2 = codes::TLIGHT_GROUP_NULL;
        st.animation_flag = 0;
        st.timer1_time = st.timer1_time_default;
    }

    /// `TLightGroup::reschedule_animation`.
    pub(crate) fn light_group_reschedule_animation(&mut self, idx: usize, time: f32) {
        let st = &mut self.comps[idx].st;
        if st.anim_timer != 0 {
            self.timers.kill_id(st.anim_timer);
        }
        st.anim_timer = 0;
        if time == 0.0 {
            st.message_field2 = codes::TLIGHT_GROUP_NULL;
            st.animation_flag = 0;
            return;
        }
        st.timer1_time = if time > 0.0 {
            time
        } else {
            st.timer1_time_default
        };
        let t1 = st.timer1_time;
        st.anim_timer = self
            .timers
            .set(t1, TimerCallback::LightGroupAnim(idx), self.time_ticks);
    }

    /// `TLightGroup::start_animation`.
    pub(crate) fn light_group_start_animation(&mut self, idx: usize) {
        let lights = self.comps[idx].st.light_list.clone();
        for &light in lights.iter().rev() {
            let on = self.comps[light].st.light_on_flag;
            self.comp_message(
                light,
                if on {
                    codes::TLIGHT_TURN_ON_TIMED
                } else {
                    codes::TLIGHT_TURN_OFF_TIMED
                },
                0.0,
            );
        }
    }

    pub(crate) fn light_group_next_light_up(&self, idx: usize) -> i32 {
        for (i, &light) in self.comps[idx].st.light_list.iter().enumerate() {
            if !self.comps[light].st.light_on_flag {
                return i as i32;
            }
        }
        -1
    }

    pub(crate) fn light_group_next_light_down(&self, idx: usize) -> i32 {
        for (i, &light) in self.comps[idx].st.light_list.iter().enumerate().rev() {
            if self.comps[light].st.light_on_flag {
                return i as i32;
            }
        }
        -1
    }

    /// `TLightGroup::TimerExpired`.
    pub(crate) fn light_group_timer_expired(&mut self, idx: usize) {
        self.comps[idx].st.anim_timer = 0;
        let (mf2, t1) = {
            let st = &self.comps[idx].st;
            (st.message_field2, st.timer1_time)
        };
        self.light_group_message(idx, mf2, t1);
    }

    /// `TLightBargraph::Message`.
    pub(crate) fn bargraph_message(&mut self, idx: usize, code: i32, value: f32) {
        match code {
            codes::TLIGHT_GROUP_GET_ON_COUNT => {
                // Returns TimeIndex — callers use the value; P1 call sites
                // only test truthiness, tracked via return through
                // `bargraph_on_count`.
            }
            codes::TLIGHT_GROUP_TOGGLE_SPLIT_INDEX => {
                if self.comps[idx].st.bargraph_timer != 0 {
                    self.timers.kill_id(self.comps[idx].st.bargraph_timer);
                    self.comps[idx].st.bargraph_timer = 0;
                }
                let mut time_index = value.floor() as i32;
                let max_count = self.comps[idx].st.light_list.len() as i32 * 2;
                if time_index >= max_count {
                    time_index = max_count - 1;
                }
                if time_index >= 0 {
                    self.light_group_message(
                        idx,
                        codes::TLIGHT_GROUP_TOGGLE_SPLIT_INDEX,
                        (time_index / 2) as f32,
                    );
                    if time_index & 1 == 0 {
                        self.light_group_message(idx, codes::TLIGHT_GROUP_START_FLASHER, 0.0);
                    }
                    if !self.comps[idx].st.bargraph_timer_times.is_empty() {
                        let t = self.comps[idx].st.bargraph_timer_times[time_index as usize];
                        let timer =
                            self.timers
                                .set(t, TimerCallback::Bargraph(idx), self.time_ticks);
                        self.comps[idx].st.bargraph_timer = timer;
                    }
                    self.comps[idx].st.time_index = time_index;
                } else {
                    self.light_group_message(idx, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
                    self.comps[idx].st.time_index = 0;
                }
            }
            codes::SET_TILT_LOCK => {
                self.bargraph_reset(idx);
            }
            codes::RESET => {
                self.bargraph_reset(idx);
                let player_count = self.player_count as usize;
                let ti = self.comps[idx].st.time_index;
                for slot in self.comps[idx].st.group_player[..player_count].iter_mut() {
                    slot.message_field2 = ti;
                }
                self.light_group_message(idx, codes::RESET, value);
            }
            _ => {
                self.light_group_message(idx, code, value);
            }
        }
    }

    pub(crate) fn bargraph_reset(&mut self, idx: usize) {
        let st = &mut self.comps[idx].st;
        if st.bargraph_timer != 0 {
            self.timers.kill_id(st.bargraph_timer);
            st.bargraph_timer = 0;
        }
        st.time_index = 0;
        self.light_group_reset(idx);
    }

    /// `TLightBargraph::BargraphTimerExpired`.
    pub(crate) fn bargraph_timer_expired(&mut self, idx: usize) {
        self.comps[idx].st.bargraph_timer = 0;
        let time_index = self.comps[idx].st.time_index;
        if time_index != 0 {
            self.bargraph_message(
                idx,
                codes::TLIGHT_GROUP_TOGGLE_SPLIT_INDEX,
                (time_index - 1) as f32,
            );
            self.control_handler(codes::CONTROL_TIMER_EXPIRED, idx);
        } else {
            self.light_group_message(idx, codes::TLIGHT_RESET_AND_TURN_OFF, 0.0);
            self.control_handler(codes::TLIGHT_GROUP_COUNTDOWN_ENDED, idx);
        }
    }

    /// Bargraph `TLightGroupGetOnCount` returns TimeIndex, not the light
    /// count (control code relies on this).
    pub fn bargraph_on_count(&self, idx: usize) -> i32 {
        self.comps[idx].st.time_index
    }

    /// `TPlunger::Message`.
    pub(crate) fn plunger_message(&mut self, idx: usize, code: i32, value: f32) {
        match code {
            codes::PLUNGER_INPUT_PRESSED => {
                let (started, mb, tilt) = {
                    let st = &self.comps[idx].st;
                    (
                        st.pullback_started_flag,
                        self.multiball_count,
                        self.tilt_lock_flag,
                    )
                };
                if !started && (!self.full_tilt_mode || (mb > 0 && tilt == 0)) {
                    {
                        let st = &mut self.comps[idx].st;
                        st.pullback_started_flag = true;
                        st.plunger_boost = 0.0;
                        st.threshold = 1_000_000_000.0;
                    }
                    let hard = self.comps[idx].st.hard_hit_sound_id;
                    self.play_sound(hard);
                    self.plunger_pullback_timer_fire(idx);
                }
            }
            codes::PLUNGER_FEED_BALL => {
                let pos = self.plunger_position;
                let offset = self.collision_comp_offset * 1.2;
                let occupied = self.balls.iter().any(|b| {
                    b.active_flag
                        && b.position.x >= pos.x - offset
                        && b.position.x <= pos.x + offset
                        && b.position.y >= pos.y - offset
                        && b.position.y <= pos.y + offset
                });
                if occupied {
                    let t =
                        self.timers
                            .set(1.0, TimerCallback::PlungerBallFeed(idx), self.time_ticks);
                    self.comps[idx].st.ball_feed_timer = t;
                } else {
                    let ball_idx = self.add_ball(pos);
                    self.multiball_count += 1;
                    self.ball_in_drain_flag = 0;
                    self.tilt_no_more();
                    let _ = ball_idx;
                }
            }
            codes::PLUNGER_START_FEED_TIMER => {
                // f32 0.95999998f == 0.96 in f32 precision (reference source)
                let t = self
                    .timers
                    .set(0.96, TimerCallback::PlungerBallFeed(idx), self.time_ticks);
                self.comps[idx].st.ball_feed_timer = t;
                let s1 = self.comps[idx].st.sound_index_p1;
                self.play_sound(s1);
            }
            codes::PLUNGER_LAUNCH_BALL => {
                let st = &mut self.comps[idx].st;
                st.pullback_started_flag = true;
                st.plunger_boost = st.max_pullback;
                self.comp_message(idx, codes::PLUNGER_INPUT_RELEASED, 0.0);
            }
            codes::PLUNGER_RELAUNCH_BALL => {
                {
                    let st = &mut self.comps[idx].st;
                    st.some_counter += 1;
                    st.pullback_started_flag = true;
                }
                let t =
                    self.timers
                        .set(value, TimerCallback::PlungerBallFeed(idx), self.time_ticks);
                self.comps[idx].st.ball_feed_timer = t;
                let s1 = self.comps[idx].st.sound_index_p1;
                self.play_sound(s1);
                self.plunger_pullback_timer_fire(idx);
            }
            codes::PLAYER_CHANGED => {
                let st = &mut self.comps[idx].st;
                st.pullback_started_flag = false;
                st.plunger_boost = 0.0;
                st.threshold = 1_000_000_000.0;
                st.some_counter = 0;
                // timer::kill(callback) removes EVERY outstanding entry
                // with that callback, not just the newest.
                self.timers
                    .kill_callback(&TimerCallback::PlungerBallFeed(idx));
                self.timers
                    .kill_callback(&TimerCallback::PlungerPullback(idx));
                self.timers
                    .kill_callback(&TimerCallback::PlungerReleased(idx));
                st.ball_feed_timer = 0;
                st.pullback_timer = 0;
                st.released_timer = 0;
            }
            codes::SET_TILT_LOCK => {
                let st = &mut self.comps[idx].st;
                st.some_counter = 0;
                self.timers
                    .kill_callback(&TimerCallback::PlungerBallFeed(idx));
                st.ball_feed_timer = 0;
            }
            codes::PLUNGER_INPUT_RELEASED | codes::RESUME | codes::LOOSE_FOCUS => {
                let (started, some_counter) = {
                    let st = &self.comps[idx].st;
                    (st.pullback_started_flag, st.some_counter)
                };
                if started && some_counter == 0 {
                    let (pullback_timer, s2, delay) = {
                        let st = &mut self.comps[idx].st;
                        st.pullback_started_flag = false;
                        st.threshold = 0.0;
                        (st.pullback_timer, st.sound_index_p2, st.pullback_delay)
                    };
                    if pullback_timer != 0 {
                        self.timers.kill_id(pullback_timer);
                    }
                    self.comps[idx].st.pullback_timer = 0;
                    self.play_sound(s2);
                    let t = self.timers.set(
                        delay,
                        TimerCallback::PlungerReleased(idx),
                        self.time_ticks,
                    );
                    self.comps[idx].st.released_timer = t;
                }
            }
            codes::RESET => {
                let st = &mut self.comps[idx].st;
                st.pullback_started_flag = false;
                st.plunger_boost = 0.0;
                st.threshold = 1_000_000_000.0;
                st.some_counter = 0;
                self.timers
                    .kill_callback(&TimerCallback::PlungerBallFeed(idx));
                self.timers
                    .kill_callback(&TimerCallback::PlungerPullback(idx));
                self.timers
                    .kill_callback(&TimerCallback::PlungerReleased(idx));
                st.ball_feed_timer = 0;
                st.pullback_timer = 0;
                st.released_timer = 0;
            }
            _ => {}
        }

        self.control_handler(code, idx);
    }

    /// `TPlunger::PullbackTimer(0, this)` — the immediate first tick.
    pub(crate) fn plunger_pullback_timer_fire(&mut self, idx: usize) {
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
        let _index = ((self.comps[idx].sprite_count as f32 - 1.0) * (boost / max_pullback)).floor();
        // SpriteSet(index): render-only.
    }

    /// `TFlipper::Message`.
    pub(crate) fn flipper_message(&mut self, idx: usize, code: i32, _value: f32) {
        match code {
            codes::TFLIPPER_EXTEND
            | codes::TFLIPPER_RETRACT
            | codes::RESUME
            | codes::LOOSE_FOCUS
            | codes::SET_TILT_LOCK
            | codes::GAME_OVER => {
                let mut code = code;
                if code == codes::TFLIPPER_EXTEND {
                    self.control_handler(codes::TFLIPPER_EXTEND, idx);
                    let hard = self.comps[idx].st.hard_hit_sound_id;
                    self.play_sound(hard);
                } else if code == codes::TFLIPPER_RETRACT {
                    let soft = self.comps[idx].st.soft_hit_sound_id;
                    self.play_sound(soft);
                } else {
                    code = codes::TFLIPPER_RETRACT;
                }
                let edge = self.comps[idx].edges[0];
                let motion = self.flipper_set_motion(edge, code);
                self.comps[idx].message_field = motion;
            }
            codes::PLAYER_CHANGED | codes::RESET if self.comps[idx].message_field != 0 => {
                let edge = self.comps[idx].edges[0];
                self.flipper_edge_reset_control_points(edge);
                self.comps[idx].message_field = 0;
                self.flipper_set_motion(edge, codes::RESET);
            }
            _ => {}
        }
    }

    /// `TFlipper::Message(Reset)` body: reset the edge angle to rest.
    fn flipper_edge_reset_control_points(&mut self, edge: usize) {
        if let EdgeKind::Flipper(fe) = &mut self.edges[edge].kind {
            fe.current_angle = 0.0;
            flipper_set_control_points(fe, 0.0);
        }
    }

    /// `TFlipperEdge::SetMotion` — returns the resulting flag as i32.
    pub(crate) fn flipper_set_motion(&mut self, edge: usize, mut code: i32) -> i32 {
        let EdgeKind::Flipper(fe) = &mut self.edges[edge].kind else {
            unreachable!()
        };
        match code {
            codes::TFLIPPER_EXTEND => {
                fe.angle_remainder = (fe.angle_max - fe.current_angle).abs();
                fe.angle_dst = fe.angle_max;
                fe.move_speed = fe.extend_speed;
            }
            codes::TFLIPPER_RETRACT => {
                fe.angle_remainder = fe.current_angle.abs();
                fe.angle_dst = 0.0;
                fe.move_speed = fe.retract_speed;
            }
            codes::RESET => {
                fe.angle_remainder = 0.0;
                fe.angle_dst = 0.0;
            }
            _ => {}
        }
        if fe.angle_remainder == 0.0 {
            code = codes::TFLIPPER_NULL;
        }
        fe.flipper_flag = code;
        code
    }

    /// `TBumper::Message`.
    pub(crate) fn bumper_message(&mut self, idx: usize, code: i32, value: f32) {
        match code {
            codes::TLIGHT_SET_ON_STATE_BMP_INDEX => {
                // TBumperSetBmpIndex shares code 11.
                self.bumper_set_bmp_index(idx, value.floor() as i32);
            }
            codes::TLIGHT_INC_ON_STATE_BMP_INDEX => {
                // TBumperIncBmpIndex shares code 12.
                let next = self.comps[idx].st.bmp_index + 1;
                let max = self.comps[idx].sprite_count as i32 - 1;
                let next = if 2 * next > max { max / 2 } else { next };
                self.bumper_set_bmp_index(idx, next);
            }
            codes::TLIGHT_DEC_ON_STATE_BMP_INDEX => {
                // TBumperDecBmpIndex shares code 13.
                let next = (self.comps[idx].st.bmp_index - 1).max(0);
                self.bumper_set_bmp_index(idx, next);
            }
            codes::RESET => {
                if self.comps[idx].st.bumper_timer != 0 {
                    self.timers.kill_id(self.comps[idx].st.bumper_timer);
                    // TimerExpired(Timer, this)
                    let st = &mut self.comps[idx].st;
                    st.bumper_timer = 0;
                    st.threshold = st.original_threshold;
                }
                let c = &mut self.comps[idx];
                c.st.bmp_index = 0;
                c.message_field = 0;
                for p in c.st.bumper_player.iter_mut() {
                    p.bmp_index = 0;
                    p.message_field = 0;
                }
                let st = &mut self.comps[idx].st;
                st.bumper_timer = 0;
                st.threshold = st.original_threshold;
            }
            _ => {}
        }
    }

    pub(crate) fn bumper_set_bmp_index(&mut self, idx: usize, mut next_bmp: i32) {
        let max_bmp = self.comps[idx].sprite_count as i32 - 1;
        if 2 * next_bmp > max_bmp {
            next_bmp = max_bmp / 2;
        }
        if next_bmp < 0 {
            next_bmp = 0;
        }
        if next_bmp != self.comps[idx].st.bmp_index {
            if next_bmp >= self.comps[idx].st.bmp_index {
                let s4 = self.comps[idx].st.sound_index4;
                self.play_sound(s4);
            }
            if next_bmp < self.comps[idx].st.bmp_index {
                let s3 = self.comps[idx].st.sound_index3;
                self.play_sound(s3);
            }
            self.comps[idx].st.bmp_index = next_bmp;
            self.bumper_fire(idx);
            self.control_handler(codes::TLIGHT_SET_ON_STATE_BMP_INDEX, idx);
        }
    }

    /// `TPopupTarget::Message`.
    pub(crate) fn popup_target_message(&mut self, idx: usize, code: i32, _value: f32) {
        match code {
            codes::TPOPUP_TARGET_DISABLE => {
                self.comps[idx].active_flag = false;
            }
            codes::TPOPUP_TARGET_ENABLE => {
                let t = self.comps[idx].st.target_timer_time;
                let timer =
                    self.timers
                        .set(t, TimerCallback::PopupTargetTimer(idx), self.time_ticks);
                self.comps[idx].st.target_timer = timer;
            }
            codes::RESET => {
                let c = &mut self.comps[idx];
                c.message_field = 0;
                for p in c.st.target_player.iter_mut() {
                    *p = 0;
                }
                if c.st.target_timer != 0 {
                    self.timers.kill_id(c.st.target_timer);
                }
                // TimerExpired(0, this): timerId 0 -> no sound.
                c.st.target_timer = 0;
                c.active_flag = true;
            }
            _ => {}
        }
    }

    /// `TSoloTarget::Message`.
    pub(crate) fn solo_target_message(&mut self, idx: usize, code: i32, _value: f32) {
        match code {
            codes::TPOPUP_TARGET_DISABLE | codes::TPOPUP_TARGET_ENABLE => {
                self.comps[idx].active_flag = code == codes::TPOPUP_TARGET_ENABLE;
            }
            codes::RESET => {
                let c = &mut self.comps[idx];
                if c.st.target_timer != 0 {
                    self.timers.kill_id(c.st.target_timer);
                }
                c.st.target_timer = 0;
                c.active_flag = true;
            }
            _ => {}
        }
    }

    /// `TGate::Message`.
    pub(crate) fn gate_message(&mut self, idx: usize, code: i32, _value: f32) {
        match code {
            codes::TGATE_DISABLE => {
                self.comps[idx].active_flag = false;
                let s3 = self.comps[idx].st.sound_index3;
                self.play_sound(s3);
            }
            codes::RESET | codes::TGATE_ENABLE => {
                self.comps[idx].active_flag = true;
                if code == codes::TGATE_ENABLE {
                    let s4 = self.comps[idx].st.sound_index4;
                    self.play_sound(s4);
                }
            }
            _ => {}
        }
        self.control_handler(code, idx);
    }

    /// `TBlocker::Message`.
    pub(crate) fn blocker_message(&mut self, idx: usize, code: i32, value: f32) {
        match code {
            codes::SET_TILT_LOCK
            | codes::PLAYER_CHANGED
            | codes::RESET
            | codes::TBLOCKER_DISABLE => {
                let c = &mut self.comps[idx];
                if c.st.blocker_timer != 0 {
                    self.timers.kill_id(c.st.blocker_timer);
                    c.st.blocker_timer = 0;
                }
                c.message_field = 0;
                c.active_flag = false;
                if code == codes::TBLOCKER_DISABLE {
                    let s3 = c.st.sound_index3;
                    self.play_sound(s3);
                }
            }
            codes::TBLOCKER_ENABLE => {
                self.comps[idx].active_flag = true;
                let s4 = self.comps[idx].st.sound_index4;
                self.play_sound(s4);
                let old_timer = self.comps[idx].st.blocker_timer;
                if old_timer != 0 {
                    self.timers.kill_id(old_timer);
                }
                self.comps[idx].st.blocker_timer = 0;
                if value >= 0.0 {
                    let t =
                        self.timers
                            .set(value, TimerCallback::BlockerTimer(idx), self.time_ticks);
                    self.comps[idx].st.blocker_timer = t;
                }
            }
            codes::TBLOCKER_RESTART_TIMEOUT => {
                let c = &mut self.comps[idx];
                if c.st.blocker_timer != 0 {
                    self.timers.kill_id(c.st.blocker_timer);
                }
                let t = self.timers.set(
                    value.max(0.0),
                    TimerCallback::BlockerTimer(idx),
                    self.time_ticks,
                );
                c.st.blocker_timer = t;
            }
            _ => {}
        }
    }

    /// `TKickout::Message`.
    pub(crate) fn kickout_message(&mut self, idx: usize, code: i32, value: f32) {
        match code {
            codes::TKICKOUT_RESTART_TIMER => self.kickout_restart_timer(idx, value),
            codes::SET_TILT_LOCK => {
                if self.comps[idx].st.not_some_flag {
                    self.comps[idx].active_flag = false;
                }
            }
            codes::RESET => {
                if self.comps[idx].st.ball_captured_flag != 0 {
                    if self.comps[idx].st.kickout_timer != 0 {
                        self.timers.kill_id(self.comps[idx].st.kickout_timer);
                    }
                    self.kickout_timer_expired(idx);
                }
                if self.comps[idx].st.not_some_flag {
                    self.comps[idx].active_flag = false;
                }
            }
            _ => {}
        }
    }

    /// `TSink::Message`.
    pub(crate) fn sink_message(&mut self, idx: usize, code: i32, value: f32) {
        match code {
            codes::TSINK_RESET_TIMER => {
                let mut v = value;
                if v < 0.0 {
                    v = self.comps[idx].st.sink_timer_time;
                }
                let t = self
                    .timers
                    .set(v, TimerCallback::SinkTimer(idx), self.time_ticks);
                self.comps[idx].st.sink_timer = t;
            }
            codes::PLAYER_CHANGED => {
                // timer::kill(TimerExpired): remove every sink timer.
                self.timers.kill_callback(&TimerCallback::SinkTimer(idx));
                self.comps[idx].st.sink_timer = 0;
            }
            codes::RESET => {
                self.timers.kill_callback(&TimerCallback::SinkTimer(idx));
                let c = &mut self.comps[idx];
                c.st.sink_timer = 0;
                c.message_field = 0;
                for p in c.st.target_player.iter_mut() {
                    *p = 0;
                }
            }
            _ => {}
        }
    }

    /// `TDemo::Message`.
    pub(crate) fn demo_message(&mut self, idx: usize, code: i32, _value: f32) {
        match code {
            codes::NEW_GAME => {
                let st = &mut self.comps[idx].st;
                if st.demo_restart_timer != 0 {
                    self.timers.kill_id(st.demo_restart_timer);
                }
                st.demo_restart_timer = 0;
            }
            codes::GAME_OVER => {
                let st = &mut self.comps[idx].st;
                if st.demo_restart_timer != 0 {
                    self.timers.kill_id(st.demo_restart_timer);
                }
                st.demo_restart_timer = 0;
                if self.comps[idx].active_flag {
                    let t = self.timers.set(
                        5.0,
                        TimerCallback::DemoNewGameRestart(idx),
                        self.time_ticks,
                    );
                    self.comps[idx].st.demo_restart_timer = t;
                }
            }
            codes::RESET => {
                let st = &mut self.comps[idx].st;
                if st.demo_flip_left_timer != 0 {
                    self.timers.kill_id(st.demo_flip_left_timer);
                    st.demo_flip_left_timer = 0;
                }
                if st.demo_flip_right_timer != 0 {
                    self.timers.kill_id(st.demo_flip_right_timer);
                    st.demo_flip_right_timer = 0;
                }
                if st.demo_flip_left_flag != 0 {
                    st.demo_flip_left_flag = 0;
                }
                if st.demo_flip_right_flag != 0 {
                    st.demo_flip_right_flag = 0;
                }
                if st.demo_plunger_flag != 0 {
                    st.demo_plunger_flag = 0;
                }
            }
            _ => {}
        }
    }

    /// `TComponentGroup::Message`.
    pub(crate) fn component_group_message(&mut self, idx: usize, code: i32, value: f32) {
        if code == codes::TLIGHT_GROUP_RESTART_NOTIFY_TIMER {
            // TComponentGroupResetNotifyTimer shares code 43.
            let st = &mut self.comps[idx].st;
            if st.notify_timer != 0 {
                self.timers.kill_id(st.notify_timer);
                st.notify_timer = 0;
            }
            if value > 0.0 {
                st.notify_timer =
                    self.timers
                        .set(value, TimerCallback::LightGroupNotify(idx), self.time_ticks);
            }
        } else if code < codes::PAUSE
            || (code > codes::SET_TILT_LOCK
                && code != codes::PLAYER_CHANGED
                && code != codes::GAME_OVER)
        {
            let members = self.comps[idx].st.light_list.clone();
            for m in members {
                self.comp_message(m, code, value);
            }
        }
    }
}
