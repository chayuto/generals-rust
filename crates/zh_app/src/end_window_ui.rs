//! The windows the scripts' `VICTORY`, `DEFEAT` and `LOCALDEFEAT` put over the game: the
//! "Victorious" and "Defeated" banners of `Victorious.wnd`, `Defeat.wnd` and `LocalDefeat.wnd`, and
//! the "Game Over" banner of `ObserverQuit.wnd` for an observer. They are `USER` windows with an
//! image and no callbacks, so nothing on them takes input: the end game timer of the script
//! engine (`FRAMES_TO_SHOW_WIN_LOSE_MESSAGE`) ends the mission, which brings up the score screen.
//! Reference: `GameLogic/ScriptEngine/ScriptActions.cpp` (`doVictory`, `doDefeat`,
//! `doLocalDefeat`, `closeWindows`) in `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Source`.
//! Tests: `tests/retail_campaign_smoke.rs`, `tests/retail_end_windows.rs`.

use zh_client_core::window::WinId;

use crate::control_bar_ui::ControlBarUi;
use crate::general_ui::read_layout;

/// Which window of the end of a game is up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndWindow {
    /// `Menus/Victorious.wnd`.
    Victory,
    /// `Menus/Defeat.wnd`.
    Defeat,
    /// `Menus/LocalDefeat.wnd`: the local player is out, the game goes on.
    LocalDefeat,
    /// `Menus/ObserverQuit.wnd`: what an observer, or a player already defeated, sees in place of
    /// the victory and defeat windows.
    Observer,
}

impl EndWindow {
    /// The layout file and the name its windows are made under.
    fn layout(self) -> (&'static str, &'static str) {
        match self {
            EndWindow::Victory => ("Window\\Menus\\Victorious.wnd", "Victorious.wnd"),
            EndWindow::Defeat => ("Window\\Menus\\Defeat.wnd", "Defeat.wnd"),
            EndWindow::LocalDefeat => ("Window\\Menus\\LocalDefeat.wnd", "LocalDefeat.wnd"),
            EndWindow::Observer => ("Window\\Menus\\ObserverQuit.wnd", "ObserverQuit.wnd"),
        }
    }
}

/// What the scripts asked of the end windows, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndCommand {
    /// `ScriptActions::closeWindows`.
    Close,
    /// `doVictory`: the observer's window when the local player is one, or was defeated already.
    ShowVictory,
    /// `doDefeat`: the same choice as `doVictory`.
    ShowDefeat,
    /// `doLocalDefeat`: no window for an observer.
    ShowLocalDefeat,
}

impl ControlBarUi {
    /// `winCreateFromScript` of an end window, over whatever is up. One at a time: the reference
    /// keeps a single `m_messageWindow`, and `closeWindows` comes before each of them.
    pub fn show_end_window(&mut self, which: EndWindow) {
        self.close_end_window();
        let (path, name) = which.layout();
        let before: Vec<WinId> = self.mgr.top_level().to_vec();
        let mut mgr = std::mem::replace(
            &mut self.mgr,
            zh_client_core::window::WindowManager::new(self.size.0, self.size.1),
        );
        let made = read_layout(self, &mut mgr, path, name);
        self.mgr = mgr;
        if !made {
            return;
        }
        crate::text_ui::resolve_labels(&mut self.mgr, &mut self.text);
        let parent = self
            .mgr
            .top_level()
            .iter()
            .copied()
            .find(|id| !before.contains(id));
        if let Some(parent) = parent {
            self.mgr.win_hide(parent, false);
            self.mgr.win_bring_to_top(parent);
            self.end_window = Some((parent, which));
        }
    }

    /// `ScriptActions::closeWindows`: the end window goes.
    pub fn close_end_window(&mut self) {
        if let Some((parent, _)) = self.end_window.take() {
            self.mgr.win_destroy(parent);
        }
    }

    /// Which end window is up.
    pub fn end_window(&self) -> Option<EndWindow> {
        self.end_window.map(|(_, which)| which)
    }
}
