//! The replay screen, from `ReplayMenu.cpp`: `ReplayMenu.wnd` lists the replays of the user's
//! `Replays` folder (`PopulateReplayFileListbox`) and plays the chosen one.
//!
//! The four columns are the replay's name (`GUI:LastReplay` for `LastReplay.rep`), the time and
//! date it was recorded, the game version and the map's display name. A replay whose map is not
//! installed is red, as the reference draws it; the load of such a replay is refused
//! (`showReplayMapNotFound`). The header is read as `readReplayHeader` does, without playback.
//!
//! The delete and copy buttons ask in a message box ([`crate::message_box`]); so do a load with
//! nothing chosen, of a replay whose map is not installed and of one that was deleted meanwhile.
//! Copy puts the file on the desktop (`copyReplay`).
//!
//! Not done: the tooltip with the replay's length and players, and the grey of a replay
//! recorded by another version (with the question that follows loading one).

use std::path::PathBuf;

use zh_client_core::gadget::{
    Handled, Msg, GBM_SELECTED, GLM_DOUBLE_CLICKED, GLM_SELECTED, GWM_INPUT_FOCUS,
};
use zh_client_core::window::{LayoutId, WinId, WindowManager};
use zh_common::io::recorder::{read_replay_header, ReplayHeader};

use crate::message_box::{BoxAction, MessageBoxSpec};
use crate::shell_menus::{short, Cmd, Host, ShellEvent};

pub const NAME: &str = "ReplayMenu.wnd";

/// The bytes of a replay file that hold its header and game options.
const HEADER_BYTES: u64 = 64 * 1024;

#[derive(Default)]
pub struct ReplayMenu {
    pub layout: Option<LayoutId>,
    /// The replays of the list, in its order.
    pub files: Vec<ReplayEntry>,
}

/// One row of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayEntry {
    pub path: PathBuf,
    pub name: String,
    pub time: String,
    pub date: String,
    pub version: String,
    /// The version number the replay was recorded by (`ReplayHeader::versionNumber`).
    pub version_number: u32,
    /// The map's display name, or its file name when the map is not installed.
    pub map: String,
    pub map_installed: bool,
}

/// `Version::getVersionNumber` of the game the port follows: major 1, minor 0 in the high and
/// low halves, which is what the reference builds record in every replay of the test corpus.
pub const GAME_VERSION_NUMBER: u32 = 1 << 16;

/// `RecorderClass::replayMatchesGameVersion`. The reference also compares the executable's and
/// the INI files' CRCs; the port has no executable, and replays of the same version recorded on
/// other platforms differ in the executable CRC, so only the version number is compared.
pub fn replay_matches_game_version(version_number: u32) -> bool {
    version_number == GAME_VERSION_NUMBER
}

/// `<user data>/Replays`.
pub fn replay_dir(user_dir: &str) -> PathBuf {
    std::path::Path::new(user_dir).join("Replays")
}

fn wide_text(chars: &[u32]) -> String {
    chars.iter().filter_map(|&c| char::from_u32(c)).collect()
}

/// A `SYSTEMTIME` as the time and date the list shows.
fn header_time(header: &ReplayHeader) -> (String, String) {
    let t = &header.system_time;
    let word = |i: usize| u16::from_le_bytes([t[i], t[i + 1]]);
    let (year, month, day, hour, minute) = (word(0), word(2), word(6), word(8), word(10));
    if year == 0 {
        return (String::new(), String::new());
    }
    let (h12, ampm) = match hour {
        0 => (12, "AM"),
        1..=11 => (hour, "AM"),
        12 => (12, "PM"),
        _ => (hour - 12, "PM"),
    };
    (
        format!("{h12}:{minute:02} {ampm}"),
        format!("{month}/{day}/{year}"),
    )
}

