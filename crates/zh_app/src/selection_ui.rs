//! The 2D feedback of selection, as quads for the renderer's overlay: the health bar over a
//! selected or moused-over object, and the drag-select box.
//!
//! The reference has no circle under selected units in Zero Hour: selection shows as the health
//! bar (`Drawable::drawHealthBar`, from `Drawable::drawIconUI` through `computeHealthRegion`) and,
//! while dragging, the box `W3DInGameUI::drawSelectionRegion` (width 2, `0x9933FF33`). Both are in
//! `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Source/GameClient/Drawable.cpp` and
//! `vendor/GeneralsX/GeneralsMD/Code/GameEngineDevice/Source/W3DDevice/GameClient/W3DInGameUI.cpp`.
//! The health box's size and place come from `Object::getHealthBoxPosition` and
//! `getHealthBoxDimensions` (`GameLogic/Object/Object.cpp`, the branch without
//! `CALC_HEALTHBAR_FROM_HITPOINTS`).

use zh_common::math::{Coord3D, IRegion2D};
use zh_common::types::{ObjectId, Real};
use zh_logic::rules::disabled_types::DisabledType;
use zh_logic::rules::kind_of::KindOfType;
use zh_logic::rules::object_status_types::ObjectStatusType;
use zh_logic::sim::{prelude::*, SimContext};
use zh_render::OverlayQuad;

use zh_client_core::placement_ghost::Ghost;

use crate::host::UiState;
use crate::view::TacticalView;

/// The drag box colour, `0xAARRGGBB`.
const DRAG_COLOR: u32 = 0x9933_FF33;

fn argb(c: u32) -> [f32; 4] {
    let ch = |shift: u32| ((c >> shift) & 0xff) as f32 / 255.0;
    [ch(16), ch(8), ch(0), ch(24)]
}

fn rgb255(r: f32, g: f32, b: f32) -> [f32; 4] {
    // `GameMakeColor` truncates each channel to a byte.
    let q = |v: f32| (v.clamp(0.0, 255.0) as u32) as f32 / 255.0;
    [q(r), q(g), q(b), 1.0]
}

/// The bar's colour and outline for a health ratio (`Drawable::drawHealthBar`): green to red, or
/// blue to cyan while under construction or disabled.
pub fn health_colors(
    ratio: Real,
    blue: bool,
    damaged: Real,
    really_damaged: Real,
) -> ([f32; 4], [f32; 4]) {
    if blue {
        return (
            rgb255(0.0, ratio * 255.0, 255.0),
            rgb255(0.0, ratio * 128.0, 128.0),
        );
    }
    let (mut red, mut green);
    if ratio >= 0.5 {
        red = 1.0 - ((ratio - 0.5) / 0.5);
        green = 1.0;
    } else {
        red = 1.0;
        green = 1.0 - ((0.5 - ratio) / 0.5);
    }
    let (out_red, out_green) = (red * 0.5, green * 0.5);
    // The model's damage state tints the bar: really damaged leans red, undamaged leans green.
    if ratio <= really_damaged {
        red = (1.0 + red) * 0.5;
        green *= 0.5;
    } else if ratio > damaged {
        green = (1.0 + green) * 0.5;
        red *= 0.5;
    }
    (
        rgb255(255.0 * red, 255.0 * green, 0.0),
        rgb255(255.0 * out_red, 255.0 * out_green, 0.0),
    )
}

/// The health bar of object `id` for a view, or `None` when the reference draws none
/// (`computeHealthRegion` and `drawHealthBar`).
pub fn health_bar(
    sim: &SimContext,
    view: &TacticalView,
    id: ObjectId,
    zoom: Real,
) -> Option<Vec<OverlayQuad>> {
    let world = &sim.world;
    let slot = world.objects.slot_by_id(id)?;
    let rec = world.objects.get(slot)?;
    let template = rec.thing.get_template(&sim.rules.thing_factory);
    if template.is_kind_of(KindOfType::IgnoredInGui) != 0
        || template.is_kind_of(KindOfType::ForceAttackable) != 0
    {
        return None;
    }
    // `getHealthBoxPosition`: over the top of the geometry, plus the object's offset.
    let p = rec.thing.get_position();
    let top = Coord3D::new(
        p.x + rec.health_box_offset.x,
        p.y + rec.health_box_offset.y,
        p.z + rec.geometry.get_max_height_above_position() + 10.0 + rec.health_box_offset.z,
    );
    let (cx, cy) = view.world_to_screen(top)?;
    // `getHealthBoxDimensions`: twice the footprint, at least 20 and at most 300 wide.
    let size =
        (rec.geometry.get_major_radius() + rec.geometry.get_minor_radius()).clamp(20.0, 150.0);
    let width = (size * 2.0).max(20.0) / zoom;
    let height = 3.0;
    let (x, y) = (cx as f32 - width * 0.45, cy as f32 - height * 0.5);
    let health = sim.object_health_ratio(slot);
    if sim.object_max_health(slot) == 0.0 || health <= 0.0 {
        return None;
    }
    let mask = &rec.disabled_mask;
    let disabled = (0..zh_logic::rules::disabled_types::DISABLED_COUNT as i32)
        .any(|i| i != DisabledType::Held.as_i32() && mask.test(i) != 0);
    let blue = rec
        .status
        .test(ObjectStatusType::UnderConstruction.as_i32())
        != 0
        || disabled;
    let g = &sim.rules.global_data;
    let (fill, outline) = health_colors(
        health,
        blue,
        g.unit_damaged_thresh,
        g.unit_really_damaged_thresh,
    );
    let mut quads = OverlayQuad::open(x, y, width, height, 1.0, outline).to_vec();
    quads.push(OverlayQuad::fill(
        x + 1.0,
        y + 1.0,
        (width - 2.0) * health,
        height - 2.0,
        fill,
    ));
    Some(quads)
}

