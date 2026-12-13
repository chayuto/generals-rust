//! `CHUNK_GameStateMap` (`GameStateMap.cpp`, packet `PKT-008`,
//! `packets/phase2/PKT-008_GameStateMap.md`; golden tests
//! `crates/zh_logic/tests/world/golden_save_game.rs` and `golden_load_game.rs`): the map's
//! names, the game mode, the whole map file, the two id counters and, in a skirmish game,
//! the lobby it was started from ([`SkirmishGameInfo`]).
//!
//! What loading then does with them, unpacking the map into the save folder and starting a
//! game on it, is the caller's: `zh_logic::gamelogic::load_game` loads into a game started
//! on the map, and `zh_app` starts that game from the lobby the block holds.

use super::skirmish_game_info::SkirmishGameInfo;
use super::{Xfer, XferError, XferLoad};
use crate::types::{DrawableId, Int, ObjectId};

/// `GameMode::GAME_SKIRMISH`.
pub const GAME_SKIRMISH: Int = 2;

/// The directories `realMapPathToPortableMapPath` recognises, each as the engine
/// spells it, with its trailing separator or without.
#[derive(Debug, Clone, Copy)]
pub struct MapDirs<'a> {
    /// `GameState::getSaveDirectory`.
    pub save: &'a str,
    /// `MapCache::getMapDir`.
    pub maps: &'a str,
    /// `MapCache::getUserMapDir`.
    pub user_maps: &'a str,
}

fn starts_with_no_case(text: &str, prefix: &str) -> bool {
    !prefix.is_empty()
        && text
            .as_bytes()
            .get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
}

fn is_separator(c: char) -> bool {
    c == '/' || c == '\\'
}

fn leaf(path: &str) -> &str {
    path.rsplit(is_separator).next().unwrap_or(path)
}

/// `getMapLeafAndDirName`: from after the second separator from the end.
fn leaf_and_dir(path: &str) -> &str {
    match path.rmatch_indices(is_separator).nth(1) {
        Some((at, _)) => &path[at + 1..],
        None => path,
    }
}

/// `GameState::realMapPathToPortableMapPath`.
pub fn portable_map_path(real: &str, dirs: MapDirs<'_>) -> String {
    let portable = if starts_with_no_case(real, dirs.save) {
        format!("Save\\{}", leaf(real))
    } else if starts_with_no_case(real, dirs.maps) {
        format!("Maps\\{}", leaf_and_dir(real))
    } else if starts_with_no_case(real, dirs.user_maps) {
        format!("UserData\\Maps\\{}", leaf_and_dir(real))
    } else {
        real.to_owned()
    };
    portable.to_ascii_lowercase().replace('/', "\\")
}

/// What `GameStateMap::xfer` writes.
#[derive(Debug, Clone, Copy)]
pub struct GameStateMapSave<'a> {
    /// `TheGlobalData->m_mapName`, a map outside the save folder: the first save of
    /// a game, which embeds that pristine file.
    pub map_path: &'a str,
    pub dirs: MapDirs<'a>,
    pub game_mode: Int,
    /// The bytes of the file at `map_path`.
    pub map: &'a [u8],
    /// `TheGameLogic->getObjectIDCounter()`.
    pub object_id_counter: ObjectId,
    /// `TheGameClient->getDrawableIDCounter()`, client state.
    pub drawable_id_counter: DrawableId,
    /// `TheSkirmishGameInfo`, written when the game mode is [`GAME_SKIRMISH`]. The reference
    /// makes an empty one when it has none; a skirmish save without it is refused here.
    pub skirmish: Option<&'a SkirmishGameInfo>,
}

