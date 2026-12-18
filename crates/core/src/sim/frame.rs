// SPDX-License-Identifier: MIT
//! The tick loop: `pb::frame`, `pb::timed_frame`, `TEdgeManager`
//! collision search, edge responses and the per-component `Message`
//! dispatch.

use crate::control::{rc_string, StrId};
use crate::maths::{dot_product, normalize_2d, Vec2};
use crate::sim::*;

use super::build::{flipper_set_control_points, ray_intersect_circle, rotate_pt};

impl Sim {
    /// `pb::frame`.
    pub fn frame(&mut self, dt_milli_sec: f32) {
        let mut dt = dt_milli_sec;
        if dt > 100.0 {
            dt = 100.0;
        }
        if dt <= 0.0 {
            return;
        }

        // IdleTimerMs path is FullTilt-only; PINBALL.DAT runs 3DPB mode.

        let dt_sec = dt * 0.001;
        self.time_next = self.time_now + dt_sec;
        self.timed_frame(dt_sec);
        self.time_now = self.time_next;

        let dt_ms = dt + self.time_ticks_remainder;
        let dt_whole = dt_ms as i32;
        self.time_ticks_remainder = dt_ms - dt_whole as f32;
        self.time_ticks += dt_whole;

        // Nudge accumulation (pb.cpp:311-318): while a nudge flag is set
        // (until the key-up release or the 0.4 s un-nudge timer clears it)
        // the count grows by `dtSec * 4` per frame; otherwise it decays by
        // dtSec.
        if self.nudged_left != 0 || self.nudged_right != 0 || self.nudged_up != 0 {
            self.nudge_count = dt_sec.mul_add(4.0, self.nudge_count);
        } else {
            let dec = self.nudge_count - dt_sec;
            self.nudge_count = if dec <= 0.0 { 0.0 } else { dec };
        }
        self.timers_check();
        // pb.cpp:322-331: "Careful..." warning at 0.5, nudge tilt at 1.0.
        if self.tilt_lock_flag == 0 {
            if self.nudge_count > 0.5 {
                let text = rc_string(StrId::String126);
                self.info_text_display(text, 2.0);
            }
            if self.nudge_count > 1.0 {
                self.tilt(self.time_now);
            }
        }
    }

    /// `pb::timed_frame`.
    pub(crate) fn timed_frame(&mut self, time_delta: f32) {
        // Stuck-ball bookkeeping.
        let n_balls = self.balls.len();
        for i in 0..n_balls {
            let (active, has_group, has_comp, speed, stuck) = {
                let b = &self.balls[i];
                (
                    b.active_flag,
                    b.has_group_flag,
                    b.collision_comp.is_some(),
                    b.speed,
                    b.stuck_counter,
                )
            };
            if !active || has_group || has_comp || speed >= 0.8 {
                if stuck > 0 {
                    let b = &self.balls[i];
                    let dist = Vec2::new(
                        b.position.x - b.prev_position.x,
                        b.position.y - b.prev_position.y,
                    );
                    let radius_x2 = b.radius * 2.0;
                    if radius_x2 * radius_x2 < magnitude_sq(dist) {
                        self.balls[i].stuck_counter = 0;
                    }
                }
                self.balls[i].last_active_time = self.time_ticks;
            } else if self.time_ticks - self.balls[i].last_active_time > 500 {
                let (dist, radius) = {
                    let b = &self.balls[i];
                    (
                        Vec2::new(
                            b.position.x - b.prev_position.x,
                            b.position.y - b.prev_position.y,
                        ),
                        b.radius,
                    )
                };
                let radius_d2 = radius / 2.0;
                let b = &mut self.balls[i];
                b.prev_position = b.position;
                if radius_d2 * radius_d2 < magnitude_sq(dist) {
                    b.stuck_counter = 0;
                } else {
                    b.stuck_counter += 1;
                }
                self.unstuck_ball(i);
            }
        }

        // Per-ball step plan.
        let mut ball_steps = [-1i32; 20];
        let mut ball_steps_distance = [0.0f32; 20];
        let mut max_step = -1i32;
        for index in 0..n_balls {
            ball_steps[index] = -1;
            if self.balls[index].active_flag {
                let mut vec_dst = Vec2::default();
                {
                    let ball = &mut self.balls[index];
                    ball.time_delta = time_delta;
                    if ball.time_delta > 0.01 && ball.speed < 0.8 {
                        ball.time_delta = 0.01;
                    }
                    ball.collision_disabled_flag = false;
                }
                if let Some(comp) = self.balls[index].collision_comp {
                    self.field_effect_of(comp, index, &mut vec_dst);
                } else {
                    self.edge_manager_field_effects(index, &mut vec_dst);
                    vec_dst.x *= self.balls[index].time_delta;
                    vec_dst.y *= self.balls[index].time_delta;
                    {
                        let ball = &mut self.balls[index];
                        ball.direction.x *= ball.speed;
                        ball.direction.y *= ball.speed;
                        ball.direction.x += vec_dst.x;
                        ball.direction.y += vec_dst.y;
                        ball.speed = normalize_2d(&mut ball.direction);
                        if ball.speed > self.ball_max_speed {
                            ball.speed = self.ball_max_speed;
                        }
                    }

                    let dist = self.balls[index].speed * self.balls[index].time_delta;
                    ball_steps_distance[index] = dist;
                    let step = (dist / self.ball_half_radius).ceil() as i32 - 1;
                    ball_steps[index] = step;
                    if step > max_step {
                        max_step = step;
                    }
                }
            }
        }

        // Flipper step angles (`GetFlipperStepAngle`).
        let mut delta_angle = [0.0f32; 4];
        let mut flipper_steps = [0i32; 4];
        for fi in 0..self.flippers.len() {
            let comp = self.flippers[fi];
            let (step, delta) = self.flipper_step_angle(comp, time_delta);
            delta_angle[fi] = delta;
            let flip_step = step - 1;
            flipper_steps[fi] = flip_step;
            if flip_step > max_step {
                max_step = flip_step;
            }
        }

        let mut ray = Ray {
            min_distance: 0.002,
            ..Ray::default()
        };
        let mut step = 0;
        while step <= max_step {
            for ball_index in 0..n_balls {
                let (disabled, steps) = {
                    let b = &self.balls[ball_index];
                    (b.collision_disabled_flag, ball_steps[ball_index])
                };
                if !disabled && steps >= step {
                    ray.collision_mask = self.balls[ball_index].collision_mask;

                    let mut distance_sum = 0.0f32;
                    while distance_sum < self.ball_half_radius {
                        let (pos, dir, ball_step) = {
                            let b = &self.balls[ball_index];
                            (b.position, b.direction, ball_steps[ball_index])
                        };
                        ray.origin = Vec2::new(pos.x, pos.y);
                        ray.direction = dir;
                        if ball_step <= step {
                            // `A - B*C` fuses in the reference build.
                            ray.max_distance = (-(ball_step as f32))
                                .mul_add(self.ball_half_radius, ball_steps_distance[ball_index]);
                        } else {
                            ray.max_distance = self.ball_half_radius;
                        }

                        self.ball_edge_target = None;
                        let mut edge: Option<usize> = None;
                        let mut distance =
                            self.find_collision_distance(&ray, ball_index, &mut edge);
                        if distance > 0.0 {
                            distance =
                                self.ball_to_ball_collision(&ray, ball_index, &mut edge, distance);
                        }
                        let reset = self.balls[ball_index].edge_collision_reset_flag;
                        if reset {
                            self.balls[ball_index].edge_collision_reset_flag = false;
                        } else {
                            self.balls[ball_index].edge_collision_count = 0;
                            self.balls[ball_index].edge_collision_reset_flag = true;
                        }
                        if distance >= 1e9 {
                            // `Y += A*B` fuses into one rounded fma in the
                            // reference build.
                            let b = &mut self.balls[ball_index];
                            b.position.x = ray.max_distance.mul_add(ray.direction.x, b.position.x);
                            b.position.y = ray.max_distance.mul_add(ray.direction.y, b.position.y);
                            break;
                        }

                        self.edge_collision(
                            edge.expect("collision with null edge"),
                            ball_index,
                            distance,
                        );
                        if distance <= 0.0 || self.balls[ball_index].collision_disabled_flag {
                            break;
                        }
                        distance_sum += distance;
                    }
                }
            }

            for fi in 0..self.flippers.len() {
                if flipper_steps[fi] >= step {
                    let comp = self.flippers[fi];
                    self.flipper_collision(comp, delta_angle[fi]);
                }
            }

            step += 1;
        }

        // Flipper UpdateSprite(): render-only. Ball Repaint(): the traced
        // Z position when the ball rides a ramp. The reference build fuses
        // the first multiply of the single statement (`-ffp-contract=on`).
        for ball in &mut self.balls {
            if ball.active_flag && ball.collision_flag != 0 {
                ball.position.z = ball
                    .collision_offset
                    .x
                    .mul_add(ball.position.x, ball.collision_offset.y * ball.position.y)
                    + ball.radius
                    + ball.collision_offset.z;
            }
        }
    }

