//! `InGameUI::popupMessage`: the window of `InGamePopupMessage.wnd` that a script's
//! `INGAME_POPUP_MESSAGE` opens. Reference: `GameClient/InGameUI.cpp` (`popupMessage`,
//! `clearPopupMessageData`) and `GUICallbacks/InGamePopupMessage.cpp` (`InGamePopupMessageInit`).
//! Tests: `tests/retail_campaign.rs`.

use zh_client_core::gadget::NoHost;
use zh_client_core::window::{WinId, WindowManager};

use crate::control_bar_ui::ControlBarUi;
use crate::general_ui::read_layout;

/// The layout file.
pub const POPUP_WND: &str = "Window\\InGamePopupMessage.wnd";

/// `PopupMessageColor` of `InGameUI.ini`, opaque white unless the file says otherwise.
const POPUP_COLOR: i32 = -1;

/// The windows of the popup that is up, and whether it holds the game.
#[derive(Debug, Clone, Copy)]
pub struct PopupWindows {
    parent: WinId,
    ok: WinId,
    pub pause: bool,
}

impl ControlBarUi {
    /// `InGameUI::popupMessage`: the message of `label` in a window at `x`, `y` (percent of the
    /// screen) and `width` pixels. A popup that is up is closed first.
    pub fn show_popup(&mut self, label: &str, x: i32, y: i32, width: i32, pause: bool) {
        self.close_popup();
        let message = self.text.text.fetch(label);
        let (screen_w, screen_h) = self.size;
        let x = (screen_w as f32 * (x.clamp(0, 100) as f32 / 100.0)) as i32;
        let y = (screen_h as f32 * (y.clamp(0, 100) as f32 / 100.0)) as i32;
        let width = width.max(50);

        let mut mgr = std::mem::replace(&mut self.mgr, WindowManager::new(screen_w, screen_h));
        let made = read_layout(self, &mut mgr, POPUP_WND, "InGamePopupMessage.wnd");
        self.mgr = mgr;
        if !made {
            return;
        }
        crate::text_ui::resolve_labels(&mut self.mgr, &mut self.text);
        let mut found = (None, None, None);
        let mut stack: Vec<WinId> = self.mgr.top_level().to_vec();
        while let Some(id) = stack.pop() {
            let w = self.mgr.window(id);
            stack.extend(w.children.iter().copied());
            match w.name.strip_prefix("InGamePopupMessage.wnd:") {
                Some("InGamePopupMessageParent") => found.0 = Some(id),
                Some("StaticTextMessage") => found.1 = Some(id),
                Some("ButtonOk") => found.2 = Some(id),
                _ => {}
            }
        }
        let (Some(parent), Some(text), Some(ok)) = found else {
            return;
        };

        // `InGamePopupMessageInit`: the text decides the height of the window.
        let spec = self
            .mgr
            .window(text)
            .font
            .clone()
            .unwrap_or_else(|| self.text.default_font());
        let (_, height) = self.text.size_of(&spec, &message, width - 14);
        self.mgr.gadget_set_text(&mut NoHost, text, &message);
        let (ok_w, ok_h) = self.mgr.window(ok).size;
        self.mgr.win_set_position(parent, x, y);
        self.mgr
            .win_set_size(parent, width, height + 7 + 2 + 2 + ok_h + 2);
        self.mgr.win_set_position(text, 2, 2);
        self.mgr.win_set_size(text, width - 4, height + 7);
        self.mgr
            .win_set_position(ok, width - ok_w - 2, height + 7 + 2 + 2);
        self.mgr.window_mut(text).enabled_text.color = POPUP_COLOR;
        if pause {
            self.mgr.win_set_modal(parent);
        }
        self.mgr.win_hide(parent, false);
        self.mgr.win_bring_to_top(parent);
        self.popup = Some(PopupWindows { parent, ok, pause });
    }

    /// `InGameUI::clearPopupMessageData`. Whether the popup held the game is for the caller to
    /// read from [`Self::popup_pauses`] before.
    pub fn close_popup(&mut self) {
        if let Some(p) = self.popup.take() {
            self.mgr.win_unset_modal(p.parent);
            self.mgr.win_destroy(p.parent);
        }
    }

    /// A popup is up and holds the game (`TheGameLogic->setGamePaused`).
    pub fn popup_pauses(&self) -> bool {
        self.popup.is_some_and(|p| p.pause)
    }

    /// A popup is up.
    pub fn popup_open(&self) -> bool {
        self.popup.is_some()
    }

    /// The OK button was pressed: closes the popup if `window` is its button.
    pub(crate) fn popup_click(&mut self, window: WinId) -> bool {
        if self.popup.is_some_and(|p| p.ok == window) {
            self.close_popup();
            return true;
        }
        false
    }
}
