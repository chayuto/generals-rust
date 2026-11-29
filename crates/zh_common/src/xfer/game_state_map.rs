//! `CHUNK_GameStateMap`, saving (`GameStateMap.cpp`, packet `PKT-008`,
//! `packets/phase2/PKT-008_GameStateMap.md`; golden test
//! `crates/zh_logic/tests/golden_save_game.rs`): the map's names, the game mode, the
//! whole map file and the two id counters.
//!
//! Not ported: loading (which unpacks the map into the save folder and starts a
//! game), and the `SkirmishGameInfo` that follows in a skirmish game.

use super::{Xfer, XferError};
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
            return Err(XferError::InvalidData);
        }
        Ok(())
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
