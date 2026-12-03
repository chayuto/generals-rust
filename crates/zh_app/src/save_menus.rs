//! The load and save screens, from `PopupSaveLoad.cpp` and `GameState::populateSaveGameListbox`:
//! `SaveLoad.wnd` from the main menu's load button (load and delete only, `SLLT_LOAD_ONLY`) and
//! `PopupSaveLoad.wnd` over a game from the in-game quit menu (save, load and delete,
//! `SLLT_SAVE_AND_LOAD`). Both run the same callbacks over their own window names.
//!
//! The list has the three columns the reference fills: what the player calls the save (here the
//! file name, with the map after it), then the time and the date of the file. A saving menu
//! starts with the "new save game" row. Save over a row asks for confirmation, save over the new
//! row asks for the name, delete asks, and load asks over a game (a load from the main menu goes
//! at once). The files are those of [`crate::saves`].
//!
//! The reference shows the time and date of the save in the region's format. The port has no
//! time zone data (no external crates), so the file's time is shown in UTC.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use zh_client_core::gadget::{
    Handled, Msg, GBM_SELECTED, GLM_DOUBLE_CLICKED, GLM_SELECTED, GWM_INPUT_FOCUS,
};
use zh_client_core::window::{LayoutId, WinId, WindowManager};

use crate::saves::{list_saves, save_dir};
use crate::shell_menus::{short, Cmd, Host, Overlay, ShellEvent};

pub const FULL: &str = "SaveLoad.wnd";
pub const POPUP: &str = "PopupSaveLoad.wnd";

/// One saved game of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveRow {
    pub name: String,
    pub path: PathBuf,
    /// The map the saved game was played on (from the setup kept beside the file).
    pub map: String,
    pub modified: Option<SystemTime>,
}

#[derive(Default)]
pub struct SaveLoadMenu {
    pub layout: Option<LayoutId>,
    /// `isPopup`: over a game, from the quit menu.
    pub popup: bool,
    /// `SLLT_LOAD_ONLY`.
    pub load_only: bool,
    /// The saved games, in the list's order (after the new save row, when there is one).
    pub rows: Vec<SaveRow>,
}

impl SaveLoadMenu {
    fn prefix(&self) -> &'static str {
        if self.popup {
            POPUP
        } else {
            FULL
        }
    }

    /// The row of the list that is the first saved game.
    fn first(&self) -> i32 {
        i32::from(!self.load_only)
    }
}

/// A time as the file system gives it, in UTC: year, month, day, hour, minute.
pub fn civil_utc(secs: i64) -> (i32, u32, u32, u32, u32) {
    let days = secs.div_euclid(86_400);
    let rest = secs.rem_euclid(86_400);
    // Days since 1970-01-01 to a calendar date (the proleptic Gregorian one).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = (yoe + era * 400 + i64::from(month <= 2)) as i32;
    (
        year,
        month,
        day,
        (rest / 3_600) as u32,
        (rest % 3_600 / 60) as u32,
    )
}

/// `getUnicodeTimeBuffer` and `getUnicodeDateBuffer` for a file time: `3:07 PM`, `12/3/2026`.
pub fn time_and_date(t: Option<SystemTime>) -> (String, String) {
    let Some(secs) = t
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
    else {
        return (String::new(), String::new());
    };
    let (y, mo, d, h, mi) = civil_utc(secs);
    let (h12, ampm) = match h {
        0 => (12, "AM"),
        1..=11 => (h, "AM"),
        12 => (12, "PM"),
        _ => (h - 12, "PM"),
    };
    (format!("{h12}:{mi:02} {ampm}"), format!("{mo}/{d}/{y}"))
}

/// The saved games of a folder with the map each was played on.
pub fn read_rows(user_dir: &str) -> Vec<SaveRow> {
    list_saves(&save_dir(user_dir))
        .into_iter()
        .map(|e| {
            let map = std::fs::read_to_string(e.path.with_extension("setup"))
                .ok()
                .and_then(|t| crate::skirmish::SkirmishSetup::from_text(&t).ok())
                .map(|s| s.map)
                .unwrap_or_default();
            SaveRow {
                name: e.name,
                path: e.path,
                map,
                modified: e.modified,
            }
        })
        .collect()
}

fn win(h: &mut Host, mgr: &WindowManager, what: &str) -> Option<WinId> {
    let prefix = h.menus.save_load.prefix();
    h.find(mgr, &format!("{prefix}:{what}"))
}

fn hide(h: &mut Host, mgr: &mut WindowManager, what: &str, hidden: bool) {
    if let Some(w) = win(h, mgr, what) {
        mgr.win_hide(w, hidden);
    }
}

fn enable(h: &mut Host, mgr: &mut WindowManager, what: &str, on: bool) {
    if let Some(w) = win(h, mgr, what) {
        mgr.win_enable(w, on);
    }
}

