//! Window transitions as time-driven state (slice U1 of
//! `docs/CLIENT_ARCHITECTURE_PLAN.md`; no packet: device code).
//!
//! Counterpart: `GameClient/GUI/GameWindowTransitions.cpp` and
//! `GameWindowTransitionsStyles.cpp`
//! (`vendor/GeneralsX/Core/GameEngine/Source/GameClient/GUI/`). The `WindowTransition`
//! INI blocks (`zh_assets::client_ini::ui::TransitionGroup`) name windows and a style
//! each; a [`TransitionGroup`] runs them against a frame counter that the handler
//! advances by a time scale per update, so what a window shows at a given elapsed time
//! is a pure function of that time and of the order of calls.
//!
//! Ported: the group and handler logic (`TransitionGroup::init/update/reverse/skip`,
//! `GameWindowTransitionsHandler::update/setGroup/reverse/remove`) and the styles
//! `FLASH` and `WINFADE`. A style's `draw` only draws rectangles and images of an alpha
//! that follows from its draw state; [`Transition::draw_alpha`] gives that alpha and the
//! renderer does the drawing. The other twelve styles (`BUTTONFLASH`, `WINSCALEUP`,
//! `MAINMENUSCALEUP`, `TYPETEXT`, `SCREENFADE`, `COUNTUP`, `FULLFADE`, `TEXTONFRAME`,
//! `MAINMENUMEDIUMSCALEUP`, `MAINMENUSMALLSCALEDOWN`, `CONTROLBARARROW`, and the two
//! sound and score ones) are not ported: [`TransitionStyle::Unported`] stands in, which
//! finishes at once and leaves its window alone. No oracle compares these states with the
//! reference; the unit tests restate the C++ switch statements.

use std::collections::BTreeMap;

use crate::window::{WinId, WindowManager};

/// `FLASHTRANSITION_*`: the frames of the flash.
const FLASH_START: i32 = 0;
const FLASH_FADE_IN_1: i32 = 1;
const FLASH_FADE_IN_3: i32 = 3;
const FLASH_FADE_TO_BACKGROUND_1: i32 = 4;
const FLASH_FADE_TO_BACKGROUND_4: i32 = 7;
const FLASH_END: i32 = 8;

/// `FADETRANSITION_*`.
const FADE_START: i32 = 0;
const FADE_FADE_IN_1: i32 = 1;
const FADE_FADE_IN_9: i32 = 9;
const FADE_END: i32 = 10;

/// The transition styles of `TransitionStyleNames`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransitionStyle {
    Flash,
    WinFade,
    /// A style whose behaviour is not ported (see the module doc), by its number.
    Unported(i32),
}

impl TransitionStyle {
    /// `getTransitionForStyle`'s `switch` on the style number.
    pub fn from_number(style: i32) -> Self {
        match style {
            0 => TransitionStyle::Flash,
            2 => TransitionStyle::WinFade,
            n => TransitionStyle::Unported(n),
        }
    }
}

/// `Transition` and its two ported subclasses, which share one state machine: a frame
/// moves the window between hidden and shown and sets a draw state.
#[derive(Clone, Debug)]
pub struct Transition {
    pub style: TransitionStyle,
    win: Option<WinId>,
    is_finished: bool,
    is_forward: bool,
    /// `m_drawState`: -1 for nothing to draw.
    draw_state: i32,
}

impl Transition {
    fn new(style: TransitionStyle) -> Self {
        Transition {
            style,
            win: None,
            is_finished: false,
            is_forward: true,
            draw_state: -1,
        }
    }

    /// `m_frameLength`.
    pub fn frame_length(&self) -> i32 {
        match self.style {
            TransitionStyle::Flash => FLASH_END,
            TransitionStyle::WinFade => FADE_END,
            TransitionStyle::Unported(_) => 0,
        }
    }

    pub fn is_finished(&self) -> bool {
        self.is_finished
    }

