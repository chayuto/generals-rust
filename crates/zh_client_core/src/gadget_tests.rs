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

struct Measure(Rec);
impl GuiHost for Measure {
    fn system(&mut self, m: &mut WindowManager, w: WinId, msg: &mut Msg) -> Handled {
        self.0.system(m, w, msg)
    }
    fn text_height(&mut self, _text: &str, _wrap: i32) -> i32 {
        12
    }
}

fn list_box(mgr: &mut WindowManager, parent: WinId, length: i16, multi: bool) -> WinId {
    gadget(
        mgr,
        parent,
        GWS_SCROLL_LISTBOX | GWS_MOUSE_TRACK,
        WIN_STATUS_IMAGE,
        (10, 10, 120, 100),
        GadgetData::ListBox(zh_assets::wnd::ListboxData {
            list_length: length,
            auto_scroll: false,
            scroll_if_at_end: false,
            auto_purge: false,
            scroll_bar: true,
            multi_select: multi,
            columns: 1,
            column_width_percentage: Vec::new(),
            force_select: false,
        }),
    )
}

#[test]
fn list_box_builds_its_scroll_bar_and_measures_rows() {
    let mut mgr = WindowManager::new(800, 600);
    let mut h = Measure(Rec::default());
    let r = root(&mut mgr);
    let l = list_box(&mut mgr, r, 20, false);
    let d = mgr.list_data(l).unwrap().clone();
    assert!(d.up_button.is_some() && d.down_button.is_some() && d.slider.is_some());
    // The column is as wide as the list less the slider and its two pixels.
    let slider_w = mgr.window(d.slider.unwrap()).size.0;
    assert_eq!(d.column_width, vec![120 - slider_w - 2]);
    for t in ["a", "b", "c"] {
        mgr.list_box_add_entry_text(&mut h, l, t, 0xffff_ffff, -1, 0, true);
    }
    let d = mgr.list_data(l).unwrap();
    assert_eq!((d.end_pos, d.total_height), (3, 39));
    assert_eq!(d.rows[2].list_height, 39);
    assert_eq!(mgr.list_box_get_text(l, 1, 0).0, "b");
}

#[test]
fn list_box_click_selects_and_double_click_is_reported() {
    let mut mgr = WindowManager::new(800, 600);
    let mut h = Measure(Rec::default());
    let r = root(&mut mgr);
    let l = list_box(&mut mgr, r, 20, false);
    for t in ["a", "b", "c"] {
        mgr.list_box_add_entry_text(&mut h, l, t, 0, -1, 0, true);
    }
    // Row 1 spans 13..26 below the top of the list.
    let (x, y) = (30, 10 + 20);
    mgr.win_process_mouse_event(&mut h, GWM_MOUSE_POS, (x, y), (0, 0));
    mgr.win_process_mouse_event(&mut h, GWM_LEFT_DOWN, (x, y), (0, 0));
    mgr.win_process_mouse_event(&mut h, GWM_LEFT_UP, (x, y), (0, 0));
    assert_eq!(mgr.list_box_get_selected(l), vec![1]);
    mgr.win_process_mouse_event(&mut h, GWM_LEFT_DOWN, (x, y), (0, 0));
    mgr.win_process_mouse_event(&mut h, GWM_LEFT_UP, (x, y), (0, 0));
    let sent: Vec<u32> = h.0.log.iter().map(|e| e.0).collect();
    assert!(sent.contains(&GLM_SELECTED));
    assert!(sent.contains(&GLM_DOUBLE_CLICKED));
}

#[test]
fn list_box_wheel_scrolls_and_selection_messages_name_the_row() {
    let mut mgr = WindowManager::new(800, 600);
    let mut h = Measure(Rec::default());
    let r = root(&mut mgr);
    let l = list_box(&mut mgr, r, 40, false);
    for _ in 0..20 {
        mgr.list_box_add_entry_text(&mut h, l, "row", 0, -1, 0, true);
    }
    assert_eq!(mgr.list_box_top_visible_entry(l), 0);
    mgr.send_input_msg(&mut h, Some(l), &mut Msg::new(GWM_WHEEL_DOWN, 0, 0));
    assert_eq!(mgr.list_box_top_visible_entry(l), 1);
    mgr.send_input_msg(&mut h, Some(l), &mut Msg::new(GWM_WHEEL_UP, 0, 0));
    assert_eq!(mgr.list_box_top_visible_entry(l), 0);
    mgr.list_box_set_selected(&mut h, l, 5);
    let last = h.0.log.last().unwrap();
    assert_eq!((last.0, last.3), (GLM_SELECTED, 5));
}

#[test]
fn multi_select_list_toggles_rows() {
    let mut mgr = WindowManager::new(800, 600);
    let mut h = Measure(Rec::default());
    let r = root(&mut mgr);
    let l = list_box(&mut mgr, r, 20, true);
    for t in ["a", "b", "c"] {
        mgr.list_box_add_entry_text(&mut h, l, t, 0, -1, 0, true);
    }
    for row in [0, 2, 0] {
        mgr.send_system_msg(&mut h, Some(l), &mut Msg::new(GLM_TOGGLE_MULTI_SELECTION, row, 0));
    }
    assert_eq!(mgr.list_box_get_selected(l), vec![2]);
}

#[test]
fn combo_box_opens_lists_and_sets_its_text() {
    let mut mgr = WindowManager::new(800, 600);
    let mut h = Measure(Rec::default());
    let r = root(&mut mgr);
    let c = gadget(
        &mut mgr,
        r,
        GWS_COMBO_BOX,
        WIN_STATUS_IMAGE,
        (10, 10, 120, 22),
        GadgetData::ComboBox(zh_assets::wnd::ComboBoxData {
            is_editable: false,
            max_chars: 16,
            max_display: 5,
            ascii_only: false,
            letters_and_numbers_only: false,
        }),
    );
    let d = mgr.combo_data(c).unwrap().clone();
    let list = d.list_box.unwrap();
    assert!(mgr.window(list).has_status(WIN_STATUS_HIDDEN));
    mgr.combo_box_add_entry(&mut h, c, "one", 0);
    mgr.combo_box_add_entry(&mut h, c, "two", 0);
    mgr.send_input_msg(&mut h, Some(c), &mut Msg::new(GWM_LEFT_UP, 0, 0));
    assert!(!mgr.window(list).has_status(WIN_STATUS_HIDDEN));
    // Picking row 1 hides the list again and puts its text in the edit box.
    mgr.list_box_set_selected(&mut h, list, 1);
    assert!(mgr.window(list).has_status(WIN_STATUS_HIDDEN));
    assert_eq!(mgr.combo_box_get_text(c), "two");
    assert_eq!(mgr.window(c).size.1, 22);
}
