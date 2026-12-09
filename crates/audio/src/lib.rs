// SPDX-License-Identifier: MIT
//! Audio for the Space Cadet port: WAV decode/playback and the MIDI music
//! player, both behind a backend trait. Native and web backends live in the
//! apps; this crate stays portable and I/O-free.
//!
//! P4 implements the decode/synth; the trait below is the boundary.

#![forbid(unsafe_code)]

/// A decoded PCM clip (16-bit, like the reference's WAV assets).
pub struct AudioClip {
    pub sample_rate: u32,
    pub samples: Vec<i16>,
}

/// Playback backend for decoded sound effects and MIDI music.
///
/// Implementations live in the apps (native audio API on macOS, Web Audio in
/// the wasm shell). The music player/synth for `PINBALL.MID` lands in P4.
pub trait AudioBackend {
    /// Start playing `clip` (fire-and-forget; overlapping playback policy is
    /// the caller's, mirroring the reference's wavemix channels later on).
    fn play(&mut self, clip: &AudioClip);

    /// Stop all currently playing sounds and music.
    fn stop_all(&mut self);
}
