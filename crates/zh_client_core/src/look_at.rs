//! `LookAtTranslator`: the camera keys, edge scrolling, right-button scrolling, middle-button
//! rotation, the wheel zoom and the saved views (slice U3 of `docs/CLIENT_ARCHITECTURE_PLAN.md`).
//!
//! Reference: `vendor/GeneralsX/Core/GameEngine/Source/GameClient/MessageStream/LookAtXlat.cpp`
//! (Release build: the `RTS_DEBUG` pitch, field-of-view and plane-lock cases are left out, and
//! so is the Win32-only windowed-app check of `canScrollAtScreenEdge`).
//!
//! The view (`TheTacticalView`), the in-game UI, the display and the global data it asks are
//! behind [`ViewHost`]; `timeGetTime()` is [`ViewHost::time_ms`]. The reference keeps the four
//! held scroll directions in a file `static`; here they belong to the translator.
//!
//! No packet. No oracle: the C++ translator needs `TheTacticalView`, `TheDisplay` and
//! `TheInGameUI` state that the headless harness has no honest stand-ins for, and reads the wall
//! clock, so `tests` below check each case against the C++ text instead.

use zh_common::math::{gm_floorf, Coord2D, Coord3D, ICoord2D};
use zh_common::types::{Int, Real, UnsignedInt};
use zh_logic::gamelogic::message_stream::{GameMessage, GameMessageDisposition, GameMessageType};

use crate::input::{KEY_DOWN, KEY_LEFT, KEY_RIGHT, KEY_STATE_UP, KEY_UP};
use crate::xlat::{ClientHost, ClientTranslator, XlatCtx};

/// `MAX_VIEW_LOCS`.
pub const MAX_VIEW_LOCS: usize = 8;
/// `View::ZoomHeightPerSecond`.
pub const ZOOM_HEIGHT_PER_SECOND: Real = 10.0;
const SCROLL_MULTIPLIER: Real = 2.0;
const SCROLL_AMT: Real = 100.0 * SCROLL_MULTIPLIER;
const EDGE_SCROLL_SIZE: Int = 3;
const MSEC_PER_SECOND: UnsignedInt = 1000;

/// `ViewLocation`: where the camera looks.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ViewLocation {
    pub position: Coord3D,
    pub angle: Real,
    pub pitch: Real,
    pub zoom: Real,
}

/// `LookAtTranslator::ScrollType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollType {
    None,
    Rmb,
    Key,
    ScreenEdge,
}

