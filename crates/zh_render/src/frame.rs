//! The renderer's view of a [`FrameLayers`] (`zh_client_core::frame_scene`): the same scene data
//! for the replay example and the game window, turned into the renderer's inputs.

use zh_client_core::frame_scene::FrameLayers;

use crate::{BoxInstance, Extras, ShroudImage};

/// The boxes of the objects that have no model.
pub fn box_instances(layers: &FrameLayers) -> Vec<BoxInstance> {
    layers
        .boxes
        .iter()
        .map(|b| BoxInstance {
            center: b.center,
            size: b.size,
            yaw: b.yaw,
            color: b.color,
        })
        .collect()
}

/// The shroud, the fog light and the particles of a frame, borrowed from its layers.
pub fn frame_extras(layers: &FrameLayers) -> Extras<'_> {
    Extras {
        shroud: layers.shroud.as_ref().map(|s| ShroudImage {
            width: s.width,
            height: s.height,
            rgba: &s.rgba,
            offset: s.offset,
            scale: s.scale,
        }),
        fog_light: layers.fog_light,
        particles: &layers.batches,
        overlay: &[],
        overlay_textures: &[],
        shadow_volumes: &layers.shadow_volumes,
        shadow_color: crate::DEFAULT_SHADOW_COLOR,
        light_map: layers.terrain_noise.light_map.as_deref(),
        cloud_map: layers.terrain_noise.cloud.as_deref(),
        cloud_offset: layers.terrain_noise.cloud_offset,
        shoreline: &layers.shoreline,
        water_min_opacity: layers.water_min_opacity,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zh_client_core::frame_scene::{FrameBox, ShroudFrame};

    #[test]
    fn extras_borrow_the_layers() {
        let layers = FrameLayers {
            boxes: vec![FrameBox {
                center: [1.0, 2.0, 3.0],
                size: [4.0, 5.0, 6.0],
                yaw: 0.5,
                color: [0.1, 0.2, 0.3],
            }],
            shroud: Some(ShroudFrame {
                width: 2,
                height: 1,
                rgba: vec![0; 8],
                offset: [0.5, 0.5],
                scale: [0.25, 0.25],
            }),
            fog_light: 0.4,
            ..FrameLayers::default()
        };
        let boxes = box_instances(&layers);
        assert_eq!(boxes[0].size, [4.0, 5.0, 6.0]);
        let extras = frame_extras(&layers);
        assert_eq!(extras.fog_light, 0.4);
        assert_eq!(extras.shroud.unwrap().rgba.len(), 8);
    }
}
