//! The map preview of the skirmish and LAN game options: the picture beside each map
//! (`Maps\<name>\<name>.tga`) drawn into the map window at the map's aspect, with black bars
//! where the window is wider or taller, and the start spot buttons put on it where the map's
//! `Player_N_Start` waypoints are.
//!
//! References: `positionStartSpots` and `positionStartSpotControls`
//! (`GUICallbacks/Menus/SkirmishGameOptionsMenu.cpp`), `findDrawPositions` and
//! `getMapPreviewImage` (`GameClient/MapUtil.cpp`) and `W3DDrawMapPreview`
//! (`W3DDevice/GameClient/GUI/GUICallbacks/W3DControlBar.cpp`), under `vendor/GeneralsX/`.
//! Tests: `tests/retail_skirmish.rs`.
//!
//! The thin frame round the window is drawn too ([`skinny_border`], `drawSkinnyBorder`).
//!
//! The skirmish's preview also marks the map's tech buildings (the `TecBuilding` image) and
//! supply sources (`Cash`) over the picture ([`marker_positions`], `positionAdditionalImages`);
//! the map scan finds them from the kind flags of the objects' templates
//! (`crate::map_cache::preview_markers`). The LAN options menu never calls
//! `positionAdditionalImages`, so it shows none.
//!
//! The `UnknownMap` image stands in for a picture that is missing, and fills the window when no
//! map is chosen.
//!
//! The tooltip over a marker is [`marker_tooltip`] (`MapSelectorTooltip`).

use zh_client_core::window::WindowManager;

use crate::map_cache::MapInfo;
use crate::shell_menus::Host;

/// `MAX_SLOTS`.
const SLOTS: usize = 8;

/// What a map window shows: the map whose picture is drawn and its extent.
#[derive(Debug, Clone, PartialEq)]
pub struct PreviewView {
    /// The name of the window (the id may be reused once the window is gone).
    pub window: String,
    /// The map's file name without the extension: `Maps\<map>\<map>.tga` is its picture.
    pub map: String,
    /// `m_extent.hi`: the map's size in world units.
    pub extent: (f32, f32),
    /// `TheSupplyAndTechImageLocations.m_techPosList`: the top left corner of each tech building
    /// marker (`SUPPLY_TECH_SIZE` square), relative to the window.
    pub tech: Vec<(i32, i32)>,
    /// `m_supplyPosList`, the same for the supply source markers.
    pub supply: Vec<(i32, i32)>,
    /// The window shows no map at all (`positionStartSpots` with no map data): the `UnknownMap`
    /// image fills it, with the thin frame, and nothing else is drawn.
    pub no_map: bool,
}

/// `SUPPLY_TECH_SIZE`: the edge of a marker in pixels.
pub const SUPPLY_TECH_SIZE: i32 = 15;

/// `MapSelectorTooltip`: the label of the tooltip of the marker the mouse is over, if any. The
/// markers are `SUPPLY_TECH_SIZE` squares at `view`'s offsets from `window` (the window's screen
/// position); the edges are exclusive, tech buildings are tried first, and the first supply
/// marker hit wins.
pub fn marker_tooltip(
    view: &PreviewView,
    window: (i32, i32),
    mouse: (i32, i32),
) -> Option<&'static str> {
    let over = |&(mx, my): &(i32, i32)| {
        mouse.0 > window.0 + mx
            && mouse.0 < window.0 + mx + SUPPLY_TECH_SIZE
            && mouse.1 > window.1 + my
            && mouse.1 < window.1 + my + SUPPLY_TECH_SIZE
    };
    if view.tech.iter().any(over) {
        Some("TOOLTIP:TechBuilding")
    } else if view.supply.iter().any(over) {
        Some("TOOLTIP:SupplyDock")
    } else {
        None
    }
}

