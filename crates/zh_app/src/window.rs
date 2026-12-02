//! The window path: a `winit` event loop, a `wgpu` surface, and real keyboard and mouse feeding the
//! same input chain as the offscreen modes (`--window`).
//!
//! This code is compiled but has not been run: opening a window is the owner's step
//! (`AGENTS.md` section 3, rule 5). It does what the offscreen loop does, once per redraw:
//! the device events of the window go to [`App::input`], [`App::tick`] runs a client frame of the
//! time since the last one, [`crate::render::draw`] draws the frame offscreen at the window's
//! physical size, and [`zh_render::Presenter`] puts the pixels on the surface. The window asks for
//! the next redraw as soon as one is done, so the client and the renderer run as fast as the
//! display allows while the pacer holds the logic at 30 a second.
//!
//! Left out: the cursor image, fullscreen and the window's options, a pause when the window loses
//! focus, text input, and drawing straight into the surface.

use std::sync::Arc;
use std::time::Instant;

use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::PhysicalKey;
use winit::window::{Window, WindowId};
use zh_render::{Presenter, Renderer};

use crate::app::{App, Logic};
use crate::input_chain::InputEvent;
use crate::keys::key_code;
use crate::render;

/// The window's size when it opens, in logical pixels.
pub const WINDOW_SIZE: (f64, f64) = (1280.0, 720.0);

/// Whether the game stops after `frame_limit` logic frames (a replay has an end).
struct Handler<'a, L: Logic> {
    app: &'a mut App<L>,
    renderer: Renderer,
    window: Option<Arc<Window>>,
    presenter: Option<Presenter>,
    last: Instant,
    cursor: PhysicalPosition<f64>,
    frame_limit: Option<u32>,
    error: Option<String>,
}

impl<L: Logic> Handler<'_, L> {
    fn cursor_px(&self) -> (i32, i32) {
        (self.cursor.x as i32, self.cursor.y as i32)
    }

    fn redraw(&mut self, event_loop: &ActiveEventLoop) {
        let (Some(window), Some(presenter)) = (&self.window, self.presenter.as_mut()) else {
            return;
        };
        let now = Instant::now();
        // A stall (a drag of the window, a long load) is capped so the logic does not run away.
        let dt = now.duration_since(self.last).as_secs_f32().min(0.25);
        self.last = now;
        if let Err(e) = self.app.tick(dt) {
            self.error = Some(e);
            event_loop.exit();
            return;
        }
        if self
            .frame_limit
            .is_some_and(|n| self.app.logic.frame() >= n)
        {
            event_loop.exit();
            return;
        }
        let (w, h) = presenter.size();
        match render::draw(self.app, &self.renderer, w, h) {
            Ok(pixels) => {
                presenter.present(&pixels, w, h);
            }
            Err(e) => {
                self.error = Some(e);
                event_loop.exit();
                return;
            }
        }
        window.request_redraw();
    }
}

impl<L: Logic> ApplicationHandler for Handler<'_, L> {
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
        let Some(presenter) = Presenter::new(window.clone(), size.width, size.height) else {
            self.error = Some("no GPU adapter can draw on the window".into());
            event_loop.exit();
            return;
        };
        self.app.edge_scroll = true;
        self.app.resize(size.width as i32, size.height as i32);
        self.presenter = Some(presenter);
        window.request_redraw();
        self.window = Some(window);
        self.last = Instant::now();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(p) = self.presenter.as_mut() {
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
pub fn run<L: Logic>(app: &mut App<L>, frame_limit: Option<u32>) -> Result<(), String> {
    let renderer = Renderer::new().ok_or("no GPU adapter")?;
    let event_loop = EventLoop::new().map_err(|e| format!("no event loop: {e}"))?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut handler = Handler {
        app,
        renderer,
        window: None,
        presenter: None,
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
