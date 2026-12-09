// SPDX-License-Identifier: MIT
//! Minimal native shell: opens a window and clears it to a solid color.
//!
//! P0 only proves the winit + softbuffer approach compiles, links and shows a
//! window. P4 replaces this with the real loop that steps `space-cadet-core`
//! and blits its RGBA framebuffer through the same surface.

use std::num::NonZeroU32;
use std::sync::Arc;

use softbuffer::{Context, Surface};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use winit::window::{Window, WindowAttributes, WindowId};

/// Solid clear color (0x00RRGGBB) proving the surface is actually presented.
const CLEAR_COLOR: u32 = 0x00_1E_2A_44;

struct App {
    window: Option<Arc<Window>>,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let window = Arc::new(
            event_loop
                .create_window(WindowAttributes::default())
                .expect("create window"),
        );
        window.request_redraw();
        self.window = Some(window);
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(_) => {
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => {
                if let Some(window) = &self.window {
                    clear_window(window);
                }
            }
            _ => {}
        }
    }
}

/// Fill the window's surface with the clear color. The surface is rebuilt per
/// redraw in P0; P4 keeps it cached alongside the window.
fn clear_window(window: &Window) {
    let size = window.inner_size();
    if size.width == 0 || size.height == 0 {
        return;
    }
    let context = Context::new(window.display_handle().unwrap()).expect("softbuffer context");
    let mut surface =
        Surface::new(&context, window.window_handle().unwrap()).expect("softbuffer surface");
    surface
        .resize(
            NonZeroU32::new(size.width).expect("non-zero width"),
            NonZeroU32::new(size.height).expect("non-zero height"),
        )
        .expect("resize surface");
    let mut buffer = surface.buffer_mut().expect("surface buffer");
    buffer.fill(CLEAR_COLOR);
    buffer.present().expect("present frame");
}

fn main() {
    let event_loop = EventLoop::new().expect("create event loop");
    let mut app = App { window: None };
    event_loop.run_app(&mut app).expect("event loop failed");
}
