//! The building shown at the cursor while a structure is being placed: `InGameUI::m_placeIcon`.
//!
//! The reference makes a drawable of the template (`placeBuildAvailable`: no state particles,
//! the owner's indicator colour, the template's `PlacementViewAngle`), gives it the opacity
//! `ObjectPlacementOpacity` of the global data, and each frame (`handleBuildPlacements`) puts it
//! at the cursor (at the anchor while the angle is being dragged) turned to the placement angle,
//! tinted red with `Drawable::colorTint(IllegalBuildColor)` where the place is not legal. For a
//! line build there is one such drawable at each tile of the line.
//!
//! Golden tests: none (client drawing); the unit tests below and
//! `crates/zh_app/tests/retail_human_skirmish.rs`.

use zh_common::math::Coord3D;
use zh_common::random_value::PrngState;
use zh_common::types::{Real, UnsignedShort};
use zh_logic::object::model_bones::draw_specs;
use zh_logic::rules::model_state::ModelConditionFlags;
use zh_logic::sim::SimContext;

use crate::model_assets::ModelAssets;
use crate::model_draw::{AnimInfo, ModelDraw, RenderEnv, RenderKind};
use crate::model_scene::{draw_posed, pose_model, root_transform, ObjectDraw};
use crate::tint_envelope::tint_object_draw;

/// `IllegalBuildColor`: added to the lights of the ghost where the place is not legal.
pub const ILLEGAL_BUILD_COLOR: [f32; 3] = [1.0, 0.0, 0.0];

/// The place icon has no animation to play: the pose is the model's rest pose.
struct NoAnimations;

impl RenderEnv for NoAnimations {
    fn render_kind(&mut self, _: &str) -> RenderKind {
        RenderKind::Hlod
    }
    fn anim(&mut self, _: &str) -> Option<AnimInfo> {
        None
    }
}

/// One place icon.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ghost {
    /// `ThingTemplate::getTemplateID`.
    pub template_id: UnsignedShort,
    pub position: Coord3D,
    /// `Drawable::getOrientation`.
    pub angle: Real,
    /// The place is not legal: the ghost is tinted red.
    pub illegal: bool,
    /// The owner's colour (`setIndicatorColor`), `0xRRGGBB` or `0`.
    pub house_color: i32,
}

/// The `shader::*` bits of a ghost's polygons: textured as they were, source alpha over one
/// minus source alpha, no depth written, no alpha test (the opacity is the vertex alpha).
fn translucent(bits: u32) -> u32 {
    const DEPTH_WRITE: u32 = 1 << 3;
    const DST_MASK: u32 = 7 << 5;
    const SRC_MASK: u32 = 3 << 14;
    const ALPHA_TEST: u32 = 1 << 18;
    (bits & !(DEPTH_WRITE | DST_MASK | SRC_MASK | ALPHA_TEST)) | (5 << 5) | (2 << 14)
}

/// The triangles of the ghost: the models of the template's draw modules in their default state,
/// at the ghost's place and angle, with `opacity` and the tint.
pub fn ghost_draws(
    sim: &SimContext,
    assets: &mut ModelAssets,
    ghost: &Ghost,
    opacity: Real,
) -> Vec<ObjectDraw> {
    let Some(template) = sim
        .rules
        .thing_factory
        .find_by_template_id_final(ghost.template_id)
    else {
        return Vec::new();
    };
    let scale = template.get_asset_scale();
    let root = root_transform(
        [ghost.position.x, ghost.position.y, ghost.position.z],
        ghost.angle,
    );
    let mut out = Vec::new();
    let mut rng = PrngState::new();
    for (_, spec) in draw_specs(&sim.rules, template) {
        // A new drawable is in the state of no model conditions.
        let mut module = ModelDraw::new();
        module.replace_model_condition_state(
            spec,
            &ModelConditionFlags::default(),
            &mut NoAnimations,
            &mut rng,
            0,
        );
        let Some(cur) = module.state.cur() else {
            continue;
        };
        let name = &spec.state(cur).model_name;
        if name.is_empty() {
            continue;
        }
        let Some(pose) = pose_model(assets, &name.to_ascii_lowercase(), None, &root, scale, &[])
        else {
            continue;
        };
        let mut draw = draw_posed(assets, &pose, scale, ghost.house_color);
        for mesh in &mut draw.meshes {
            for v in &mut mesh.vertices {
                v.color[3] *= opacity;
            }
            for g in &mut mesh.groups {
                g.shader = translucent(g.shader);
            }
        }
        if ghost.illegal {
            tint_object_draw(&mut draw, ILLEGAL_BUILD_COLOR);
        }
        if !draw.meshes.is_empty() {
            out.push(draw);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh_prep::shader;

    #[test]
    fn a_ghost_blends_by_source_alpha_and_writes_no_depth() {
        // An opaque, depth writing, alpha tested, textured shader.
        let bits = (1 << 3) | (1 << 16) | (1 << 18) | 3;
        let t = translucent(bits);
        assert_eq!(shader::src_blend(t), 2);
        assert_eq!(shader::dst_blend(t), 5);
        assert!(!shader::depth_write(t) && !shader::alpha_test(t));
        // What the shader had besides the blend stays.
        assert!(shader::texturing(t));
        assert_eq!(shader::depth_compare(t), shader::depth_compare(bits));
    }
}
