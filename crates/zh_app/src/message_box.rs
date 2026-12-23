//! The generic message box: `GameWindowManager::gogoMessageBox` and the callbacks of
//! `MessageBox.wnd` and `QuitMessageBox.wnd` (`MessageBoxSystem`, `QuitMessageBoxSystem`), with
//! the convenience calls of `GUICallbacks/MessageBox.cpp` (`MessageBoxOk`, `MessageBoxYesNo`,
//! `MessageBoxOkCancel`, `MessageBoxYesNoCancel`, `MessageBoxCancel`, `QuitMessageBoxYesNo`).
//! Reference: `vendor/GeneralsX/Core/GameEngine/Source/GameClient/GUI/GameWindowManager.cpp`
//! (`gogoMessageBox`) and `.../GUICallbacks/MessageBox.cpp`.
//!
//! The reference passes a function pointer for each button. The port names what a button does in
//! a [`BoxAction`], which the shell runs when the button is pressed ([`run_action`]); a box is
//! opened by queuing a [`Cmd::MessageBox`] and is an overlay of the shell, modal like the
//! reference's. Tests: `tests/retail_save_replay_menus.rs`.

use std::path::PathBuf;

use zh_client_core::gadget::{Handled, Msg, GBM_SELECTED, GWM_INPUT_FOCUS};
use zh_client_core::window::{WinId, WindowManager};

use crate::shell_menus::{short, Cmd, Host, ShellEvent};

/// `MSG_BOX_YES`, `MSG_BOX_NO`, `MSG_BOX_CANCEL` and `MSG_BOX_OK`.
pub const MSG_BOX_YES: u16 = 0x01;
pub const MSG_BOX_NO: u16 = 0x02;
pub const MSG_BOX_CANCEL: u16 = 0x04;
pub const MSG_BOX_OK: u16 = 0x08;

/// What a button of a message box does when it is pressed (the box's `GameWinMsgBoxFunc`).
#[derive(Debug, Clone, PartialEq)]
pub enum BoxAction {
    /// `deleteReplay`: the replay file goes.
    DeleteReplay(PathBuf),
    /// `copyReplay`: the replay file is copied to the copy folder (the desktop).
    CopyReplay(PathBuf),
    /// `reallyLoadReplay`: the replay of an older version plays anyway.
    PlayReplay(PathBuf),
    /// `exitQuitMenu`.
    ExitGame,
    /// `restartMissionMenu`.
    RestartGame,
    /// `surrenderQuitMenu`: the menu closes and the player's self-destruct goes out.
    Surrender,
    /// A test's marker: what was answered is kept in [`MessageBoxState::answered`].
    Mark(u32),
}

/// One message box to open.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MessageBoxSpec {
    /// `MSG_BOX_*` of the buttons shown.
    pub flags: u16,
    pub title: String,
    pub body: String,
    pub yes: Option<BoxAction>,
    pub no: Option<BoxAction>,
    pub ok: Option<BoxAction>,
    pub cancel: Option<BoxAction>,
    /// `QuitMessageBox.wnd`, with the logo, instead of `MessageBox.wnd`.
    pub logo: bool,
}

impl MessageBoxSpec {
    /// `MessageBoxOk`.
    pub fn ok(title: &str, body: &str, ok: Option<BoxAction>) -> Self {
        Self {
            flags: MSG_BOX_OK,
            title: title.into(),
            body: body.into(),
            ok,
            ..Self::default()
        }
    }

    /// `MessageBoxYesNo`.
    pub fn yes_no(title: &str, body: &str, yes: Option<BoxAction>, no: Option<BoxAction>) -> Self {
        Self {
            flags: MSG_BOX_YES | MSG_BOX_NO,
            title: title.into(),
            body: body.into(),
            yes,
            no,
            ..Self::default()
        }
    }

    /// `QuitMessageBoxYesNo`.
    pub fn quit_yes_no(
        title: &str,
        body: &str,
        yes: Option<BoxAction>,
        no: Option<BoxAction>,
    ) -> Self {
        Self {
            logo: true,
            ..Self::yes_no(title, body, yes, no)
        }
    }

    /// `MessageBoxYesNoCancel`.
    pub fn yes_no_cancel(
        title: &str,
        body: &str,
        yes: Option<BoxAction>,
        no: Option<BoxAction>,
        cancel: Option<BoxAction>,
    ) -> Self {
        Self {
            flags: MSG_BOX_YES | MSG_BOX_NO | MSG_BOX_CANCEL,
            title: title.into(),
            body: body.into(),
            yes,
            no,
            cancel,
            ..Self::default()
        }
    }

