// SPDX-License-Identifier: MIT
//! WASM shell stub for the web build.
//!
//! P0 only proves the wasm-bindgen + web-sys crate compiles for
//! `wasm32-unknown-unknown` and exports an `init` entry point. P4 wires the
//! canvas presentation, input and Web Audio here.

use wasm_bindgen::prelude::*;

/// Handle to the running game shell. P1+ owns the real core state here.
#[wasm_bindgen]
pub struct Game {
    width: u32,
    height: u32,
}

#[wasm_bindgen]
impl Game {
    /// Canvas size the shell was initialized with.
    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// Advance one fixed simulation step (stub; P1 wires `space-cadet-core`).
    pub fn frame(&mut self) {}
}

/// Initialize the shell with a canvas size and return the game handle.
#[wasm_bindgen]
pub fn init(width: u32, height: u32) -> Game {
    if let Some(window) = web_sys::window() {
        web_sys::console::log_1(&format!("space-cadet shell init {width}x{height}").into());
        let _ = window; // P4: locate the canvas, attach input listeners.
    }
    Game { width, height }
}