    /// `control::UnstuckBall`.
    pub(crate) fn unstuck_ball(&mut self, ball_idx: usize) {
        let in_bounds = |sim: &Sim, ball_idx: usize, comp: usize| {
            let offset = sim.collision_comp_offset / 2.0;
            let b = &sim.balls[ball_idx];
            let aabb = &sim.comps[comp].st.aabb;
            b.active_flag
                && b.position.x >= aabb.x_min - offset
                && b.position.x <= aabb.x_max + offset
                && b.position.y >= aabb.y_min - offset
                && b.position.y <= aabb.y_max + offset
        };
        let flip1 = self.flippers[0];
        let flip2 = self.flippers[1];
        let plunger = self.plunger;
        if !in_bounds(self, ball_idx, flip1)
            && !in_bounds(self, ball_idx, flip2)
            && !in_bounds(self, ball_idx, plunger)
        {
            let stuck = self.balls[ball_idx].stuck_counter;
            if stuck <= 20 {
                let dir = Vec2::new(0.0, -1.0);
                self.throw_ball(ball_idx, dir, 90.0, 1.0, 0.0);
            } else {
                self.disable_ball(ball_idx);
                self.multiball_count -= 1;
                let p = self.plunger;
                self.comp_message(p, codes::PLUNGER_RELAUNCH_BALL, 0.0);
            }
        }
    }

    pub(crate) fn disable_ball(&mut self, idx: usize) {
        let ball = &mut self.balls[idx];
        ball.active_flag = false;
        ball.collision_disabled_flag = true;
    }

    /// `TCollisionComponent::FieldEffect` dispatch for a captured ball.
    pub(crate) fn field_effect_of(&mut self, comp: usize, ball_idx: usize, dst: &mut Vec2) {
        match self.comps[comp].kind {
            ComponentKind::TableLayer => {
                self.table_layer_field_effect(ball_idx, dst);
            }
            ComponentKind::Kickout => {
                // TKickout::FieldEffect
                let (captured, field_mult, circle) = {
                    let st = &self.comps[comp].st;
                    (st.ball_captured_flag, st.field_mult, st.field_circle)
                };
                if captured != 0 {
                    return;
                }
                let ball = &self.balls[ball_idx];
                let dx = circle.center.x - ball.position.x;
                let dy = circle.center.y - ball.position.y;
                if dy * dy + dx * dx > circle.radius_sq {
                    return;
                }
                let mut direction = Vec2::new(dx, dy);
                normalize_2d(&mut direction);
                dst.x = direction.x * field_mult - ball.direction.x * ball.speed;
                dst.y = direction.y * field_mult - ball.direction.y * ball.speed;
            }
            ComponentKind::Hole => {
                self.hole_field_effect(comp, ball_idx, dst);
            }
            ComponentKind::Ramp => {
                // TRamp::FieldEffect — fused like the TTableLayer twin.
                let mult = self.comps[comp].st.ramp_ball_field_mult;
                let ball = &self.balls[ball_idx];
                dst.x = (-(ball.direction.x * ball.speed)).mul_add(mult, ball.ramp_field_force.x);
                dst.y = (-(ball.direction.y * ball.speed)).mul_add(mult, ball.ramp_field_force.y);
            }
            _ => {}
        }
    }

    /// `THole::FieldEffect`.
    pub(crate) fn hole_field_effect(&mut self, comp: usize, ball_idx: usize, dst: &mut Vec2) {
        let (captured, second, circle, gravity_pull) = {
            let st = &self.comps[comp].st;
            (
                st.ball_captured_flag,
                st.ball_captured_second_stage,
                st.hole_circle,
                st.hole_gravity_pull,
            )
        };
        if captured != 0 {
            if second {
                let gmult = self.comps[comp].st.hole_gravity_mult;
                let gdvm = self.gravity_dir_vect_mult;
                let z_set = self.comps[comp].st.hole_z_set_value;
                let ball = &mut self.balls[ball_idx];
                // THole.cpp:107: `Z -= A * B * C` fuses to one rounded fma.
                ball.direction_z = (-(gdvm * ball.time_delta)).mul_add(gmult, ball.direction_z);
                ball.position.z += ball.direction_z;
                if ball.position.z <= z_set {
                    let mask = self.comps[comp].st.hole_collision_mask;
                    let st = &mut self.comps[comp].st;
                    st.ball_captured_flag = 0;
                    st.ball_captured_second_stage = false;
                    let ball = &mut self.balls[ball_idx];
                    ball.position.z = z_set;
                    ball.collision_mask = mask;
                    ball.collision_comp = None;
                    ball.direction = Vec2::default();
                    ball.speed = 0.0;
                    let soft = self.comps[comp].st.soft_hit_sound_id;
                    self.play_sound(soft);
                    self.control_handler(codes::CONTROL_BALL_RELEASED, comp);
                }
            }
            return;
        }
        let ball = &self.balls[ball_idx];
        let dx = circle.center.x - ball.position.x;
        let dy = circle.center.y - ball.position.y;
        if dx * dx + dy * dy <= circle.radius_sq {
            let mut direction = Vec2::new(dx, dy);
            normalize_2d(&mut direction);
            dst.x = direction.x * gravity_pull - ball.direction.x * ball.speed;
            dst.y = direction.y * gravity_pull - ball.direction.y * ball.speed;
        }
    }

    /// `TEdgeManager::FieldEffects` — gravity + fields in the ball's box.
    pub(crate) fn edge_manager_field_effects(&mut self, ball_idx: usize, dst: &mut Vec2) {
        let (bx, by) = {
            let b = &self.balls[ball_idx];
            (
                self.edge_manager.box_x(b.position.x),
                self.edge_manager.box_y(b.position.y),
            )
        };
        let box_ix = (bx + by * self.edge_manager.max_box_x) as usize;
        let fields: Vec<usize> = self.edge_manager.boxes[box_ix].fields.clone();
        for field_ix in fields.iter().rev() {
            let field_comp = self.fields[*field_ix].comp;
            let active = self.comps[field_comp].active_flag;
            if active
                && self.balls[ball_idx].collision_mask & self.fields[*field_ix].collision_group != 0
            {
                let mut vec = Vec2::default();
                self.field_effect_of(field_comp, ball_idx, &mut vec);
                dst.x += vec.x;
                dst.y += vec.y;
            }
        }
    }

    /// `TTableLayer::FieldEffect`.
    ///
    /// The reference build fuses the final multiply of each `A - B*C`
    /// expression into a single-rounded fused multiply-subtract
    /// (`-ffp-contract=on`); `mul_add` reproduces that exact result.
    pub(crate) fn table_layer_field_effect(&mut self, ball_idx: usize, dst: &mut Vec2) {
        let rnd = self.rng.rand_float_f32();
        let graity_mult = self.gravity_mult;
        let (gx, gy) = (self.gravity_dir_x, self.gravity_dir_y);
        let ball = &self.balls[ball_idx];
        let t = (0.5 - rnd + ball.direction.x) * ball.speed;
        dst.x = (-t).mul_add(graity_mult, gx);
        dst.y = (-(ball.direction.y * ball.speed)).mul_add(graity_mult, gy);
    }

    /// `TEdgeManager::FindCollisionDistance`.
    pub(crate) fn find_collision_distance(
        &mut self,
        ray: &Ray,
        ball_idx: usize,
        edge_dst: &mut Option<usize>,
    ) -> f32 {
        let mut distance = 1_000_000_000.0f32;
        let mut edge_index: Vec<usize> = Vec::new();

        let x0 = ray.origin.x;
        let y0 = ray.origin.y;
        let x1 = ray.direction.x.mul_add(ray.max_distance, ray.origin.x);
        let y1 = ray.direction.y.mul_add(ray.max_distance, ray.origin.y);

        let x_box0 = self.edge_manager.box_x(x0);
        let y_box0 = self.edge_manager.box_y(y0);
        let x_box1 = self.edge_manager.box_x(x1);
        let y_box1 = self.edge_manager.box_y(y1);

        let dir_x = if x0 >= x1 { -1 } else { 1 };
        let dir_y = if y0 >= y1 { -1 } else { 1 };

        if y_box0 == y_box1 {
            if dir_x == 1 {
                let mut index_x = x_box0;
                while index_x <= x_box1 {
                    self.test_grid_box(
                        index_x,
                        y_box0,
                        &mut distance,
                        edge_dst,
                        ray,
                        ball_idx,
                        &mut edge_index,
                    );
                    index_x += 1;
                }
            } else {
                let mut index_x = x_box0;
                while index_x >= x_box1 {
                    self.test_grid_box(
                        index_x,
                        y_box0,
                        &mut distance,
                        edge_dst,
                        ray,
                        ball_idx,
                        &mut edge_index,
                    );
                    index_x -= 1;
                }
            }
        } else if x_box0 == x_box1 {
            if dir_y == 1 {
                let mut index_y = y_box0;
                while index_y <= y_box1 {
                    self.test_grid_box(
                        x_box0,
                        index_y,
                        &mut distance,
                        edge_dst,
                        ray,
                        ball_idx,
                        &mut edge_index,
                    );
                    index_y += 1;
                }
            } else {
                let mut index_y = y_box0;
                while index_y >= y_box1 {
                    self.test_grid_box(
                        x_box0,
                        index_y,
                        &mut distance,
                        edge_dst,
                        ray,
                        ball_idx,
                        &mut edge_index,
                    );
                    index_y -= 1;
                }
            }
        } else {
            self.test_grid_box(
                x_box0,
                y_box0,
                &mut distance,
                edge_dst,
                ray,
                ball_idx,
                &mut edge_index,
            );

            let dy_dx = (y0 - y1) / (x0 - x1);
            let precomp = -x0 * dy_dx + y0;
            let x_bias = if dir_x == 1 { 1 } else { 0 };
            let y_bias = if dir_y == 1 { 1 } else { 0 };

            let advance_x = self.edge_manager.advance_x;
            let advance_y = self.edge_manager.advance_y;
            let min_x = self.edge_manager.min_x;
            let min_y = self.edge_manager.min_y;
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
                self.test_grid_box(
                    index_x,
                    index_y,
                    &mut distance,
                    edge_dst,
                    ray,
                    ball_idx,
                    &mut edge_index,
                );
            }
        }