/// What `LookAtTranslator` asks of the view, the UI, the display and the global data. The
/// defaults describe an idle camera and the stock settings.
pub trait ViewHost {
    /// `timeGetTime()`.
    fn time_ms(&self) -> UnsignedInt {
        0
    }
    // TheInGameUI
    fn input_enabled(&self) -> bool {
        true
    }
    fn is_selecting(&self) -> bool {
        false
    }
    fn ui_is_scrolling(&self) -> bool {
        false
    }
    fn set_ui_scrolling(&mut self, _scrolling: bool) {}
    fn is_in_force_attack_mode(&self) -> bool {
        false
    }
    fn should_move_rmb_scroll_anchor(&self) -> bool {
        false
    }
    fn set_scroll_amount(&mut self, _offset: Coord2D) {}
    /// `TheInGameUI->message(format(GUI:BookmarkXSet, slot))`.
    fn bookmark_set_message(&mut self, _slot: Int) {}
    // TheDisplay, TheMouse
    fn display_size(&self) -> (Int, Int) {
        (800, 600)
    }
    fn cursor_captured(&self) -> bool {
        true
    }
    fn mouse_cursor(&self) -> Int {
        0
    }
    fn set_mouse_cursor(&mut self, _cursor: Int) {}
    // TheTacticalView
    fn view_angle(&self) -> Real {
        0.0
    }
    fn view_pitch(&self) -> Real {
        0.0
    }
    fn view_location(&self) -> ViewLocation {
        ViewLocation::default()
    }
    fn view_camera_3d_position(&self) -> Coord3D {
        Coord3D::default()
    }
    fn view_camera_3d_direction(&self) -> Coord3D {
        Coord3D::default()
    }
    fn set_mouse_lock(&mut self, _locked: bool) {}
    fn user_set_angle(&mut self, _angle: Real) {}
    fn user_set_pitch(&mut self, _pitch: Real) {}
    fn user_zoom(&mut self, _zoom: Real) {}
    fn user_reset_pivot_to_ground(&mut self) {}
    fn user_set_angle_to_default(&mut self) {}
    fn user_set_pitch_to_default(&mut self) {}
    fn user_set_zoom_to_default(&mut self) {}
    fn user_set_location(&mut self, _location: &ViewLocation) {}
    fn scroll_by(&mut self, _offset: Coord2D) {}
    fn user_scroll_by(&mut self, _offset: Coord2D) {}
    // TheGlobalData, TheFramePacer, TheGameLogic
    fn mouse_scroll_factor(&self) -> Real {
        1.0
    }
    fn keyboard_scroll_factor(&self) -> Real {
        0.5
    }
    fn horizontal_scroll_speed_factor(&self) -> Real {
        1.0
    }
    fn vertical_scroll_speed_factor(&self) -> Real {
        1.0
    }
    fn use_alternate_mouse(&self) -> bool {
        false
    }
    fn use_right_mouse_scroll_with_alternate_mouse(&self) -> bool {
        false
    }
    fn save_camera_in_replay(&self) -> bool {
        false
    }
    fn in_single_player_or_skirmish(&self) -> bool {
        false
    }
    /// `TheFramePacer->getBaseOverUpdateFpsRatio()`.
    fn base_over_update_fps_ratio(&self) -> Real {
        1.0
    }
    /// The statistics collector's scroll timer (`startScrollTime`, `endScrollTime`).
    fn scroll_time(&mut self, _start: bool) {}
}

/// The translator and its state.
#[derive(Debug)]
pub struct LookAtTranslator {
    scroll_dir: [bool; 4],
    is_scrolling: bool,
    is_rotating: bool,
    scroll_type: ScrollType,
    anchor: ICoord2D,
    original_anchor: ICoord2D,
    current_pos: ICoord2D,
    anchor_angle: Real,
    middle_button_down_time_msec: UnsignedInt,
    last_mouse_move_time_msec: UnsignedInt,
    prev_cursor: Int,
    view_location: [ViewLocation; MAX_VIEW_LOCS],
}

const DIR_UP: usize = 0;
const DIR_DOWN: usize = 1;
const DIR_LEFT: usize = 2;
const DIR_RIGHT: usize = 3;

impl Default for LookAtTranslator {
    fn default() -> Self {
        Self::new()
    }
}

impl LookAtTranslator {
    pub fn new() -> Self {
        Self {
            scroll_dir: [false; 4],
            is_scrolling: false,
            is_rotating: false,
            scroll_type: ScrollType::None,
            anchor: ICoord2D { x: 0, y: 0 },
            original_anchor: ICoord2D { x: 0, y: 0 },
            current_pos: ICoord2D { x: 0, y: 0 },
            anchor_angle: 0.0,
            middle_button_down_time_msec: 0,
            last_mouse_move_time_msec: 0,
            prev_cursor: 0,
            view_location: [ViewLocation::default(); MAX_VIEW_LOCS],
        }
    }

    pub fn is_scrolling(&self) -> bool {
        self.is_scrolling
    }

    pub fn scroll_type(&self) -> ScrollType {
        self.scroll_type
    }

    /// `getRMBScrollAnchor`.
    pub fn rmb_scroll_anchor(&self) -> Option<ICoord2D> {
        (self.is_scrolling && self.scroll_type == ScrollType::Rmb).then_some(self.anchor)
    }

    /// `hasMouseMovedRecently`.
    pub fn has_mouse_moved_recently(&self, now: UnsignedInt) -> bool {
        now.wrapping_sub(self.last_mouse_move_time_msec) <= MSEC_PER_SECOND
    }

    pub fn set_current_pos(&mut self, pos: ICoord2D) {
        self.current_pos = pos;
    }

