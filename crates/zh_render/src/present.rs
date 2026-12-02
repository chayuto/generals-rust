//! Putting a frame on a window's surface (`zh_app --window`).
//!
//! [`Presenter`] owns a `wgpu` surface for any window that provides raw window handles (a `winit`
//! window in an `Arc`), a device of its own, and writes the RGBA pixels of a frame that
//! [`crate::Renderer`] drew offscreen into the surface's texture. That costs a read back and an
//! upload a frame. [`SurfaceRenderer`] is the direct path: the renderer's own device owns the
//! surface and the frame is drawn straight into the surface's texture, with no read back.
//!
//! macOS (Metal) only for now, as the renderer is. This code is compiled but needs a window and a
//! display, so no test here opens one: the byte conversion alone is tested.

use crate::exec::block_on;
use crate::{Extras, Renderer, Scene};

/// Whether a surface format stores blue before red.
fn is_bgra(format: wgpu::TextureFormat) -> bool {
    matches!(
        format,
        wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
    )
}

/// RGBA bytes as the surface stores them: swapped to BGRA when the format asks, and the alpha made
/// opaque.
pub fn to_surface_bytes(rgba: &[u8], bgra: bool) -> Vec<u8> {
    let mut out = rgba.to_vec();
    for px in out.chunks_exact_mut(4) {
        if bgra {
            px.swap(0, 2);
        }
        px[3] = 255;
    }
    out
}

/// A surface on a window, and the device that writes to it.
pub struct Presenter {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    pub adapter_name: String,
}

impl Presenter {
    /// A presenter for `window` at `width` by `height` physical pixels, or `None` when there is no
    /// adapter that can draw on it.
    pub fn new(
        window: impl Into<wgpu::SurfaceTarget<'static>>,
        width: u32,
        height: u32,
    ) -> Option<Presenter> {
        if !cfg!(target_vendor = "apple") {
            return None;
        }
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let surface = instance.create_surface(window).ok()?;
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: Some(&surface),
            apply_limit_buckets: false,
        }))
        .ok()?;
        let adapter_name = adapter.get_info().name;
        let (device, queue) =
            block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()?;
        let mut config = surface.get_default_config(&adapter, width.max(1), height.max(1))?;
        config.usage |= wgpu::TextureUsages::COPY_DST;
        surface.configure(&device, &config);
        Some(Presenter {
            surface,
            device,
            queue,
            config,
            adapter_name,
        })
    }

    /// The surface's size in pixels.
    pub fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    /// Reconfigures the surface for a resized window.
    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
    }

    /// Shows a frame of the surface's size. `false` when the surface had no texture to give (the
    /// window is hidden or was resized): the caller draws the next frame as usual.
    pub fn present(&mut self, rgba: &[u8], width: u32, height: u32) -> bool {
        if (width, height) != self.size() || rgba.len() != (width * height * 4) as usize {
            return false;
        }
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                return false;
            }
            _ => return false,
        };
        let bytes = to_surface_bytes(rgba, is_bgra(self.config.format));
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &frame.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.present(frame);
        true
    }
}

/// The surface format to draw in: an 8 bit format that is not sRGB (the renderer's colours are
/// already the display's, as offscreen pictures are), or the first the surface offers.
pub fn pick_surface_format(offered: &[wgpu::TextureFormat]) -> Option<wgpu::TextureFormat> {
    [
        wgpu::TextureFormat::Bgra8Unorm,
        wgpu::TextureFormat::Rgba8Unorm,
    ]
    .into_iter()
    .find(|f| offered.contains(f))
    .or_else(|| offered.first().copied())
}

/// A renderer that draws straight into a window's surface: one device for both, the pipelines
/// built for the surface's format, and no read back (`zh_app --window`).
///
/// Like [`Presenter`] it is compiled but needs a window and a display, so no test opens one.
pub struct SurfaceRenderer {
    renderer: Renderer,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
}

impl SurfaceRenderer {
    /// A renderer for `window` at `width` by `height` physical pixels, or `None` when no adapter
    /// can draw on it.
    pub fn new(
        window: impl Into<wgpu::SurfaceTarget<'static>>,
        width: u32,
        height: u32,
    ) -> Option<SurfaceRenderer> {
        if !cfg!(target_vendor = "apple") {
            return None;
        }
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let surface = instance.create_surface(window).ok()?;
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: Some(&surface),
            apply_limit_buckets: false,
        }))
        .ok()?;
        let adapter_name = adapter.get_info().name;
        let (device, queue) =
            block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()?;
        let mut config = surface.get_default_config(&adapter, width.max(1), height.max(1))?;
        config.format = pick_surface_format(&surface.get_capabilities(&adapter).formats)?;
        config.usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
        surface.configure(&device, &config);
        let renderer = Renderer::with_device(device, queue, adapter_name, config.format);
        Some(SurfaceRenderer {
            renderer,
            surface,
            config,
        })
    }

    /// The surface's size in pixels.
    pub fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    /// The adapter's name, for logs.
    pub fn adapter_name(&self) -> &str {
        &self.renderer.adapter_name
    }

    /// Reconfigures the surface for a resized window.
    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(self.renderer.device(), &self.config);
    }

    /// Draws `scene` (of the surface's size) into the surface and shows it. `false` when the
    /// surface had no texture to give (the window is hidden or was resized): the caller draws the
    /// next frame as usual.
    pub fn render(&mut self, scene: &Scene, extras: &Extras) -> bool {
        if (scene.width, scene.height) != self.size() {
            return false;
        }
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(self.renderer.device(), &self.config);
                return false;
            }
            _ => return false,
        };
        let view = frame.texture.create_view(&Default::default());
        self.renderer.render_to_view(scene, extras, &view);
        self.renderer.queue().present(frame);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_surface_format_is_plain_8_bit_when_offered() {
        use wgpu::TextureFormat as F;
        assert_eq!(
            pick_surface_format(&[F::Bgra8UnormSrgb, F::Bgra8Unorm, F::Rgba16Float]),
            Some(F::Bgra8Unorm)
        );
        assert_eq!(
            pick_surface_format(&[F::Rgba16Float, F::Bgra8UnormSrgb]),
            Some(F::Rgba16Float)
        );
        assert_eq!(pick_surface_format(&[]), None);
    }

    #[test]
    fn bgra_surfaces_get_blue_first_and_every_pixel_is_opaque() {
        let px = [10u8, 20, 30, 0, 1, 2, 3, 128];
        assert_eq!(
            to_surface_bytes(&px, true),
            vec![30, 20, 10, 255, 3, 2, 1, 255]
        );
        assert_eq!(
            to_surface_bytes(&px, false),
            vec![10, 20, 30, 255, 1, 2, 3, 255]
        );
    }
}