        for &e in &edge_index {
            self.edges[e].processed_flag = false;
        }

        distance
    }

    /// `TEdgeManager::TestGridBox`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn test_grid_box(
        &mut self,
        x: i32,
        y: i32,
        distance: &mut f32,
        edge_dst: &mut Option<usize>,
        ray: &Ray,
        ball_idx: usize,
        edge_index: &mut Vec<usize>,
    ) {
        let max_box_x = self.edge_manager.max_box_x;
        let max_box_y = self.edge_manager.max_box_y;
        if x < 0 || x >= max_box_x || y < 0 || y >= max_box_y {
            return;
        }
        let box_ix = (x + y * max_box_x) as usize;
        let edges: Vec<usize> = self.edge_manager.boxes[box_ix].edges.clone();
        for &edge in edges.iter().rev() {
            let e = &self.edges[edge];
            let active = self.edge_active(e);
            if !e.processed_flag
                && active
                && (e.collision_group as i32 & ray.collision_mask) != 0
                && !self.ball_already_hit(ball_idx, edge)
            {
                self.edges[edge].processed_flag = true;
                edge_index.push(edge);
                let dist = self.edge_find_collision_distance(edge, ray);
                if dist < *distance {
                    *distance = dist;
                    *edge_dst = Some(edge);
                }
            }
        }
    }

    pub(crate) fn edge_active(&self, edge: &Edge) -> bool {
        if edge.flag_is_rollover {
            self.comps[edge.comp].st.rollover_flag
        } else {
            edge.flag_active && self.comps[edge.comp].active_flag
        }
    }

    /// `TBall::already_hit`.
    pub(crate) fn ball_already_hit(&self, ball_idx: usize, edge: usize) -> bool {
        let ball = &self.balls[ball_idx];
        ball.collisions[..ball.edge_collision_count].contains(&edge)
    }

    /// `TEdgeSegment::FindCollisionDistance` dispatch.
    pub(crate) fn edge_find_collision_distance(&mut self, edge: usize, ray: &Ray) -> f32 {
        match &mut self.edges[edge].kind {
            EdgeKind::Line { line, .. } => ray_intersect_line(ray, line),
            EdgeKind::Circle { center, radius_sq } => {
                let circle = Circle {
                    center: *center,
                    radius_sq: *radius_sq,
                };
                ray_intersect_circle(ray, &circle)
            }
            EdgeKind::Flipper(fe) => {
                if fe.control_point_dirty_flag {
                    flipper_set_control_points(fe, fe.current_angle);
                }
                let mut dst_ray = Ray::default();
                let distance = distance_to_flipper(fe, ray, &mut dst_ray);
                if distance >= 1e9 {
                    return 1e9;
                }
                fe.next_ball_position = dst_ray.origin;
                fe.collision_direction = dst_ray.direction;
                distance
            }
        }
    }

    /// `pb::BallToBallCollision`.
    pub(crate) fn ball_to_ball_collision(
        &mut self,
        ray: &Ray,
        ball_idx: usize,
        edge: &mut Option<usize>,
        collision_distance: f32,
    ) -> f32 {
        let mut collision_distance = collision_distance;
        let n = self.balls.len();
        for cur in 0..n {
            let (active, mask, pos) = {
                let b = &self.balls[cur];
                (b.active_flag, b.collision_mask, b.position)
            };
            let ball = &self.balls[ball_idx];
            if active
                && cur != ball_idx
                && (mask & ball.collision_mask) != 0
                && (pos.x - ball.position.x).abs() < self.ball_to_ball_collision_distance
                && (pos.y - ball.position.y).abs() < self.ball_to_ball_collision_distance
            {
                let circle = Circle {
                    center: Vec2::new(pos.x, pos.y),
                    radius_sq: self.balls[cur].radius * self.balls[cur].radius * 4.0,
                };
                let distance = ray_intersect_circle(ray, &circle);
                if distance < 1e9 {
                    let distance = (distance - 0.002).max(0.0);
                    if distance < collision_distance {
                        collision_distance = distance;
                        *edge = Some(self.balls[cur].comp);
                        self.ball_edge_target = Some(cur);
                    }
                }
            }
        }
        collision_distance
    }

    /// `TEdgeSegment::EdgeCollision` dispatch — `edge` may be another
    /// ball's `TBall` segment (`BallEdge` target from
    /// `ball_to_ball_collision`).
    pub(crate) fn edge_collision(&mut self, edge: usize, ball_idx: usize, distance: f32) {
        if let Some(target) = self.ball_edge_target.take() {
            // Ball-to-ball hit: the edge is the other ball's TBall segment.
            self.ball_edge_ball_collision(target, ball_idx, distance);
            return;
        }
        let kind = self.edges[edge].kind.clone();
        let comp = self.edges[edge].comp;
        match &kind {
            EdgeKind::Line { line, .. } => {
                let next_position = line.ray_intersect;
                let direction = line.perpendicular_c;
                self.component_collision(comp, ball_idx, next_position, direction, distance, edge);
            }
            EdgeKind::Circle { center, .. } => {
                let ball = &self.balls[ball_idx];
                let next_position = Vec2::new(
                    distance.mul_add(ball.direction.x, ball.position.x),
                    distance.mul_add(ball.direction.y, ball.position.y),
                );
                let mut direction =
                    Vec2::new(next_position.x - center.x, next_position.y - center.y);
                normalize_2d(&mut direction);
                self.component_collision(comp, ball_idx, next_position, direction, distance, edge);
            }
            EdgeKind::Flipper(_) => {
                self.flipper_edge_collision(edge, ball_idx, distance);
            }
        }
    }

    /// `TBall::EdgeCollision` (ball-ball hit).
    pub(crate) fn ball_edge_ball_collision(
        &mut self,
        target_ball: usize,
        ball_idx: usize,
        distance: f32,
    ) {
        // TBall::EdgeCollision(TBall* ball, ...): the RAY-CASTING ball
        // (`ball`, here `ball_idx`) is disabled, advanced and rescaled;
        // `this` (the target) only rescales its direction. `A + B*C`
        // statements fuse in the reference build.
        {
            let b = &mut self.balls[ball_idx];
            b.collision_disabled_flag = true;
            b.position.x = b.direction.x.mul_add(distance, b.position.x);
            b.position.y = b.direction.y.mul_add(distance, b.position.y);
            b.direction.x *= b.speed;
            b.direction.y *= b.speed;
        }
        {
            let b = &mut self.balls[target_ball];
            b.direction.x *= b.speed;
            b.direction.y *= b.speed;
        }
        // AB = vector from target(this) to ball; collision direction.
        let (tp, bp) = {
            (
                self.balls[target_ball].position,
                self.balls[ball_idx].position,
            )
        };
        let mut ab = Vec2::new(bp.x - tp.x, bp.y - tp.y);
        normalize_2d(&mut ab);
        let ba = Vec2::new(-ab.x, -ab.y);
        let (bd, td) = {
            (
                self.balls[ball_idx].direction,
                self.balls[target_ball].direction,
            )
        };
        let proj_ab = -dot_product(bd, ab);
        let proj_ba = -dot_product(td, ba);
        let delta = Vec2::new(
            ab.x * proj_ab - ba.x * proj_ba,
            ab.y * proj_ab - ba.y * proj_ba,
        );
        {
            let b = &mut self.balls[ball_idx];
            b.direction.x += delta.x;
            b.direction.y += delta.y;
            b.speed = normalize_2d(&mut b.direction);
        }
        let t = &mut self.balls[target_ball];
        t.direction.x -= delta.x;
        t.direction.y -= delta.y;
        t.speed = normalize_2d(&mut t.direction);
    }

    /// `TFlipperEdge::EdgeCollision`.
    pub(crate) fn flipper_edge_collision(&mut self, edge: usize, ball_idx: usize, _distance: f32) {
        let (flag, angle_max) = {
            let EdgeKind::Flipper(fe) = &self.edges[edge].kind else {
                unreachable!()
            };
            (fe.flipper_flag, fe.angle_max)
        };
        if flag == codes::TFLIPPER_NULL {
            let (next, dir, elasticity, smoothness) = {
                let EdgeKind::Flipper(fe) = &self.edges[edge].kind else {
                    unreachable!()
                };
                (
                    fe.next_ball_position,
                    fe.collision_direction,
                    fe.elasticity,
                    fe.smoothness,
                )
            };
            self.basic_collision(ball_idx, next, dir, elasticity, smoothness, 1e9, 0.0);
            return;
        }

        let (t1, rot_origin, next_pos) = {
            let EdgeKind::Flipper(fe) = &self.edges[edge].kind else {
                unreachable!()
            };
            (fe.t1, fe.rot_origin, fe.next_ball_position)
        };
        let t1_next_pos = Vec2::new(next_pos.x - t1.x, next_pos.y - t1.y);
        let t1_rot_origin = Vec2::new(rot_origin.x - t1.x, rot_origin.y - t1.y);
        let cross_product = cross_z_f(t1_rot_origin, t1_next_pos);

        let mut front_collision = false;
        if cross_product <= 0.0 {
            if angle_max > 0.0 {
                front_collision = true;
            }
        } else if angle_max <= 0.0 {
            front_collision = true;
        }

        let (perp, retracting) = {
            let EdgeKind::Flipper(fe) = &self.edges[edge].kind else {
                unreachable!()
            };
            if fe.flipper_flag == codes::TFLIPPER_RETRACT {
                (fe.line_b.perpendicular_c, true)
            } else {
                (fe.line_a.perpendicular_c, false)
            }
        };
        if retracting {
            front_collision ^= true;
        }
        {
            let EdgeKind::Flipper(fe) = &mut self.edges[edge].kind else {
                unreachable!()
            };
            fe.collision_line_perp = perp;
        }

        let (
            rot_origin,
            next_pos,
            base_radius_sq,
            distance_div_sq,
            collision_mult,
            elasticity,
            smoothness,
            collision_direction,
        ) = {
            let EdgeKind::Flipper(fe) = &self.edges[edge].kind else {
                unreachable!()
            };
            (
                fe.rot_origin,
                fe.next_ball_position,
                fe.circlebase_radius_sq,
                fe.distance_div_sq,
                fe.collision_mult,
                fe.elasticity,
                fe.smoothness,
                fe.collision_direction,
            )
        };
        let dx = next_pos.x - rot_origin.x;
        let dy = next_pos.y - rot_origin.y;
        let distance_sq = dy * dy + dx * dx;
        if front_collision {
            let mut boost = 0.0f32;
            if base_radius_sq * 1.01 < distance_sq {
                let v21 = {
                    let EdgeKind::Flipper(fe) = &self.edges[edge].kind else {
                        unreachable!()
                    };
                    fe.move_speed.abs() * (distance_sq / distance_div_sq).sqrt()
                };
                let dot1 = dot_product(perp, collision_direction);
                if dot1 >= 0.0 {
                    boost = collision_mult * dot1 * v21;
                }
            }
            let threshold = if boost <= 0.0 { 1e9 } else { -1.0 };
            self.basic_collision(
                ball_idx,
                next_pos,
                collision_direction,
                elasticity,
                smoothness,
                threshold,
                boost,
            );
        } else {
            let mut elasticity = elasticity;
            if base_radius_sq * 1.01 < distance_sq {
                elasticity *= 1.0 - (distance_sq / distance_div_sq).sqrt();
            }
            self.basic_collision(
                ball_idx,
                next_pos,
                collision_direction,
                elasticity,
                smoothness,
                1e9,
                0.0,
            );
        }
    }

    /// `maths::basic_collision`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn basic_collision(
        &mut self,
        ball_idx: usize,
        next_position: Vec2,
        direction: Vec2,
        elasticity: f32,
        smoothness: f32,
        threshold: f32,
        boost: f32,
    ) -> f32 {
        let ball = &mut self.balls[ball_idx];
        // `A + B*C` statements are single-rounded fmas in the reference
        // build; mirror them with `mul_add`.
        ball.position.x = direction.x.mul_add(0.0005, next_position.x);
        ball.position.y = direction.y.mul_add(0.0005, next_position.y);

        let mut rebound_proj = -dot_product(direction, ball.direction);
        if rebound_proj < 0.0 {
            rebound_proj = -rebound_proj;
        } else {
            let dx1 = rebound_proj * direction.x;
            let dy1 = rebound_proj * direction.y;
            ball.direction.x = (dx1 + ball.direction.x).mul_add(smoothness, dx1 * elasticity);
            ball.direction.y = (dy1 + ball.direction.y).mul_add(smoothness, dy1 * elasticity);
            normalize_2d(&mut ball.direction);
        }

        let rebound_speed = rebound_proj * ball.speed;
        ball.speed = (-(1.0 - elasticity)).mul_add(rebound_speed, ball.speed);

        if rebound_speed >= threshold {
            ball.direction.x = ball.speed.mul_add(ball.direction.x, direction.x * boost);
            ball.direction.y = ball.speed.mul_add(ball.direction.y, direction.y * boost);
            ball.speed = normalize_2d(&mut ball.direction);
        }
        rebound_speed
    }

    /// `TCollisionComponent::Collision` (the base implementation).
    pub(crate) fn base_collision_response(
        &mut self,
        comp: usize,
        ball_idx: usize,
        next_position: Vec2,
        direction: Vec2,
    ) {
        let (elasticity, smoothness, threshold, boost, hard, soft) = {
            let st = &self.comps[comp].st;
            (
                st.elasticity,
                st.smoothness,
                st.threshold,
                st.boost,
                st.hard_hit_sound_id,
                st.soft_hit_sound_id,
            )
        };
        if self.tilt_lock_flag != 0 {
            self.basic_collision(
                ball_idx,
                next_position,
                direction,
                elasticity,
                smoothness,
                1_000_000_000.0,
                0.0,
            );
            return;
        }
        let proj_speed = self.basic_collision(
            ball_idx,
            next_position,
            direction,
            elasticity,
            smoothness,
            threshold,
            boost,
        );
        if proj_speed > threshold {
            self.play_sound(hard);
        } else if proj_speed > 0.2 {
            self.play_sound(soft);
        }
    }

    /// `TCollisionComponent::DefaultCollision`.
    pub(crate) fn default_collision(
        &mut self,
        comp: usize,
        ball_idx: usize,
        next_position: Vec2,
        direction: Vec2,
    ) -> bool {
        let (elasticity, smoothness, threshold, boost, hard, soft) = {
            let st = &self.comps[comp].st;
            (
                st.elasticity,
                st.smoothness,
                st.threshold,
                st.boost,
                st.hard_hit_sound_id,
                st.soft_hit_sound_id,
            )
        };
        if self.tilt_lock_flag != 0 {
            self.basic_collision(
                ball_idx,
                next_position,
                direction,
                elasticity,
                smoothness,
                1_000_000_000.0,
                0.0,
            );
            return false;
        }
        let proj_speed = self.basic_collision(
            ball_idx,
            next_position,
            direction,
            elasticity,
            smoothness,
            threshold,
            boost,
        );
        let mut collision = false;
        if proj_speed > threshold {
            self.play_sound(hard);
            collision = true;
        } else if proj_speed > 0.2 {
            self.play_sound(soft);
        }
        collision
    }

    /// Per-component `Collision(ball, nextPosition, direction, distance,
    /// edge)` dispatch.
    pub(crate) fn component_collision(
        &mut self,
        comp: usize,
        ball_idx: usize,
        next_position: Vec2,
        direction: Vec2,
        distance: f32,
        edge: usize,
    ) {
        match self.comps[comp].kind {
            ComponentKind::Wall => {
                if self.default_collision(comp, ball_idx, next_position, direction) {
                    let has_sprites = self.comps[comp].sprite_count > 0;
                    if has_sprites {
                        // SpriteSet(0): render-only.
                        let t =
                            self.timers
                                .set(0.1, TimerCallback::WallTimer(comp), self.time_ticks);
                        self.comps[comp].st.wall_timer = t;
                    }
                    self.control_handler(codes::CONTROL_COLLISION, comp);
                }
            }
            ComponentKind::TableLayer => {
                self.base_collision_response(comp, ball_idx, next_position, direction);
            }
            ComponentKind::Ramp => {
                self.ramp_collision(comp, ball_idx, next_position, distance, edge);
            }
            ComponentKind::Oneway => {
                self.oneway_collision(comp, ball_idx, next_position, direction, distance, edge);
            }
            ComponentKind::Plunger => {
                self.plunger_collision(comp, ball_idx, next_position, direction);
            }
            ComponentKind::Drain => {
                self.drain_collision(comp, ball_idx, next_position, direction, distance, edge);
            }
            ComponentKind::Bumper => {
                if self.default_collision(comp, ball_idx, next_position, direction) {
                    self.bumper_fire(comp);
                    self.control_handler(codes::CONTROL_COLLISION, comp);
                }
            }
            ComponentKind::PopupTarget => {
                self.popup_target_collision(comp, ball_idx, next_position, direction);
            }
            ComponentKind::SoloTarget => {
                if self.default_collision(comp, ball_idx, next_position, direction) {
                    let c = &mut self.comps[comp];
                    c.active_flag = false;
                    let t = self.timers.set(
                        c.st.target_timer_time,
                        TimerCallback::SoloTargetTimer(comp),
                        self.time_ticks,
                    );
                    c.st.target_timer = t;
                    self.control_handler(codes::CONTROL_COLLISION, comp);
                }
            }
            ComponentKind::Rollover | ComponentKind::Tripwire => {
                self.rollover_collision(comp, ball_idx, next_position, distance, edge);
            }
            ComponentKind::LightRollover => {
                self.light_rollover_collision(comp, ball_idx, next_position, distance, edge);
            }
            ComponentKind::Kickback => {
                self.kickback_collision(comp, ball_idx, next_position, direction);
            }
            ComponentKind::Kickout => {
                self.kickout_collision(comp, ball_idx, next_position, distance, edge);
            }
            ComponentKind::Hole => {
                self.hole_collision(comp, ball_idx, next_position, direction);
            }
            ComponentKind::Gate => {
                self.base_collision_response(comp, ball_idx, next_position, direction);
            }
            ComponentKind::Demo => {
                self.demo_collision(comp, ball_idx, next_position, distance, edge);
            }
            ComponentKind::Flipper => {
                // TFlipper::Collision is empty.
            }
            ComponentKind::Sink => {
                self.sink_collision(comp, ball_idx, next_position, direction, distance, edge);
            }
            ComponentKind::FlagSpinner => {
                self.flag_spinner_collision(comp, ball_idx, next_position, distance, edge);
            }
            _ => {
                // Remaining kinds have no collision surfaces in P1 scope.
            }
        }
    }

    /// `TRamp::Collision`.
    pub(crate) fn ramp_collision(
        &mut self,
        comp: usize,
        ball_idx: usize,
        next_position: Vec2,
        distance: f32,
        edge: usize,
    ) {
        self.not_again(ball_idx, edge);
        let b = &mut self.balls[ball_idx];
        b.position.x = next_position.x;
        b.position.y = next_position.y;
        b.ray_max_distance -= distance;

        let wall_value = self.edges[edge].wall_value;
        if wall_value >= 10 {
            let plane = (wall_value - 10) as usize;
            let (offset, force, group) = {
                let c = &self.comps[comp];
                (
                    c.ramp_planes[plane].ball_collision_offset,
                    c.ramp_planes[plane].field_force,
                    c.st.ramp_collision_group,
                )
            };
            let b = &mut self.balls[ball_idx];
            b.collision_flag = 1;
            b.collision_offset = offset;
            b.ramp_field_force = force;
            // `X * CX + Y * CY + Radius + CZ` fuses its first multiply in the
            // reference build (single-statement contract).
            b.position.z = b
                .position
                .x
                .mul_add(b.collision_offset.x, b.position.y * b.collision_offset.y)
                + b.radius
                + b.collision_offset.z;
            b.collision_mask = group as i32;
            return;
        }

        if wall_value == 1 {
            // Line1
            if self.tilt_lock_flag == 0 {
                let soft = self.comps[comp].st.soft_hit_sound_id;
                self.play_sound(soft);
                self.control_handler(codes::CONTROL_COLLISION, comp);
            }
        } else {
            let (z_flag, wall_groups, wall_offsets) = {
                let st = &self.comps[comp].st;
                (
                    st.ramp_ball_z_offset_flag,
                    st.ramp_wall_groups,
                    st.ramp_wall_ball_offsets,
                )
            };
            let b = &mut self.balls[ball_idx];
            b.collision_flag = 0;
            if wall_value == 2 {
                b.collision_mask = wall_groups[0] as i32;
                if z_flag != 0 {
                    b.position.z = b.radius + wall_offsets[0];
                }
            } else {
                b.collision_mask = wall_groups[1] as i32;
                if z_flag != 0 {
                    b.position.z = b.radius + wall_offsets[1];
                }
            }
        }
    }

    /// `TOneway::Collision`.
    pub(crate) fn oneway_collision(
        &mut self,
        comp: usize,
        ball_idx: usize,
        next_position: Vec2,
        direction: Vec2,
        distance: f32,
        edge: usize,
    ) {
        let is_line = self.edges[edge].wall_value == 1;
        if is_line {
            self.not_again(ball_idx, edge);
            let b = &mut self.balls[ball_idx];
            b.position.x = next_position.x;
            b.position.y = next_position.y;
            b.ray_max_distance -= distance;
            if self.tilt_lock_flag == 0 {
                let hard = self.comps[comp].st.hard_hit_sound_id;
                if hard > 0 {
                    self.play_sound(hard);
                }
                self.control_handler(codes::CONTROL_COLLISION, comp);
            }
        } else if self.tilt_lock_flag != 0 {
            let st = &self.comps[comp].st;
            self.basic_collision(
                ball_idx,
                next_position,
                direction,
                st.elasticity,
                st.smoothness,
                1_000_000_000.0,
                0.0,
            );
        } else {
            let st = &self.comps[comp].st;
            let proj = self.basic_collision(
                ball_idx,
                next_position,
                direction,
                st.elasticity,
                st.smoothness,
                st.threshold,
                st.boost,
            );
            if proj > 0.2 {
                let soft = self.comps[comp].st.soft_hit_sound_id;
                if soft > 0 {
                    self.play_sound(soft);
                }
            }
        }
    }

    /// `TPlunger::Collision`.
    pub(crate) fn plunger_collision(
        &mut self,
        comp: usize,
        ball_idx: usize,
        next_position: Vec2,
        direction: Vec2,
    ) {
        let (tilt, some_counter, boost_state, threshold, elasticity, smoothness, max_pullback) = {
            let st = &self.comps[comp].st;
            (
                self.tilt_lock_flag,
                st.some_counter,
                st.plunger_boost,
                st.threshold,
                st.elasticity,
                st.smoothness,
                st.max_pullback,
            )
        };
        if tilt != 0 || some_counter > 0 {
            let rnd = self.rng.rand_float_f32();
            let boost = rnd * max_pullback * 0.1 + max_pullback;
            self.basic_collision(
                ball_idx,
                next_position,
                direction,
                elasticity,
                smoothness,
                0.0,
                boost,
            );
            if some_counter != 0 {
                self.comps[comp].st.some_counter -= 1;
            }
            self.comp_message(comp, codes::PLUNGER_INPUT_RELEASED, 0.0);
        } else {
            let rnd = self.rng.rand_float_f32();
            let boost = rnd * boost_state * 0.1 + boost_state;
            self.basic_collision(
                ball_idx,
                next_position,
                direction,
                elasticity,
                smoothness,
                threshold,
                boost,
            );
        }
        let _ = threshold;
    }

    /// `TDrain::Collision`.
    pub(crate) fn drain_collision(
        &mut self,
        comp: usize,
        ball_idx: usize,
        _next: Vec2,
        _dir: Vec2,
        _distance: f32,
        _edge: usize,
    ) {
        self.disable_ball(ball_idx);
        self.multiball_count -= 1;
        if self.multiball_count <= 0 {
            self.multiball_count = 0;
            self.ball_in_drain_flag = 1;
            let timer_time = self.comps[comp].st.drain_timer_time;
            let t = self
                .timers
                .set(timer_time, TimerCallback::Drain(comp), self.time_ticks);
            self.comps[comp].st.drain_timer = t;
        }
        self.control_handler(codes::CONTROL_COLLISION, comp);
    }

    /// `TBumper::Collision` support: `TBumper::Fire`.
    pub(crate) fn bumper_fire(&mut self, comp: usize) {
        // SpriteSet(2*BmpIndex+1): render-only.
        let timer_time = self.comps[comp].st.bumper_timer_time;
        let t = self.timers.set(
            timer_time,
            TimerCallback::BumperTimer(comp),
            self.time_ticks,
        );
        let st = &mut self.comps[comp].st;
        st.bumper_timer = t;
        st.threshold = 1_000_000_000.0;
    }

    /// `TPopupTarget::Collision`.
    pub(crate) fn popup_target_collision(
        &mut self,
        comp: usize,
        ball_idx: usize,
        next_position: Vec2,
        direction: Vec2,
    ) {
        let (elasticity, smoothness, threshold, boost, hard) = {
            let st = &self.comps[comp].st;
            (
                st.elasticity,
                st.smoothness,
                st.threshold,
                st.boost,
                st.hard_hit_sound_id,
            )
        };
        if self.tilt_lock_flag != 0 {
            self.basic_collision(
                ball_idx,
                next_position,
                direction,
                elasticity,
                smoothness,
                1_000_000_000.0,
                0.0,
            );
        } else if self.basic_collision(
            ball_idx,
            next_position,
            direction,
            elasticity,
            smoothness,
            threshold,
            boost,
        ) > threshold
        {
            if hard > 0 {
                self.play_sound(hard);
            }
            let c = &mut self.comps[comp];
            c.active_flag = false;
            self.control_handler(codes::CONTROL_COLLISION, comp);
        }
    }

    /// `TRollover::Collision` (TTripwire shares the flag-toggle behavior
    /// via its own override).
    pub(crate) fn rollover_collision(
        &mut self,
        comp: usize,
        ball_idx: usize,
        next_position: Vec2,
        distance: f32,
        edge: usize,
    ) {
        let is_tripwire = self.comps[comp].kind == ComponentKind::Tripwire;
        self.not_again(ball_idx, edge);
        {
            let b = &mut self.balls[ball_idx];
            b.position.x = next_position.x;
            b.position.y = next_position.y;
            b.ray_max_distance -= distance;
        }
        if self.tilt_lock_flag != 0 {
            return;
        }
        if is_tripwire {
            let soft = self.comps[comp].st.soft_hit_sound_id;
            self.play_sound(soft);
            self.control_handler(codes::CONTROL_COLLISION, comp);
            return;
        }
        let flag = self.comps[comp].st.rollover_flag;
        if flag {
            let t = self
                .timers
                .set(0.1, TimerCallback::RolloverTimer(comp), self.time_ticks);
            let c = &mut self.comps[comp];
            c.st.rollover_timer = t;
            c.active_flag = false;
        } else {
            let soft = self.comps[comp].st.soft_hit_sound_id;
            self.play_sound(soft);
            self.control_handler(codes::CONTROL_COLLISION, comp);
        }
        let c = &mut self.comps[comp];
        c.st.rollover_flag = !c.st.rollover_flag;
    }

    /// `TLightRollover::Collision`.
    pub(crate) fn light_rollover_collision(
        &mut self,
        comp: usize,
        ball_idx: usize,
        next_position: Vec2,
        distance: f32,
        edge: usize,
    ) {
        self.not_again(ball_idx, edge);
        {
            let b = &mut self.balls[ball_idx];
            b.position.x = next_position.x;
            b.position.y = next_position.y;
            b.ray_max_distance -= distance;
        }
        if self.tilt_lock_flag != 0 {
            return;
        }
        let flag = self.comps[comp].st.rollover_flag;
        if flag {
            // TRollover::Collision body: 0.1s flag reset + ActiveFlag=0.
            self.timers.set(
                0.1,
                TimerCallback::LightRolloverFlagReset(comp),
                self.time_ticks,
            );
            let c = &mut self.comps[comp];
            c.active_flag = false;
            c.st.rollover_flag = !c.st.rollover_flag;
            // TLightRollover: `Timer` (sprite delay) when free.
            if c.st.target_timer == 0 {
                let delay = c.st.light_rollover_float_arr;
                let t2 = self.timers.set(
                    delay,
                    TimerCallback::LightRolloverDelayExpired(comp),
                    self.time_ticks,
                );
                let c = &mut self.comps[comp];
                c.st.target_timer = t2;
            }
        } else {
            let soft = self.comps[comp].st.soft_hit_sound_id;
            self.play_sound(soft);
            self.control_handler(codes::CONTROL_COLLISION, comp);
            let c = &mut self.comps[comp];
            c.st.rollover_flag = !c.st.rollover_flag;
        }
    }

    /// `TKickback::Collision`.
    pub(crate) fn kickback_collision(
        &mut self,
        comp: usize,
        ball_idx: usize,
        next_position: Vec2,
        direction: Vec2,
    ) {
        if self.tilt_lock_flag != 0 {
            let (el, sm, boost) = {
                let st = &self.comps[comp].st;
                (st.elasticity, st.smoothness, st.boost)
            };
            self.basic_collision(ball_idx, next_position, direction, el, sm, 0.0, boost);
        } else {
            let active = self.comps[comp].st.kick_active_flag;
            if active == 0 {
                let st = &mut self.comps[comp].st;
                st.threshold = 1_000_000_000.0;
                st.kick_active_flag = 1;
                let t = self.timers.set(
                    st.kick_timer_time,
                    TimerCallback::KickbackTimer(comp),
                    self.time_ticks,
                );
                st.kick_timer = t;
            }
            if self.default_collision(comp, ball_idx, next_position, direction) {
                self.comps[comp].st.kick_active_flag = 0;
            }
        }
    }

    /// `TKickback::TimerExpired`.
    pub(crate) fn kickback_timer_expired(&mut self, comp: usize) {
        let active = self.comps[comp].st.kick_active_flag;
        if active != 0 {
            let st = &mut self.comps[comp].st;
            st.threshold = 0.0;
            let t = self.timers.set(
                st.kick_timer_time2,
                TimerCallback::KickbackTimer(comp),
                self.time_ticks,
            );
            st.kick_timer = t;
            let hard = st.hard_hit_sound_id;
            self.play_sound(hard);
        } else {
            self.comps[comp].st.kick_timer = 0;
            self.control_handler(codes::CONTROL_TIMER_EXPIRED, comp);
        }
    }

    /// `TKickout::Collision`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn kickout_collision(
        &mut self,
        comp: usize,
        ball_idx: usize,
        next_position: Vec2,
        distance: f32,
        edge: usize,
    ) {
        let captured = self.comps[comp].st.ball_captured_flag;
        if captured == 0 {
            let center = self.comps[comp].st.field_circle.center;
            let set_z = self.comps[comp].st.collision_ball_set_z;
            let soft = self.comps[comp].st.soft_hit_sound_id;
            {
                let c = &mut self.comps[comp];
                c.st.ball_captured_flag = 1;
                c.st.captured_ball = Some(ball_idx);
                c.st.threshold = 1_000_000_000.0;
            }
            {
                let b = &mut self.balls[ball_idx];
                b.collision_comp = Some(comp);
                b.position.x = center.x;
                b.position.y = center.y;
                b.collision_disabled_flag = true;
                self.comps[comp].st.original_ball_z = b.position.z;
                b.position.z = set_z;
            }
            if self.tilt_lock_flag != 0 {
                self.kickout_restart_timer(comp, 0.1);
            } else {
                self.play_sound(soft);
                self.control_handler(codes::CONTROL_COLLISION, comp);
            }
        } else {
            self.not_again(ball_idx, edge);
            let b = &mut self.balls[ball_idx];
            b.position.x = next_position.x;
            b.position.y = next_position.y;
            b.ray_max_distance -= distance;
        }
    }

    pub(crate) fn kickout_restart_timer(&mut self, comp: usize, mut value: f32) {
        if self.comps[comp].st.ball_captured_flag != 0 {
            if value < 0.0 {
                value = self.comps[comp].st.kickout_timer_time1;
            }
            let t = self
                .timers
                .set(value, TimerCallback::KickoutTimer(comp), self.time_ticks);
            self.comps[comp].st.kickout_timer = t;
        }
    }

    /// `TKickout::TimerExpired`.
    pub(crate) fn kickout_timer_expired(&mut self, comp: usize) {
        if self.comps[comp].st.ball_captured_flag != 0 {
            self.comps[comp].st.ball_captured_flag = 0;
            let t2 = self.comps[comp].st.kickout_timer_time2;
            let t = self
                .timers
                .set(t2, TimerCallback::KickoutResetTimer(comp), self.time_ticks);
            self.comps[comp].st.kickout_timer = t;
            let captured = self.comps[comp].st.captured_ball.take();
            if let Some(ball_idx) = captured {
                let hard = self.comps[comp].st.hard_hit_sound_id;
                self.play_sound(hard);
                let dir = self.comps[comp].st.ball_throw_direction;
                let angle_mult = self.comps[comp].st.throw_angle_mult;
                let sm1 = self.comps[comp].st.throw_speed_mult1;
                let sm2 = self.comps[comp].st.throw_speed_mult2;
                let orig_z = self.comps[comp].st.original_ball_z;
                self.balls[ball_idx].position.z = orig_z;
                self.throw_ball(ball_idx, dir, angle_mult, sm1, sm2);
                self.comps[comp].active_flag = false;
            }
        } else {
            self.comps[comp].st.kickout_timer = 0;
            self.control_handler(codes::CONTROL_TIMER_EXPIRED, comp);
        }
    }

    /// `THole::Collision`.
    pub(crate) fn hole_collision(
        &mut self,
        comp: usize,
        ball_idx: usize,
        next_position: Vec2,
        direction: Vec2,
    ) {
        let captured = self.comps[comp].st.ball_captured_flag;
        if captured == 0 {
            let center = self.comps[comp].st.hole_circle.center;
            let hard = self.comps[comp].st.hard_hit_sound_id;
            {
                let st = &mut self.comps[comp].st;
                st.ball_captured_second_stage = false;
                st.threshold = 1e9;
                st.ball_captured_flag = 1;
            }
            let capture_time = if self.full_tilt_mode { 0.0 } else { 0.5 };
            {
                let b = &mut self.balls[ball_idx];
                b.collision_comp = Some(comp);
                b.position.x = center.x;
                b.position.y = center.y;
                b.direction_z = 0.0;
                b.collision_disabled_flag = true;
            }
            let t = self.timers.set(
                capture_time,
                TimerCallback::HoleTimer(comp),
                self.time_ticks,
            );
            self.comps[comp].st.hole_timer = t;
            if self.tilt_lock_flag == 0 {
                self.play_sound(hard);
                self.control_handler(codes::CONTROL_BALL_CAPTURED, comp);
            }
        } else {
            self.default_collision(comp, ball_idx, next_position, direction);
        }
    }

    /// `TSink::Collision`.
    pub(crate) fn sink_collision(
        &mut self,
        comp: usize,
        ball_idx: usize,
        next_position: Vec2,
        direction: Vec2,
        distance: f32,
        edge: usize,
    ) {
        // TSink::Collision: tilt forwards to the drain; otherwise the ball
        // is disabled with the sink sound. (Sinks install no edges in this
        // table, so this path is currently unreachable — ported for
        // parity.)
        let _ = (next_position, direction, distance, edge);
        if self.tilt_lock_flag != 0 {
            let drain = self.drain;
            let vec = Vec2::default();
            self.drain_collision(drain, ball_idx, vec, vec, 0.0, usize::MAX);
        } else {
            self.disable_ball(ball_idx);
            let s4 = self.comps[comp].st.sound_index4;
            self.play_sound(s4);
            self.control_handler(codes::CONTROL_COLLISION, comp);
        }
    }

    /// `TSink::TimerExpired`: re-arm at 0.5s while the sink area is
    /// occupied, otherwise spawn a ball at the sink and throw it.
    pub(crate) fn sink_timer_expired(&mut self, comp: usize) {
        let (pos, margin) = {
            let st = &self.comps[comp].st;
            (st.sink_ball_position, self.collision_comp_offset * 2.0)
        };
        let occupied = self.balls.iter().any(|b| {
            b.active_flag
                && b.position.x >= pos.x - margin
                && b.position.x <= pos.x + margin
                && b.position.y >= pos.y - margin
                && b.position.y <= pos.y + margin
        });
        if occupied {
            self.timers
                .set(0.5, TimerCallback::SinkTimer(comp), self.time_ticks);
            return;
        }
        let ball_idx = self.add_ball(pos);
        self.balls[ball_idx].collision_disabled_flag = true;
        let (dir, angle, sm1, sm2, s3) = {
            let st = &self.comps[comp].st;
            (
                st.sink_throw_direction,
                st.sink_throw_angle_mult,
                st.sink_throw_speed_mult1,
                st.sink_throw_speed_mult2,
                st.sound_index3,
            )
        };
        self.throw_ball(ball_idx, dir, angle, sm1, sm2);
        if s3 > 0 {
            self.play_sound(s3);
        }
    }

    /// `TFlagSpinner::Collision`.
    pub(crate) fn flag_spinner_collision(
        &mut self,
        comp: usize,
        ball_idx: usize,
        next_position: Vec2,
        distance: f32,
        edge: usize,
    ) {
        {
            let b = &mut self.balls[ball_idx];
            b.position.x = next_position.x;
            b.position.y = next_position.y;
            b.ray_max_distance -= distance;
            self.not_again(ball_idx, edge);
        }
        let prev = self.comps[comp].st.prev_collider_edge;
        let spin = if prev != Some(edge) { 1 } else { -1 };
        let ball_speed = self.balls[ball_idx].speed;
        let (min_speed, max_speed) = {
            let st = &self.comps[comp].st;
            (st.spinner_min_speed, st.spinner_max_speed)
        };
        let mut speed = if ball_speed == 0.0 {
            min_speed
        } else {
            ball_speed * 20.0
        };
        if speed < min_speed {
            speed = min_speed;
        }
        if speed > max_speed {
            speed = max_speed;
        }
        let st = &mut self.comps[comp].st;
        st.spin_direction = spin;
        st.spinner_speed = speed;
        self.spinner_next_frame(comp);
    }

    /// `TFlagSpinner::NextFrame`.
    pub(crate) fn spinner_next_frame(&mut self, comp: usize) {
        let bmp_count = self.comps[comp].sprite_count;
        {
            let st = &mut self.comps[comp].st;
            st.bmp_index += st.spin_direction;
            if st.bmp_index >= bmp_count as i32 {
                st.bmp_index = 0;
            } else if st.bmp_index < 0 {
                st.bmp_index = bmp_count as i32 - 1;
            }
        }
        if self.tilt_lock_flag == 0 {
            self.control_handler(codes::CONTROL_COLLISION, comp);
            let soft = self.comps[comp].st.soft_hit_sound_id;
            if soft > 0 {
                self.play_sound(soft);
            }
            if self.comps[comp].st.bmp_index == 0 {
                self.control_handler(codes::CONTROL_SPINNER_LOOP_RESET, comp);
            }
        }
        let speed = self.comps[comp].st.spinner_speed;
        let dec = self.comps[comp].st.spinner_speed_decrement;
        let new_speed = speed * dec;
        let min_speed = self.comps[comp].st.spinner_min_speed;
        let st = &mut self.comps[comp].st;
        st.spinner_speed = new_speed;
        if new_speed >= min_speed {
            let t = self.timers.set(
                1.0 / new_speed,
                TimerCallback::SpinnerSpin(comp),
                self.time_ticks,
            );
            st.spinner_timer = t;
        }
    }

    /// `TDemo::Collision` (inactive in P1 scenarios; edges never fire).
    pub(crate) fn demo_collision(
        &mut self,
        comp: usize,
        ball_idx: usize,
        next_position: Vec2,
        distance: f32,
        edge: usize,
    ) {
        self.not_again(ball_idx, edge);
        {
            let b = &mut self.balls[ball_idx];
            b.position.x = next_position.x;
            b.position.y = next_position.y;
            b.ray_max_distance -= distance;
        }
        let wall_value = self.edges[edge].wall_value;
        match wall_value {
            1400 => {
                let (lt, lf) = {
                    let st = &self.comps[comp].st;
                    (st.demo_flip_left_timer, st.demo_flip_left_flag)
                };
                if lt == 0 && lf == 0 {
                    let (t1, t2) = {
                        let st = &self.comps[comp].st;
                        (st.demo_flip_timer_time1, st.demo_flip_timer_time2)
                    };
                    let rnd = self.rng.rand_float_f32();
                    let time = t1 + t2 - rnd * (t2 + t2);
                    let t =
                        self.timers
                            .set(time, TimerCallback::DemoFlipLeft(comp), self.time_ticks);
                    self.comps[comp].st.demo_flip_left_timer = t;
                }
            }
            1401 => self.demo_flip_left(comp),
            1402 => {
                let (rt, rf) = {
                    let st = &self.comps[comp].st;
                    (st.demo_flip_right_timer, st.demo_flip_right_flag)
                };
                if rt == 0 && rf == 0 {
                    let (t1, t2) = {
                        let st = &self.comps[comp].st;
                        (st.demo_flip_timer_time1, st.demo_flip_timer_time2)
                    };
                    let rnd = self.rng.rand_float_f32();
                    let time = t1 + t2 - rnd * (t2 + t2);
                    let t =
                        self.timers
                            .set(time, TimerCallback::DemoFlipRight(comp), self.time_ticks);
                    self.comps[comp].st.demo_flip_right_timer = t;
                }
            }
            1403 => self.demo_flip_right(comp),
            1404 => {
                let pf = self.comps[comp].st.demo_plunger_flag;
                if pf == 0 {
                    self.table_message(codes::PLUNGER_INPUT_PRESSED, 0.0);
                    let rnd = self.rng.rand_float_f32();
                    let time = rnd + 2.0;
                    let t = self.timers.set(
                        time,
                        TimerCallback::DemoPlungerRelease(comp),
                        self.time_ticks,
                    );
                    self.comps[comp].st.demo_plunger_flag = t;
                }
            }
            _ => {}
        }
    }

    pub(crate) fn demo_flip_left(&mut self, comp: usize) {
        if self.comps[comp].st.demo_flip_left_flag == 0 {
            if self.comps[comp].st.demo_flip_left_timer != 0 {
                self.timers
                    .kill_id(self.comps[comp].st.demo_flip_left_timer);
                self.comps[comp].st.demo_flip_left_timer = 0;
            }
            self.table_message(codes::LEFT_FLIPPER_INPUT_PRESSED, self.time_next);
            self.comps[comp].st.demo_flip_left_flag = 1;
            let (t1, t2) = {
                let st = &self.comps[comp].st;
                (st.demo_unflip_timer_time1, st.demo_unflip_timer_time2)
            };
            let rnd = self.rng.rand_float_f32();
            let time = t1 + t2 - rnd * (t2 + t2);
            let t = self
                .timers
                .set(time, TimerCallback::DemoUnFlipLeft(comp), self.time_ticks);
            let _ = t;
        }
    }

    pub(crate) fn demo_flip_right(&mut self, comp: usize) {
        if self.comps[comp].st.demo_flip_right_flag == 0 {
            if self.comps[comp].st.demo_flip_right_timer != 0 {
                self.timers
                    .kill_id(self.comps[comp].st.demo_flip_right_timer);
                self.comps[comp].st.demo_flip_right_timer = 0;
            }
            self.table_message(codes::RIGHT_FLIPPER_INPUT_PRESSED, self.time_next);
            self.comps[comp].st.demo_flip_right_flag = 1;
            let (t1, t2) = {
                let st = &self.comps[comp].st;
                (st.demo_unflip_timer_time1, st.demo_unflip_timer_time2)
            };
            let rnd = self.rng.rand_float_f32();
            let time = t1 + t2 - rnd * (t2 + t2);
            let t = self
                .timers
                .set(time, TimerCallback::DemoUnFlipRight(comp), self.time_ticks);
            let _ = t;
        }
    }

    pub(crate) fn demo_unflip_left(&mut self, comp: usize) {
        if self.comps[comp].st.demo_flip_left_flag != 0 {
            self.table_message(codes::LEFT_FLIPPER_INPUT_RELEASED, self.time_next);
        }
        self.comps[comp].st.demo_flip_left_flag = 0;
    }

    pub(crate) fn demo_unflip_right(&mut self, comp: usize) {
        if self.comps[comp].st.demo_flip_right_flag != 0 {
            self.table_message(codes::RIGHT_FLIPPER_INPUT_RELEASED, self.time_next);
        }
        self.comps[comp].st.demo_flip_right_flag = 0;
    }

    /// `TBall::not_again`.
    pub(crate) fn not_again(&mut self, ball_idx: usize, edge: usize) {
        let ball = &mut self.balls[ball_idx];
        if ball.edge_collision_count < 16 {
            ball.collisions[ball.edge_collision_count] = edge;
            ball.edge_collision_count += 1;
        } else {
            for i in 0..8 {
                ball.collisions[i] = ball.collisions[i + 8];
            }
            ball.collisions[8] = edge;
            ball.edge_collision_count = 9;
        }
        ball.edge_collision_reset_flag = true;
    }

    /// `TFlipper::GetFlipperStepAngle`.
    pub(crate) fn flipper_step_angle(&self, comp: usize, dt: f32) -> (i32, f32) {
        let EdgeKind::Flipper(fe) = &self.edges[self.comps[comp].edges[0]].kind else {
            unreachable!()
        };
        if self.comps[comp].message_field == 0 {
            return (0, 0.0);
        }
        let delta_angle = if fe.flipper_flag == codes::TFLIPPER_NULL {
            0.0
        } else {
            let delta = fe.move_speed * dt;
            if delta.abs() > fe.angle_remainder {
                fe.angle_dst - fe.current_angle
            } else {
                delta
            }
        };
        let mut step = (fe.distance_div * delta_angle * fe.inv_t1_radius)
            .ceil()
            .abs();
        if step > 3.0 {
            step = 3.0;
        }
        if step >= 2.0 {
            return (step as i32, delta_angle / step);
        }
        (1, delta_angle)
    }

    /// `TFlipper::FlipperCollision`.
    pub(crate) fn flipper_collision(&mut self, comp: usize, delta_angle: f32) {
        if self.comps[comp].message_field == 0 {
            return;
        }
        let edge = self.comps[comp].edges[0];
        let (group, y_max, y_min, x_max, x_min) = {
            let EdgeKind::Flipper(fe) = &self.edges[edge].kind else {
                unreachable!()
            };
            let e = &self.edges[edge];
            (e.collision_group, fe.y_max, fe.y_min, fe.x_max, fe.x_min)
        };
        let mut collision_flag = false;
        let n = self.balls.len();
        for ball_idx in 0..n {
            let b = &self.balls[ball_idx];
            if (group as i32 & b.collision_mask) != 0
                && y_max >= b.position.y
                && y_min <= b.position.y
                && x_max >= b.position.x
                && x_min <= b.position.x
            {
                {
                    let EdgeKind::Flipper(fe) = &mut self.edges[edge].kind else {
                        unreachable!()
                    };
                    if fe.control_point_dirty_flag {
                        flipper_set_control_points(fe, fe.current_angle);
                    }
                }
                let mut ray = Ray {
                    collision_mask: b.collision_mask,
                    origin: Vec2::new(b.position.x, b.position.y),
                    min_distance: 0.002,
                    ..Ray::default()
                };
                let rot_origin = {
                    let EdgeKind::Flipper(fe) = &self.edges[edge].kind else {
                        unreachable!()
                    };
                    fe.rot_origin
                };
                // maths::SinCos(-deltaAngle, ...): double-precision.
                let (sin, cos) = crate::maths::sin_cos(-delta_angle);
                let mut ball_pos_rot = ray.origin;
                rotate_pt(&mut ball_pos_rot, sin, cos, rot_origin);
                ray.direction =
                    Vec2::new(ball_pos_rot.x - ray.origin.x, ball_pos_rot.y - ray.origin.y);
                ray.max_distance = normalize_2d(&mut ray.direction);
                let mut ray_dst = Ray::default();
                let distance = {
                    let EdgeKind::Flipper(fe) = &mut self.edges[edge].kind else {
                        unreachable!()
                    };
                    distance_to_flipper(fe, &ray, &mut ray_dst)
                };
                if distance < 1e9 {
                    {
                        let EdgeKind::Flipper(fe) = &mut self.edges[edge].kind else {
                            unreachable!()
                        };
                        fe.next_ball_position = ray.origin;
                        fe.collision_direction = ray_dst.direction;
                    }
                    self.flipper_edge_collision(edge, ball_idx, distance);
                    collision_flag = true;
                }
            }
        }

        let EdgeKind::Flipper(fe) = &mut self.edges[edge].kind else {
            unreachable!()
        };
        if collision_flag {
            let angle_advance = delta_angle / (fe.move_speed.abs() * 5.0);
            fe.current_angle -= angle_advance;
            fe.angle_remainder += angle_advance.abs();
        } else {
            fe.current_angle += delta_angle;
            fe.angle_remainder -= delta_angle.abs();
        }
        if fe.angle_remainder <= 0.0001 {
            fe.current_angle = fe.angle_dst;
            fe.flipper_flag = codes::TFLIPPER_NULL;
            self.comps[comp].message_field = 0;
        }
        fe.control_point_dirty_flag = true;
    }
}

