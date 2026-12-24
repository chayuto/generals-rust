//! Where the installed retail game and the user data directory are.
//!
//! One lookup for `zh-sim`, the client and the retail tests, so no caller spells out a path.
//!
//! * The game directory (the folder holding `INIZH.big`) is `ZH_DIR`, else `CNC_GENERALS_ZH_PATH`,
//!   else `~/Games/generalszh` (`%USERPROFILE%\Games\generalszh` on Windows).
//! * The user data directory is `ZH_USER_DIR`, else the reference engine's own default for the
//!   platform (`GlobalData::buildUserDataPathFromRegistry`):
//!   * macOS: `~/Library/Application Support/GeneralsX/GeneralsZH`. This is the layout in use today.
//!   * Windows: `<Documents>\Command and Conquer Generals Zero Hour Data`. The reference asks the
//!     shell for the Documents folder and reads the leaf name from the `UserDataLeafName` registry
//!     key; here the folder is `%USERPROFILE%\Documents` and the leaf is the reference's default.
//!   * Linux and other Unix: `$XDG_DATA_HOME/GeneralsX/GeneralsZH`, else
//!     `~/.local/share/GeneralsX/GeneralsZH`, as the reference does.
//!
//! Only the macOS branch has been run against a real install. The Windows and Linux branches are
//! compiled everywhere and unit-tested as pure functions of a [`Platform`] and an environment, but
//! no one has checked them against a Windows or Linux machine.

use std::path::{Path, PathBuf};

/// The game directory override.
pub const GAME_DIR_VAR: &str = "ZH_DIR";
/// The older game directory override, also read by the asset tests.
pub const GAME_PATH_VAR: &str = "CNC_GENERALS_ZH_PATH";
/// The user data directory override.
pub const USER_DIR_VAR: &str = "ZH_USER_DIR";

/// An archive every Zero Hour install has; its presence marks the game directory.
const MARKER: &str = "INIZH.big";

/// The operating system families whose default layouts differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    MacOs,
    Windows,
    Unix,
}

impl Platform {
    /// The platform this build runs on.
    pub const fn current() -> Self {
        if cfg!(target_os = "macos") {
            Platform::MacOs
        } else if cfg!(windows) {
            Platform::Windows
        } else {
            Platform::Unix
        }
    }
}

/// The game directory for `platform`, given `env` (a variable lookup; empty values count as unset).
pub fn game_dir_for(platform: Platform, env: &dyn Fn(&str) -> Option<String>) -> PathBuf {
    let get = |name: &str| env(name).filter(|v| !v.is_empty());
    if let Some(dir) = get(GAME_DIR_VAR).or_else(|| get(GAME_PATH_VAR)) {
        return PathBuf::from(dir);
    }
    home_for(platform, env).join("Games").join("generalszh")
}

/// The user data directory for `platform`, given `env`.
pub fn user_dir_for(platform: Platform, env: &dyn Fn(&str) -> Option<String>) -> PathBuf {
    let get = |name: &str| env(name).filter(|v| !v.is_empty());
    if let Some(dir) = get(USER_DIR_VAR) {
        return PathBuf::from(dir);
    }
    let home = home_for(platform, env);
    match platform {
        Platform::MacOs => home
            .join("Library")
            .join("Application Support")
            .join("GeneralsX")
            .join("GeneralsZH"),
        Platform::Windows => home
            .join("Documents")
            .join("Command and Conquer Generals Zero Hour Data"),
        Platform::Unix => get("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local").join("share"))
            .join("GeneralsX")
            .join("GeneralsZH"),
    }
}

/// The home directory: `HOME`, or `USERPROFILE` on Windows. Empty when neither is set, so a
/// missing home gives a relative path that does not exist rather than a panic.
fn home_for(platform: Platform, env: &dyn Fn(&str) -> Option<String>) -> PathBuf {
    let name = if platform == Platform::Windows {
        "USERPROFILE"
    } else {
        "HOME"
    };
    PathBuf::from(env(name).unwrap_or_default())
}

