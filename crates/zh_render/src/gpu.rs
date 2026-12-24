//! Opening the GPU: which adapter the renderer draws on, offscreen or for a window.
//!
//! macOS has one backend (Metal) and wgpu's own choice is right. Windows builds have Direct3D 12
//! and Vulkan, and Linux builds have Vulkan. There the adapters are ranked: a real GPU before a
//! software one (WARP, llvmpipe), Direct3D 12 before Vulkan, and a discrete GPU before an
//! integrated one. `WGPU_BACKEND` (`dx12`, `vulkan`) names the backend instead.

use crate::exec::block_on;

/// Whether this build has a graphics backend at all: `Instance::new` panics without one.
pub(crate) const HAS_BACKEND: bool = cfg!(any(
    target_vendor = "apple",
    target_os = "windows",
    target_os = "linux"
));

/// An open device and what it runs on.
pub(crate) struct Gpu {
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    /// The adapter's name and backend, for logs.
    pub name: String,
}

/// How good an adapter is; the smallest wins.
fn rank(kind: wgpu::DeviceType, backend: wgpu::Backend) -> (u8, u8, u8) {
    use wgpu::DeviceType as T;
    let software = (kind == T::Cpu) as u8;
    let backend = match backend {
        wgpu::Backend::Metal => 0,
        wgpu::Backend::Dx12 => 1,
        wgpu::Backend::Vulkan => 2,
        _ => 3,
    };
    let kind = match kind {
        T::DiscreteGpu => 0,
        T::IntegratedGpu => 1,
        T::VirtualGpu => 2,
        T::Other => 3,
        T::Cpu => 4,
    };
    // A discrete GPU on Vulkan alone beats an integrated one on Direct3D 12.
    (software, kind, backend)
}

/// The instance the adapters come from.
pub(crate) fn instance() -> Option<wgpu::Instance> {
    HAS_BACKEND.then(|| {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = desc.backends.with_env();
        wgpu::Instance::new(desc)
    })
}

/// The best adapter that can draw on `surface` (any, when there is none), opened.
pub(crate) fn open(instance: &wgpu::Instance, surface: Option<&wgpu::Surface<'_>>) -> Option<Gpu> {
    let adapter = if cfg!(target_vendor = "apple") {
        block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: surface,
            apply_limit_buckets: false,
        }))
        .ok()?
    } else {
        block_on(instance.enumerate_adapters(wgpu::Backends::all()))
            .into_iter()
            .filter(|a| surface.is_none_or(|s| a.is_surface_supported(s)))
            .min_by_key(|a| {
                let i = a.get_info();
                rank(i.device_type, i.backend)
            })?
    };
    let info = adapter.get_info();
    let (device, queue) =
        block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()?;
    Some(Gpu {
        adapter,
        device,
        queue,
        name: format!("{} ({:?})", info.name, info.backend),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use wgpu::{Backend as B, DeviceType as T};

    #[test]
    fn a_real_gpu_beats_software_and_direct3d_beats_vulkan() {
        let mut offered = [
            (T::Cpu, B::Dx12),
            (T::IntegratedGpu, B::Dx12),
            (T::DiscreteGpu, B::Vulkan),
            (T::DiscreteGpu, B::Dx12),
        ];
        offered.sort_by_key(|&(t, b)| rank(t, b));
        assert_eq!(
            offered,
            [
                (T::DiscreteGpu, B::Dx12),
                (T::DiscreteGpu, B::Vulkan),
                (T::IntegratedGpu, B::Dx12),
                (T::Cpu, B::Dx12),
            ]
        );
    }
}
