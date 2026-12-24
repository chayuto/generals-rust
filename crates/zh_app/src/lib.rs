//! `zh_app`: the game loop that joins the pieces (U4-U6 of `docs/CLIENT_ARCHITECTURE_PLAN.md`).
//!
//! - [`app`]: [`App`], one struct owning the simulation, the live client, the input chain and the
//!   view, and the frame loop in the reference's order (`GameEngine::update`).
//! - [`pacer`]: the frame pacer: the logic at 30 a second whatever the client rate.
//! - [`view`]: the tactical view's camera state.
//! - [`host`]: the client's answers to its translators (`InGameUI`, `TheTacticalView`).
//! - [`input_chain`]: devices to raw messages to the translators to commands for the logic.
//! - [`skirmish`] and [`retail`]: starting a game from a map and a setup, or from a replay,
//!   over the installed game's files.
//! - [`movie_ui`]: movies: `Video.ini` names, full screen and radar playback, the intro, skipping.
//! - [`render`]: a frame of the game as pixels, offscreen.
//! - [`window`]: the `winit` event loop and the surface it presents on (`--window`).
//!
//! This crate is presentation and input. It is not part of the lockstep simulation: it reads the
//! simulation by shared reference, and its only way into it is the command list. Floating point
//! is used freely here.

pub mod app;
pub mod campaign;
pub mod campaign_menus;
pub mod bar_host;
pub mod control_bar_ui;
pub mod general_ui;
pub mod end_window_ui;
pub mod popup_ui;
pub mod host;
pub mod input_chain;
pub mod keys;
pub mod lan_menus;
pub mod lan_net;
pub mod map_cache;
pub mod map_preview;
pub mod replay_menu;
pub mod save_menus;
pub mod net_game;
pub mod menu_text;
pub mod message_box;
pub mod options;
pub mod movie_sound;
pub mod movie_ui;
pub mod observer_ui;
pub mod pacer;
pub mod program;
pub mod radar_ui;
pub mod script;
pub mod script_ui;
pub mod render;
pub mod retail;
pub mod saves;
pub mod selection_ui;
pub mod shell;
pub mod shell_menus;
pub mod skirmish;
pub mod slots;
pub mod sound;
pub mod text_ui;
pub mod view;
pub mod window;
pub mod window_paint;

pub use app::{App, Logic, SessionLogic, TickReport};
pub use input_chain::{InputChain, InputEvent};
pub use pacer::FramePacer;
pub use view::{TacticalView, ViewSettings};
