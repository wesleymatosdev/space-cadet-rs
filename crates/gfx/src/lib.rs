// SPDX-License-Identifier: MIT
//! Graphics for the Space Cadet port: DAT bitmap/group decoding, palettes,
//! the z-ordered blit list and the software RGBA renderer, plus `FONT.DAT`
//! text rendering.
//!
//! P4 implements these behind the boundary below. The shells (native or web)
//! only ever need to present the finished RGBA framebuffer, so rendering
//! stays deterministic and platform-independent.

#![forbid(unsafe_code)]

/// Receives a finished RGBA framebuffer (4 bytes per pixel, row-major,
/// top-left origin) each frame.
///
/// The software renderer lands in P4 and produces the pixels; the apps hand
/// an implementation of this trait to the presentation layer to blit the
/// frame onto a window (softbuffer) or a canvas (wasm).
pub trait FramebufferSink {
    /// Present one frame. `pixels.len()` must be `width * height * 4`.
    fn present(&mut self, width: u32, height: u32, pixels: &[u8]);
}
