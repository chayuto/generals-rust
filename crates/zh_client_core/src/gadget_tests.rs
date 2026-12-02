//! Unit tests of the small gadgets (slice U2); the comparison with the reference is
//! `tests/golden_gadgets.rs`.

use crate::gadget::*;
use crate::window::*;

#[derive(Default)]
struct Rec {
    log: Vec<(u32, Option<WinId>, isize, isize)>,
    sounds: usize,
}

impl GuiHost for Rec {
    fn system(&mut self, _m: &mut WindowManager, _w: WinId, msg: &mut Msg) -> Handled {
        self.log.push((msg.msg, msg.from, msg.d1, msg.d2));
        Handled::Handled
    }
    fn sound(&mut self, _n: &str) {
        self.sounds += 1;
    }
}

fn root(mgr: &mut WindowManager) -> WinId {
    let r = mgr.win_create(None, WIN_STATUS_ENABLED, 0, 0, 400, 300);
    mgr.window_mut(r).system = Callback::Named("Screen".into());
    r
}

fn gadget(
    mgr: &mut WindowManager,
    parent: WinId,
    style: u32,
    status: u32,
    rect: (i32, i32, i32, i32),
    data: GadgetData,
) -> WinId {
    let w = mgr.win_create(
        Some(parent),
        status | WIN_STATUS_ENABLED,
        rect.0,
        rect.1,
        rect.2,
        rect.3,
    );
    mgr.window_mut(w).style = style;
    mgr.window_mut(w).gadget = data;
    mgr.init_gadget(w, 7);
    w
}

#[test]
fn push_button_selects_on_up_inside() {
    let mut mgr = WindowManager::new(800, 600);
    let mut h = Rec::default();
    let r = root(&mut mgr);
    let b = gadget(
        &mut mgr,
        r,
        GWS_PUSH_BUTTON | GWS_MOUSE_TRACK,
        0,
        (10, 10, 50, 20),
        GadgetData::None,
    );
    mgr.win_process_mouse_event(&mut h, GWM_MOUSE_POS, (20, 20), (0, 0));
    assert_eq!(mgr.window(b).state & WIN_STATE_HILITED, WIN_STATE_HILITED);
    mgr.win_process_mouse_event(&mut h, GWM_LEFT_DOWN, (20, 20), (0, 0));
    assert!(mgr.window(b).state & WIN_STATE_SELECTED != 0);
    assert_eq!(h.sounds, 1);
    mgr.win_process_mouse_event(&mut h, GWM_LEFT_UP, (20, 20), (0, 0));
    assert_eq!(mgr.window(b).state & WIN_STATE_SELECTED, 0);
    assert!(h
        .log
        .contains(&(GBM_SELECTED, Some(b), 0, pack_coords(20, 20))));
    // Moving out clears the highlight and tells the owner.
    mgr.win_process_mouse_event(&mut h, GWM_MOUSE_POS, (300, 200), (0, 0));
    assert_eq!(mgr.window(b).state & WIN_STATE_HILITED, 0);
    assert!(h.log.iter().any(|l| l.0 == GBM_MOUSE_LEAVING));
}

#[test]
fn check_like_button_toggles_on_down() {
    let mut mgr = WindowManager::new(800, 600);
    let mut h = Rec::default();
    let r = root(&mut mgr);
    let b = gadget(
        &mut mgr,
        r,
        GWS_PUSH_BUTTON,
        WIN_STATUS_CHECK_LIKE,
        (0, 0, 50, 20),
        GadgetData::None,
    );
    mgr.win_process_mouse_event(&mut h, GWM_LEFT_DOWN, (5, 5), (0, 0));
    assert!(mgr.check_like_button_is_checked(b));
    mgr.win_process_mouse_event(&mut h, GWM_LEFT_UP, (5, 5), (0, 0));
    assert!(mgr.check_like_button_is_checked(b));
    mgr.win_process_mouse_event(&mut h, GWM_LEFT_DOWN, (5, 5), (0, 0));
    assert!(!mgr.check_like_button_is_checked(b));
    assert_eq!(h.log.iter().filter(|l| l.0 == GBM_SELECTED).count(), 2);
}

#[test]
fn radio_group_unselects_the_others() {
    let mut mgr = WindowManager::new(800, 600);
    let mut h = Rec::default();
    let r = root(&mut mgr);
    let d = GadgetData::RadioButton { group: 3 };
    let a = gadget(&mut mgr, r, GWS_RADIO_BUTTON, 0, (0, 0, 40, 20), d.clone());
    let b = gadget(&mut mgr, r, GWS_RADIO_BUTTON, 0, (0, 30, 40, 20), d);
    mgr.radio_set_selection(&mut h, a, false);
    assert!(mgr.window(a).state & WIN_STATE_SELECTED != 0);
    mgr.win_process_mouse_event(&mut h, GWM_LEFT_DOWN, (5, 35), (0, 0));
    mgr.win_process_mouse_event(&mut h, GWM_LEFT_UP, (5, 35), (0, 0));
    assert!(mgr.window(b).state & WIN_STATE_SELECTED != 0);
    assert_eq!(mgr.window(a).state & WIN_STATE_SELECTED, 0);
}