    /// `MessageBoxOkCancel`.
    pub fn ok_cancel(
        title: &str,
        body: &str,
        ok: Option<BoxAction>,
        cancel: Option<BoxAction>,
    ) -> Self {
        Self {
            flags: MSG_BOX_OK | MSG_BOX_CANCEL,
            title: title.into(),
            body: body.into(),
            ok,
            cancel,
            ..Self::default()
        }
    }

    /// `MessageBoxCancel`.
    pub fn cancel(title: &str, body: &str, cancel: Option<BoxAction>) -> Self {
        Self {
            flags: MSG_BOX_CANCEL,
            title: title.into(),
            body: body.into(),
            cancel,
            ..Self::default()
        }
    }

    /// The layout file (`gogoMessageBox`'s `useLogo`).
    pub fn file(&self) -> &'static str {
        if self.logo {
            "Menus/QuitMessageBox.wnd"
        } else {
            "Menus/MessageBox.wnd"
        }
    }
}

/// The message boxes that are up, and what the player has answered.
#[derive(Debug, Default)]
pub struct MessageBoxState {
    /// The first window of each box's layout (the window that carries the callbacks' data), with
    /// what its buttons do.
    pub open: Vec<(WinId, MessageBoxSpec)>,
    /// The markers of the [`BoxAction::Mark`] actions that ran, in order (for tests).
    pub answered: Vec<u32>,
    /// The folder a replay is copied to (`CSIDL_DESKTOPDIRECTORY`), the desktop when `None`.
    pub copy_dir: Option<PathBuf>,
}

/// `gogoMessageBox`'s setup of an opened layout: the buttons the flags ask for are shown and put
/// where the reference puts them, and the title and the message are set.
pub fn arrange(mgr: &mut WindowManager, root: WinId, spec: &MessageBoxSpec) {
    let find = |mgr: &WindowManager, name: &str| {
        let mut stack = vec![root];
        while let Some(w) = stack.pop() {
            let win = mgr.window(w);
            if win.name.rsplit(':').next() == Some(name) {
                return Some(w);
            }
            stack.extend(win.children.iter().copied());
        }
        None
    };
    let (Some(ok), Some(yes), Some(no), Some(cancel)) = (
        find(mgr, "ButtonOk"),
        find(mgr, "ButtonYes"),
        find(mgr, "ButtonNo"),
        find(mgr, "ButtonCancel"),
    ) else {
        return;
    };
    // The Ok, No and Cancel buttons mark the three places; a yes goes where the Ok goes.
    let place = |mgr: &WindowManager, w: WinId| mgr.window(w).region.0;
    let at = [place(mgr, ok), place(mgr, no), place(mgr, cancel)];
    let f = spec.flags;
    let put = |mgr: &mut WindowManager, w: WinId, p: (i32, i32)| {
        mgr.win_set_position(w, p.0, p.1);
        mgr.win_hide(w, false);
    };
    if f & MSG_BOX_OK != 0 {
        put(mgr, ok, at[0]);
    } else if f & MSG_BOX_YES != 0 {
        put(mgr, yes, at[0]);
    }
    if f & (MSG_BOX_NO | MSG_BOX_CANCEL) == (MSG_BOX_NO | MSG_BOX_CANCEL) {
        put(mgr, no, at[1]);
        put(mgr, cancel, at[2]);
    } else if f & MSG_BOX_NO != 0 {
        put(mgr, no, at[2]);
    } else if f & MSG_BOX_CANCEL != 0 {
        put(mgr, cancel, at[2]);
    }
    for (name, text) in [
        ("StaticTextTitle", &spec.title),
        ("StaticTextMessage", &spec.body),
    ] {
        if let Some(w) = find(mgr, name) {
            mgr.gadget_set_text(&mut zh_client_core::gadget::NoHost, w, text);
        }
    }
}

/// The top-level window of the window `win`.
fn root_of(mgr: &WindowManager, mut win: WinId) -> WinId {
    while let Some(p) = mgr.window(win).parent {
        win = p;
    }
    win
}

