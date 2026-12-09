// SPDX-License-Identifier: MIT
//! Vector maths and edge geometry for the simulation.
//!
//! P1 fills this in with the port of `maths.cpp` (vector ops, ray/edge
//! intersection). Everything here is `f32`, matching the reference's float
//! math, so results stay reproducible across native and wasm builds.

/// 2D vector, `f32` like the reference.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}