    pub fn draw_state(&self) -> i32 {
        self.draw_state
    }

    pub fn window(&self) -> Option<WinId> {
        self.win
    }

    /// `init(win)`: at frame 0 the window is shown for a reversed sequence and left as
    /// it is for a forward one; the sequence then runs forward.
    pub fn init(&mut self, mgr: &mut WindowManager, win: Option<WinId>) {
        self.win = win;
        if matches!(self.style, TransitionStyle::Unported(_)) || win.is_none() {
            self.is_finished = true;
            return;
        }
        self.is_forward = false;
        self.update(mgr, 0);
        self.is_finished = false;
        self.is_forward = true;
    }

    /// `update(frame)` for a frame relative to the window's delay.
    pub fn update(&mut self, mgr: &mut WindowManager, frame: i32) {
        let (start, end) = match self.style {
            TransitionStyle::Flash => (FLASH_START, FLASH_END),
            TransitionStyle::WinFade => (FADE_START, FADE_END),
            TransitionStyle::Unported(_) => return,
        };
        self.draw_state = -1;
        let Some(win) = self.win else {
            self.is_finished = true;
            return;
        };
        if frame < start || frame > end {
            return;
        }
        if frame == start {
            if !self.is_forward {
                mgr.win_hide(win, true);
                self.is_finished = true;
            }
        } else if frame == end {
            if self.is_forward {
                mgr.win_hide(win, false);
                self.is_finished = true;
            }
        } else {
            let fading_in = match self.style {
                TransitionStyle::Flash => (FLASH_FADE_IN_1..=FLASH_FADE_IN_3).contains(&frame),
                _ => (FADE_FADE_IN_1..=FADE_FADE_IN_9).contains(&frame),
            };
            // The flash's `FADE_TO_BACKGROUND` frames show the window under the fill.
            let to_background = self.style == TransitionStyle::Flash
                && (FLASH_FADE_TO_BACKGROUND_1..=FLASH_FADE_TO_BACKGROUND_4).contains(&frame);
            if fading_in {
                mgr.win_hide(win, true);
                self.draw_state = frame;
            } else if to_background {
                mgr.win_hide(win, false);
                self.draw_state = frame;
            }
        }
    }

    /// `reverse`: the sequence runs backward and is unfinished again.
    pub fn reverse(&mut self) {
        if matches!(self.style, TransitionStyle::Unported(_)) {
            return;
        }
        self.is_finished = self.win.is_none();
        self.is_forward = false;
    }

    /// `skip`: straight to the last frame.
    pub fn skip(&mut self, mgr: &mut WindowManager) {
        if matches!(self.style, TransitionStyle::Unported(_)) {
            return;
        }
        if self.win.is_none() {
            self.is_finished = true;
            return;
        }
        let end = self.frame_length();
        self.update(mgr, end);
    }

    /// `unlinkGameWindow`: the window is gone.
    pub fn unlink_game_window(&mut self, win: WinId) {
        if self.win == Some(win) {
            self.win = None;
        }
    }

    /// What `draw` draws now, as `(border alpha, fill alpha)` of the flash (white,
    /// `RTS_ZEROHOUR`) or `(0, image alpha)` of the fade, or `None` for nothing.
    pub fn draw_alpha(&self) -> Option<(u8, u8)> {
        self.win?;
        let s = self.draw_state;
        match self.style {
            TransitionStyle::Flash => {
                let border = [100, 150, 200, 250, 250, 250, 250];
                let fill = [33, 66, 99, 75, 50, 25, 10];
                (FLASH_FADE_IN_1..=FLASH_FADE_TO_BACKGROUND_4)
                    .contains(&s)
                    .then(|| (border[(s - 1) as usize], fill[(s - 1) as usize]))
            }
            TransitionStyle::WinFade => (FADE_FADE_IN_1..=FADE_FADE_IN_9)
                .contains(&s)
                .then(|| (0, (25 * s) as u8)),
            TransitionStyle::Unported(_) => None,
        }
    }
}