/// `positionAdditionalImages`: where the tech and supply markers go in a window of `size`
/// showing `map`, as the top left corners relative to the window. The reference builds each list
/// with `push_front`, so the lists come out in the reverse of the map's order, and that is the
/// order they are drawn in.
pub fn marker_positions(
    map: &MapInfo,
    size: (i32, i32),
) -> (Vec<(i32, i32)>, Vec<(i32, i32)>) {
    let (ul, lr) = find_draw_positions((0, 0), size, map.extent);
    let (small_w, small_h) = ((lr.0 - ul.0) as f32, (lr.1 - ul.1) as f32);
    let place = |&(px, py): &(f32, f32)| {
        let fx = px / map.extent.0;
        let fy = py / map.extent.1;
        (
            (fx * small_w - (SUPPLY_TECH_SIZE / 2) as f32 + ul.0 as f32) as i32,
            ((1.0 - fy) * small_h - (SUPPLY_TECH_SIZE / 2) as f32 + ul.1 as f32) as i32,
        )
    };
    (
        map.tech.iter().rev().map(place).collect(),
        map.supply.iter().rev().map(place).collect(),
    )
}

/// `findDrawPositions`: the corners of the picture, fitted to the map's aspect in a window of
/// `width` by `height` whose corner is at `start`.
pub fn find_draw_positions(
    start: (i32, i32),
    (width, height): (i32, i32),
    extent: (f32, f32),
) -> ((i32, i32), (i32, i32)) {
    let (w, h) = (width as f32, height as f32);
    let ratio_width = extent.0 / w;
    let ratio_height = extent.1 / h;
    let (ul, lr);
    if ratio_width >= ratio_height {
        let (rx, ry) = (extent.0 / ratio_width, extent.1 / ratio_width);
        let uly = ((h - ry) / 2.0) as i32;
        ul = (0, uly);
        lr = (rx as i32, height - uly);
    } else {
        let (rx, ry) = (extent.0 / ratio_height, extent.1 / ratio_height);
        let ulx = ((w - rx) / 2.0) as i32;
        ul = (ulx, 0);
        lr = (width - ulx, ry as i32);
    }
    (
        (ul.0 + start.0, ul.1 + start.1),
        (lr.0 + start.0, lr.1 + start.1),
    )
}

