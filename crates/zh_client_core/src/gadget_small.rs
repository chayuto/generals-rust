//! The push button, check box, radio button, sliders, progress bar, static text, text entry
//! and tab control gadgets (slice U2). See [`crate::gadget`] for the conventions.
//!
//! Counterparts: `GameClient/GUI/Gadget/Gadget*.cpp`.

use crate::gadget::*;
use crate::window::*;

fn bit(v: u32, b: u32) -> bool {
    v & b != 0
}

fn clamp(lo: i32, v: i32, hi: i32) -> i32 {
    if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

impl WindowManager {
    fn mouse_track_pair(&mut self, host: &mut dyn GuiHost, w: WinId, enter: bool, d1: isize) {
        // The mouse-track part the push button, check box, radio button and text entry share.
        if bit(self.windows[w.0].style, GWS_MOUSE_TRACK) {
            if enter {
                self.set_state(w, WIN_STATE_HILITED);
            } else {
                self.clear_state(w, WIN_STATE_HILITED);
            }
            let o = self.owner_of(w);
            let msg = if enter {
                GBM_MOUSE_ENTERING
            } else {
                GBM_MOUSE_LEAVING
            };
            self.sys(host, o, msg, w, d1);
        }
    }

    // ---- push button -----------------------------------------------------------------

    fn button_on_down(&self, w: WinId) -> bool {
        let s = self.windows[w.0].status;
        bit(s, WIN_STATUS_ON_MOUSE_DOWN) || bit(s, WIN_STATUS_CHECK_LIKE)
    }

    pub(crate) fn push_button_input(
        &mut self,
        host: &mut dyn GuiHost,
        w: WinId,
        m: &mut Msg,
    ) -> Handled {
        let owner = self.owner_of(w);
        let check_like = bit(self.windows[w.0].status, WIN_STATUS_CHECK_LIKE);
        let parent_horz_slider = self.windows[w.0]
            .parent
            .filter(|&p| bit(self.windows[p.0].style, GWS_HORZ_SLIDER));
        match m.msg {
            GWM_MOUSE_ENTERING => {
                self.mouse_track_pair(host, w, true, m.d1);
                if let Some(p) = parent_horz_slider {
                    self.set_state(p, WIN_STATE_HILITED);
                }
            }
            GWM_MOUSE_LEAVING => {
                self.mouse_track_pair(host, w, false, m.d1);
                if !check_like && bit(self.st(w), WIN_STATE_SELECTED) {
                    self.clear_state(w, WIN_STATE_SELECTED);
                }
                if let Some(p) = parent_horz_slider {
                    self.clear_state(p, WIN_STATE_HILITED);
                }
            }
            GWM_LEFT_DRAG => {
                self.sys(host, owner, GGM_LEFT_DRAG, w, m.d1);
            }
            GWM_LEFT_DOWN | GWM_LEFT_DOUBLE_CLICK => {
                host.sound("GUIClick");
                if check_like {
                    self.windows[w.0].state ^= WIN_STATE_SELECTED;
                } else {
                    self.set_state(w, WIN_STATE_SELECTED);
                }
                if self.button_on_down(w) {
                    self.sys(host, owner, GBM_SELECTED, w, m.d1);
                }
            }
            GWM_LEFT_UP => {
                if bit(self.st(w), WIN_STATE_SELECTED) && !check_like {
                    if !self.button_on_down(w) {
                        self.sys(host, owner, GBM_SELECTED, w, m.d1);
                    }
                    self.clear_state(w, WIN_STATE_SELECTED);
                } else {
                    return Handled::Ignored;
                }
            }
            GWM_RIGHT_DOWN => {
                if bit(self.windows[w.0].status, WIN_STATUS_RIGHT_CLICK) {
                    host.sound("GUIClick");
                    if check_like {
                        self.windows[w.0].state ^= WIN_STATE_SELECTED;
                        self.sys(host, owner, GBM_SELECTED_RIGHT, w, m.d1);
                    } else {
                        self.set_state(w, WIN_STATE_SELECTED);
                    }
                } else {
                    return Handled::Ignored;
                }
            }
            GWM_RIGHT_UP => {
                if bit(self.windows[w.0].status, WIN_STATUS_RIGHT_CLICK) {
                    if bit(self.st(w), WIN_STATE_SELECTED) && !check_like {
                        self.sys(host, owner, GBM_SELECTED_RIGHT, w, m.d1);
                        self.clear_state(w, WIN_STATE_SELECTED);
                    } else {
                        return Handled::Ignored;
                    }
                } else {
                    return Handled::Ignored;
                }
            }
            GWM_CHAR => match m.d1 as i32 {
                KEY_ENTER | KEY_SPACE => {
                    if m.d2 as i32 & KEY_STATE_UP != 0 {
                        if bit(self.st(w), WIN_STATE_SELECTED) && !check_like {
                            self.sys(host, owner, GBM_SELECTED, w, 0);
                            self.clear_state(w, WIN_STATE_SELECTED);
                        }
                    } else if check_like {
                        self.windows[w.0].state ^= WIN_STATE_SELECTED;
                        self.sys(host, owner, GBM_SELECTED, w, m.d1);
                    } else {
                        self.set_state(w, WIN_STATE_SELECTED);
                    }
                }
                KEY_DOWN | KEY_RIGHT | KEY_TAB => {
                    if m.d2 as i32 & KEY_STATE_DOWN != 0 {
                        self.win_next_tab(host, w);
                    }
                }
                KEY_UP | KEY_LEFT => {
                    if m.d2 as i32 & KEY_STATE_DOWN != 0 {
                        self.win_prev_tab(host, w);
                    }
                }
                _ => return Handled::Ignored,
            },
            _ => return Handled::Ignored,
        }
        Handled::Handled
    }

    /// The `GWM_INPUT_FOCUS` of the push button and check box.
    fn focus_hilite(&mut self, host: &mut dyn GuiHost, w: WinId, m: &mut Msg, answer_false: bool) {
        if m.d1 == 0 {
            self.clear_state(w, WIN_STATE_HILITED);
        } else {
            self.set_state(w, WIN_STATE_HILITED);
        }
        let o = self.owner_of(w);
        let id = self.windows[w.0].id as isize;
        self.sys_i(host, o, GGM_FOCUS_CHANGE, m.d1, id);
        if answer_false {
            m.d2 = (m.d1 != 0) as isize;
        } else {
            m.d2 = 1;
        }
    }

    pub(crate) fn push_button_system(
        &mut self,
        host: &mut dyn GuiHost,
        w: WinId,
        m: &mut Msg,
    ) -> Handled {
        match m.msg {
            GGM_SET_LABEL => {
                let t = m.text.clone();
                self.win_set_text(w, &t);
            }
            GWM_CREATE | GWM_DESTROY => {}
            GWM_INPUT_FOCUS => self.focus_hilite(host, w, m, true),
            _ => return Handled::Ignored,
        }
        Handled::Handled
    }

    /// `GadgetCheckLikeButtonSetVisualCheck`: no message is sent.
    pub fn check_like_button_set_visual_check(&mut self, w: WinId, checked: bool) {
        if !bit(self.windows[w.0].status, WIN_STATUS_CHECK_LIKE) {
            return;
        }
        if checked {
            self.set_state(w, WIN_STATE_SELECTED);
        } else {
            self.clear_state(w, WIN_STATE_SELECTED);
        }
    }

    /// `GadgetCheckLikeButtonIsChecked`.
    pub fn check_like_button_is_checked(&self, w: WinId) -> bool {
        bit(self.st(w), WIN_STATE_SELECTED)
    }

    /// `GadgetButtonSetText` and its relatives: `GGM_SET_LABEL`.
    pub fn gadget_set_text(&mut self, host: &mut dyn GuiHost, w: WinId, text: &str) {
        let mut m = Msg::new(GGM_SET_LABEL, 1, 0);
        m.text = text.to_string();
        self.send_system_msg(host, Some(w), &mut m);
    }

    // ---- check box -----------------------------------------------------------------

    pub(crate) fn check_box_input(
        &mut self,
        host: &mut dyn GuiHost,
        w: WinId,
        m: &mut Msg,
    ) -> Handled {
        let owner = self.owner_of(w);
        match m.msg {
            GWM_MOUSE_ENTERING => self.mouse_track_pair(host, w, true, m.d1),
            GWM_MOUSE_LEAVING => self.mouse_track_pair(host, w, false, m.d1),
            GWM_LEFT_DRAG => {
                self.sys(host, owner, GGM_LEFT_DRAG, w, m.d1);
            }
            GWM_LEFT_DOWN | GWM_RIGHT_DOWN => {}
            GWM_LEFT_UP => {
                if !bit(self.st(w), WIN_STATE_HILITED) {
                    return Handled::Ignored;
                }
                self.windows[w.0].state ^= WIN_STATE_SELECTED;
                self.sys(host, owner, GBM_SELECTED, w, m.d1);
            }
            GWM_RIGHT_UP => {
                if bit(self.st(w), WIN_STATE_SELECTED) {
                    self.sys(host, owner, GBM_SELECTED_RIGHT, w, m.d1);
                    self.clear_state(w, WIN_STATE_SELECTED);
                } else {
                    return Handled::Ignored;
                }
            }
            GWM_CHAR => match m.d1 as i32 {
                KEY_ENTER | KEY_SPACE => {
                    if m.d2 as i32 & KEY_STATE_DOWN != 0 {
                        self.windows[w.0].state ^= WIN_STATE_SELECTED;
                        self.sys(host, owner, GBM_SELECTED, w, 0);
                    }
                }
                KEY_DOWN | KEY_RIGHT | KEY_TAB => {
                    if m.d2 as i32 & KEY_STATE_DOWN != 0 {
                        self.win_next_tab(host, w);
                    }
                }
                KEY_UP | KEY_LEFT => {
                    if m.d2 as i32 & KEY_STATE_DOWN != 0 {
                        self.win_prev_tab(host, w);
                    }
                }
                _ => return Handled::Ignored,
            },
            _ => return Handled::Ignored,
        }
        Handled::Handled
    }

    pub(crate) fn check_box_system(
        &mut self,
        host: &mut dyn GuiHost,
        w: WinId,
        m: &mut Msg,
    ) -> Handled {
        match m.msg {
            GGM_SET_LABEL => {
                let t = m.text.clone();
                self.win_set_text(w, &t);
            }
            GWM_CREATE | GWM_DESTROY => {}
            GWM_INPUT_FOCUS => self.focus_hilite(host, w, m, true),
            _ => return Handled::Ignored,
        }
        Handled::Handled
    }

    /// `GadgetCheckBoxSetChecked`: sets the state and tells the owner `GBM_SELECTED`.
    pub fn check_box_set_checked(&mut self, host: &mut dyn GuiHost, w: WinId, checked: bool) {
        if checked {
            self.set_state(w, WIN_STATE_SELECTED);
        } else {
            self.clear_state(w, WIN_STATE_SELECTED);
        }
        let o = self.owner_of(w);
        self.sys(host, o, GBM_SELECTED, w, 0);
    }

    /// `GadgetCheckBoxToggle`.
    pub fn check_box_toggle(&mut self, host: &mut dyn GuiHost, w: WinId) {
        self.windows[w.0].state ^= WIN_STATE_SELECTED;
        let o = self.owner_of(w);
        self.sys(host, o, GBM_SELECTED, w, 0);
    }

    /// `GadgetCheckBoxIsChecked`.
    pub fn check_box_is_checked(&self, w: WinId) -> bool {
        bit(self.st(w), WIN_STATE_SELECTED)
    }

    // ---- radio button -----------------------------------------------------------------

    fn radio_data(&self, w: WinId) -> (i32, i32) {
        match &self.windows[w.0].user {
            UserData::Radio { group, screen } => (*group, *screen),
            _ => (0, 0),
        }
    }

    fn do_radio_unselect(&mut self, window: WinId, group: i32, screen: i32, except: WinId) {
        if window != except && bit(self.windows[window.0].style, GWS_RADIO_BUTTON) {
            if self.radio_data(window) == (group, screen) {
                self.clear_state(window, WIN_STATE_SELECTED);
            }
        }
        for c in self.windows[window.0].children.clone() {
            self.do_radio_unselect(c, group, screen, except);
        }
    }

    fn unselect_other_radio_of_group(&mut self, group: i32, screen: i32, except: WinId) {
        for w in self.list.clone() {
            self.do_radio_unselect(w, group, screen, except);
        }
    }

    fn radio_select(&mut self, host: &mut dyn GuiHost, w: WinId, d1: isize) {
        let (group, screen) = self.radio_data(w);
        let o = self.owner_of(w);
        self.sys(host, o, GBM_SELECTED, w, d1);
        if group != 0 {
            self.unselect_other_radio_of_group(group, screen, w);
        }
        self.set_state(w, WIN_STATE_SELECTED);
    }

    pub(crate) fn radio_button_input(
        &mut self,
        host: &mut dyn GuiHost,
        w: WinId,
        m: &mut Msg,
    ) -> Handled {
        let owner = self.owner_of(w);
        match m.msg {
            GWM_MOUSE_ENTERING => self.mouse_track_pair(host, w, true, m.d1),
            GWM_MOUSE_LEAVING => self.mouse_track_pair(host, w, false, m.d1),
            GWM_LEFT_DRAG => {
                self.sys(host, owner, GGM_LEFT_DRAG, w, m.d1);
            }
            GWM_LEFT_DOWN => {}
            GWM_LEFT_UP => {
                if !bit(self.st(w), WIN_STATE_SELECTED) {
                    self.radio_select(host, w, m.d1);
                } else if !bit(self.st(w), WIN_STATE_HILITED) {
                    return Handled::Ignored;
                }
            }
            GWM_CHAR => match m.d1 as i32 {
                KEY_ENTER | KEY_SPACE => {
                    if m.d2 as i32 & KEY_STATE_DOWN != 0 && !bit(self.st(w), WIN_STATE_SELECTED) {
                        self.radio_select(host, w, m.d1);
                    }
                }
                // `window->winNextTab()` and `winPrevTab()` of the window itself do nothing.
                KEY_DOWN | KEY_RIGHT | KEY_TAB | KEY_UP | KEY_LEFT => {}
                _ => return Handled::Ignored,
            },
            _ => return Handled::Ignored,
        }
        Handled::Handled
    }

    pub(crate) fn radio_button_system(
        &mut self,
        host: &mut dyn GuiHost,
        w: WinId,
        m: &mut Msg,
    ) -> Handled {
        match m.msg {
            GBM_SET_SELECTION => {
                if !bit(self.st(w), WIN_STATE_SELECTED) {
                    let o = self.owner_of(w);
                    if m.d1 != 0 {
                        self.sys(host, o, GBM_SELECTED, w, 0);
                    }
                    let (group, screen) = self.radio_data(w);
                    if group != 0 {
                        self.unselect_other_radio_of_group(group, screen, w);
                    }
                    self.set_state(w, WIN_STATE_SELECTED);
                }
            }
            GGM_SET_LABEL => {
                let t = m.text.clone();
                self.win_set_text(w, &t);
            }
            GWM_CREATE | GWM_DESTROY => {}
            GWM_INPUT_FOCUS => {
                if m.d1 == 0 {
                    self.clear_state(w, WIN_STATE_HILITED);
                }
                let o = self.owner_of(w);
                let id = self.windows[w.0].id as isize;
                self.sys_i(host, o, GGM_FOCUS_CHANGE, m.d1, id);
                m.d2 = 1;
            }
            _ => return Handled::Ignored,
        }
        Handled::Handled
    }

    /// `GadgetRadioSetSelection`.
    pub fn radio_set_selection(&mut self, host: &mut dyn GuiHost, w: WinId, send_msg: bool) {
        // The engine passes `&sendMsg`, which is never zero, so the owner is told always.
        let _ = send_msg;
        self.send_system_msg(host, Some(w), &mut Msg::new(GBM_SET_SELECTION, 1, 0));
    }

    /// `GadgetRadioSetGroup`.
    pub fn radio_set_group(&mut self, w: WinId, group: i32, screen: i32) {
        self.windows[w.0].user = UserData::Radio { group, screen };
    }

    // ---- sliders -----------------------------------------------------------------------

    pub(crate) fn slider(&self, w: WinId) -> SliderData {
        match &self.windows[w.0].user {
            UserData::Slider(s) => s.clone(),
            _ => SliderData::default(),
        }
    }

    pub(crate) fn slider_mut(&mut self, w: WinId) -> &mut SliderData {
        if !matches!(self.windows[w.0].user, UserData::Slider(_)) {
            self.windows[w.0].user = UserData::Slider(SliderData::default());
        }
        match &mut self.windows[w.0].user {
            UserData::Slider(s) => s,
            _ => unreachable!(),
        }
    }

    /// The slider's own part of `GWM_MOUSE_ENTERING` / `LEAVING` and the drag, shared by
    /// both orientations; `child_hilite` is the horizontal slider's thumb highlight.
    fn slider_mouse(
        &mut self,
        host: &mut dyn GuiHost,
        w: WinId,
        m: &Msg,
        child_hilite: bool,
    ) -> bool {
        let owner = self.owner_of(w);
        let tracked = bit(self.windows[w.0].style, GWS_MOUSE_TRACK);
        match m.msg {
            GWM_MOUSE_ENTERING | GWM_MOUSE_LEAVING => {
                let enter = m.msg == GWM_MOUSE_ENTERING;
                if tracked {
                    if enter {
                        self.set_state(w, WIN_STATE_HILITED);
                    } else {
                        self.clear_state(w, WIN_STATE_HILITED);
                    }
                    let msg = if enter {
                        GBM_MOUSE_ENTERING
                    } else {
                        GBM_MOUSE_LEAVING
                    };
                    self.sys(host, owner, msg, w, 0);
                }
                if child_hilite {
                    if let Some(c) = self.first_child(w) {
                        if bit(self.windows[c.0].style, GWS_PUSH_BUTTON) {
                            if enter {
                                self.set_state(c, WIN_STATE_HILITED);
                            } else {
                                self.clear_state(c, WIN_STATE_HILITED);
                            }
                        }
                    }
                }
                true
            }
            GWM_LEFT_DRAG => {
                if tracked {
                    self.sys(host, owner, GGM_LEFT_DRAG, w, m.d1);
                }
                true
            }
            GWM_LEFT_DOWN => true,
            _ => false,
        }
    }

    pub(crate) fn horz_slider_input(
        &mut self,
        host: &mut dyn GuiHost,
        w: WinId,
        m: &mut Msg,
    ) -> Handled {
        if self.slider_mouse(host, w, m, true) {
            return Handled::Handled;
        }
        let size = self.windows[w.0].size;
        let owner = self.owner_of(w);
        match m.msg {
            GWM_LEFT_UP => {
                let mousex = unpack_x(m.d1);
                let Some(child) = self.first_child(w) else {
                    return Handled::Handled;
                };
                let (x, _y) = self.win_get_screen_position(w);
                let cs = self.windows[child.0].size;
                let cp = self.windows[child.0].region.0;
                let center_x = cp.0 + cs.0 / 2;
                let page = size.0 / 5;
                let mut click = mousex - x;
                if click >= center_x {
                    click = center_x + page;
                    if click > mousex - x {
                        click = mousex - x;
                    }
                } else {
                    click = center_x - page;
                    if click < mousex - x {
                        click = mousex - x;
                    }
                }
                if click > x + size.0 - cs.0 / 2 {
                    click = x + size.1 - cs.0 / 2;
                }
                if click < cs.0 / 2 {
                    click = cs.0 / 2;
                }
                self.win_set_position(child, click - cs.0 / 2, HORIZONTAL_SLIDER_THUMB_POSITION);
                self.sys_i(host, Some(w), GGM_LEFT_DRAG, 0, m.d1);
            }
            GWM_CHAR => match m.d1 as i32 {
                KEY_RIGHT => {
                    if m.d2 as i32 & KEY_STATE_DOWN != 0 {
                        let s = self.slider(w);
                        if s.position > s.min_val + 1 {
                            let child = self.first_child(w);
                            let pos = s.position - 2;
                            self.slider_mut(w).position = pos;
                            self.sys(host, owner, GSM_SLIDER_TRACK, w, pos as isize);
                            if let Some(c) = child {
                                self.win_set_position(
                                    c,
                                    ((pos - s.min_val) as f32 * s.num_ticks) as i32,
                                    HORIZONTAL_SLIDER_THUMB_POSITION,
                                );
                            }
                        }
                    }
                }
                KEY_LEFT => {
                    if m.d2 as i32 & KEY_STATE_DOWN != 0 {
                        let s = self.slider(w);
                        if s.position < s.max_val - 1 {
                            let child = self.first_child(w);
                            let pos = s.position + 2;
                            self.slider_mut(w).position = pos;
                            self.sys(host, owner, GSM_SLIDER_TRACK, w, pos as isize);
                            if let Some(c) = child {
                                self.win_set_position(
                                    c,
                                    ((pos - s.min_val) as f32 * s.num_ticks) as i32,
                                    HORIZONTAL_SLIDER_THUMB_POSITION,
                                );
                            }
                        }
                    }
                }
                // `winNextTab()` / `winPrevTab()` of the window itself do nothing.
                KEY_DOWN | KEY_TAB | KEY_UP => {}
                _ => return Handled::Ignored,
            },
            _ => return Handled::Ignored,
        }
        Handled::Handled
    }

    pub(crate) fn horz_slider_system(
        &mut self,
        host: &mut dyn GuiHost,
        w: WinId,
        m: &mut Msg,
    ) -> Handled {
        let size = self.windows[w.0].size;
        let owner = self.owner_of(w);
        match m.msg {
            GGM_LEFT_DRAG => {
                let mousex = unpack_x(m.d2);
                let Some(child) = self.first_child(w) else {
                    return Handled::Handled;
                };
                let (x, _) = self.win_get_screen_position(w);
                let cs = self.windows[child.0].size;
                let (cx, _) = self.win_get_screen_position(child);
                let rel = self.windows[child.0].region.0;
                let center_x = cx + cs.0 / 2;
                let s = self.slider(w);
                if mousex > x + size.0 - HORIZONTAL_SLIDER_THUMB_WIDTH / 2 {
                    self.sys_i(host, Some(w), GSM_SET_SLIDER, s.max_val as isize, 0);
                    let p = self.slider(w).position;
                    self.sys(host, owner, GSM_SLIDER_TRACK, w, p as isize);
                    return Handled::Handled;
                } else if mousex < x + HORIZONTAL_SLIDER_THUMB_WIDTH / 2 {
                    self.sys_i(host, Some(w), GSM_SET_SLIDER, s.min_val as isize, 0);
                    let p = self.slider(w).position;
                    self.sys(host, owner, GSM_SLIDER_TRACK, w, p as isize);
                    return Handled::Handled;
                }
                if center_x < x + cs.0 / 2 {
                    self.win_set_position(child, 0, HORIZONTAL_SLIDER_THUMB_POSITION);
                    self.slider_mut(w).position = s.min_val;
                } else if center_x >= x + size.0 - cs.0 / 2 {
                    self.win_set_position(
                        child,
                        ((s.max_val - s.min_val) as f32 * s.num_ticks) as i32
                            - HORIZONTAL_SLIDER_THUMB_WIDTH / 2,
                        HORIZONTAL_SLIDER_THUMB_POSITION,
                    );
                    self.slider_mut(w).position = s.max_val;
                } else {
                    let delta = center_x - x - HORIZONTAL_SLIDER_THUMB_WIDTH / 2;
                    let mut pos = (delta as f32 / s.num_ticks) as i32 + s.min_val;
                    if pos > s.max_val {
                        pos = s.max_val;
                    }
                    if pos < s.min_val {
                        pos = s.min_val;
                    }
                    self.slider_mut(w).position = pos;
                    self.win_set_position(child, rel.0, HORIZONTAL_SLIDER_THUMB_POSITION);
                }
                let p = self.slider(w).position;
                self.sys(host, owner, GSM_SLIDER_TRACK, w, p as isize);
            }
            GSM_SET_SLIDER => {
                let s = self.slider(w);
                let child = self.first_child(w);
                self.slider_mut(w).position = m.d1 as i32;
                let mut np = ((m.d1 as i32 - s.min_val) as f32 * s.num_ticks) as i32;
                np = clamp(0, np, ((s.max_val - s.min_val) as f32 * s.num_ticks) as i32);
                if let Some(c) = child {
                    self.win_set_position(c, np, HORIZONTAL_SLIDER_THUMB_POSITION);
                }
            }
            GSM_SET_MIN_MAX => {
                let child = self.first_child(w);
                let (mn, mx) = (m.d1 as i32, m.d2 as i32);
                let s = self.slider_mut(w);
                s.min_val = mn;
                s.max_val = mx;
                s.num_ticks = (size.0 - HORIZONTAL_SLIDER_THUMB_WIDTH) as f32 / (mx - mn) as f32;
                s.position = mn;
                if let Some(c) = child {
                    self.win_set_position(c, 0, HORIZONTAL_SLIDER_THUMB_POSITION);
                }
            }
            GWM_CREATE | GWM_DESTROY => {}
            GWM_INPUT_FOCUS => {
                if m.d1 == 0 {
                    self.clear_state(w, WIN_STATE_HILITED);
                } else {
                    self.set_state(w, WIN_STATE_HILITED);
                }
                let id = self.windows[w.0].id as isize;
                self.sys_i(host, owner, GGM_FOCUS_CHANGE, m.d1, id);
                m.d2 = 1;
            }
            GGM_RESIZED => {
                if let Some(t) = self.first_child(w) {
                    self.win_set_size(t, GADGET_SIZE, m.d2 as i32);
                }
            }
            _ => return Handled::Ignored,
        }
        Handled::Handled
    }

    pub(crate) fn vert_slider_input(
        &mut self,
        host: &mut dyn GuiHost,
        w: WinId,
        m: &mut Msg,
    ) -> Handled {
        if self.slider_mouse(host, w, m, false) {
            return Handled::Handled;
        }
        let owner = self.owner_of(w);
        match m.msg {
            GWM_LEFT_UP => {
                let mousey = unpack_y(m.d1);
                let Some(child) = self.first_child(w) else {
                    return Handled::Handled;
                };
                let (_x, y) = self.win_get_screen_position(w);
                let size = self.windows[w.0].size;
                let cs = self.windows[child.0].size;
                let cp = self.windows[child.0].region.0;
                let center_y = cp.1 + cs.1 / 2;
                let page = size.1 / 5;
                let mut click = mousey - y;
                if click >= center_y {
                    click = center_y + page;
                    if click > mousey - y {
                        click = mousey - y;
                    }
                } else {
                    click = center_y - page;
                    if click < mousey - y {
                        click = mousey - y;
                    }
                }
                if click > y + size.1 - cs.1 / 2 {
                    click = y + size.1 - cs.1 / 2;
                }
                if click < cs.1 / 2 {
                    click = cs.1 / 2;
                }
                self.win_set_position(child, 0, click - cs.1 / 2);
                self.sys_i(host, Some(w), GGM_LEFT_DRAG, 0, m.d1);
            }
            GWM_CHAR => match m.d1 as i32 {
                KEY_UP => {
                    if m.d2 as i32 & KEY_STATE_DOWN != 0 {
                        let s = self.slider(w);
                        if s.position < s.max_val - 1 {
                            let child = self.first_child(w);
                            let pos = s.position + 2;
                            self.slider_mut(w).position = pos;
                            self.sys(host, owner, GSM_SLIDER_TRACK, w, pos as isize);
                            if let Some(c) = child {
                                self.win_set_position(
                                    c,
                                    0,
                                    ((s.max_val - pos) as f32 * s.num_ticks) as i32,
                                );
                            }
                        }
                    }
                }
                KEY_DOWN => {
                    if m.d2 as i32 & KEY_STATE_DOWN != 0 {
                        let s = self.slider(w);
                        if s.position > s.min_val + 1 {
                            let child = self.first_child(w);
                            let pos = s.position - 2;
                            self.slider_mut(w).position = pos;
                            self.sys(host, owner, GSM_SLIDER_TRACK, w, pos as isize);
                            if let Some(c) = child {
                                self.win_set_position(
                                    c,
                                    0,
                                    ((s.max_val - pos) as f32 * s.num_ticks) as i32,
                                );
                            }
                        }
                    }
                }
                KEY_RIGHT | KEY_TAB | KEY_LEFT => {}
                _ => return Handled::Ignored,
            },
            _ => return Handled::Ignored,
        }
        Handled::Handled
    }

    pub(crate) fn vert_slider_system(
        &mut self,
        host: &mut dyn GuiHost,
        w: WinId,
        m: &mut Msg,
    ) -> Handled {
        let owner = self.owner_of(w);
        match m.msg {
            GBM_SELECTED => {
                let p = self.slider(w).position;
                self.sys(host, owner, GSM_SLIDER_DONE, w, p as isize);
            }
            GGM_LEFT_DRAG => {
                let mousey = unpack_y(m.d2);
                let Some(child) = self.first_child(w) else {
                    return Handled::Handled;
                };
                let (_, y) = self.win_get_screen_position(w);
                let size = self.windows[w.0].size;
                let cs = self.windows[child.0].size;
                let (_, cy) = self.win_get_screen_position(child);
                let center_y = cy + cs.1 / 2;
                let s = self.slider(w);
                if mousey > y + size.1 {
                    self.sys_i(host, Some(w), GSM_SET_SLIDER, s.min_val as isize, 0);
                    let p = self.slider(w).position;
                    self.sys(host, owner, GSM_SLIDER_TRACK, w, p as isize);
                    return Handled::Handled;
                } else if mousey < y {
                    self.sys_i(host, Some(w), GSM_SET_SLIDER, s.max_val as isize, 0);
                    let p = self.slider(w).position;
                    self.sys(host, owner, GSM_SLIDER_TRACK, w, p as isize);
                    return Handled::Handled;
                }
                if center_y <= y + cs.1 / 2 {
                    self.win_set_position(child, 0, 0);
                    self.slider_mut(w).position = s.max_val;
                } else if center_y >= y + size.1 - cs.1 / 2 {
                    self.win_set_position(child, 0, size.1 - cs.1);
                    self.slider_mut(w).position = s.min_val;
                } else {
                    let delta = center_y - y - cs.1 / 2;
                    let mut pos = (delta as f32 / s.num_ticks) as i32;
                    if pos > s.max_val {
                        pos = s.max_val;
                    }
                    self.slider_mut(w).position = s.max_val - pos;
                }
                let p = self.slider(w).position;
                self.sys(host, owner, GSM_SLIDER_TRACK, w, p as isize);
            }
            GSM_SET_SLIDER => {
                let s = self.slider(w);
                let child = self.first_child(w);
                self.slider_mut(w).position = m.d1 as i32;
                let mut np = ((s.max_val - m.d1 as i32) as f32 * s.num_ticks) as i32;
                np = clamp(0, np, ((s.max_val - s.min_val) as f32 * s.num_ticks) as i32);
                if let Some(c) = child {
                    self.win_set_position(c, 0, np);
                }
            }
            GSM_SET_MIN_MAX => {
                let child = self.first_child(w);
                let size = self.windows[w.0].size;
                let (mn, mx) = (m.d1 as i32, m.d2 as i32);
                let s = self.slider_mut(w);
                s.min_val = mn;
                s.max_val = mx;
                s.num_ticks = (size.1 - GADGET_SIZE) as f32 / (mx - mn) as f32;
                s.position = mn;
                let np = ((mx - mn) as f32 * s.num_ticks) as i32;
                if let Some(c) = child {
                    self.win_set_position(c, 0, np);
                }
            }
            GWM_CREATE | GWM_DESTROY => {}
            GWM_INPUT_FOCUS => {
                if m.d1 == 0 {
                    self.clear_state(w, WIN_STATE_HILITED);
                } else {
                    self.set_state(w, WIN_STATE_HILITED);
                }
                let id = self.windows[w.0].id as isize;
                self.sys_i(host, owner, GGM_FOCUS_CHANGE, m.d1, id);
                m.d2 = 1;
            }
            GGM_RESIZED => {
                if let Some(t) = self.first_child(w) {
                    self.win_set_size(t, m.d1 as i32, GADGET_SIZE);
                }
            }
            _ => return Handled::Ignored,
        }
        Handled::Handled
    }

    /// `GadgetSliderGetPosition`.
    pub fn slider_position(&self, w: WinId) -> i32 {
        self.slider(w).position
    }

    // ---- progress bar ------------------------------------------------------------------

    pub(crate) fn progress_bar_system(&mut self, w: WinId, m: &mut Msg) -> Handled {
        match m.msg {
            GWM_DESTROY => self.windows[w.0].user = UserData::None,
            GPM_SET_PROGRESS => {
                let p = m.d1 as i32;
                if (0..=100).contains(&p) {
                    self.windows[w.0].user = UserData::Progress(p);
                }
            }
            _ => return Handled::Ignored,
        }
        Handled::Handled
    }

    /// The progress a bar shows (`winGetUserData` cast to an integer).
    pub fn progress(&self, w: WinId) -> i32 {
        match self.windows[w.0].user {
            UserData::Progress(p) => p,
            _ => 0,
        }
    }

    // ---- static text -------------------------------------------------------------------

    pub(crate) fn static_text_input(&mut self, w: WinId, m: &mut Msg) -> Handled {
        let _ = w;
        if m.msg == GWM_CHAR {
            match m.d1 as i32 {
                KEY_DOWN | KEY_RIGHT | KEY_TAB | KEY_UP | KEY_LEFT => return Handled::Handled,
                _ => return Handled::Ignored,
            }
        }
        Handled::Ignored
    }

    pub(crate) fn static_text_system(&mut self, w: WinId, m: &mut Msg) -> Handled {
        match m.msg {
            GGM_GET_LABEL => {
                if let UserData::Text(t) = &self.windows[w.0].user {
                    m.text = t.clone();
                }
            }
            GGM_SET_LABEL => {
                if m.d1 != 0 {
                    if let UserData::Text(t) = &mut self.windows[w.0].user {
                        *t = m.text.clone();
                    }
                }
            }
            GWM_CREATE => {}
            GWM_DESTROY => self.windows[w.0].user = UserData::None,
            _ => return Handled::Ignored,
        }
        Handled::Handled
    }

    /// `GadgetStaticTextGetText`.
    pub fn static_text_get_text(&self, w: WinId) -> String {
        match &self.windows[w.0].user {
            UserData::Text(t) => t.clone(),
            _ => String::new(),
        }
    }

    // ---- text entry ----------------------------------------------------------------------

    fn entry_mut(&mut self, w: WinId) -> &mut EntryState {
        match &mut self.windows[w.0].user {
            UserData::Entry(e) => e,
            _ => panic!("not a text entry"),
        }
    }

    /// `GadgetTextEntryGetText`.
    pub fn text_entry_get_text(&self, w: WinId) -> String {
        match &self.windows[w.0].user {
            UserData::Entry(e) => e.text.iter().collect(),
            _ => String::new(),
        }
    }

    /// `GadgetTextEntrySetText` (`GEM_SET_TEXT`).
    pub fn text_entry_set_text(&mut self, host: &mut dyn GuiHost, w: WinId, text: &str) {
        let mut m = Msg::new(GEM_SET_TEXT, 1, 0);
        m.text = text.to_string();
        self.send_system_msg(host, Some(w), &mut m);
    }

    /// `GadgetTextEntrySetMaxLen`.
    pub fn text_entry_set_max_len(&mut self, w: WinId, len: i32) {
        let e = self.entry_mut(w);
        e.max_text_len = len.min(ENTRY_TEXT_LEN);
    }

    pub(crate) fn text_entry_input(
        &mut self,
        host: &mut dyn GuiHost,
        w: WinId,
        m: &mut Msg,
    ) -> Handled {
        let owner = self.owner_of(w);
        match m.msg {
            GWM_IME_CHAR => {
                let ch = char::from_u32(m.d1 as u32).unwrap_or('\0');
                if m.d1 == 0x0D {
                    self.sys(host, owner, GEM_EDIT_DONE, w, 0);
                    return Handled::Handled;
                }
                if ch != '\0' {
                    let e = self.entry_mut(w);
                    if e.numerical_only && !ch.is_ascii_digit() {
                        return Handled::Handled;
                    }
                    if e.alpha_numerical_only && !ch.is_ascii_alphanumeric() {
                        return Handled::Handled;
                    }
                    if e.ascii_only && !ch.is_ascii() {
                        return Handled::Handled;
                    }
                    if e.char_pos < e.max_text_len - 1 {
                        e.text.push(ch);
                        e.secret.push('*');
                        e.char_pos += 1;
                        self.sys(host, owner, GEM_UPDATE_TEXT, w, 0);
                    }
                }
            }
            GWM_CHAR => {
                let state = m.d2 as i32;
                if state & KEY_STATE_DOWN != 0 && state & (KEY_STATE_ALT | KEY_STATE_CONTROL) != 0 {
                    return Handled::Ignored;
                }
                match m.d1 as i32 {
                    KEY_KPENTER | KEY_ENTER => {
                        if state & KEY_STATE_DOWN != 0 {
                            self.sys(host, owner, GEM_EDIT_DONE, w, 0);
                        }
                        return Handled::Handled;
                    }
                    KEY_ESC | KEY_PGUP | KEY_PGDN | KEY_HOME | KEY_END | KEY_CAPS | KEY_DEL => {
                        return Handled::Ignored
                    }
                    k if (KEY_F1..=KEY_F10).contains(&k) || k == KEY_F11 || k == KEY_F12 => {
                        return Handled::Ignored
                    }
                    KEY_DOWN | KEY_RIGHT | KEY_TAB => {
                        if state & KEY_STATE_DOWN != 0 {
                            let p = self.windows[w.0]
                                .parent
                                .filter(|&p| bit(self.windows[p.0].style, GWS_COMBO_BOX));
                            self.win_next_tab(host, p.unwrap_or(w));
                        }
                    }
                    KEY_UP | KEY_LEFT => {
                        if state & KEY_STATE_DOWN != 0 {
                            let p = self.windows[w.0]
                                .parent
                                .filter(|&p| bit(self.windows[p.0].style, GWS_COMBO_BOX));
                            self.win_prev_tab(host, p.unwrap_or(w));
                        }
                    }
                    KEY_BACKSPACE => {
                        if state & KEY_STATE_DOWN != 0 {
                            let e = self.entry_mut(w);
                            if e.con_char_pos == 0 && e.char_pos > 0 {
                                e.text.pop();
                                e.secret.pop();
                                e.char_pos -= 1;
                                self.sys(host, owner, GEM_UPDATE_TEXT, w, 0);
                            }
                        }
                    }
                    _ => {}
                }
            }
            GWM_LEFT_DOWN => {
                self.set_state(w, WIN_STATE_HILITED);
                self.win_set_focus_msg(host, Some(w));
            }
            GWM_MOUSE_ENTERING => {
                if bit(self.windows[w.0].style, GWS_MOUSE_TRACK) {
                    self.set_state(w, WIN_STATE_HILITED);
                    self.sys(host, owner, GBM_MOUSE_ENTERING, w, 0);
                }
            }
            GWM_MOUSE_LEAVING => {
                if bit(self.windows[w.0].style, GWS_MOUSE_TRACK) {
                    self.clear_state(w, WIN_STATE_HILITED);
                    self.sys(host, owner, GBM_MOUSE_LEAVING, w, 0);
                }
            }
            GWM_LEFT_DRAG => {
                if bit(self.windows[w.0].style, GWS_MOUSE_TRACK) {
                    self.sys(host, owner, GGM_LEFT_DRAG, w, 0);
                }
            }
            _ => return Handled::Ignored,
        }
        Handled::Handled
    }

    pub(crate) fn text_entry_system(
        &mut self,
        host: &mut dyn GuiHost,
        w: WinId,
        m: &mut Msg,
    ) -> Handled {
        match m.msg {
            GEM_GET_TEXT => m.text = self.text_entry_get_text(w),
            GEM_SET_TEXT => {
                let chars: Vec<char> = m.text.chars().collect();
                let e = self.entry_mut(w);
                e.char_pos = chars.len() as i32;
                e.secret = vec!['*'; chars.len()];
                e.text = chars;
                e.con_char_pos = 0;
            }
            GWM_CREATE | GWM_DESTROY => {}
            GWM_INPUT_FOCUS => {
                if m.d1 == 0 {
                    self.clear_state(w, WIN_STATE_SELECTED | WIN_STATE_HILITED);
                    self.entry_mut(w).con_char_pos = 0;
                } else {
                    self.set_state(w, WIN_STATE_SELECTED | WIN_STATE_HILITED);
                }
                let o = self.owner_of(w);
                let id = self.windows[w.0].id as isize;
                self.sys_i(host, o, GGM_FOCUS_CHANGE, m.d1, id);
                m.d2 = 1;
            }
            _ => return Handled::Ignored,
        }
        Handled::Handled
    }

    // ---- tab control ---------------------------------------------------------------------

    pub(crate) fn tab(&self, w: WinId) -> TabState {
        match &self.windows[w.0].user {
            UserData::Tab(t) => t.clone(),
            _ => TabState::default(),
        }
    }

    pub(crate) fn tab_mut(&mut self, w: WinId) -> &mut TabState {
        match &mut self.windows[w.0].user {
            UserData::Tab(t) => t,
            _ => panic!("not a tab control"),
        }
    }

    /// `gogoGadgetTabControl` after the window: the data, the panes, pane 0 shown.
    pub(crate) fn create_tab_control(&mut self, tab: WinId, gadget: &GadgetData) {
        let mut t = TabState::default();
        if let GadgetData::TabControl(d) = gadget {
            t.tab_orientation = d.tab_orientation;
            t.tab_edge = d.tab_edge;
            t.tab_width = d.tab_width;
            t.tab_height = d.tab_height;
            t.tab_count = d.tab_count;
            t.pane_border = d.pane_border;
            for (i, v) in d.sub_pane_disabled.iter().take(NUM_TAB_PANES).enumerate() {
                t.sub_pane_disabled[i] = *v;
            }
        }
        self.windows[tab.0].user = UserData::Tab(t);
        self.tab_control_compute_tab_region(tab);
        self.tab_control_create_sub_panes(tab);
        self.tab_control_show_sub_pane(tab, 0);
    }

    pub fn tab_control_compute_tab_region(&mut self, tab: WinId) {
        let (ww, wh) = self.windows[tab.0].size;
        let t = self.tab(tab);
        let (mut horz, mut vert) = (0, 0);
        let span_h = ww - 2 * t.pane_border - t.tab_count * t.tab_width;
        let span_v = wh - 2 * t.pane_border - t.tab_count * t.tab_height;
        if t.tab_edge == TP_TOP_SIDE || t.tab_edge == TP_BOTTOM_SIDE {
            if t.tab_orientation == TP_CENTER {
                horz = span_h / 2;
            } else if t.tab_orientation == TP_BOTTOMRIGHT {
                horz = span_h;
            }
        } else if t.tab_orientation == TP_CENTER {
            vert = span_v / 2;
        } else if t.tab_orientation == TP_BOTTOMRIGHT {
            vert = span_v;
        }
        let d = self.tab_mut(tab);
        if d.tab_edge == TP_TOP_SIDE {
            d.tabs_top = d.pane_border;
            d.tabs_bottom = d.pane_border + d.tab_height;
            d.tabs_left = d.pane_border + horz;
            d.tabs_right = d.pane_border + horz + d.tab_width * d.tab_count;
        } else if d.tab_edge == TP_BOTTOM_SIDE {
            d.tabs_top = wh - d.pane_border - d.tab_height;
            d.tabs_bottom = wh - d.pane_border;
            d.tabs_left = d.pane_border + horz;
            d.tabs_right = d.pane_border + horz + d.tab_width * d.tab_count;
        } else if d.tab_edge == TP_RIGHT_SIDE {
            d.tabs_left = ww - d.pane_border - d.tab_width;
            d.tabs_right = ww - d.pane_border;
            d.tabs_top = d.pane_border + vert;
            d.tabs_bottom = d.pane_border + vert + d.tab_height * d.tab_count;
        } else if d.tab_edge == TP_LEFT_SIDE {
            d.tabs_left = d.pane_border;
            d.tabs_right = d.pane_border + d.tab_width;
            d.tabs_top = d.pane_border + vert;
            d.tabs_bottom = d.pane_border + vert + d.tab_height * d.tab_count;
        }
    }

    fn tab_sub_pane_size(&self, tab: WinId) -> (i32, i32, i32, i32) {
        let (ww, wh) = self.windows[tab.0].size;
        let t = self.tab(tab);
        let height = if t.tab_edge == TP_TOP_SIDE || t.tab_edge == TP_BOTTOM_SIDE {
            wh - 2 * t.pane_border - t.tab_height
        } else {
            wh - 2 * t.pane_border
        };
        let width = if t.tab_edge == TP_LEFT_SIDE || t.tab_edge == TP_RIGHT_SIDE {
            ww - 2 * t.pane_border - t.tab_width
        } else {
            ww - 2 * t.pane_border
        };
        let x = if t.tab_edge == TP_LEFT_SIDE {
            t.pane_border + t.tab_width
        } else {
            t.pane_border
        };
        let y = if t.tab_edge == TP_TOP_SIDE {
            t.pane_border + t.tab_height
        } else {
            t.pane_border
        };
        (width, height, x, y)
    }

    /// `GadgetTabControlShowSubPane`.
    pub fn tab_control_show_sub_pane(&mut self, tab: WinId, which: i32) {
        let t = self.tab(tab);
        for p in t.sub_panes.iter().flatten() {
            self.win_hide(*p, true);
        }
        let mut active = if which >= 0
            && (which as usize) < NUM_TAB_PANES
            && t.sub_panes[which as usize].is_some()
        {
            which
        } else {
            0
        };
        active = active.min(t.tab_count - 1);
        self.tab_mut(tab).active_tab = active;
        if active >= 0 {
            if let Some(Some(p)) = t.sub_panes.get(active as usize) {
                self.win_hide(*p, false);
            }
        }
    }

    pub fn tab_control_create_sub_panes(&mut self, tab: WinId) {
        let (width, height, x, y) = self.tab_sub_pane_size(tab);
        for i in 0..NUM_TAB_PANES {
            match self.tab(tab).sub_panes[i] {
                None => {
                    let p = self.win_create(Some(tab), 0, x, y, width, height);
                    {
                        let pw = &mut self.windows[p.0];
                        pw.style |= GWS_TAB_PANE;
                        pw.name = format!("Pane {i}");
                        pw.system = Callback::Builtin(Builtin::PassSelectedButtonsToParent);
                    }
                    let en = bit(self.windows[tab.0].status, WIN_STATUS_ENABLED);
                    self.win_enable(p, en);
                    self.tab_mut(tab).sub_panes[i] = Some(p);
                }
                Some(p) => {
                    self.win_set_size(p, width, height);
                    self.win_set_position(p, x, y);
                }
            }
        }
        let a = self.tab(tab).active_tab;
        self.tab_control_show_sub_pane(tab, a);
    }

    pub fn tab_control_resize_sub_panes(&mut self, tab: WinId) {
        let (width, height, x, y) = self.tab_sub_pane_size(tab);
        for p in self.tab(tab).sub_panes.into_iter().flatten() {
            self.win_set_size(p, width, height);
            self.win_set_position(p, x, y);
        }
    }

    /// `GadgetTabControlFixupSubPaneList`: after the layout's own children exist, the pane
    /// array is refilled from the children, oldest first.
    pub fn tab_control_fixup_sub_pane_list(&mut self, tab: WinId) {
        let children = self.windows[tab.0].children.clone();
        let mut idx = 0;
        for &c in children.iter().rev() {
            if idx < NUM_TAB_PANES {
                self.tab_mut(tab).sub_panes[idx] = Some(c);
            }
            idx += 1;
        }
    }

    pub(crate) fn tab_control_input(
        &mut self,
        _host: &mut dyn GuiHost,
        tab: WinId,
        m: &mut Msg,
    ) -> Handled {
        let t = self.tab(tab);
        let (tx, ty) = self.win_get_screen_position(tab);
        let mx = unpack_x(m.d1) - tx;
        let my = unpack_y(m.d1) - ty;
        if m.msg == GWM_LEFT_DOWN {
            if mx < t.tabs_left || mx > t.tabs_right || my < t.tabs_top || my > t.tabs_bottom {
                return Handled::Handled;
            }
            let (dist, size) = if t.tab_edge == TP_RIGHT_SIDE || t.tab_edge == TP_LEFT_SIDE {
                (my - t.tabs_top, t.tab_height)
            } else {
                (mx - t.tabs_left, t.tab_width)
            };
            if size != 0 {
                let pressed = dist / size;
                if pressed >= 0
                    && (pressed as usize) < NUM_TAB_PANES
                    && !t.sub_pane_disabled[pressed as usize]
                    && pressed != t.active_tab
                {
                    self.tab_control_show_sub_pane(tab, pressed);
                }
            }
        }
        // The engine falls through to the default branch, so even a click on a tab is
        // reported as not handled.
        Handled::Ignored
    }

    pub(crate) fn tab_control_system(
        &mut self,
        host: &mut dyn GuiHost,
        tab: WinId,
        m: &mut Msg,
    ) -> Handled {
        match m.msg {
            GWM_CREATE | GWM_DESTROY => {}
            GGM_RESIZED => {
                self.tab_control_resize_sub_panes(tab);
                self.tab_control_compute_tab_region(tab);
            }
            GBM_SELECTED => {
                if let Some(p) = self.windows[tab.0].parent {
                    return self.send_system_msg(host, Some(p), m);
                }
            }
            _ => return Handled::Ignored,
        }
        Handled::Handled
    }
}