/// `TransitionWindow`: one window of a group, its style and its start delay.
#[derive(Clone, Debug)]
pub struct TransitionWindow {
    pub win_name: String,
    pub style: i32,
    pub frame_delay: i32,
    current_frame_delay: i32,
    transition: Option<Transition>,
}

impl TransitionWindow {
    pub fn new(win_name: &str, style: i32, frame_delay: i32) -> Self {
        TransitionWindow {
            win_name: win_name.to_string(),
            style,
            frame_delay,
            current_frame_delay: frame_delay,
            transition: None,
        }
    }

    /// `init`: finds the window by name id and starts a fresh transition of the style.
    pub fn init(&mut self, mgr: &mut WindowManager, id_of_name: &mut dyn FnMut(&str) -> i32) {
        let id = id_of_name(&self.win_name);
        let win = mgr.win_get_window_from_id(None, id);
        self.current_frame_delay = self.frame_delay;
        let mut t = Transition::new(TransitionStyle::from_number(self.style));
        t.init(mgr, win);
        self.transition = Some(t);
    }

    pub fn transition(&self) -> Option<&Transition> {
        self.transition.as_ref()
    }

    fn update(&mut self, mgr: &mut WindowManager, frame: i32) {
        let Some(t) = self.transition.as_mut() else {
            return;
        };
        if frame < self.current_frame_delay || frame > self.current_frame_delay + t.frame_length() {
            return;
        }
        t.update(mgr, frame - self.current_frame_delay);
    }

    fn is_finished(&self) -> bool {
        self.transition.as_ref().is_none_or(Transition::is_finished)
    }

    /// `getTotalFrames`.
    fn total_frames(&self) -> i32 {
        self.frame_delay + self.transition.as_ref().map_or(0, Transition::frame_length)
    }
}

/// `TransitionGroup`.
#[derive(Clone, Debug, Default)]
pub struct TransitionGroup {
    pub name: String,
    pub fire_once: bool,
    pub windows: Vec<TransitionWindow>,
    current_frame: f32,
    direction: i32,
}

impl TransitionGroup {
    pub fn new(name: &str, fire_once: bool) -> Self {
        TransitionGroup {
            name: name.to_string(),
            fire_once,
            windows: Vec::new(),
            current_frame: 0.0,
            direction: 1,
        }
    }

    /// `addWindow`.
    pub fn add_window(&mut self, win_name: &str, style: i32, frame_delay: i32) {
        self.windows
            .push(TransitionWindow::new(win_name, style, frame_delay));
    }

    /// `hasWindow`.
    pub fn has_window(&self, win_name: &str) -> bool {
        self.windows
            .iter()
            .any(|w| w.win_name.eq_ignore_ascii_case(win_name))
    }

    pub fn current_frame(&self) -> f32 {
        self.current_frame
    }

    /// `init`: back to frame 0, forward, every window found and started.
    pub fn init(&mut self, mgr: &mut WindowManager, id_of_name: &mut dyn FnMut(&str) -> i32) {
        self.current_frame = 0.0;
        self.direction = 1;
        for w in &mut self.windows {
            w.init(mgr, id_of_name);
        }
    }

    /// `update`: the frame counter moves by `direction * time_scale`
    /// (`getBaseOverUpdateFpsRatio() * m_gameWindowTransitionSpeedMultiplier`) and every
    /// whole frame it passes is run for each window, stopping early once all finished.
    pub fn update(&mut self, mgr: &mut WindowManager, time_scale: f32) {
        let prev = self.current_frame as i32;
        self.current_frame += self.direction as f32 * time_scale;
        let new = self.current_frame as i32;
        if new == prev {
            return;
        }
        let step = if new > prev { 1 } else { -1 };
        let mut frame = prev + step;
        while frame != new + step {
            let mut finished = true;
            for w in &mut self.windows {
                w.update(mgr, frame);
                finished &= w.is_finished();
            }
            if finished {
                break;
            }
            frame += step;
        }
    }