/// The replays of the folder, readable ones only, by file name.
pub fn read_entries(h: &mut Host) -> Vec<ReplayEntry> {
    use std::io::Read;
    let Some(rules) = h.data.replay_rules.as_ref() else {
        return Vec::new();
    };
    let dir = replay_dir(&h.data.user_dir);
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("rep"))
        })
        .collect();
    paths.sort();
    let mut parsed = Vec::new();
    for path in paths {
        let mut data = Vec::new();
        let read =
            std::fs::File::open(&path).and_then(|f| f.take(HEADER_BYTES).read_to_end(&mut data));
        if read.is_err() {
            continue;
        }
        let Ok((header, options)) = read_replay_header(&data, rules) else {
            continue;
        };
        parsed.push((path, header, options.map));
    }
    let maps = h.data.all_maps();
    let last = h.data.text.text("GUI:LastReplay");
    parsed
        .into_iter()
        .map(|(path, header, map)| {
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_owned();
            let portable = String::from_utf8_lossy(&map).replace('\\', "/");
            let map_file = portable
                .rsplit('/')
                .next()
                .unwrap_or_default()
                .trim_end_matches(".map")
                .to_owned();
            let found = maps.iter().find(|m| m.name.eq_ignore_ascii_case(&map_file));
            let (time, date) = header_time(&header);
            ReplayEntry {
                name: if stem.eq_ignore_ascii_case("LastReplay") {
                    last.clone()
                } else {
                    stem
                },
                path,
                time,
                date,
                version: wide_text(&header.version_string),
                version_number: header.version_number,
                map_installed: found.is_some(),
                map: found.map_or(map_file, |m| m.display_name.clone()),
            }
        })
        .collect()
}

fn list(h: &mut Host, mgr: &WindowManager) -> Option<WinId> {
    h.find(mgr, &format!("{NAME}:ListboxReplayFiles"))
}

/// `PopulateReplayFileListbox`.
pub(crate) fn repopulate(h: &mut Host, mgr: &mut WindowManager) {
    populate(h, mgr);
}

fn populate(h: &mut Host, mgr: &mut WindowManager) {
    let entries = read_entries(h);
    let Some(list) = list(h, mgr) else {
        return;
    };
    mgr.list_box_reset(h, list);
    for e in &entries {
        let white = 0xFFFF_FFFF;
        let red = 0xFFF3_1818;
        let at = mgr.list_box_add_entry_text(h, list, &e.name, white, -1, 0, true);
        let stamp = format!("{} {}", e.time, e.date);
        mgr.list_box_add_entry_text(h, list, stamp.trim(), white, at, 1, true);
        mgr.list_box_add_entry_text(h, list, &e.version, white, at, 2, true);
        let color = if e.map_installed { white } else { red };
        mgr.list_box_add_entry_text(h, list, &e.map, color, at, 3, true);
    }
    h.menus.replay.files = entries;
    mgr.list_box_set_selected(h, list, 0);
}

/// `ReplayMenuInit`.
pub fn init(h: &mut Host, mgr: &mut WindowManager, layout: LayoutId) {
    h.menus.replay = ReplayMenu {
        layout: Some(layout),
        files: Vec::new(),
    };
    populate(h, mgr);
    mgr.layout_hide(layout, false);
    mgr.layout_bring_forward(layout);
}

/// A label of the string table, or the text the reference substitutes (`FETCH_OR_SUBSTITUTE`).
fn fetch_or(h: &Host, label: &str, fallback: &str) -> String {
    h.data
        .text
        .fetch(label)
        .unwrap_or_else(|| fallback.to_owned())
}

/// The chosen replay (`GetReplayFilenameFromListbox`); a box asks for a choice when there is none.
fn chosen(h: &mut Host, mgr: &WindowManager, row: Option<i32>) -> Option<ReplayEntry> {
    let list = list(h, mgr)?;
    let row = row.or_else(|| mgr.list_box_get_selected(list).first().copied());
    let entry = row
        .filter(|r| *r >= 0)
        .and_then(|r| h.menus.replay.files.get(r as usize))
        .cloned();
    if entry.is_none() {
        crate::message_box::ok_box(h, "GUI:NoFileSelected", "GUI:PleaseSelectAFile");
    }
    entry
}

