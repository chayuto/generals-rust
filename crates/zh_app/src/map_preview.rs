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
//! Not done: the supply and tech building markers the reference draws over the picture, and the
//! `UnknownMap` image for a map without a picture (a grey fill is drawn).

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
        for b in buttons.into_iter().flatten() {
            mgr.win_hide(b, true);
        }
        return;
    };
    h.data.previews.insert(
        window,
        PreviewView {
            window: window_name,
            map: map.name.clone(),
            extent: map.extent,
        },
    );
    let size = mgr.window(window).size;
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