    /// `resetModes`.
    pub fn reset_modes(&mut self) {
        self.is_scrolling = false;
        self.is_rotating = false;
    }

    fn set_scrolling(&mut self, scroll_type: ScrollType, host: &mut dyn ClientHost) {
        if !host.input_enabled() {
            return;
        }
        self.prev_cursor = host.mouse_cursor();
        self.is_scrolling = true;
        host.set_ui_scrolling(true);
        host.set_mouse_lock(true);
        self.scroll_type = scroll_type;
        host.scroll_time(true);
    }

    fn stop_scrolling(&mut self, host: &mut dyn ClientHost) {
        self.is_scrolling = false;
        host.set_ui_scrolling(false);
        host.set_mouse_lock(false);
        host.set_mouse_cursor(self.prev_cursor);
        self.scroll_type = ScrollType::None;
        host.scroll_time(false);
    }

    fn can_scroll_at_screen_edge(host: &dyn ClientHost) -> bool {
        host.cursor_captured()
    }

    fn on_mouse_position(&mut self, msg: &GameMessage, host: &mut dyn ClientHost) {
        let pos = msg.get_argument(0).pixel;
        if self.current_pos.x != pos.x || self.current_pos.y != pos.y {
            self.last_mouse_move_time_msec = host.time_ms();
        }
        self.current_pos = pos;
        let (width, height) = host.display_size();
        if !host.input_enabled() {
            if self.is_scrolling {
                self.stop_scrolling(host);
            }
            return;
        }
        let e = EDGE_SCROLL_SIZE;
        if Self::can_scroll_at_screen_edge(host) {
            if self.is_scrolling {
                if self.scroll_type == ScrollType::ScreenEdge
                    && self.current_pos.x >= e
                    && self.current_pos.y >= e
                    && self.current_pos.y < height - e
                    && self.current_pos.x < width - e
                {
                    self.stop_scrolling(host);
                }
            } else if self.current_pos.x < e
                || self.current_pos.y < e
                || self.current_pos.y >= height - e
                || self.current_pos.x >= width - e
            {
                self.set_scrolling(ScrollType::ScreenEdge, host);
            }
        }
        if self.is_rotating {
            const FACTOR: Real = 0.01;
            let angle = FACTOR * (self.current_pos.x - self.original_anchor.x) as Real;
            let mut target_angle = self.anchor_angle + angle;
            if host.is_in_force_attack_mode() {
                let snap_radians: Real = 45.0 * (std::f32::consts::PI / 180.0);
                target_angle = gm_floorf(target_angle / snap_radians + 0.5) * snap_radians;
            }
            host.user_set_angle(target_angle);
            self.anchor = pos;
        }
    }