    pub fn is_finished(&self) -> bool {
        self.windows.iter().all(TransitionWindow::is_finished)
    }

    /// `reverse`: runs backward from the longest window's total frames.
    pub fn reverse(&mut self) {
        self.direction = -1;
        let total = self
            .windows
            .iter()
            .map(TransitionWindow::total_frames)
            .max()
            .unwrap_or(0);
        for w in &mut self.windows {
            if let Some(t) = w.transition.as_mut() {
                t.reverse();
            }
        }
        self.current_frame = total as f32;
    }

    pub fn is_reversed(&self) -> bool {
        self.direction < 0
    }

    pub fn skip(&mut self, mgr: &mut WindowManager) {
        for w in &mut self.windows {
            if let Some(t) = w.transition.as_mut() {
                t.skip(mgr);
            }
        }
    }

    /// `unlinkGameWindow` of every window's transition.
    pub fn unlink_game_window(&mut self, win: WinId) {
        for w in &mut self.windows {
            if let Some(t) = w.transition.as_mut() {
                t.unlink_game_window(win);
            }
        }
    }
}

/// `GameWindowTransitionsHandler`: the groups by name and which one runs, which waits and
/// which was drawn last.
#[derive(Clone, Debug, Default)]
pub struct TransitionsHandler {
    groups: BTreeMap<String, TransitionGroup>,
    current: Option<String>,
    pending: Option<String>,
    draw: Option<String>,
    secondary_draw: Option<String>,
}

impl TransitionsHandler {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds the groups of the parsed `WindowTransition` blocks.
    pub fn load(&mut self, blocks: &BTreeMap<String, zh_assets::client_ini::ui::TransitionGroup>) {
        for g in blocks.values() {
            let mut group = TransitionGroup::new(&g.name, g.fire_once != 0);
            for w in &g.windows {
                group.add_window(&w.win_name, w.style, w.frame_delay);
            }
            self.groups.insert(g.name.to_ascii_lowercase(), group);
        }
    }

    fn key(name: &str) -> String {
        name.to_ascii_lowercase()
    }

    pub fn find_group(&self, name: &str) -> Option<&TransitionGroup> {
        self.groups.get(&Self::key(name))
    }

    pub fn current(&self) -> Option<&TransitionGroup> {
        self.current.as_ref().and_then(|k| self.groups.get(k))
    }

    pub fn pending_name(&self) -> Option<&str> {
        self.pending.as_deref()
    }

    pub fn draw_groups(&self) -> (Option<&str>, Option<&str>) {
        (self.draw.as_deref(), self.secondary_draw.as_deref())
    }

    /// `reset`.
    pub fn reset(&mut self) {
        self.current = None;
        self.pending = None;
        self.draw = None;
        self.secondary_draw = None;
    }

    /// `isFinished`: no group runs, or the running one is done.
    pub fn is_finished(&self) -> bool {
        self.current().is_none_or(TransitionGroup::is_finished)
    }

    fn found(&self, name: &str) -> Option<String> {
        let k = Self::key(name);
        self.groups.contains_key(&k).then_some(k)
    }

    fn group_mut(&mut self, key: &str) -> &mut TransitionGroup {
        self.groups.get_mut(key).expect("group exists")
    }

    /// `update`.
    pub fn update(&mut self, mgr: &mut WindowManager, time_scale: f32) {
        self.secondary_draw = if self.draw != self.current {
            self.draw.clone()
        } else {
            None
        };
        self.draw = self.current.clone();
        if let Some(c) = self.current.clone() {
            if !self.groups[&c].is_finished() {
                self.group_mut(&c).update(mgr, time_scale);
            }
        }
        if let Some(c) = &self.current {
            let g = &self.groups[c];
            if g.is_finished() && g.fire_once {
                self.current = None;
            }
        }
        if let (Some(c), Some(_)) = (&self.current, &self.pending) {
            if self.groups[c].is_finished() {
                self.current = self.pending.take();
            }
        }
        if self.current.is_none() && self.pending.is_some() {
            self.current = self.pending.take();
        }
        if let Some(c) = &self.current {
            let g = &self.groups[c];
            if g.is_finished() && g.is_reversed() {
                self.current = None;
            }
        }
    }