fn process_env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// The game directory of this machine (it may not exist).
pub fn game_dir() -> PathBuf {
    game_dir_for(Platform::current(), &process_env)
}

/// The user data directory of this machine (it may not exist).
pub fn user_dir() -> PathBuf {
    user_dir_for(Platform::current(), &process_env)
}

/// Whether `dir` holds an installed game.
pub fn is_game_dir(dir: &Path) -> bool {
    dir.join(MARKER).is_file()
}

/// The game directory when the game is installed there.
pub fn installed_game_dir() -> Option<PathBuf> {
    Some(game_dir()).filter(|d| is_game_dir(d))
}

/// The game directory when it holds the loose `Data` folder: what the movie tests read.
pub fn retail_data_dir() -> Option<PathBuf> {
    Some(game_dir()).filter(|d| d.join("Data").is_dir())
}

/// `(game directory, user data directory)` when the game is installed and the user directory
/// exists.
pub fn installed_dirs() -> Option<(PathBuf, PathBuf)> {
    let (game, user) = (installed_game_dir()?, user_dir());
    user.is_dir().then_some((game, user))
}

/// Makes the user data directory when the game is installed and has never been started, as the
/// game does at its first start.
pub fn ensure_user_dir() {
    if installed_game_dir().is_some() {
        let _ = std::fs::create_dir_all(user_dir());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: BTreeMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |name| map.get(name).cloned()
    }

    #[test]
    fn game_dir_prefers_zh_dir_then_the_asset_path_then_the_default() {
        let both = env(&[
            ("ZH_DIR", "/a"),
            ("CNC_GENERALS_ZH_PATH", "/b"),
            ("HOME", "/h"),
        ]);
        assert_eq!(game_dir_for(Platform::MacOs, &both), PathBuf::from("/a"));
        let path_only = env(&[("CNC_GENERALS_ZH_PATH", "/b"), ("HOME", "/h")]);
        assert_eq!(
            game_dir_for(Platform::MacOs, &path_only),
            PathBuf::from("/b")
        );
        let empty = env(&[("ZH_DIR", ""), ("HOME", "/h")]);
        assert_eq!(
            game_dir_for(Platform::MacOs, &empty),
            Path::new("/h").join("Games").join("generalszh")
        );
    }

    #[test]
    fn macos_user_dir_is_the_application_support_layout() {
        let e = env(&[("HOME", "/Users/x")]);
        assert_eq!(
            user_dir_for(Platform::MacOs, &e),
            Path::new("/Users/x/Library/Application Support/GeneralsX/GeneralsZH")
        );
        let over = env(&[("HOME", "/Users/x"), ("ZH_USER_DIR", "/u")]);
        assert_eq!(user_dir_for(Platform::MacOs, &over), PathBuf::from("/u"));
    }

    #[test]
    fn windows_user_dir_is_the_documents_folder() {
        let e = env(&[("USERPROFILE", "C:\\Users\\x")]);
        assert_eq!(
            user_dir_for(Platform::Windows, &e),
            Path::new("C:\\Users\\x")
                .join("Documents")
                .join("Command and Conquer Generals Zero Hour Data")
        );
        assert_eq!(
            game_dir_for(Platform::Windows, &e),
            Path::new("C:\\Users\\x").join("Games").join("generalszh")
        );
    }

    #[test]
    fn unix_user_dir_follows_xdg() {
        let home = env(&[("HOME", "/home/x")]);
        assert_eq!(
            user_dir_for(Platform::Unix, &home),
            Path::new("/home/x/.local/share/GeneralsX/GeneralsZH")
        );
        let xdg = env(&[("HOME", "/home/x"), ("XDG_DATA_HOME", "/data")]);
        assert_eq!(
            user_dir_for(Platform::Unix, &xdg),
            Path::new("/data/GeneralsX/GeneralsZH")
        );
    }
}