    fn on_frame_tick(&mut self, ctx: &mut XlatCtx<'_>) {
        let host = &mut *ctx.host;
        let mut offset = Coord2D::new(0.0, 0.0);
        if self.is_scrolling && !host.ui_is_scrolling() {
            host.set_scroll_amount(offset);
            host.scroll_by(offset);
            self.stop_scrolling(host);
        } else if self.is_scrolling {
            let fps_ratio = host.base_over_update_fps_ratio();
            let hs = host.horizontal_scroll_speed_factor();
            let vs = host.vertical_scroll_speed_factor();
            let ks = host.keyboard_scroll_factor();
            match self.scroll_type {
                ScrollType::Rmb => {
                    if host.should_move_rmb_scroll_anchor() {
                        let (w, h) = host.display_size();
                        let (max_x, max_y) = (w / 2, h / 2);
                        if self.current_pos.x + max_x < self.anchor.x {
                            self.anchor.x = self.current_pos.x + max_x;
                        } else if self.current_pos.x - max_x > self.anchor.x {
                            self.anchor.x = self.current_pos.x - max_x;
                        }
                        if self.current_pos.y + max_y < self.anchor.y {
                            self.anchor.y = self.current_pos.y + max_y;
                        } else if self.current_pos.y - max_y > self.anchor.y {
                            self.anchor.y = self.current_pos.y - max_y;
                        }
                    }
                    let mut vec = Coord2D::new(
                        (self.current_pos.x - self.anchor.x) as Real,
                        (self.current_pos.y - self.anchor.y) as Real,
                    );
                    let vec_length = vec.length();
                    vec.normalize();
                    offset.x = hs * fps_ratio * vec_length * vec.x * SCROLL_MULTIPLIER * ks;
                    offset.y = vs * fps_ratio * vec_length * vec.y * SCROLL_MULTIPLIER * ks;
                }
                ScrollType::Key => {
                    if self.scroll_dir[DIR_UP] {
                        offset.y -= vs * fps_ratio * SCROLL_AMT * ks;
                    }
                    if self.scroll_dir[DIR_DOWN] {
                        offset.y += vs * fps_ratio * SCROLL_AMT * ks;
                    }
                    if self.scroll_dir[DIR_LEFT] {
                        offset.x -= hs * fps_ratio * SCROLL_AMT * ks;
                    }
                    if self.scroll_dir[DIR_RIGHT] {
                        offset.x += hs * fps_ratio * SCROLL_AMT * ks;
                    }
                }
                ScrollType::ScreenEdge => {
                    let (width, height) = host.display_size();
                    let e = EDGE_SCROLL_SIZE;
                    if self.current_pos.y < e {
                        offset.y -= vs * fps_ratio * SCROLL_AMT * ks;
                    }
                    if self.current_pos.y >= height - e {
                        offset.y += vs * fps_ratio * SCROLL_AMT * ks;
                    }
                    if self.current_pos.x < e {
                        offset.x -= hs * fps_ratio * SCROLL_AMT * ks;
                    }
                    if self.current_pos.x >= width - e {
                        offset.x += hs * fps_ratio * SCROLL_AMT * ks;
                    }
                }
                ScrollType::None => {}
            }
            host.set_scroll_amount(offset);
            host.user_scroll_by(offset);
        } else {
            host.set_scroll_amount(offset);
            host.scroll_by(offset);
        }
        if host.save_camera_in_replay() && host.in_single_player_or_skirmish() {
            let view = host.view_location();
            let cursor = host.mouse_cursor();
            let camera_pos = host.view_camera_3d_position();
            let camera_dir = host.view_camera_3d_direction();
            let id = ctx.append_message(GameMessageType::MsgSetReplayCamera);
            if let Some(m) = ctx.list.get_message_mut(id) {
                m.append_location_argument(view.position);
                m.append_real_argument(view.angle);
                m.append_real_argument(view.pitch);
                m.append_real_argument(view.zoom);
                m.append_integer_argument(cursor);
                m.append_pixel_argument(self.current_pos);
                m.append_location_argument(camera_pos);
                m.append_location_argument(camera_dir);
            }
        }
    }
}