/// `maths::magnitudeSq` for the stuck checks; fused like the reference.
fn magnitude_sq(v: Vec2) -> f32 {
    v.x.mul_add(v.x, v.y * v.y)
}

/// `maths::cross` for two 2D vectors (fused like the reference build).
fn cross_z_f(a: Vec2, b: Vec2) -> f32 {
    crate::maths::cross_z(a, b)
}

/// `maths::ray_intersect_line` (full port, includes RayIntersect output).
pub fn ray_intersect_line(ray: &Ray, line: &mut FullLine) -> f32 {
    let v1 = Vec2::new(ray.origin.x - line.origin.x, ray.origin.y - line.origin.y);
    let v2 = line.direction;
    let v3 = Vec2::new(-ray.direction.y, ray.direction.x);

    let v2_dot_v3 = dot_product(v2, v3);
    if v2_dot_v3 < 0.0 {
        let distance = cross_z_f(v2, v1) / v2_dot_v3;
        if distance >= -ray.min_distance && distance <= ray.max_distance {
            // `A*B + C` fuses in the reference build.
            line.ray_intersect.x = distance.mul_add(ray.direction.x, ray.origin.x);
            line.ray_intersect.y = distance.mul_add(ray.direction.y, ray.origin.y);
            let test_point = if line.direction.x != 0.0 {
                line.ray_intersect.x
            } else {
                line.ray_intersect.y
            };
            if test_point >= line.min_coord && test_point <= line.max_coord {
                return distance;
            }
        }
    }
    1_000_000_000.0
}