/// The drag-select box (`drawSelectionRegion`).
pub fn drag_box(region: &IRegion2D) -> [OverlayQuad; 4] {
    OverlayQuad::open(
        region.lo.x as f32,
        region.lo.y as f32,
        (region.hi.x - region.lo.x) as f32,
        (region.hi.y - region.lo.y) as f32,
        2.0,
        argb(DRAG_COLOR),
    )
}

/// All the selection feedback of a frame: the health bar of each selected object and of the one
/// under the cursor, then the drag box.
pub fn selection_overlay(sim: &SimContext, ui: &UiState, view: &TacticalView) -> Vec<OverlayQuad> {
    let zoom = view.zoom().max(0.01);
    let mut ids: Vec<ObjectId> = ui.selected.clone();
    if let Some(h) = ui.hovered {
        if !ids.contains(&h) {
            ids.push(h);
        }
    }
    let mut quads = Vec::new();
    for id in ids {
        if let Some(bar) = health_bar(sim, view, id, zoom) {
            quads.extend(bar);
        }
    }
    if let Some(region) = &ui.drag_region {
        quads.extend(drag_box(region));
    }
    quads
}

/// The place icons of a pending placement (`InGameUI::handleBuildPlacements`): the building at
/// the cursor, or at the anchor while the angle is dragged, turned to the placement angle and
/// red where `isLocationLegalToBuild` refuses it; for a line build one at each tile of the line
/// from the anchor to the drag's end (`buildTiledLocations`).
pub fn placement_ghosts(
    sim: &SimContext,
    ui: &UiState,
    view: &TacticalView,
    mouse: zh_common::math::ICoord2D,
) -> Vec<Ghost> {
    use zh_client_core::place_xlat::PlaceHost;
    use zh_client_core::select_xlat::SelectionHost;
    let Some(pending) = ui.pending_build else {
        return Vec::new();
    };
    let (mut ui_copy, mut view_copy) = (ui.clone(), view.clone());
    let mut host = crate::host::AppHost {
        sim: Some(sim),
        ui: &mut ui_copy,
        view: &mut view_copy,
        time_ms: 0,
        edge_scroll: false,
        base_over_update_fps_ratio: 1.0,
        in_replay: false,
    };
    let Some(build) = host.place_pending_build() else {
        return Vec::new();
    };
    let Some(template) = sim
        .rules
        .thing_factory
        .find_by_template_id_final(pending.template_id as zh_common::types::UnsignedShort)
    else {
        return Vec::new();
    };
    let angle = host.place_angle();
    let anchor = ui.place_start;
    let Some(at) = host.view_screen_to_terrain(anchor.unwrap_or(mouse)) else {
        return Vec::new();
    };
    let legal = host.place_is_location_legal(pending.source, build, at, angle)
        == zh_logic::player::build_assistant::LegalBuildCode::Ok;
    let house_color = sim
        .world
        .objects
        .slot_by_id(pending.source)
        .and_then(|s| sim.world.objects.get(s))
        .and_then(|o| sim.player_of_team(o.team_id))
        .map_or(0, |p| p.color);
    let ghost = |position: Coord3D, illegal: bool| Ghost {
        template_id: pending.template_id as zh_common::types::UnsignedShort,
        position,
        angle,
        illegal,
        house_color,
    };
    let mut out = vec![ghost(at, !legal)];
    if let (true, Some(start)) = (build.is_line_build, anchor) {
        let end = ui.place_end;
        if let (Some(a), Some(b)) = (
            host.view_screen_to_terrain(start),
            host.view_screen_to_terrain(end),
        ) {
            let extent = sim
                .terrain
                .terrain_logic()
                .map_or_else(Default::default, |t| t.maximum_pathfind_extent());
            let size = template.get_template_geometry_info().get_major_radius() * 2.0;
            let tiles = zh_logic::player::build_assistant::build_tiled_locations(
                sim,
                zh_logic::arena::ThingTemplateId(pending.template_id as u32),
                angle,
                &a,
                &b,
                size,
                sim.rules.global_data.max_line_build_objects,
                sim.world.objects.slot_by_id(pending.source),
                &extent,
            );
            out = tiles
                .into_iter()
                .enumerate()
                .map(|(i, p)| ghost(p, i == 0 && !legal))
                .collect();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_healthy_bar_is_green_and_a_dying_one_is_red() {
        let (full, _) = health_colors(1.0, false, 0.5, 0.1);
        let (low, _) = health_colors(0.05, false, 0.5, 0.1);
        assert!(full[1] > full[0], "green over red when healthy: {full:?}");
        assert!(low[0] > low[1], "red over green when dying: {low:?}");
    }

    #[test]
    fn a_disabled_or_building_bar_is_blue_to_cyan() {
        let (fill, outline) = health_colors(0.5, true, 0.5, 0.1);
        assert_eq!(fill[2], 1.0);
        assert!(fill[0] == 0.0 && outline[0] == 0.0);
        assert!((fill[1] - 127.0 / 255.0).abs() < 1e-6);
    }

    #[test]
    fn the_drag_box_is_the_reference_green() {
        let region = IRegion2D {
            lo: zh_common::math::ICoord2D { x: 10, y: 20 },
            hi: zh_common::math::ICoord2D { x: 110, y: 90 },
        };
        let edges = drag_box(&region);
        assert_eq!(edges[0].rect, [10.0, 20.0, 110.0, 22.0]);
        assert!((edges[0].color[3] - 0.6).abs() < 0.01);
        assert_eq!(edges[0].color[1], 1.0);
    }
}