impl ClientTranslator for LookAtTranslator {
    fn translate_game_message(
        &mut self,
        msg: &GameMessage,
        ctx: &mut XlatCtx<'_>,
    ) -> GameMessageDisposition {
        use GameMessageType as T;
        let mut disp = GameMessageDisposition::KeepMessage;
        let t = msg.message_type();
        match t {
            T::MsgRawKeyDown | T::MsgRawKeyUp => {
                let key = msg.get_argument(0).integer as u8;
                let state = msg.get_argument(1).integer as u8 as u16;
                let is_pressed = state & KEY_STATE_UP == 0;
                if ctx.host.shell_active() {
                    return disp;
                }
                match key {
                    KEY_UP => self.scroll_dir[DIR_UP] = is_pressed,
                    KEY_DOWN => self.scroll_dir[DIR_DOWN] = is_pressed,
                    KEY_LEFT => self.scroll_dir[DIR_LEFT] = is_pressed,
                    KEY_RIGHT => self.scroll_dir[DIR_RIGHT] = is_pressed,
                    _ => {}
                }
                if ctx.host.is_selecting()
                    || (self.is_scrolling && self.scroll_type != ScrollType::Key)
                {
                    return disp;
                }
                let num_dirs = self.scroll_dir.iter().filter(|d| **d).count();
                if num_dirs > 0 && !self.is_scrolling {
                    self.set_scrolling(ScrollType::Key, &mut *ctx.host);
                } else if num_dirs == 0 && self.is_scrolling {
                    self.stop_scrolling(&mut *ctx.host);
                }
            }
            T::MsgRawMouseRightButtonDown => {
                let host = &mut *ctx.host;
                self.last_mouse_move_time_msec = host.time_ms();
                self.anchor = msg.get_argument(0).pixel;
                self.current_pos = msg.get_argument(0).pixel;
                let wants_rmb_scroll = !host.use_alternate_mouse()
                    || host.use_right_mouse_scroll_with_alternate_mouse();
                if wants_rmb_scroll && !host.is_selecting() && !self.is_scrolling {
                    self.set_scrolling(ScrollType::Rmb, host);
                }
            }
            T::MsgRawMouseRightButtonUp => {
                self.last_mouse_move_time_msec = ctx.host.time_ms();
                if self.scroll_type == ScrollType::Rmb {
                    self.stop_scrolling(&mut *ctx.host);
                }
            }
            T::MsgRawMouseMiddleButtonDown => {
                let now = ctx.host.time_ms();
                self.last_mouse_move_time_msec = now;
                self.middle_button_down_time_msec = now;
                self.is_rotating = true;
                self.anchor = msg.get_argument(0).pixel;
                self.anchor_angle = ctx.host.view_angle();
                self.original_anchor = msg.get_argument(0).pixel;
                self.current_pos = msg.get_argument(0).pixel;
            }
            T::MsgRawMouseMiddleButtonUp => {
                let host = &mut *ctx.host;
                let now = host.time_ms();
                self.last_mouse_move_time_msec = now;
                const CLICK_DURATION_MSEC: UnsignedInt = 167;
                const PIXEL_OFFSET: Int = 5;
                self.is_rotating = false;
                let dx = (self.current_pos.x - self.original_anchor.x).abs();
                let dy = (self.current_pos.y - self.original_anchor.y).abs();
                let did_move = dx > PIXEL_OFFSET || dy > PIXEL_OFFSET;
                let elapsed = now.wrapping_sub(self.middle_button_down_time_msec);
                if !did_move && elapsed < CLICK_DURATION_MSEC {
                    host.user_reset_pivot_to_ground();
                    host.user_set_angle_to_default();
                    host.user_set_pitch_to_default();
                    host.user_set_zoom_to_default();
                }
            }
            T::MsgRawMousePosition => self.on_mouse_position(msg, &mut *ctx.host),
            T::MsgRawMouseWheel => {
                let host = &mut *ctx.host;
                self.last_mouse_move_time_msec = host.time_ms();
                let spin = msg.get_argument(1).real;
                let zoom = -spin * ZOOM_HEIGHT_PER_SECOND * host.mouse_scroll_factor();
                host.user_zoom(zoom);
            }
            T::MsgMetaOptions => self.stop_scrolling(&mut *ctx.host),
            T::MsgFrameTick => self.on_frame_tick(ctx),
            T::MsgMetaSaveView1
            | T::MsgMetaSaveView2
            | T::MsgMetaSaveView3
            | T::MsgMetaSaveView4
            | T::MsgMetaSaveView5
            | T::MsgMetaSaveView6
            | T::MsgMetaSaveView7
            | T::MsgMetaSaveView8 => {
                let slot = t.as_i32() - T::MsgMetaSaveView1.as_i32() + 1;
                if slot > 0 && slot as usize <= MAX_VIEW_LOCS {
                    self.view_location[slot as usize - 1] = ctx.host.view_location();
                    ctx.host.bookmark_set_message(slot);
                }
                disp = GameMessageDisposition::DestroyMessage;
            }
            T::MsgMetaViewView1
            | T::MsgMetaViewView2
            | T::MsgMetaViewView3
            | T::MsgMetaViewView4
            | T::MsgMetaViewView5
            | T::MsgMetaViewView6
            | T::MsgMetaViewView7
            | T::MsgMetaViewView8 => {
                let slot = t.as_i32() - T::MsgMetaViewView1.as_i32() + 1;
                if slot > 0 && slot as usize <= MAX_VIEW_LOCS {
                    let loc = self.view_location[slot as usize - 1];
                    ctx.host.user_set_location(&loc);
                }
                disp = GameMessageDisposition::DestroyMessage;
            }
            _ => {}
        }
        disp
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{Keyboard, Mouse, KEY_STATE_DOWN};
    use crate::xlat::{ClientStream, PRIORITY_LOOK_AT};

    #[derive(Default)]
    struct Host {
        now: u32,
        selecting: bool,
        ui_scrolling: bool,
        mouse_lock: bool,
        offsets: Vec<(&'static str, Coord2D)>,
        zoom: Vec<Real>,
        angle: Real,
        angles_set: Vec<Real>,
        resets: u32,
        location: ViewLocation,
        set_locations: Vec<ViewLocation>,
        bookmarks: Vec<Int>,
        force_attack: bool,
    }

    impl ViewHost for Host {
        fn time_ms(&self) -> u32 {
            self.now
        }
        fn is_selecting(&self) -> bool {
            self.selecting
        }
        fn ui_is_scrolling(&self) -> bool {
            self.ui_scrolling
        }
        fn set_ui_scrolling(&mut self, s: bool) {
            self.ui_scrolling = s;
        }
        fn set_mouse_lock(&mut self, l: bool) {
            self.mouse_lock = l;
        }
        fn is_in_force_attack_mode(&self) -> bool {
            self.force_attack
        }
        fn view_angle(&self) -> Real {
            self.angle
        }
        fn view_location(&self) -> ViewLocation {
            self.location
        }
        fn bookmark_set_message(&mut self, slot: Int) {
            self.bookmarks.push(slot);
        }
        fn user_set_angle(&mut self, a: Real) {
            self.angles_set.push(a);
        }
        fn user_zoom(&mut self, z: Real) {
            self.zoom.push(z);
        }
        fn user_reset_pivot_to_ground(&mut self) {
            self.resets += 1;
        }
        fn user_set_location(&mut self, l: &ViewLocation) {
            self.set_locations.push(*l);
        }
        fn scroll_by(&mut self, o: Coord2D) {
            self.offsets.push(("scroll", o));
        }
        fn user_scroll_by(&mut self, o: Coord2D) {
            self.offsets.push(("user", o));
        }
    }
    impl crate::select_xlat::SelectionHost for Host {}
    impl crate::place_xlat::PlaceHost for Host {}
    impl crate::command_xlat::CommandHost for Host {}
    impl ClientHost for Host {}

    /// Runs the messages through a chain of the translator alone (it is moved into the chain).
    fn run(
        look: &mut LookAtTranslator,
        host: &mut Host,
        msgs: Vec<GameMessage>,
    ) -> Vec<GameMessage> {
        let mut stream = ClientStream::new();
        for m in msgs {
            stream.list.append_message(m);
        }
        let (kb, mouse) = (Keyboard::new(), Mouse::new());
        stream.attach_translator(Box::new(std::mem::take(look)), PRIORITY_LOOK_AT);
        stream.propagate_messages(&kb, &mouse, host)
    }

    fn key(down: bool, key: u8) -> GameMessage {
        let mut m = GameMessage::new(
            if down {
                GameMessageType::MsgRawKeyDown
            } else {
                GameMessageType::MsgRawKeyUp
            },
            0,
        );
        m.append_integer_argument(key as Int);
        m.append_integer_argument(if down { KEY_STATE_DOWN } else { KEY_STATE_UP } as Int);
        m
    }

    fn tick() -> GameMessage {
        GameMessage::new(GameMessageType::MsgFrameTick, 0)
    }

    #[test]
    fn arrow_key_scrolls_until_released() {
        let mut host = Host::default();
        let mut look = LookAtTranslator::new();
        let out = run(
            &mut look,
            &mut host,
            vec![key(true, KEY_LEFT), tick(), key(false, KEY_LEFT), tick()],
        );
        // Keys are kept for the other translators; the ticks too.
        assert_eq!(out.len(), 4);
        // First tick: key scroll of -1 * 1 * 1 * 200 * 0.5 on x; second: stopped, scroll_by of zero.
        assert_eq!(host.offsets[0].0, "user");
        assert_eq!(host.offsets[0].1.x, -100.0);
        assert_eq!(host.offsets[0].1.y, 0.0);
        assert_eq!(host.offsets[1].0, "scroll");
        assert!(!host.mouse_lock && !host.ui_scrolling);
    }

    #[test]
    fn a_selection_in_progress_blocks_key_scrolling() {
        let mut host = Host {
            selecting: true,
            ..Host::default()
        };
        let mut look = LookAtTranslator::new();
        run(&mut look, &mut host, vec![key(true, KEY_UP), tick()]);
        assert_eq!(host.offsets, vec![("scroll", Coord2D::new(0.0, 0.0))]);
    }

    #[test]
    fn wheel_zooms_by_the_spin() {
        let mut host = Host::default();
        let mut look = LookAtTranslator::new();
        let mut wheel = GameMessage::new(GameMessageType::MsgRawMouseWheel, 0);
        wheel.append_pixel_argument(ICoord2D { x: 5, y: 5 });
        wheel.append_real_argument(2.0);
        wheel.append_integer_argument(0);
        run(&mut look, &mut host, vec![wheel]);
        assert_eq!(host.zoom, vec![-20.0]);
    }

    #[test]
    fn middle_button_click_resets_the_camera_and_drag_rotates() {
        let mut host = Host {
            angle: 1.0,
            now: 100,
            ..Host::default()
        };
        let mut look = LookAtTranslator::new();
        let mk = |t, x, y| {
            let mut m = GameMessage::new(t, 0);
            m.append_pixel_argument(ICoord2D { x, y });
            m.append_integer_argument(0);
            m
        };
        // press, move 100 pixels, release: a rotation, no reset.
        run(
            &mut look,
            &mut host,
            vec![
                mk(GameMessageType::MsgRawMouseMiddleButtonDown, 10, 10),
                mk(GameMessageType::MsgRawMousePosition, 110, 10),
                mk(GameMessageType::MsgRawMouseMiddleButtonUp, 110, 10),
            ],
        );
        assert_eq!(host.angles_set, vec![1.0 + 0.01 * 100.0]);
        assert_eq!(host.resets, 0);
        // press and release in place: the camera resets.
        let mut look = LookAtTranslator::new();
        run(
            &mut look,
            &mut host,
            vec![
                mk(GameMessageType::MsgRawMouseMiddleButtonDown, 10, 10),
                mk(GameMessageType::MsgRawMouseMiddleButtonUp, 10, 10),
            ],
        );
        assert_eq!(host.resets, 1);
    }

    #[test]
    fn saved_views_are_eaten_and_restored() {
        let mut host = Host::default();
        host.location = ViewLocation {
            position: Coord3D {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            },
            angle: 0.5,
            pitch: 0.25,
            zoom: 0.75,
        };
        let mut look = LookAtTranslator::new();
        let out = run(
            &mut look,
            &mut host,
            vec![
                GameMessage::new(GameMessageType::MsgMetaSaveView3, 0),
                GameMessage::new(GameMessageType::MsgMetaViewView3, 0),
                GameMessage::new(GameMessageType::MsgMetaViewView4, 0),
            ],
        );
        assert!(out.is_empty());
        assert_eq!(host.bookmarks, vec![3]);
        assert_eq!(host.set_locations.len(), 2);
        assert_eq!(host.set_locations[0], host.location);
        assert_eq!(host.set_locations[1], ViewLocation::default());
    }

    #[test]
    fn edge_of_the_screen_scrolls_and_leaving_it_stops() {
        let mut host = Host::default();
        let mut look = LookAtTranslator::new();
        let pos = |x, y| {
            let mut m = GameMessage::new(GameMessageType::MsgRawMousePosition, 0);
            m.append_pixel_argument(ICoord2D { x, y });
            m.append_integer_argument(0);
            m
        };
        run(
            &mut look,
            &mut host,
            vec![pos(799, 300), tick(), pos(400, 300), tick()],
        );
        assert_eq!(host.offsets[0], ("user", Coord2D::new(100.0, 0.0)));
        assert_eq!(host.offsets[1].0, "scroll");
    }
}