    /// `setGroup`: with `immediate` the running group is skipped and replaced; otherwise
    /// it is reversed (unless fire-once or already reversed) and the new one waits.
    pub fn set_group(
        &mut self,
        mgr: &mut WindowManager,
        name: &str,
        immediate: bool,
        id_of_name: &mut dyn FnMut(&str) -> i32,
    ) {
        if name.is_empty() && immediate {
            self.current = None;
        }
        if immediate {
            if let Some(c) = self.current.clone() {
                self.group_mut(&c).skip(mgr);
                self.current = self.found(name);
                if let Some(n) = self.current.clone() {
                    self.group_mut(&n).init(mgr, id_of_name);
                }
                return;
            }
        }
        if let Some(c) = self.current.clone() {
            let g = self.group_mut(&c);
            if !g.fire_once && !g.is_reversed() {
                g.reverse();
            }
            self.pending = self.found(name);
            if let Some(p) = self.pending.clone() {
                self.group_mut(&p).init(mgr, id_of_name);
            }
            return;
        }
        self.current = self.found(name);
        if let Some(n) = self.current.clone() {
            self.group_mut(&n).init(mgr, id_of_name);
        }
    }

    /// `reverse(groupName)`.
    pub fn reverse(
        &mut self,
        mgr: &mut WindowManager,
        name: &str,
        id_of_name: &mut dyn FnMut(&str) -> i32,
    ) {
        let Some(g) = self.found(name) else { return };
        if self.current.as_ref() == Some(&g) {
            self.group_mut(&g).reverse();
            return;
        }
        if self.pending.as_ref() == Some(&g) {
            self.pending = None;
            return;
        }
        if let Some(c) = self.current.clone() {
            self.group_mut(&c).skip(mgr);
        }
        if let Some(p) = self.pending.clone() {
            self.group_mut(&p).skip(mgr);
        }
        self.group_mut(&g).init(mgr, id_of_name);
        self.group_mut(&g).skip(mgr);
        self.group_mut(&g).reverse();
        self.current = Some(g);
        self.pending = None;
    }

    /// `remove(groupName, skipPending)`.
    pub fn remove(&mut self, mgr: &mut WindowManager, name: &str, skip_pending: bool) {
        let Some(g) = self.found(name) else { return };
        if self.pending.as_ref() == Some(&g) {
            if skip_pending {
                self.group_mut(&g).skip(mgr);
            }
            self.pending = None;
        }
        if self.current.as_ref() == Some(&g) {
            self.group_mut(&g).skip(mgr);
            self.current = self.pending.clone();
        }
    }