/// `loadReplay` and `reallyLoadReplay`: the selected replay plays, if its file is still there and
/// its map is installed.
fn load(h: &mut Host, mgr: &mut WindowManager, row: Option<i32>) {
    let Some(entry) = chosen(h, mgr, row) else {
        return;
    };
    if !entry.path.exists() {
        // `handleReplayLoadFailure`.
        let title = fetch_or(h, "GUI:ReplayLoadFailedTitle", "REPLAY CANNOT BE LOADED");
        let body = fetch_or(
            h,
            "GUI:ReplayLoadFailed",
            "The replay file could not be opened or is invalid.",
        );
        h.cmds.push(Cmd::MessageBox(Box::new(MessageBoxSpec::ok(
            &title, &body, None,
        ))));
        populate(h, mgr);
        return;
    }
    if !entry.map_installed {
        // `showReplayMapNotFound`.
        let title = fetch_or(h, "GUI:ReplayMapNotFoundTitle", "MAP NOT FOUND");
        let body = fetch_or(
            h,
            "GUI:ReplayMapNotFound",
            "This replay cannot be loaded because the map was not found on this device.",
        );
        h.cmds.push(Cmd::MessageBox(Box::new(MessageBoxSpec::ok(
            &title, &body, None,
        ))));
        return;
    }
    if !replay_matches_game_version(entry.version_number) {
        // Pressing OK loads the replay (`reallyLoadReplay`).
        let title = h.data.text.text("GUI:OlderReplayVersionTitle");
        let body = h.data.text.text("GUI:OlderReplayVersion");
        h.cmds.push(Cmd::MessageBox(Box::new(MessageBoxSpec::ok_cancel(
            &title,
            &body,
            Some(BoxAction::PlayReplay(entry.path)),
            None,
        ))));
        return;
    }
    h.cmds.push(Cmd::Event(ShellEvent::PlayReplay(entry.path)));
}

/// The delete and copy buttons: the question, and the action it confirms.
fn ask(h: &mut Host, mgr: &WindowManager, title: &str, body: &str, copy: bool) {
    let Some(entry) = chosen(h, mgr, None) else {
        return;
    };
    let action = if copy {
        BoxAction::CopyReplay(entry.path)
    } else {
        BoxAction::DeleteReplay(entry.path)
    };
    let (title, body) = (h.data.text.text(title), h.data.text.text(body));
    h.cmds.push(Cmd::MessageBox(Box::new(MessageBoxSpec::yes_no(
        &title,
        &body,
        Some(action),
        None,
    ))));
}

/// `ReplayMenuSystem`.
pub fn system(h: &mut Host, mgr: &mut WindowManager, _win: WinId, msg: &mut Msg) -> Handled {
    match msg.msg {
        GWM_INPUT_FOCUS => {
            if msg.d1 != 0 {
                msg.d2 = 1;
            }
            Handled::Handled
        }
        GLM_DOUBLE_CLICKED => {
            load(h, mgr, Some(msg.d2 as i32));
            Handled::Handled
        }
        GLM_SELECTED => Handled::Handled,
        GBM_SELECTED => {
            let Some(from) = msg.from else {
                return Handled::Handled;
            };
            match short(mgr, from).as_str() {
                "ButtonBack" => h.cmds.push(Cmd::Pop),
                "ButtonLoadReplay" => load(h, mgr, None),
                "ButtonDeleteReplay" => {
                    ask(h, mgr, "GUI:DeleteFile", "GUI:AreYouSureDelete", false)
                }
                "ButtonCopyReplay" => ask(h, mgr, "GUI:CopyReplay", "GUI:AreYouSureCopy", true),
                _ => {}
            }
            Handled::Handled
        }
        _ => Handled::Ignored,
    }
}
