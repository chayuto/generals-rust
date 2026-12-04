//! Saved games in the app: the files under the user data `Save` folder
//! (`GameState::getFilePathInSaveDirectory`, `Save\<name>.sav` as the reference has them), a quick
//! save and quick load key, and the calls a menu makes.
//!
//! The menus are another module's: `SaveLoad.wnd` and the quit menu need only these functions,
//!
//! * [`App::save_game_as`] (a name from the player) and [`App::load_game_from`] (a file of
//!   [`list_saves`]),
//! * [`App::quick_save`] and [`App::quick_load`], which the keys call.
//!
//! A skirmish game saves and loads; a replay does not (its commands come from the recording). Next
//! to `<name>.sav` the app keeps `<name>.setup`, the text of the skirmish setup, because the
//! reference's save holds only the map and the load must start the same players first. The file is
//! the port's: the reference cannot read it (it ends with the port's own block, see
//! `zh_logic::gamelogic::save_extra`).

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::app::{App, Logic};

/// F9 saves the game as `QuickSave`.
pub const KEY_QUICK_SAVE: u8 = zh_client_core::input::KEY_F1 + 8;
/// F10 loads `QuickSave`.
pub const KEY_QUICK_LOAD: u8 = zh_client_core::input::KEY_F1 + 9;
/// The name the quick save uses.
pub const QUICK_NAME: &str = "QuickSave";

/// One file of the save folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveEntry {
    /// The name without the extension.
    pub name: String,
    pub path: PathBuf,
    pub modified: Option<SystemTime>,
}

/// `<user data>/Save`.
pub fn save_dir(user_dir: &str) -> PathBuf {
    Path::new(user_dir).join("Save")
}

/// The saved games of a folder, the newest first (the list `SaveLoad.wnd` shows).
pub fn list_saves(dir: &Path) -> Vec<SaveEntry> {
    let mut out: Vec<SaveEntry> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension()?.to_str()? != "sav" {
                return None;
            }
            Some(SaveEntry {
                name: path.file_stem()?.to_str()?.to_owned(),
                modified: entry.metadata().ok()?.modified().ok(),
                path,
            })
        })
        .collect();
    out.sort_by(|a, b| b.modified.cmp(&a.modified).then(a.name.cmp(&b.name)));
    out
}

/// A file name the player's text can make: letters, digits, space, `-` and `_`.
pub fn file_name(text: &str) -> Option<String> {
    let name: String = text
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_'))
        .collect();
    (!name.is_empty()).then_some(name)
}

/// What a save or load tells the player.
pub fn message(result: Result<PathBuf, String>) -> String {
    match result {
        Ok(path) => format!("{}", path.display()),
        Err(e) => e,
    }
}

impl<L: Logic> App<L> {
    /// Saves the game as `<save folder>/<name>.sav` (and its setup beside it).
    pub fn save_game_as(&mut self, name: &str) -> Result<PathBuf, String> {
        let dir = self
            .save_dir
            .clone()
            .ok_or("this game has no save folder")?;
        let name = file_name(name).ok_or("a saved game needs a name")?;
        let (bytes, setup) = self.logic.save_game()?;
        std::fs::create_dir_all(&dir).map_err(|e| format!("cannot make {}: {e}", dir.display()))?;
        let path = dir.join(format!("{name}.sav"));
        std::fs::write(&path, bytes)
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        let side = path.with_extension("setup");
        match setup {
            Some(text) => std::fs::write(&side, text)
                .map_err(|e| format!("cannot write {}: {e}", side.display()))?,
            None => {
                let _ = std::fs::remove_file(&side);
            }
        }
        Ok(path)
    }

    /// Loads a saved game: the game is started again as it was and the file is read into it. The
    /// interface forgets what it held of the old game (the selection, a pending order).
    pub fn load_game_from(&mut self, path: &Path) -> Result<(), String> {
        let bytes =
            std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let setup = std::fs::read_to_string(path.with_extension("setup")).ok();
        self.logic.load_game(&bytes, setup.as_deref())?;
        self.ui = Default::default();
        self.local_player = self
            .logic
            .sim()
            .map_or(0, |s| s.world.players.local_player());
        // The new game's logs start empty, and its terrain may be another map's: what the
        // effects remember of the old game (their read positions in the logs, the systems in
        // flight) and the scene are made again.
        if let Some(e) = self.effects.as_mut() {
            e.reset_for_new_game();
        }
        if let Some(bar) = self.control_bar.as_mut() {
            bar.events_drained();
        }
        if let (Some(scene), Some(sim), Some(map)) =
            (self.scene.as_ref(), self.logic.sim(), self.logic.map_bytes())
        {
            self.scene = Some(scene.rebuilt(map, &sim.rules)?);
        }
        Ok(())
    }

    pub fn quick_save(&mut self) -> Result<PathBuf, String> {
        self.save_game_as(QUICK_NAME)
    }

    pub fn quick_load(&mut self) -> Result<PathBuf, String> {
        let dir = self
            .save_dir
            .clone()
            .ok_or("this game has no save folder")?;
        let path = dir.join(format!("{QUICK_NAME}.sav"));
        self.load_game_from(&path)?;
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_name_keeps_only_safe_characters() {
        assert_eq!(file_name("  My game 2! "), Some("My game 2".to_owned()));
        assert_eq!(file_name("../../etc"), Some("etc".to_owned()));
        assert_eq!(file_name("***"), None);
    }

    #[test]
    fn the_list_has_only_sav_files_newest_first() {
        let dir = std::env::temp_dir().join(format!("zh_saves_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.sav"), b"1").unwrap();
        std::fs::write(dir.join("a.setup"), b"x").unwrap();
        std::fs::write(dir.join("b.txt"), b"x").unwrap();
        let names: Vec<_> = list_saves(&dir).into_iter().map(|e| e.name).collect();
        assert_eq!(names, ["a"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
