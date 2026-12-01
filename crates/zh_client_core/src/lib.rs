//! Client side of the port (slice R1 of `docs/CLIENT_ARCHITECTURE_PLAN.md`): the
//! parts of `Drawable` and `W3DModelDraw` that are plain computation.
//!
//! - [`model_state`]: which condition state a draw module is in
//!   (`W3DModelDraw::findBestInfo`, `setModelState`, transition states).
//! - [`pose`]: the bone matrices of a hierarchy at an animation frame
//!   (`HTreeClass::Anim_Update`).
//! - [`drawable`]: one drawable per object, with no rendering.
//!
//! Nothing here writes to the simulation. No packet: device code, golden tests in
//! `tests/golden_model_state.rs` and `tests/golden_model_pose.rs`.

pub mod drawable;
pub mod model_draw;
pub mod model_state;
pub mod pose;