/// `maths::distance_to_flipper`.
pub fn distance_to_flipper(fe: &mut FlipperEdge, ray1: &Ray, ray2: &mut Ray) -> f32 {
    let mut distance = 1_000_000_000.0f32;
    let mut distance_type = -1i32;

    let mut new_distance = ray_intersect_line(ray1, &mut fe.line_a);
    if new_distance < distance {
        distance = new_distance;
        distance_type = 0; // lineA
    }
    new_distance = ray_intersect_circle(ray1, &fe.circlebase);
    if new_distance < distance {
        distance = new_distance;
        distance_type = 2; // circlebase
    }
    new_distance = ray_intersect_circle(ray1, &fe.circle_t1);
    if new_distance < distance {
        distance = new_distance;
        distance_type = 3; // circleT1
    }
    new_distance = ray_intersect_line(ray1, &mut fe.line_b);
    if new_distance < distance {
        distance = new_distance;
        distance_type = 1; // lineB
    }

    match distance_type {
        0 => {
            ray2.direction = fe.line_a.perpendicular_c;
            ray2.origin = fe.line_a.ray_intersect;
        }
        1 => {
            ray2.direction = fe.line_b.perpendicular_c;
            ray2.origin = fe.line_b.ray_intersect;
        }
        2 | 3 => {
            ray2.origin.x = distance.mul_add(ray1.direction.x, ray1.origin.x);
            ray2.origin.y = distance.mul_add(ray1.direction.y, ray1.origin.y);
            let center = if distance_type == 2 {
                fe.circlebase.center
            } else {
                fe.circle_t1.center
            };
            ray2.direction = Vec2::new(ray2.origin.x - center.x, ray2.origin.y - center.y);
            normalize_2d(&mut ray2.direction);
        }
        _ => {}
    }

    distance
}