impl GameStateMapSave<'_> {
    /// Version 2.
    pub fn save(&self, xfer: &mut dyn Xfer) -> Result<(), XferError> {
        let mut version = 2;
        xfer.xfer_version(&mut version, 2)?;
        // The path the loader will unpack the map to.
        let in_save_dir = format!("{}{}", self.dirs.save, leaf(self.map_path));
        xfer.xfer_ascii_string(&mut portable_map_path(&in_save_dir, self.dirs))?;
        xfer.xfer_ascii_string(&mut portable_map_path(self.map_path, self.dirs))?;
        let mut mode = self.game_mode;
        xfer.xfer_int(&mut mode)?;
        xfer.begin_block()?;
        xfer.xfer_user(&mut self.map.to_vec())?;
        xfer.end_block()?;
        let mut object_id = self.object_id_counter;
        xfer.xfer_object_id(&mut object_id)?;
        let mut drawable_id = self.drawable_id_counter;
        xfer.xfer_drawable_id(&mut drawable_id)?;
        if self.game_mode == GAME_SKIRMISH {
            let info = self.skirmish.ok_or(XferError::InvalidData)?;
            info.save(xfer, self.dirs)?;
        }
        Ok(())
    }
}

/// What `GameStateMap::xfer` reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameStateMapLoad {
    /// Portable path in the save directory the map is unpacked to.
    pub save_map_path: String,
    /// Portable path of the map the game was started on.
    pub pristine_map_path: String,
    pub game_mode: Int,
    /// The embedded map file.
    pub map: Vec<u8>,
    pub object_id_counter: ObjectId,
    pub drawable_id_counter: DrawableId,
    /// The lobby of a skirmish game, its map name in the portable form. Loaded into a fresh
    /// info: a block older than version 3 (Generals) leaves the starting cash at 0, where the
    /// reference takes `m_defaultStartingCash`.
    pub skirmish: Option<SkirmishGameInfo>,
}

impl GameStateMapLoad {
    /// Version 2.
    pub fn load(xfer: &mut XferLoad<'_>) -> Result<Self, XferError> {
        let mut version = 2;
        xfer.xfer_version(&mut version, 2)?;
        let mut save_map_path = String::new();
        xfer.xfer_ascii_string(&mut save_map_path)?;
        if !starts_with_no_case(&save_map_path, "Save\\") {
            return Err(XferError::InvalidData);
        }
        let mut pristine_map_path = String::new();
        xfer.xfer_ascii_string(&mut pristine_map_path)?;
        let mut game_mode = 0;
        if version >= 2 {
            xfer.xfer_int(&mut game_mode)?;
        }
        let size = xfer.begin_block()?;
        let mut map = vec![0; usize::try_from(size).map_err(|_| XferError::InvalidData)?];
        xfer.xfer_user(&mut map)?;
        let mut object_id_counter = ObjectId::INVALID;
        xfer.xfer_object_id(&mut object_id_counter)?;
        let mut drawable_id_counter = DrawableId(0);
        xfer.xfer_drawable_id(&mut drawable_id_counter)?;
        let skirmish = if game_mode == GAME_SKIRMISH {
            let mut info = SkirmishGameInfo::fresh(0, 0);
            SkirmishGameInfo::load(xfer, &mut info)?;
            Some(info)
        } else {
            None
        };
        Ok(Self {
            save_map_path,
            pristine_map_path,
            game_mode,
            map,
            object_id_counter,
            drawable_id_counter,
            skirmish,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_paths_name_their_directory() {
        let dirs = MapDirs {
            save: "C:\\Data\\Save\\",
            maps: "Maps",
            user_maps: "C:\\Data\\Maps",
        };
        let path = |real| portable_map_path(real, dirs);
        assert_eq!(
            path("Maps\\Foo Bar\\Foo Bar.map"),
            "maps\\foo bar\\foo bar.map"
        );
        assert_eq!(path("maps/a/b.map"), "maps\\a\\b.map");
        assert_eq!(path("C:\\Data\\Save\\X.map"), "save\\x.map");
        assert_eq!(path("C:\\Data\\Maps\\u\\u.map"), "userdata\\maps\\u\\u.map");
        assert_eq!(path("Other/Place/Z.map"), "other\\place\\z.map");
    }
}
