//! The player's options and their file: `OptionPreferences` over `UserPreferences`
//! (`vendor/GeneralsX/GeneralsMD/Code/GameEngine/Source/GameClient/GUI/GUICallbacks/Menus/OptionsMenu.cpp`,
//! `.../Common/UserPreferences.cpp`), saved as `Options.ini` in the user directory.
//!
//! The file is `key = value` a line (`UserPreferences::write`), the keys the reference writes
//! (`saveOptions`): `Resolution = W H`, `MusicVolume`, `SFXVolume`, `VoiceVolume` and
//! `ScrollFactor` as whole percents, and `UseAlternateMouse`, `Retaliation` and
//! `UseDoubleClickAttackMove` as `yes` or `no`. A key the file does not have keeps its default
//! (`OptionPreferences::getXxx`). Keys this file does not know are kept and written back, so a
//! file the reference's own game wrote loses nothing.
//!
//! The values are stored only: the volumes wait for the audio, and the resolution is the window's
//! size at its next start (`Resolution`). The scroll speed and the alternate mouse are applied by
//! [`crate::app::App::apply_options`].
//!
//! Not done: the video options (detail level, anti-aliasing, gamma, texture filter, the advanced
//! display toggles) and the network options (firewall, proxy, IP).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The file's name in the user directory.
pub const OPTIONS_FILE: &str = "Options.ini";

/// The resolutions the combo box offers (`ComboBoxResolution`), the reference's list of modes.
pub const RESOLUTIONS: [(i32, i32); 5] = [
    (800, 600),
    (1024, 768),
    (1280, 720),
    (1600, 900),
    (1920, 1080),
];

/// The options the menu edits, with the reference's defaults.
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    pub resolution: (i32, i32),
    pub music_volume: i32,
    pub sfx_volume: i32,
    pub voice_volume: i32,
    /// `ScrollFactor`: 1 to 100; the keyboard scroll factor is this over 100.
    pub scroll_speed: i32,
    /// `UseAlternateMouse`: the right button scheme.
    pub alternate_mouse: bool,
    pub retaliation: bool,
    pub double_click_attack_move: bool,
    /// What the file had that this struct does not model.
    extra: BTreeMap<String, String>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            resolution: (800, 600),
            music_volume: 55,
            sfx_volume: 70,
            voice_volume: 70,
            scroll_speed: 50,
            alternate_mouse: false,
            retaliation: true,
            double_click_attack_move: false,
            extra: BTreeMap::new(),
        }
    }
}

fn yes_no(v: bool) -> &'static str {
    if v {
        "yes"
    } else {
        "no"
    }
}

fn parse_yes_no(v: &str) -> Option<bool> {
    match v.trim().to_ascii_lowercase().as_str() {
        "yes" | "true" | "1" => Some(true),
        "no" | "false" | "0" => Some(false),
        _ => None,
    }
}

impl Options {
    /// `UserPreferences::load` and the getters: the options of a file's text.
    pub fn parse(text: &str) -> Self {
        let mut o = Options::default();
        for line in text.lines() {
            let line = line.trim();
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let (key, value) = (key.trim(), value.trim());
            let int = || value.parse::<i32>().ok();
            match key.to_ascii_lowercase().as_str() {
                "resolution" => {
                    let mut w = value
                        .split_whitespace()
                        .filter_map(|n| n.parse::<i32>().ok());
                    if let (Some(x), Some(y)) = (w.next(), w.next()) {
                        if x > 0 && y > 0 {
                            o.resolution = (x, y);
                        }
                    }
                }
                "musicvolume" => o.music_volume = int().unwrap_or(o.music_volume).clamp(0, 100),
                "sfxvolume" => o.sfx_volume = int().unwrap_or(o.sfx_volume).clamp(0, 100),
                "voicevolume" => o.voice_volume = int().unwrap_or(o.voice_volume).clamp(0, 100),
                "scrollfactor" => o.scroll_speed = int().unwrap_or(o.scroll_speed).clamp(1, 100),
                "usealternatemouse" => {
                    o.alternate_mouse = parse_yes_no(value).unwrap_or(o.alternate_mouse)
                }
                "retaliation" => o.retaliation = parse_yes_no(value).unwrap_or(o.retaliation),
                "usedoubleclickattackmove" => {
                    o.double_click_attack_move =
                        parse_yes_no(value).unwrap_or(o.double_click_attack_move)
                }
                _ => {
                    o.extra.insert(key.to_owned(), value.to_owned());
                }
            }
        }
        o
    }

    /// The file's text: the keys in a fixed order, then the keys this struct does not know.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        let mut put = |k: &str, v: String| out.push_str(&format!("{k} = {v}\n"));
        put(
            "Resolution",
            format!("{} {}", self.resolution.0, self.resolution.1),
        );
        put("MusicVolume", self.music_volume.to_string());
        put("SFXVolume", self.sfx_volume.to_string());
        put("VoiceVolume", self.voice_volume.to_string());
        put("ScrollFactor", self.scroll_speed.to_string());
        put("UseAlternateMouse", yes_no(self.alternate_mouse).into());
        put("Retaliation", yes_no(self.retaliation).into());
        put(
            "UseDoubleClickAttackMove",
            yes_no(self.double_click_attack_move).into(),
        );
        for (k, v) in &self.extra {
            put(k, v.clone());
        }
        out
    }

    /// The file in a user directory.
    pub fn path(user_dir: &str) -> PathBuf {
        Path::new(user_dir).join(OPTIONS_FILE)
    }

    /// Reads the file; the defaults when it is missing or unreadable.
    pub fn load(user_dir: &str) -> Self {
        std::fs::read_to_string(Self::path(user_dir))
            .map(|t| Self::parse(&t))
            .unwrap_or_default()
    }

    /// `OptionPreferences::write`.
    pub fn save(&self, user_dir: &str) -> Result<(), String> {
        let path = Self::path(user_dir);
        std::fs::write(&path, self.to_text())
            .map_err(|e| format!("cannot write {}: {e}", path.display()))
    }

    /// `m_keyboardScrollFactor`: the scroll speed as the view uses it.
    pub fn keyboard_scroll_factor(&self) -> f32 {
        self.scroll_speed as f32 / 100.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_round_trips() {
        let o = Options {
            resolution: (1280, 720),
            music_volume: 10,
            sfx_volume: 20,
            voice_volume: 30,
            scroll_speed: 77,
            alternate_mouse: true,
            retaliation: false,
            double_click_attack_move: true,
            extra: BTreeMap::new(),
        };
        let back = Options::parse(&o.to_text());
        assert_eq!(o, back);
    }

    #[test]
    fn unknown_keys_survive_and_bad_values_keep_the_default() {
        let o = Options::parse(
            "AntiAliasing = 2\nMusicVolume = loud\nScrollFactor = 400\nResolution = 0 0\n",
        );
        assert_eq!(o.music_volume, Options::default().music_volume);
        assert_eq!(o.scroll_speed, 100);
        assert_eq!(o.resolution, (800, 600));
        assert!(o.to_text().contains("AntiAliasing = 2"));
    }

    #[test]
    fn the_file_is_written_to_and_read_from_the_user_directory() {
        let dir = std::env::temp_dir().join(format!("zh_options_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let d = dir.to_str().unwrap();
        let mut o = Options::load(d);
        assert_eq!(o, Options::default());
        o.scroll_speed = 33;
        o.save(d).unwrap();
        assert_eq!(Options::load(d).scroll_speed, 33);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
