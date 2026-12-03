//! The map list of the game, built at run time from the map archives: the reference's `MapCache`
//! (`vendor/GeneralsX/Core/GameEngine/Source/GameClient/MapUtil.cpp`, `MapCache::loadMap`).
//!
//! A map's number of players is the count of its `Player_N_Start` waypoints numbered from one with
//! no gap (`WaypointMap::update`); a map with two or more is a multiplayer map
//! (`m_isMultiplayer`), the only kind a skirmish lists. The display name is the text the world
//! dictionary's `mapName` key names, followed by ` (N)` for a multiplayer map. A map without that
//! key shows its file name.
//!
//! Not done: the `MapCache.ini` file the reference keeps between runs (the maps are read at each
//! start of the menu), the map's CRC and size, the preview images and the user map directory.

use zh_assets::map;
use zh_common::core::dict::DictValue;
use zh_common::io::archive_file_system::ArchiveFilter;
use zh_common::io::big_file_system::BigFileSystem;

use crate::menu_text::MenuText;

/// What `MapMetaData` keeps of a map that the menus use.
#[derive(Debug, Clone, PartialEq)]
pub struct MapInfo {
    /// The map's file name without the directory or the extension, which is also its directory
    /// name in `Maps\`: `Maps\<name>\<name>.map`.
    pub name: String,
    pub display_name: String,
    pub num_players: i32,
    pub is_multiplayer: bool,
    /// The `mapName` text key, if the map has one.
    pub name_tag: String,
    /// `m_extent.hi`: the map's width and height in world units (`lo` is the origin).
    pub extent: (f32, f32),
    /// The start spots `Player_1_Start`, `Player_2_Start`, ... as `(x, y)` in world units.
    pub spots: Vec<(f32, f32)>,
}

/// `MAP_XY_FACTOR`: the width of a height map square in world units.
pub const MAP_XY_FACTOR: f32 = 10.0;

/// The number of start spots: `Player_1_Start`, `Player_2_Start`, ... with no gap.
pub fn start_spot_count(waypoint_names: &[String]) -> i32 {
    let has = |n: i32| {
        let want = format!("Player_{n}_Start");
        waypoint_names.iter().any(|w| *w == want)
    };
    (1..=8).take_while(|&n| has(n)).count() as i32
}

/// Reads one map file into its list entry; `None` for a file that is not a map.
pub fn read_map_info(name: &str, bytes: &[u8], text: &MenuText) -> Option<MapInfo> {
    let visual = map::parse(bytes).ok()?;
    let waypoint_names: Vec<String> = visual
        .objects
        .iter()
        .filter_map(|o| {
            o.properties.iter().find_map(|(k, v)| match v {
                DictValue::AsciiString(s) if k.eq_ignore_ascii_case("waypointName") => {
                    Some(s.clone())
                }
                _ => None,
            })
        })
        .collect();
    let num_players = start_spot_count(&waypoint_names);
    // `getExtent`: the squares inside the border, in world units.
    let extent = visual.height_map.as_ref().map_or((0.0, 0.0), |h| {
        (
            (h.width - 2 * h.border_size) as f32 * MAP_XY_FACTOR,
            (h.height - 2 * h.border_size) as f32 * MAP_XY_FACTOR,
        )
    });
    let spots: Vec<(f32, f32)> = (1..=num_players)
        .filter_map(|n| {
            let want = format!("Player_{n}_Start");
            visual.objects.iter().find_map(|o| {
                o.properties
                    .iter()
                    .any(|(k, v)| {
                        k.eq_ignore_ascii_case("waypointName")
                            && matches!(v, DictValue::AsciiString(s) if *s == want)
                    })
                    .then_some((o.location[0], o.location[1]))
            })
        })
        .collect();
    let name_tag = visual
        .world_info
        .iter()
        .find_map(|(k, v)| match v {
            DictValue::AsciiString(s) if k.eq_ignore_ascii_case("mapName") => Some(s.clone()),
            _ => None,
        })
        .unwrap_or_default();
    let base = if name_tag.is_empty() {
        name.to_owned()
    } else {
        text.fetch(&name_tag).unwrap_or_else(|| name.to_owned())
    };
    let display_name = if num_players >= 2 {
        format!("{base} ({num_players})")
    } else {
        base
    };
    Some(MapInfo {
        name: name.to_owned(),
        display_name,
        num_players,
        is_multiplayer: num_players >= 2,
        name_tag,
        extent,
        spots,
    })
}

/// Every map of the archives, multiplayer or not, sorted by display name.
pub fn scan(fs: &BigFileSystem, text: &MenuText) -> Vec<MapInfo> {
    let mut out: Vec<MapInfo> = Vec::new();
    for key in fs.get_file_list_in_directory("Maps\\", "*.map") {
        let path = key.as_str();
        let Some(file) = path.rsplit(['\\', '/']).next() else {
            continue;
        };
        let name = file.trim_end_matches(".map").trim_end_matches(".MAP");
        let Some(f) = fs.open_file(path, 0, ArchiveFilter::All) else {
            continue;
        };
        if let Some(info) = read_map_info(name, f.as_bytes(), text) {
            if !out.iter().any(|m| m.name.eq_ignore_ascii_case(&info.name)) {
                out.push(info);
            }
        }
    }
    out.sort_by_key(|m| m.display_name.to_lowercase());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(n: &[&str]) -> Vec<String> {
        n.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn start_spots_are_counted_from_one_without_a_gap() {
        assert_eq!(start_spot_count(&[]), 0);
        assert_eq!(
            start_spot_count(&names(&[
                "Player_1_Start",
                "Player_2_Start",
                "Player_3_Start"
            ])),
            3
        );
        // Player_3 without Player_2 stops the count at one.
        assert_eq!(
            start_spot_count(&names(&["Player_1_Start", "Player_3_Start"])),
            1
        );
        assert_eq!(start_spot_count(&names(&["Player_2_Start"])), 0);
    }
}
