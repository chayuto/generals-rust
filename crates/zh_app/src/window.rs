//! The window path: a `winit` event loop, a `wgpu` surface, and real keyboard and mouse feeding the
//! same input chain as the offscreen modes (`--window`).
//!
//! This code is compiled but has not been run: opening a window is the owner's step
//! (`AGENTS.md` section 3, rule 5). It does what the offscreen loop does, once per redraw:
//! the device events of the window go to [`App::input`], [`App::tick`] runs a client frame of the
//! time since the last one, and [`crate::render::with_frame`] builds the frame for the window's
//! physical size and [`zh_render::SurfaceRenderer`] draws it straight into the surface's texture
//! (no read back and no upload; the offscreen path stays for the tests). The window asks for
//! the next redraw as soon as one is done, so the client and the renderer run as fast as the
//! display allows while the pacer holds the logic at 30 a second.
//!
//! Left out: the cursor image, fullscreen and the window's options, a pause when the window loses
//! focus, and text input.

use std::sync::Arc;
use std::time::Instant;

use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::PhysicalKey;
use winit::window::{Window, WindowId};
use zh_render::SurfaceRenderer;

use crate::app::{App, Logic};
use crate::input_chain::InputEvent;
use crate::keys::key_code;
use crate::render;

/// What the window path drives: a game, or the program with its menus.
pub trait Drive {
    /// The window's size changed.
    fn resize(&mut self, width: i32, height: i32);
    /// A device event.
    fn input(&mut self, event: InputEvent);
    /// One client frame of `dt` seconds; `false` when the application should end.
    fn tick(&mut self, dt: f32) -> Result<bool, String>;
    /// The logic frame, for the frame limit of a replay.
    fn frame_number(&self) -> u32;
    /// A frame, built for `width` by `height` pixels and handed to `f`.
    fn frame<R>(
        &mut self,
        width: u32,
        height: u32,
        f: impl FnOnce(&zh_render::Scene, &zh_render::Extras) -> R,
    ) -> Result<R, String>;
    /// Whether the cursor at the edge scrolls the view (a window sets it).
    fn set_edge_scroll(&mut self, _on: bool) {}
    /// A window size the player asked for in the options.
    fn requested_size(&mut self) -> Option<(i32, i32)> {
        None
    }
}

impl<L: Logic> Drive for App<L> {
    fn resize(&mut self, width: i32, height: i32) {
        App::resize(self, width, height)
    }
    fn input(&mut self, event: InputEvent) {
        App::input(self, event)
    }
    fn tick(&mut self, dt: f32) -> Result<bool, String> {
        App::tick(self, dt).map(|_| true)
    }
    fn frame_number(&self) -> u32 {
        self.logic.frame()
    }
    fn frame<R>(
        &mut self,
        width: u32,
        height: u32,
        f: impl FnOnce(&zh_render::Scene, &zh_render::Extras) -> R,
    ) -> Result<R, String> {
        render::with_frame(self, width, height, f)
    }
    fn set_edge_scroll(&mut self, on: bool) {
        self.edge_scroll = on;
    }
}

impl Drive for crate::program::Program<'_> {
    fn resize(&mut self, width: i32, height: i32) {
        crate::program::Program::resize(self, width, height)
    }
    fn input(&mut self, event: InputEvent) {
        crate::program::Program::input(self, event)
    }
    fn tick(&mut self, dt: f32) -> Result<bool, String> {
        crate::program::Program::tick(self, dt)
    }
    fn frame_number(&self) -> u32 {
        0
    }
    fn frame<R>(
        &mut self,
        width: u32,
        height: u32,
        f: impl FnOnce(&zh_render::Scene, &zh_render::Extras) -> R,
    ) -> Result<R, String> {
        crate::program::Program::frame(self, width, height, f)
    }
    fn set_edge_scroll(&mut self, on: bool) {
        crate::program::Program::set_edge_scroll(self, on)
    }
    fn requested_size(&mut self) -> Option<(i32, i32)> {
        self.requested_size.take()
    }
}

/// The window's size when it opens, in logical pixels.
pub const WINDOW_SIZE: (f64, f64) = (1280.0, 720.0);

/// Whether the game stops after `frame_limit` logic frames (a replay has an end).
struct Handler<'a, D: Drive> {
    app: &'a mut D,
    window: Option<Arc<Window>>,
    surface: Option<SurfaceRenderer>,
    last: Instant,
    cursor: PhysicalPosition<f64>,
    frame_limit: Option<u32>,
    error: Option<String>,
}

