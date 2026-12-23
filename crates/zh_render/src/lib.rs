//! `zh_render`: the offscreen renderer of R2 (`docs/CLIENT_ARCHITECTURE_PLAN.md`).
//!
//! It draws the terrain mesh of `zh_client_core::terrain_mesh` with its tile atlas and blend layer,
//! and plain coloured boxes for objects, into an offscreen texture (no window, no surface) and
//! returns the pixels or a PNG. Rendering is presentation only and is not part of the lockstep
//! simulation, so floating point is used freely here.
//!
//! `wgpu` is approved for this crate only (`docs/OPEN_DECISIONS.md` item 12). When no GPU adapter
//! exists (CI's Linux runner), [`Renderer::new`] returns `None` and callers skip.

pub mod atlas;
pub mod deflate;
mod exec;
mod gpu;
pub mod font;
pub mod overlay;
pub mod frame;
pub mod particles;
pub mod png;
pub mod present;
mod renderer;
pub mod texture;
mod view;

pub use atlas::{build_atlas, procedural_class_image, Image, ATLAS_SCALE};
pub use exec::block_on;
pub use font::{FontId, FontLibrary, TextFormat, TextStyle, TEXT_ATLAS_ID};
pub use frame::{box_instances, frame_extras};
pub use overlay::{OverlayQuad, OverlayTexture, DYNAMIC_TEXTURE_BASE};
pub use present::{Presenter, SurfaceRenderer};
pub use renderer::{
    texture_key, Blend, BoxInstance, Extras, DEFAULT_SHADOW_COLOR, Renderer, Scene, ShroudImage, TextureKey,
};
pub use view::{
    d3d9_pixel_centers, default_tactical_camera, default_view_camera, view_projection, ViewDefaults,
};
