//! The map list of the game, built at run time from the map archives: the reference's `MapCache`
//! (`vendor/GeneralsX/Core/GameEngine/Source/GameClient/MapUtil.cpp`, `MapCache::loadMap`).
//!
//! A map's number of players is the count of its `Player_N_Start` waypoints numbered from one with
//! no gap (`WaypointMap::update`); a map with two or more is a multiplayer map
//! (`m_isMultiplayer`), the only kind a skirmish lists. The display name is the text the world
//! dictionary's `mapName` key names, followed by ` (N)` for a multiplayer map. A map without that
//! key shows its file name.
//!
//! The tech building and supply source positions the preview marks (`m_techPositions`,
//! `m_supplyPositions`) come from the map's objects whose template has `KINDOF_TECH_BUILDING` or
//! `KINDOF_SUPPLY_SOURCE_ON_PREVIEW`; [`preview_markers`] collects them through a lookup of the
//! templates' kinds that the caller passes (`ParseObjectDataChunk`).
//!
//! Not done: the `MapCache.ini` file the reference keeps between runs (the maps are read at each
//! start of the menu), the map's CRC and size, the preview images and the user map directory.

use zh_assets::map::{self, MapObjectEntry};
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
    /// `m_techPositions` as `(x, y)`, in the order the objects come in the file.
    pub tech: Vec<(f32, f32)>,
    /// `m_supplyPositions` as `(x, y)`, in the order the objects come in the file.
    pub supply: Vec<(f32, f32)>,
}

/// What a map object's template makes it on the preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewKind {
    /// `KINDOF_TECH_BUILDING`.
    Tech,
    /// `KINDOF_SUPPLY_SOURCE_ON_PREVIEW`.
    Supply,
}

/// `ParseObjectDataChunk`'s collection of the preview markers: an object that is a waypoint
/// (it has an int `waypointID`) is not one; otherwise a tech building goes to the tech list, and
/// failing that a supply source to the supply list. `kind_of` looks a template up by the
/// object's name and says what it is, or `None` for an unknown template or one that is neither.
pub fn preview_markers(
    objects: &[MapObjectEntry],
    kind_of: &dyn Fn(&str) -> Option<PreviewKind>,
) -> (Vec<(f32, f32)>, Vec<(f32, f32)>) {
    let (mut tech, mut supply) = (Vec::new(), Vec::new());
    for o in objects {
        let is_waypoint = o
            .properties
            .iter()
            .any(|(k, v)| k.eq_ignore_ascii_case("waypointID") && matches!(v, DictValue::Int(_)));
        if is_waypoint {
            continue;
        }
        match kind_of(&o.name) {
            Some(PreviewKind::Tech) => tech.push((o.location[0], o.location[1])),
            Some(PreviewKind::Supply) => supply.push((o.location[0], o.location[1])),
            None => {}
        }
    }
    (tech, supply)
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
pub fn read_map_info(
    name: &str,
    bytes: &[u8],
    text: &MenuText,
    kind_of: &dyn Fn(&str) -> Option<PreviewKind>,
) -> Option<MapInfo> {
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
    let (tech, supply) = preview_markers(&visual.objects, kind_of);
    Some(MapInfo {
        name: name.to_owned(),
        display_name,
        num_players,
        is_multiplayer: num_players >= 2,
        name_tag,
        extent,
        spots,
        tech,
        supply,
    })
}

/// Every map of the archives, multiplayer or not, sorted by display name.
pub fn scan(
    fs: &BigFileSystem,
    text: &MenuText,
    kind_of: &dyn Fn(&str) -> Option<PreviewKind>,
) -> Vec<MapInfo> {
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
        if let Some(info) = read_map_info(name, f.as_bytes(), text, kind_of) {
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

    fn object(name: &str, x: f32, y: f32, props: Vec<(String, DictValue)>) -> MapObjectEntry {
        MapObjectEntry {
            location: [x, y, 0.0],
            angle: 0.0,
            flags: 0,
            name: name.to_owned(),
            properties: props,
        }
    }

    #[test]
    fn tech_and_supply_objects_are_collected_and_waypoints_and_others_are_not() {
        let kinds = |n: &str| match n {
            "CivHospital" => Some(PreviewKind::Tech),
            "SupplyPile" => Some(PreviewKind::Supply),
            _ => None,
        };
        let waypoint = vec![("waypointID".to_owned(), DictValue::Int(7))];
        let objects = vec![
            object("CivHospital", 100.0, 200.0, vec![]),
            object("SupplyPile", 300.0, 400.0, vec![]),
            object("Tree", 1.0, 2.0, vec![]),
            // A waypoint is never a marker, even if its name had a kind.
            object("CivHospital", 5.0, 6.0, waypoint),
            object("SupplyPile", 500.0, 600.0, vec![]),
            object("CivHospital", 700.0, 800.0, vec![]),
        ];
        let (tech, supply) = preview_markers(&objects, &kinds);
        assert_eq!(tech, vec![(100.0, 200.0), (700.0, 800.0)]);
        assert_eq!(supply, vec![(300.0, 400.0), (500.0, 600.0)]);
    }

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