impl<D: Drive> Handler<'_, D> {
    fn cursor_px(&self) -> (i32, i32) {
        (self.cursor.x as i32, self.cursor.y as i32)
    }

    fn redraw(&mut self, event_loop: &ActiveEventLoop) {
        let (Some(window), Some(surface)) = (&self.window, self.surface.as_mut()) else {
            return;
        };
        let now = Instant::now();
        // A stall (a drag of the window, a long load) is capped so the logic does not run away.
        let dt = now.duration_since(self.last).as_secs_f32().min(0.25);
        self.last = now;
        match self.app.tick(dt) {
            Ok(true) => {}
            Ok(false) => {
                event_loop.exit();
                return;
            }
            Err(e) => {
                self.error = Some(e);
                event_loop.exit();
                return;
            }
        }
        if self
            .frame_limit
            .is_some_and(|n| self.app.frame_number() >= n)
        {
            event_loop.exit();
            return;
        }
        // A resolution the options accepted: the window takes the size.
        if let Some((rw, rh)) = self.app.requested_size() {
            let _ = window.request_inner_size(winit::dpi::PhysicalSize::new(rw as u32, rh as u32));
        }
        let (w, h) = surface.size();
        let _t = zh_client_core::prof::scope("DRAW total");
        if let Err(e) = self.app.frame(w, h, |scene, extras| {
            let _t = zh_client_core::prof::scope("gpu_render");
            surface.render(scene, extras)
        }) {
            self.error = Some(e);
            event_loop.exit();
            return;
        }
        drop(_t);
        if zh_client_core::prof::enabled() {
            static DRAWN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            if DRAWN.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 100 == 99 {
                eprintln!("profile: {}", zh_client_core::prof::take_report());
            }
        }
        window.request_redraw();
    }
}

impl<D: Drive> ApplicationHandler for Handler<'_, D> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attributes = Window::default_attributes()
            .with_title("Generals Zero Hour (Rust)")
            .with_inner_size(LogicalSize::new(WINDOW_SIZE.0, WINDOW_SIZE.1));
        let window = match event_loop.create_window(attributes) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                self.error = Some(format!("no window: {e}"));
                event_loop.exit();
                return;
            }
        };
        let size = window.inner_size();
        let Some(surface) = SurfaceRenderer::new(window.clone(), size.width, size.height) else {
            self.error = Some("no GPU adapter can draw on the window".into());
            event_loop.exit();
            return;
        };
        self.app.set_edge_scroll(true);
        self.app.resize(size.width as i32, size.height as i32);
        self.surface = Some(surface);
        window.request_redraw();
        self.window = Some(window);
        self.last = Instant::now();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(p) = self.surface.as_mut() {
                    p.resize(size.width, size.height);
                }
                self.app.resize(size.width as i32, size.height as i32);
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = position;
                let (x, y) = self.cursor_px();
                self.app.input(InputEvent::MouseMove { x, y });
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let (x, y) = self.cursor_px();
                let down = state == ElementState::Pressed;
                let event = match (button, down) {
                    (MouseButton::Left, true) => InputEvent::LeftDown { x, y },
                    (MouseButton::Left, false) => InputEvent::LeftUp { x, y },
                    (MouseButton::Right, true) => InputEvent::RightDown { x, y },
                    (MouseButton::Right, false) => InputEvent::RightUp { x, y },
                    (MouseButton::Middle, true) => InputEvent::MiddleDown { x, y },
                    (MouseButton::Middle, false) => InputEvent::MiddleUp { x, y },
                    _ => return,
                };
                self.app.input(event);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let notches = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y.round() as i32,
                    MouseScrollDelta::PixelDelta(p) => (p.y / 40.0).round() as i32,
                };
                if notches != 0 {
                    let (x, y) = self.cursor_px();
                    self.app.input(InputEvent::Wheel { x, y, notches });
                }
            }
            WindowEvent::KeyboardInput { event, .. } if !event.repeat => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    if let Some(key) = key_code(code) {
                        self.app.input(if event.state == ElementState::Pressed {
                            InputEvent::KeyDown(key)
                        } else {
                            InputEvent::KeyUp(key)
                        });
                    }
                }
            }
            WindowEvent::RedrawRequested => self.redraw(event_loop),
            _ => {}
        }
    }
}

/// Opens a window and runs the game in it until it is closed (or `frame_limit` logic frames have
/// run). Needs a display and a GPU: the caller is a person at the machine.
pub fn run<D: Drive>(app: &mut D, frame_limit: Option<u32>) -> Result<(), String> {
    let event_loop = EventLoop::new().map_err(|e| format!("no event loop: {e}"))?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut handler = Handler {
        app,
        window: None,
        surface: None,
        last: Instant::now(),
        cursor: PhysicalPosition::new(0.0, 0.0),
        frame_limit,
        error: None,
    };
    event_loop
        .run_app(&mut handler)
        .map_err(|e| format!("the event loop failed: {e}"))?;
    handler.error.map_or(Ok(()), Err)
}