/// `populateSaveGameListbox`.
fn populate(h: &mut Host, mgr: &mut WindowManager) {
    let rows = read_rows(&h.data.user_dir);
    let load_only = h.menus.save_load.load_only;
    let Some(list) = win(h, mgr, "ListboxGames") else {
        return;
    };
    mgr.list_box_reset(h, list);
    if !load_only {
        let text = h.data.text.text("GUI:NewSaveGame");
        mgr.list_box_add_entry_text(h, list, &text, argb(200, 200, 255), -1, 0, true);
    }
    for (count, row) in rows.iter().enumerate() {
        // The colours alternate with each game (`RTS_GENERALS` is not defined for this game).
        let color = if count & 1 == 1 {
            argb(255, 255, 255)
        } else {
            argb(170, 170, 235)
        };
        let label = if row.map.is_empty() {
            row.name.clone()
        } else {
            format!("{} ({})", row.name, row.map)
        };
        let (time, date) = time_and_date(row.modified);
        let at = mgr.list_box_add_entry_text(h, list, &label, color, -1, 0, true);
        mgr.list_box_add_entry_text(h, list, &time, color, at, 1, true);
        mgr.list_box_add_entry_text(h, list, &date, color, at, 2, true);
    }
    h.menus.save_load.rows = rows;
    // The top entry is selected.
    mgr.list_box_set_selected(h, list, 0);
}

fn argb(r: u32, g: u32, b: u32) -> u32 {
    0xFF00_0000 | (r << 16) | (g << 8) | b
}

/// The saved game the list has selected, if it is one (the new save row is none).
fn selected(h: &mut Host, mgr: &WindowManager) -> Option<usize> {
    let list = win(h, mgr, "ListboxGames")?;
    let row = *mgr.list_box_get_selected(list).first()?;
    let at = row - h.menus.save_load.first();
    (at >= 0 && (at as usize) < h.menus.save_load.rows.len()).then_some(at as usize)
}

/// `updateMenuActions`: save is for a saving menu, load and delete need a saved game selected.
fn update_actions(h: &mut Host, mgr: &mut WindowManager) {
    let load_only = h.menus.save_load.load_only;
    enable(h, mgr, "ButtonSave", !load_only);
    let some = selected(h, mgr).is_some();
    enable(h, mgr, "ButtonLoad", some);
    enable(h, mgr, "ButtonDelete", some);
}

/// `SaveLoadMenuFullScreenInit` (`popup` false) and `SaveLoadMenuInit` (true).
pub fn init(h: &mut Host, mgr: &mut WindowManager, layout: LayoutId, popup: bool) {
    h.menus.save_load = SaveLoadMenu {
        layout: Some(layout),
        popup,
        load_only: !popup,
        rows: Vec::new(),
    };
    for what in [
        "OverwriteConfirmParent",
        "LoadConfirmParent",
        "SaveDescParent",
        "DeleteConfirmParent",
    ] {
        hide(h, mgr, what, true);
    }
    enable(h, mgr, "MenuButtonFrame", true);
    populate(h, mgr);
    update_actions(h, mgr);
    mgr.layout_hide(layout, false);
    mgr.layout_bring_forward(layout);
}

/// Back out of every confirmation and let the list and the buttons be used again.
fn settle(h: &mut Host, mgr: &mut WindowManager) {
    for what in [
        "OverwriteConfirmParent",
        "LoadConfirmParent",
        "SaveDescParent",
        "DeleteConfirmParent",
    ] {
        hide(h, mgr, what, true);
    }
    enable(h, mgr, "ListboxGames", true);
    enable(h, mgr, "MenuButtonFrame", true);
    update_actions(h, mgr);
}

/// `closeSaveMenu`: the popup goes, or the shell hides (the load that follows starts a game).
fn close(h: &mut Host) {
    if h.menus.save_load.popup {
        h.cmds.push(Cmd::CloseOverlay(Overlay::SaveLoad));
    }
}

/// `processLoadButtonPress` and `doLoadGame`.
fn do_load(h: &mut Host, mgr: &mut WindowManager) {
    let Some(at) = selected(h, mgr) else {
        return;
    };
    let path = h.menus.save_load.rows[at].path.clone();
    if h.menus.save_load.popup {
        // The load also closes the quit menu (`destroyQuitMenu`).
        h.cmds.push(Cmd::CloseOverlay(Overlay::SaveLoad));
        h.cmds.push(Cmd::CloseOverlay(Overlay::Quit));
    }
    h.cmds.push(Cmd::Event(ShellEvent::LoadGame(path)));
}

fn press_load(h: &mut Host, mgr: &mut WindowManager) {
    if selected(h, mgr).is_none() {
        return;
    }
    if h.menus.save_load.popup {
        // Over a game, loading asks first.
        enable(h, mgr, "ListboxGames", false);
        enable(h, mgr, "MenuButtonFrame", false);
        hide(h, mgr, "LoadConfirmParent", false);
    } else {
        do_load(h, mgr);
    }
}

