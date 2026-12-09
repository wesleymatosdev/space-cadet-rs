// SPDX-License-Identifier: MIT
//! Fixed-seed, machine-independent test RNG, port of
//! `tools/reference/patches/test_rand.h`.
//!
//! The stock reference consumes unseeded host-libc `rand()` in gameplay
//! paths (`RandFloat()` in `pch.h` and four raw `rand()` sites in
//! `TLightGroup.cpp`), which the test instrumentation replaces with this
//! generator: the classic ANSI C suggested standard LCG. The simulation must
//! call it exactly where the reference calls `rand()` — see
//! tools/reference/TRACE_SCHEMA.md ("Determinism notes").
//!
//! - state: unsigned 32-bit
//! - step: `state = state * 1103515245 + 12345` (mod 2^32)
//! - output: `(state >> 16) & 0x7fff`, range `[0, 32767]`
//! - default seed `1`

/// Maximum value returned by [`TestRng::rand`] (`test_rand::kRandMax`).
pub const RAND_MAX: u32 = 32767;

/// The fixed-seed LCG (`test_rand` namespace in the reference patches).
#[derive(Debug, Clone)]
pub struct TestRng {
    state: u32,
}

impl TestRng {
    /// `test_rand::Seed` — seeds the state verbatim (the scenario runner
    /// passes the documented default `1` when no seed is given).
    pub fn new(seed: u32) -> Self {
        Self { state: seed }
    }

    /// `test_rand::Rand` — advances the LCG and returns `(state >> 16) &
    /// 0x7fff`.
    pub fn rand(&mut self) -> u32 {
        self.state = self.state.wrapping_mul(1103515245).wrapping_add(12345);
        (self.state >> 16) & 0x7fff
    }

    /// `RandFloat()` from the patched `pch.h`:
    /// `Rand() / (double)kRandMax`, consumed as `float` by callers. The
    /// division happens in `f64` in the reference; callers convert to `f32`
    /// where the C++ variable is `float`, and keep `f64` where the C++
    /// expression propagates `double` (e.g. `TLightGroup` animation
    /// timings). We expose both:
    /// [`rand_float_f32`](Self::rand_float_f32) and
    /// [`rand_float_f64`](Self::rand_float_f64).
    pub fn rand_float_f64(&mut self) -> f64 {
        f64::from(self.rand()) / f64::from(RAND_MAX)
    }

    /// `RandFloat()` immediately narrowed to `float` (`float rnd =
    /// RandFloat();` call sites such as `TBall::throw_ball`).
    pub fn rand_float_f32(&mut self) -> f32 {
        self.rand_float_f64() as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_sequence_matches_reference_lcg() {
        let mut rng = TestRng::new(1);
        // state=1: 1*1103515245+12345 = 1103527590; >>16 & 0x7fff = 16838
        assert_eq!(rng.rand(), 16838);
        // 1103527590*1103515245+12345 mod 2^32 = 2824752490... check chain
        let r2 = rng.rand();
        let state = 1103527590u32.wrapping_mul(1103515245).wrapping_add(12345);
        assert_eq!(r2, (state >> 16) & 0x7fff);
    }

    #[test]
    fn seed_zero_is_verbatim() {
        // test_rand::Seed(0) seeds the LCG state with 0; the first output
        // is then 12345 >> 16 & 0x7fff = 0.
        let mut rng = TestRng::new(0);
        assert_eq!(rng.rand(), 0);
    }

    #[test]
    fn rand_float_in_unit_interval() {
        let mut rng = TestRng::new(1);
        for _ in 0..100 {
            let v = rng.rand_float_f32();
            assert!((0.0..=1.0).contains(&v));
        }
    }
}
