// SPDX-License-Identifier: MIT
//! Vector maths and edge geometry, ported from the reference `maths.cpp`.
//!
//! Everything is `f32`, mirroring the reference's `float` math, so results
//! stay reproducible across native and wasm builds. Operation order follows
//! the reference source exactly — float arithmetic is not associative, and
//! the table dump compares values bit-for-bit via `%.9g` text.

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

/// 3D vector, `f32` like the reference (`vector3`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }
}

/// Line segment geometry, ported from `maths::line_init` (`line_type`).
///
/// Only the fields the table dump and later collision code need are kept:
/// origin/end points, normalized direction, clockwise perpendicular and the
/// min/max coordinate range (over X, or Y for vertical lines).
#[derive(Debug, Clone, Copy, Default)]
pub struct LineType {
    pub origin: Vec2,
    pub end: Vec2,
    pub direction: Vec2,
    /// Clockwise perpendicular to the direction vector.
    pub perpendicular_c: Vec2,
    pub min_coord: f32,
    pub max_coord: f32,
}

/// Normalizes `vec` in place; returns the original magnitude.
///
/// Port of `maths::normalize_2d`: a zero vector is left untouched. The
/// reference binary is compiled with the platform default `-ffp-contract=on`,
/// so `x*x + y*y` is a fused multiply-add there; `mul_add` reproduces the
/// same single-rounding result (verified against the reference dump).
pub fn normalize_2d(vec: &mut Vec2) -> f32 {
    let mag = vec.x.mul_add(vec.x, vec.y * vec.y).sqrt();
    if mag != 0.0 {
        vec.x /= mag;
        vec.y /= mag;
    }
    mag
}

/// Port of `maths::line_init`.
pub fn line_init(line: &mut LineType, x0: f32, y0: f32, x1: f32, y1: f32) {
    line.origin = Vec2::new(x0, y0);
    line.end = Vec2::new(x1, y1);
    line.direction = Vec2::new(x1 - x0, y1 - y0);
    normalize_2d(&mut line.direction);

    // Clockwise perpendicular to the line direction vector
    line.perpendicular_c = Vec2::new(line.direction.y, -line.direction.x);

    let mut line_start = x0;
    let mut line_end = x1;
    if line.direction.x.abs() < 0.000_000_001 {
        line.direction.x = 0.0;
        line_start = y0;
        line_end = y1;
    }

    line.min_coord = line_start.min(line_end);
    line.max_coord = line_start.max(line_end);
}

/// Dot product of two 2D vectors (`maths::DotProduct`); FMA-contracted like
/// the reference build (see [`normalize_2d`]).
pub fn dot_product(a: Vec2, b: Vec2) -> f32 {
    a.x.mul_add(b.x, a.y * b.y)
}

/// Z component of the cross product of two 2D vectors (`maths::cross` with
/// the reference's implicit vector2 -> vector3 zero-z promotion); expressed
/// as a fused multiply-subtract like the reference build.
pub fn cross_z(a: Vec2, b: Vec2) -> f32 {
    a.x.mul_add(b.y, -(b.x * a.y))
}

/// Squared distance between two points (`maths::Distance_Squared`);
/// FMA-contracted like the reference build (see [`normalize_2d`]).
pub fn distance_squared(a: Vec2, b: Vec2) -> f32 {
    let dx = a.x - b.x;
    let dy = a.y - b.y;
    dy.mul_add(dy, dx * dx)
}

/// Distance between two points (`maths::Distance`).
pub fn distance(a: Vec2, b: Vec2) -> f32 {
    distance_squared(a, b).sqrt()
}

/// `maths::SinCos`: the reference calls the double-precision `sin`/`cos`
/// and narrows to float, so Rust must compute in `f64` too (f32 libm
/// differs by 1 ulp at some angles, which shifts flipper control points).
pub fn sin_cos(angle: f32) -> (f32, f32) {
    let a = f64::from(angle);
    (f64::sin(a) as f32, f64::cos(a) as f32)
}

/// Ramp plane corner points, ported from `ramp_plane_type` field order
/// (`V1`, `V2`, `V3`, then the gravity angles and Z values; only the corners
/// are needed for edge construction).
#[derive(Debug, Clone, Copy)]
pub struct RampPlaneCorner {
    pub v1: Vec2,
    pub v2: Vec2,
    pub v3: Vec2,
}

/// Wall endpoints as stored in the float attribute arrays (`wall_point_type`).
#[derive(Debug, Clone, Copy)]
pub struct WallPoints {
    pub pt0: Vec2,
    pub pt1: Vec2,
}

/// Port of `maths::find_closest_edge`: of all plane corner edges, finds the
/// one closest to `wall` and writes its endpoints to `line_end`/`line_start`.
pub fn find_closest_edge(
    planes: &[RampPlaneCorner],
    wall: &WallPoints,
    line_end: &mut Vec2,
    line_start: &mut Vec2,
) {
    let mut best = 1_000_000_000.0_f32;
    let corners = |plane: &RampPlaneCorner| [plane.v1, plane.v2, plane.v3];
    for plane in planes {
        let pts = corners(plane);
        let order = [pts[0], pts[1], pts[2], pts[0]];
        for pt in 0..3 {
            let point1 = order[pt];
            let point2 = order[pt + 1];
            let new_distance = distance(wall.pt0, point1) + distance(wall.pt1, point2);
            if new_distance < best {
                best = new_distance;
                *line_end = point1;
                *line_start = point2;
            }
        }
    }
}