    /// `GameWindow::unlinkFromTransitionWindows` for a window about to be destroyed.
    pub fn unlink_game_window(&mut self, win: WinId) {
        for g in self.groups.values_mut() {
            g.unlink_game_window(win);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::{WIN_STATUS_ENABLED, WIN_STATUS_HIDDEN};

    fn setup() -> (WindowManager, WinId) {
        let mut m = WindowManager::new(800, 600);
        let w = m.win_create(None, WIN_STATUS_ENABLED, 0, 0, 100, 50);
        m.window_mut(w).id = 7;
        (m, w)
    }

    fn ids(name: &str) -> i32 {
        if name == "win" {
            7
        } else {
            0
        }
    }

    fn group(style: i32, delay: i32) -> TransitionGroup {
        let mut g = TransitionGroup::new("g", false);
        g.add_window("win", style, delay);
        g
    }

    #[test]
    fn a_flash_hides_then_flashes_then_shows() {
        let (mut m, w) = setup();
        let mut g = group(0, 2);
        g.init(&mut m, &mut ids);
        // `init` runs frame 0 backward, which hides the window until the flash is done.
        assert!(m.window(w).has_status(WIN_STATUS_HIDDEN));
        let mut states = Vec::new();
        for _ in 0..12 {
            g.update(&mut m, 1.0);
            let t = g.windows[0].transition().unwrap();
            states.push((t.draw_state(), m.window(w).has_status(WIN_STATUS_HIDDEN)));
        }
        // Frames 1, 2 before the delay: nothing. Then delay 2: frame 0 .. 8 at frames 2..10.
        assert_eq!(states[0], (-1, true));
        assert_eq!(states[2], (1, true)); // frame 3 = flash frame 1: hidden, drawing
        assert_eq!(states[4], (3, true));
        assert_eq!(states[5], (4, false)); // fade to background: shown under the fill
        assert_eq!(states[8], (7, false));
        assert!(g.is_finished());
        assert_eq!(states[9], (-1, false)); // frame 10 = END
        assert_eq!(g.windows[0].transition().unwrap().frame_length(), FLASH_END);
    }

    #[test]
    fn reversing_runs_back_to_a_hidden_window() {
        let (mut m, w) = setup();
        let mut g = group(2, 0);
        g.init(&mut m, &mut ids);
        g.skip(&mut m);
        assert!(g.is_finished());
        g.reverse();
        assert!(g.is_reversed());
        assert_eq!(g.current_frame(), 10.0);
        assert!(!g.is_finished());
        for _ in 0..12 {
            g.update(&mut m, 1.0);
        }
        assert!(g.is_finished());
        assert!(m.window(w).has_status(WIN_STATUS_HIDDEN));
    }

    #[test]
    fn a_fractional_time_scale_runs_each_frame_once() {
        let (mut m, _w) = setup();
        let mut g = group(2, 0);
        g.init(&mut m, &mut ids);
        let mut seen = Vec::new();
        for _ in 0..8 {
            g.update(&mut m, 0.5);
            seen.push(g.windows[0].transition().unwrap().draw_state());
        }
        // 0.5, 1.0 (frame 1), 1.5, 2.0 (frame 2) ...: a new frame runs on every second
        // update and the draw state stays as the last frame left it in between.
        assert_eq!(seen, vec![-1, 1, 1, 2, 2, 3, 3, 4]);
        assert_eq!(
            g.windows[0].transition().unwrap().draw_alpha(),
            Some((0, 100))
        );
    }

    #[test]
    fn the_handler_reverses_the_current_group_and_starts_the_next() {
        let (mut m, _w) = setup();
        let mut h = TransitionsHandler::new();
        let mut a = group(2, 0);
        a.name = "A".into();
        let mut b = group(0, 0);
        b.name = "B".into();
        h.groups.insert("a".into(), a);
        h.groups.insert("b".into(), b);
        h.set_group(&mut m, "A", false, &mut ids);
        assert_eq!(h.current().map(|g| g.name.as_str()), Some("A"));
        h.set_group(&mut m, "B", false, &mut ids);
        assert!(h.current().unwrap().is_reversed());
        assert_eq!(h.pending_name(), Some("b"));
        for _ in 0..30 {
            h.update(&mut m, 1.0);
        }
        assert_eq!(h.current().map(|g| g.name.as_str()), Some("B"));
        assert_eq!(h.pending_name(), None);
    }

    #[test]
    fn unported_styles_finish_at_once() {
        let (mut m, w) = setup();
        let mut g = group(4, 0);
        g.init(&mut m, &mut ids);
        assert!(g.is_finished());
        g.update(&mut m, 1.0);
        assert!(!m.window(w).has_status(WIN_STATUS_HIDDEN));
        assert_eq!(
            TransitionStyle::from_number(4),
            TransitionStyle::Unported(4)
        );
    }
}