/// `positionStartSpots`: the map window of `prefix` (`SkirmishGameOptionsMenu.wnd`,
/// `LanGameOptionsMenu.wnd`) shows `map`'s picture, and the start spot buttons go where the map's
/// start waypoints are. With no map the picture goes and the buttons are hidden.
pub fn position_start_spots(
    h: &mut Host,
    mgr: &mut WindowManager,
    prefix: &str,
    map: Option<&MapInfo>,
) {
    let Some(window) = h.find(mgr, &format!("{prefix}:MapWindow")) else {
        return;
    };
    let buttons: Vec<_> = (0..SLOTS)
        .map(|i| h.find(mgr, &format!("{prefix}:ButtonMapStartPosition{i}")))
        .collect();
    let window_name = mgr.window(window).name.clone();
    h.data.previews.retain(|_, v| v.window != window_name);
    let usable = map.filter(|m| m.extent.0 > 0.0 && m.extent.1 > 0.0);
    let Some(map) = usable else {
        h.data.previews.insert(
            window,
            PreviewView {
                window: window_name,
                map: String::new(),
                extent: (0.0, 0.0),
                tech: Vec::new(),
                supply: Vec::new(),
                no_map: true,
            },
        );
        for b in buttons.into_iter().flatten() {
            mgr.win_hide(b, true);
        }
        return;
    };
    let size = mgr.window(window).size;
    // Only the skirmish screen calls `positionAdditionalImages`.
    let (tech, supply) = if prefix.starts_with("Skirmish") {
        marker_positions(map, size)
    } else {
        (Vec::new(), Vec::new())
    };
    h.data.previews.insert(
        window,
        PreviewView {
            window: window_name,
            map: map.name.clone(),
            extent: map.extent,
            tech,
            supply,
            no_map: false,
        },
    );
    let (ul, lr) = find_draw_positions((0, 0), size, map.extent);
    let (small_w, small_h) = ((lr.0 - ul.0) as f32, (lr.1 - ul.1) as f32);
    let shown = if map.is_multiplayer {
        (map.num_players.max(0) as usize).min(map.spots.len())
    } else {
        0
    };
    for (i, button) in buttons.iter().enumerate() {
        let Some(&b) = button.as_ref() else {
            continue;
        };
        if i >= shown {
            mgr.win_hide(b, true);
            continue;
        }
        // `positionStartSpotControls`: the spot's place on the picture, the button centred on it.
        let (gx, gy) = mgr.window(b).size;
        let (px, py) = map.spots[i];
        let fx = px / map.extent.0;
        let fy = py / map.extent.1;
        let mut x = (fx * small_w - gx as f32 / 2.0 + ul.0 as f32) as i32;
        let mut y = ((1.0 - fy) * small_h - gy as f32 / 2.0 + ul.1 as f32) as i32;
        // A button that would sit on an earlier one moves beside or below it.
        for earlier in buttons[..i].iter().flatten() {
            let (tx, ty) = mgr.window(*earlier).region.0;
            if x > tx && x < tx + gx && y > ty && y < ty + gy {
                let closer_right = tx + gx - x;
                let closer_bottom = ty + gy - y;
                if closer_right < closer_bottom {
                    x = tx + gx + 1;
                } else if closer_bottom < closer_right {
                    y = ty + gy + 1;
                } else {
                    x = tx + gx + 1;
                    y = ty + gy + 1;
                }
            }
        }
        mgr.win_set_position(b, x, y);
        mgr.win_hide(b, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(extent: (f32, f32), tech: &[(f32, f32)], supply: &[(f32, f32)]) -> MapInfo {
        MapInfo {
            name: "Synthetic".into(),
            display_name: "Synthetic".into(),
            num_players: 2,
            is_multiplayer: true,
            name_tag: String::new(),
            extent,
            spots: Vec::new(),
            tech: tech.to_vec(),
            supply: supply.to_vec(),
        }
    }

    #[test]
    fn a_marker_has_a_tooltip_inside_its_edges_tech_before_supply() {
        let mut view = PreviewView {
            window: "MapWindow".into(),
            map: "Synthetic".into(),
            extent: (1000.0, 1000.0),
            tech: vec![(10, 10)],
            supply: vec![(10, 10), (60, 20)],
            no_map: false,
        };
        // The window is at (100, 50): the tech marker covers x 110..125, y 60..75, edges out.
        assert_eq!(marker_tooltip(&view, (100, 50), (115, 65)), Some("TOOLTIP:TechBuilding"));
        assert_eq!(marker_tooltip(&view, (100, 50), (110, 65)), None);
        assert_eq!(marker_tooltip(&view, (100, 50), (125, 65)), None);
        assert_eq!(marker_tooltip(&view, (100, 50), (170, 80)), Some("TOOLTIP:SupplyDock"));
        assert_eq!(marker_tooltip(&view, (100, 50), (150, 150)), None);
        view.tech.clear();
        assert_eq!(marker_tooltip(&view, (100, 50), (115, 65)), Some("TOOLTIP:SupplyDock"));
    }

    #[test]
    fn markers_sit_on_the_picture_centred_with_y_flipped_and_listed_in_reverse() {
        // A square map in a 200 by 100 window: the picture is 100 by 100 with 50 pixels either side.
        let m = map(
            (1000.0, 1000.0),
            &[(0.0, 0.0), (1000.0, 1000.0)],
            &[(500.0, 250.0)],
        );
        let (tech, supply) = marker_positions(&m, (200, 100));
        // Map point (0, 0) is the bottom left of the picture, centred on a marker of 15 (offset 7).
        // The list is the reverse of the map's order.
        assert_eq!(tech, vec![(50 + 100 - 7, 0 - 7), (50 - 7, 100 - 7)]);
        assert_eq!(supply, vec![(50 + 50 - 7, 75 - 7)]);
        // No objects, no markers.
        let none = map((1000.0, 1000.0), &[], &[]);
        assert_eq!(marker_positions(&none, (200, 100)), (vec![], vec![]));
    }

    #[test]
    fn a_wide_map_has_bars_above_and_below_and_a_tall_one_beside() {
        // 2000 by 1000 world units in a 200 by 200 window: full width, half the height.
        let (ul, lr) = find_draw_positions((10, 20), (200, 200), (2000.0, 1000.0));
        assert_eq!((ul, lr), ((10, 70), (210, 170)));
        // A tall one fills the height.
        let (ul, lr) = find_draw_positions((0, 0), (200, 200), (1000.0, 2000.0));
        assert_eq!((ul, lr), ((50, 0), (150, 200)));
        // A square one fills the window.
        let (ul, lr) = find_draw_positions((0, 0), (200, 100), (500.0, 250.0));
        assert_eq!((ul, lr), ((0, 0), (200, 100)));
    }
}

/// `drawSkinnyBorder` (`W3DControlBar.cpp`): the pieces of the thin frame around a window whose
/// corner is `(x, y)`, as `(mapped image, [left, top, right, bottom])` in pixels, in the order
/// the reference draws them. The edge art repeats every five pixels; what is left at the end is
/// a half piece, shifted to line up with the repeat, and the corners cover the overlap.
pub fn skinny_border(x: i32, y: i32, width: i32, height: i32) -> Vec<(&'static str, [i32; 4])> {
    const SIZE: i32 = 5;
    const HALF: i32 = SIZE / 2;
    const OFFSET: i32 = 2;
    const OFFSET_LOWER: i32 = 5;
    let (ox, oy) = (x, y);
    let (max_x, max_y) = (x + width, y + height);
    let mut out = Vec::new();
    // The horizontal edges.
    let (ty, by) = (oy - OFFSET, max_y - OFFSET_LOWER);
    let mut px = ox + 3;
    while px <= max_x - (OFFSET_LOWER + SIZE) {
        out.push(("FrameT", [px, ty, px + SIZE, ty + SIZE]));
        out.push(("FrameB", [px, by, px + SIZE, by + SIZE]));
        px += SIZE;
    }
    let end = max_x - 5;
    if end - px >= SIZE / 2 {
        out.push(("FrameT", [px, ty, px + HALF, ty + SIZE]));
        out.push(("FrameB", [px, by, px + HALF, by + SIZE]));
        px += SIZE / 2;
    }
    if px < end {
        px -= SIZE / 2 - (((end - px) + 1) & !1);
        out.push(("FrameT", [px, ty, px + HALF, ty + SIZE]));
        out.push(("FrameB", [px, by, px + HALF, by + SIZE]));
    }
    // The vertical edges.
    let (lx, rx) = (ox - OFFSET, max_x - OFFSET_LOWER);
    let mut py = oy + 3;
    while py <= max_y - (OFFSET_LOWER + SIZE) {
        out.push(("FrameL", [lx, py, lx + SIZE, py + SIZE]));
        out.push(("FrameR", [rx, py, rx + SIZE, py + SIZE]));
        py += SIZE;
    }
    let end = max_y - OFFSET_LOWER;
    if end - py >= SIZE / 2 {
        out.push(("FrameL", [lx, py, lx + SIZE, py + HALF]));
        out.push(("FrameR", [rx, py, rx + SIZE, py + HALF]));
        py += SIZE / 2;
    }
    if py < end {
        py -= SIZE / 2 - (((end - py) + 1) & !1);
        out.push(("FrameL", [lx, py, lx + SIZE, py + HALF]));
        out.push(("FrameR", [rx, py, rx + SIZE, py + HALF]));
    }
    // The corners.
    let (left, top) = (ox - 2, oy - 2);
    let (right, bottom) = (max_x - 5, max_y - 5);
    out.push(("FrameCornerUL", [left, top, left + SIZE, top + SIZE]));
    out.push(("FrameCornerUR", [right, top, right + SIZE, top + SIZE]));
    out.push(("FrameCornerLL", [left, bottom, left + SIZE, bottom + SIZE]));
    out.push(("FrameCornerLR", [right, bottom, right + SIZE, bottom + SIZE]));
    out
}

#[cfg(test)]
mod border_tests {
    use super::*;

    #[test]
    fn the_skinny_border_repeats_its_edges_and_ends_in_the_corners() {
        // A 20 by 20 window: the pieces start three pixels in and repeat every five.
        let pieces = skinny_border(0, 0, 20, 20);
        let top: Vec<[i32; 4]> = pieces
            .iter()
            .filter(|(n, _)| *n == "FrameT")
            .map(|(_, r)| *r)
            .collect();
        assert_eq!(top[0], [3, -2, 8, 3]);
        assert_eq!(top[1], [8, -2, 13, 3]);
        assert_eq!(top.len(), 3, "two whole pieces and a half: {top:?}");
        assert_eq!(top[2][2] - top[2][0], 2);
        let last: Vec<_> = pieces.iter().rev().take(4).map(|(n, _)| *n).collect();
        assert_eq!(
            last,
            ["FrameCornerLR", "FrameCornerLL", "FrameCornerUR", "FrameCornerUL"]
        );
        assert_eq!(pieces.last().unwrap().1, [15, 15, 20, 20]);
    }
}