/// `MessageBoxSystem` and `QuitMessageBoxSystem`: a button runs its action, then the box goes.
pub fn system(h: &mut Host, mgr: &mut WindowManager, win: WinId, msg: &mut Msg) -> Handled {
    match msg.msg {
        GWM_INPUT_FOCUS => {
            if msg.d1 != 0 {
                msg.d2 = 1;
            }
            Handled::Handled
        }
        GBM_SELECTED => {
            let Some(from) = msg.from else {
                return Handled::Handled;
            };
            let root = root_of(mgr, win);
            let Some((_, spec)) = h.data.boxes.open.iter().find(|(r, _)| *r == root) else {
                return Handled::Handled;
            };
            let action = match short(mgr, from).as_str() {
                "ButtonOk" => spec.ok.clone(),
                "ButtonYes" => spec.yes.clone(),
                "ButtonNo" => spec.no.clone(),
                "ButtonCancel" => spec.cancel.clone(),
                _ => return Handled::Handled,
            };
            if let Some(a) = action {
                h.cmds.push(Cmd::Action(a));
            }
            h.cmds.push(Cmd::CloseBox(root));
            Handled::Handled
        }
        _ => Handled::Ignored,
    }
}

/// Where `copyReplay` puts the copy: the folder tests name, else the user's desktop.
fn copy_target(h: &Host) -> Option<PathBuf> {
    h.data
        .boxes
        .copy_dir
        .clone()
        .or_else(|| {
            let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
            std::env::var_os(home).map(|home| PathBuf::from(home).join("Desktop"))
        })
}

/// Runs what a pressed button asked for.
pub fn run_action(h: &mut Host, mgr: &mut WindowManager, action: BoxAction) {
    match action {
        BoxAction::DeleteReplay(path) => {
            if let Err(e) = std::fs::remove_file(&path) {
                error_box(h, &e.to_string());
            }
            crate::replay_menu::repopulate(h, mgr);
        }
        BoxAction::CopyReplay(path) => {
            let result = copy_target(h)
                .zip(path.file_name().map(|n| n.to_owned()))
                .ok_or_else(|| std::io::Error::other("no place to copy to"))
                .and_then(|(dir, name)| {
                    std::fs::create_dir_all(&dir)?;
                    std::fs::copy(&path, dir.join(name))
                });
            if let Err(e) = result {
                error_box(h, &e.to_string());
            }
        }
        BoxAction::PlayReplay(path) => h.cmds.push(Cmd::Event(ShellEvent::PlayReplay(path))),
        BoxAction::ExitGame => {
            h.cmds
                .push(Cmd::CloseOverlay(crate::shell_menus::Overlay::Quit));
            h.cmds.push(Cmd::Event(ShellEvent::ExitGame));
        }
        BoxAction::RestartGame => {
            h.cmds
                .push(Cmd::CloseOverlay(crate::shell_menus::Overlay::Quit));
            h.cmds.push(Cmd::Event(ShellEvent::RestartGame));
        }
        BoxAction::Surrender => {
            h.cmds
                .push(Cmd::CloseOverlay(crate::shell_menus::Overlay::Quit));
            h.cmds.push(Cmd::Event(ShellEvent::Surrender));
        }
        BoxAction::Mark(n) => h.data.boxes.answered.push(n),
    }
}

/// `MessageBoxOk(TheGameText->fetch("GUI:Error"), what, nullptr)`.
pub fn error_box(h: &mut Host, what: &str) {
    let title = h.data.text.text("GUI:Error");
    h.cmds.push(Cmd::MessageBox(Box::new(MessageBoxSpec::ok(
        &title, what, None,
    ))));
}

/// `MessageBoxOk` of two labels of the string table.
pub fn ok_box(h: &mut Host, title: &str, body: &str) {
    let title = h.data.text.text(title);
    let body = h.data.text.text(body);
    h.cmds.push(Cmd::MessageBox(Box::new(MessageBoxSpec::ok(
        &title, &body, None,
    ))));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_convenience_calls_set_the_buttons_the_reference_sets() {
        let s = MessageBoxSpec::yes_no("t", "b", Some(BoxAction::ExitGame), None);
        assert_eq!(s.flags, MSG_BOX_YES | MSG_BOX_NO);
        assert!(!s.logo);
        assert!(MessageBoxSpec::quit_yes_no("t", "b", None, None).logo);
        assert_eq!(MessageBoxSpec::ok("t", "b", None).flags, MSG_BOX_OK);
        assert_eq!(
            MessageBoxSpec::ok_cancel("t", "b", None, None).flags,
            MSG_BOX_OK | MSG_BOX_CANCEL
        );
        assert_eq!(MessageBoxSpec::cancel("t", "b", None).flags, MSG_BOX_CANCEL);
        assert_eq!(
            MessageBoxSpec::yes_no_cancel("t", "b", None, None, None).flags,
            0x07
        );
        assert_eq!(s.file(), "Menus/MessageBox.wnd");
    }
}