/// `SaveLoadMenuSystem`.
pub fn system(h: &mut Host, mgr: &mut WindowManager, _win: WinId, msg: &mut Msg) -> Handled {
    match msg.msg {
        GWM_INPUT_FOCUS => {
            if msg.d1 != 0 {
                msg.d2 = 1;
            }
            Handled::Handled
        }
        GLM_DOUBLE_CLICKED => {
            if let Some(list) = win(h, mgr, "ListboxGames") {
                mgr.list_box_set_selected(h, list, msg.d2 as i32);
                update_actions(h, mgr);
                if msg.from == Some(list) {
                    press_load(h, mgr);
                }
            }
            Handled::Handled
        }
        GLM_SELECTED => {
            update_actions(h, mgr);
            Handled::Handled
        }
        GBM_SELECTED => {
            let Some(from) = msg.from else {
                return Handled::Handled;
            };
            button(h, mgr, &short(mgr, from));
            Handled::Handled
        }
        _ => Handled::Ignored,
    }
}

fn button(h: &mut Host, mgr: &mut WindowManager, id: &str) {
    match id {
        "ButtonLoad" => press_load(h, mgr),
        "ButtonSave" => {
            if h.menus.save_load.load_only {
                return;
            }
            enable(h, mgr, "ListboxGames", false);
            if selected(h, mgr).is_none() {
                // A new save: the name is asked for, starting from the map's.
                hide(h, mgr, "SaveDescParent", false);
                let label = h.data.game_label.clone();
                if let Some(entry) = win(h, mgr, "EntryDesc") {
                    mgr.text_entry_set_text(h, entry, &label);
                    mgr.win_set_focus_msg(h, Some(entry));
                }
            } else {
                enable(h, mgr, "MenuButtonFrame", false);
                hide(h, mgr, "OverwriteConfirmParent", false);
            }
        }
        "ButtonDelete" => {
            if selected(h, mgr).is_some() {
                enable(h, mgr, "ListboxGames", false);
                enable(h, mgr, "MenuButtonFrame", false);
                hide(h, mgr, "DeleteConfirmParent", false);
            }
        }
        "ButtonBack" => {
            settle(h, mgr);
            if h.menus.save_load.popup {
                close(h);
            } else {
                h.cmds.push(Cmd::Pop);
            }
        }
        "ButtonDeleteConfirm" | "ButtonDeleteCancel" => {
            if id == "ButtonDeleteConfirm" {
                if let Some(at) = selected(h, mgr) {
                    let path = h.menus.save_load.rows[at].path.clone();
                    let _ = std::fs::remove_file(&path);
                    let _ = std::fs::remove_file(path.with_extension("setup"));
                    populate(h, mgr);
                }
            }
            settle(h, mgr);
        }
        "ButtonOverwriteConfirm" | "ButtonOverwriteCancel" => {
            let chosen = selected(h, mgr);
            settle(h, mgr);
            if let (true, Some(at)) = (id == "ButtonOverwriteConfirm", chosen) {
                let name = h.menus.save_load.rows[at].name.clone();
                close(h);
                h.cmds.push(Cmd::Event(ShellEvent::SaveGame(name)));
            }
        }
        "ButtonSaveDescConfirm" => {
            let text = win(h, mgr, "EntryDesc")
                .map(|w| mgr.text_entry_get_text(w))
                .unwrap_or_default();
            let name = crate::saves::file_name(&text);
            settle(h, mgr);
            // A name with no letters in it cannot be a file: the entry stays up.
            let Some(name) = name else {
                enable(h, mgr, "ListboxGames", false);
                hide(h, mgr, "SaveDescParent", false);
                return;
            };
            close(h);
            h.cmds.push(Cmd::Event(ShellEvent::SaveGame(name)));
        }
        "ButtonSaveDescCancel" => settle(h, mgr),
        "ButtonLoadConfirm" | "ButtonLoadCancel" => {
            settle(h, mgr);
            if id == "ButtonLoadConfirm" {
                do_load(h, mgr);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_unix_time_is_a_utc_date() {
        // 2023-11-14 22:13:20 UTC.
        assert_eq!(civil_utc(1_700_000_000), (2023, 11, 14, 22, 13));
        assert_eq!(civil_utc(0), (1970, 1, 1, 0, 0));
        // A leap day.
        assert_eq!(civil_utc(951_782_400 + 3_600), (2000, 2, 29, 1, 0));
    }

    #[test]
    fn the_time_and_date_read_as_the_reference_shows_them() {
        let t = UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        assert_eq!(
            time_and_date(Some(t)),
            ("10:13 PM".to_owned(), "11/14/2023".to_owned())
        );
        let noon = UNIX_EPOCH + std::time::Duration::from_secs(86_400 + 12 * 3_600 + 5 * 60);
        assert_eq!(time_and_date(Some(noon)).0, "12:05 PM");
        let midnight = UNIX_EPOCH + std::time::Duration::from_secs(86_400 + 30 * 60);
        assert_eq!(time_and_date(Some(midnight)).0, "12:30 AM");
        assert_eq!(time_and_date(None), (String::new(), String::new()));
    }
}
