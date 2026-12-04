//! Client side of the port (slice R1 of `docs/CLIENT_ARCHITECTURE_PLAN.md`): the
//! parts of `Drawable` and `W3DModelDraw` that are plain computation.
//!
//! - [`model_state`]: which condition state a draw module is in
//!   (`W3DModelDraw::findBestInfo`, `setModelState`, transition states).
//! - [`pose`]: the bone matrices of a hierarchy at an animation frame
//!   (`HTreeClass::Anim_Update`).
//! - [`derived_draw`]: the per-frame state of the tank, truck, supply, dependency
//!   and debris draw modules.
//! - [`model_draw`]: which animation plays and from which frame, per frame.
//! - [`camera`]: the tactical view's camera, frustum and ray picking.
//! - [`drawable`]: one drawable per object, with no rendering.
//! - [`input`] and [`xlat`] (slice U3): the keyboard and mouse as raw messages, and the client's
//!   `MessageStream` translators (`MetaEventTranslator`, `HotKeyTranslator`, `HintSpyTranslator`, ...).
//!
//! Nothing here writes to the simulation. No packet: device code, golden tests in
//! `tests/golden_model_state.rs` and `tests/golden_model_pose.rs`.

pub mod client_update;
pub mod command_xlat;
pub mod gui_command_xlat;
pub mod control_bar;
pub mod control_bar_cmd;
#[cfg(test)]
mod control_bar_tests;
#[cfg(test)]
mod command_xlat_tests;
pub mod derived_draw;
pub mod drawable;
pub mod fx_nuggets;
#[cfg(test)]
mod fx_nuggets_tests;
pub mod frame_scene;
pub mod gadget;
pub mod gadget_list;
pub mod gadget_small;
pub mod in_game_ui;
#[cfg(test)]
mod in_game_ui_tests;
pub mod input;
pub mod live_client;
pub mod placement_ghost;
pub mod live_effects;
pub mod look_at;
#[cfg(test)]
mod gadget_tests;
pub mod house_color;
pub mod meta_tables;
pub mod mesh_prep;
pub mod model_assets;
pub mod model_draw;
pub mod model_scene;
pub mod camera;
pub mod model_state;
pub mod terrain_mesh;
pub mod tint_envelope;
pub mod place_xlat;
pub mod particle_draw;
pub mod particle_sys;
#[cfg(test)]
mod particle_sys_tests;
pub mod pose;
pub mod prof;
pub mod pose_trail;
pub mod radar;
#[cfg(test)]
mod radar_tests;
pub mod roads;
pub mod scorch;
pub mod select_xlat;
pub mod shadow;
pub mod shadow_volume;
pub mod shroud;
pub mod tracer;
pub mod transitions;
pub mod flood_water;
pub mod water;
pub mod window;
pub mod window_functions;
pub mod window_script;
pub mod xlat;
pub mod w3d_emitter;
