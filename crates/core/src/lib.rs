// SPDX-License-Identifier: MIT
//! Deterministic core of the Space Cadet port.
//!
//! This crate holds everything the game *simulates*: DAT data parsing, vector
//! maths and edge collisions, the ball, the table components, the table
//! itself, the rules/mission engine (`control`), scoring and high scores.
//!
//! ## Determinism policy
//!
//! - All simulation math is `f32`, mirroring the reference's `float` math. No
//!   `f64` in simulation paths, no fast-math flags.
//! - No `std::time`: every step is driven by a caller-supplied `dt`, in
//!   milliseconds, like `pb::frame(dtMilliSec)` in the reference.
//! - No I/O: the DAT loader takes bytes, not paths; the shell owns files.
//! - No randomness in simulation (the reference only rolls dice for cosmetic
//!   light animation in `TLightGroup`).
//!
//! P0 ships compiling placeholders only; each module notes what lands there
//! in later phases.
#![forbid(unsafe_code)]

pub mod ball;
pub mod components;
pub mod control;
pub mod dat;
pub mod high_scores;
pub mod maths;
pub mod scoring;
pub mod table;