#[test]
fn horizontal_slider_follows_set_slider_and_keys() {
    let mut mgr = WindowManager::new(800, 600);
    let mut h = Rec::default();
    let r = root(&mut mgr);
    let s = gadget(
        &mut mgr,
        r,
        GWS_HORZ_SLIDER,
        0,
        (10, 10, 113, 20),
        GadgetData::Slider {
            min_val: 0,
            max_val: 100,
        },
    );
    let thumb = mgr.window(s).children[0];
    // numTicks = (113 - 13) / 100 = 1.
    mgr.send_system_msg(&mut h, Some(s), &mut Msg::new(GSM_SET_SLIDER, 40, 0));
    assert_eq!(mgr.slider_position(s), 40);
    assert_eq!(
        mgr.window(thumb).region.0,
        (40, HORIZONTAL_SLIDER_THUMB_POSITION)
    );
    mgr.win_set_focus_msg(&mut h, Some(s));
    assert!(mgr.win_process_key(&mut h, KEY_LEFT, KEY_STATE_DOWN));
    assert_eq!(mgr.slider_position(s), 42);
    assert!(h.log.contains(&(GSM_SLIDER_TRACK, Some(s), 0, 42)));
}

#[test]
fn text_entry_types_and_filters() {
    let mut mgr = WindowManager::new(800, 600);
    let mut h = Rec::default();
    let r = root(&mut mgr);
    let e = gadget(
        &mut mgr,
        r,
        GWS_ENTRY_FIELD,
        0,
        (0, 0, 80, 20),
        GadgetData::TextEntry(zh_assets::wnd::EntryData {
            max_text_len: 5,
            secret_text: false,
            numerical_only: true,
            alpha_numerical_only: false,
            ascii_only: false,
        }),
    );
    mgr.win_process_mouse_event(&mut h, GWM_LEFT_DOWN, (5, 5), (0, 0));
    assert_eq!(mgr.win_get_focus(), Some(e));
    for c in "1a23456".chars() {
        mgr.send_input_msg(&mut h, Some(e), &mut Msg::new(GWM_IME_CHAR, c as isize, 0));
    }
    // maxTextLen 5 allows four characters.
    assert_eq!(mgr.text_entry_get_text(e), "1234");
    assert!(mgr.win_process_key(&mut h, KEY_BACKSPACE, KEY_STATE_DOWN));
    assert_eq!(mgr.text_entry_get_text(e), "123");
    mgr.win_process_key(&mut h, KEY_ENTER, KEY_STATE_DOWN);
    assert!(h.log.iter().any(|l| l.0 == GEM_EDIT_DONE && l.1 == Some(e)));
}

#[test]
fn tab_control_shows_the_clicked_pane() {
    let mut mgr = WindowManager::new(800, 600);
    let mut h = Rec::default();
    let r = root(&mut mgr);
    let t = gadget(
        &mut mgr,
        r,
        GWS_TAB_CONTROL,
        0,
        (0, 0, 200, 100),
        GadgetData::TabControl(zh_assets::wnd::TabControlData {
            tab_orientation: TP_TOPLEFT,
            tab_edge: TP_TOP_SIDE,
            tab_width: 40,
            tab_height: 16,
            tab_count: 3,
            pane_border: 2,
            sub_pane_disabled: vec![false; 8],
        }),
    );
    let panes: Vec<WinId> = mgr.window(t).children.iter().rev().copied().collect();
    assert_eq!(panes.len(), 8);
    assert!(!mgr.window(panes[0]).has_status(WIN_STATUS_HIDDEN));
    assert!(mgr.window(panes[1]).has_status(WIN_STATUS_HIDDEN));
    // The second tab spans x 42..82 on the strip at y 2..18.
    mgr.win_process_mouse_event(&mut h, GWM_LEFT_DOWN, (50, 8), (0, 0));
    assert!(mgr.window(panes[0]).has_status(WIN_STATUS_HIDDEN));
    assert!(!mgr.window(panes[1]).has_status(WIN_STATUS_HIDDEN));
}

#[test]
fn progress_bar_ignores_out_of_range() {
    let mut mgr = WindowManager::new(800, 600);
    let mut h = Rec::default();
    let r = root(&mut mgr);
    let p = gadget(
        &mut mgr,
        r,
        GWS_PROGRESS_BAR,
        0,
        (0, 0, 80, 10),
        GadgetData::None,
    );
    mgr.send_system_msg(&mut h, Some(p), &mut Msg::new(GPM_SET_PROGRESS, 55, 0));
    mgr.send_system_msg(&mut h, Some(p), &mut Msg::new(GPM_SET_PROGRESS, 101, 0));
    assert_eq!(mgr.progress(p), 55);
}
