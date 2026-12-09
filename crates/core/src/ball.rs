// SPDX-License-Identifier: MIT
//! Ball state and motion.
//!
//! P1 ports `TBall` from the reference (`ball.cpp`): position, velocity and
//! the edge-collision integration loop.

use crate::maths::Vec2;

/// Placeholder ball state.
pub struct Ball {
    pub position: Vec2,
    pub velocity: Vec2,
}
