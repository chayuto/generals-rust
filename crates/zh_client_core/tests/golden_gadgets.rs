//! The gadget behaviour of `zh_client_core::gadget` against the reference
//! (`docs/golden_vectors/Gadgets.json`, recorded by `tests/cpp_harness/gen_gadgets.cpp`):
//! every retail `Window\*.wnd` layout at 800x600 is loaded, the screens' own callbacks are
//! recorders, and up to ten gadgets of each file (push button, check box, radio button,
//! sliders, progress bar, static text, text entry, tab control) are fed a seeded script of
//! twenty events (mouse moves, clicks, drags, right clicks, keys, characters, data
//! messages) through `win_process_mouse_event`, `win_process_key` and the system and input
//! messages. After each event one line holds the state of every window of the file and one
//! the messages the screens saw. Files that hold a list box or a combo box are skipped until
//! those gadgets are ported. The digests hold counts and hashes only. The test needs the
//! retail archives (`ZH_DIR`) and skips cleanly without them; `GADGETS_DUMP=<file>` writes
//! the lines for a diff against the oracle's `ORACLE_DUMP`.

mod common;

use std::collections::BTreeMap;

use common::game_dir;
use zh_assets::wnd;
use zh_client_core::gadget::*;
use zh_client_core::gadget_list::*;
use zh_client_core::window::*;
use zh_client_core::window_script::{create_from_script, FunctionLexicon};
use zh_common::core::name_key_generator::NameKeyGenerator;
use zh_common::golden_json::{get_str, get_u32};
use zh_common::io::archive_file_system::ArchiveFilter;
use zh_common::io::file::OsDiskFileHost;
use zh_logic::gamelogic::game_engine::{mount_game_archives, GameDataLoader};

const VECTORS: &str = include_str!("../../../docs/golden_vectors/Gadgets.json");

/// The screens' callbacks: record the system messages, ignore the input.
#[derive(Default)]
struct Recorder {
    paths: BTreeMap<WinId, String>,
    msgs: Vec<String>,
}

impl GuiHost for Recorder {
    /// The measure of the oracle's display strings: 7 pixels a character, 12 a line, at
    /// most two lines.
    fn text_height(&mut self, text: &str, word_wrap: i32) -> i32 {
        let len = text.chars().count() as i32;
        let lines = if word_wrap > 0 {
            ((7 * len + word_wrap - 1) / word_wrap).max(1)
        } else {
            1
        };
        12 * lines.min(2)
    }

    fn system(&mut self, _mgr: &mut WindowManager, win: WinId, m: &mut Msg) -> Handled {
        let d1 = match m.from {
            Some(f) => format!("w:{}", self.paths[&f]),
            None => (m.d1 as i32).to_string(),
        };
        // Placeholders as in the oracle: a pointer, and a name key.
        let second = if m.msg == GWM_INPUT_FOCUS || m.msg == GGM_FOCUS_CHANGE {
            "_".to_string()
        } else if m.msg == GLM_RIGHT_CLICKED {
            format!("{},{},{}", m.d2 as i32, unpack_x(m.ret), unpack_y(m.ret))
        } else {
            (m.d2 as i32).to_string()
        };
        self.msgs
            .push(format!("{}:{}:{}:{}", self.paths[&win], m.msg, d1, second));
        Handled::Handled
    }
}

fn walk(mgr: &WindowManager, w: WinId, path: String, all: &mut Vec<WinId>, rec: &mut Recorder) {
    rec.paths.insert(w, path.clone());
    all.push(w);
    for (i, &c) in mgr.window(w).children.iter().enumerate() {
        walk(mgr, c, format!("{path}/{i}"), all, rec);
    }
}

fn text_hex(s: &str) -> String {
    s.chars().map(|c| format!("{:x}.", c as u32)).collect()
}

fn state_line(mgr: &WindowManager, all: &[WinId], rec: &Recorder) -> String {
    let mut s = String::new();
    // Name keys depend on the order they were made in: radio screens are written by first use.
    let mut screens: Vec<i32> = Vec::new();
    for &id in all {
        let w = mgr.window(id);
        s += &format!(
            "{:x},{:x},{},{},{},{},{}",
            w.status,
            w.state,
            w.region.0 .0,
            w.region.0 .1,
            w.region.1 .0,
            w.region.1 .1,
            text_hex(&w.text)
        );
        let style = w.style;
        match &w.user {
            UserData::List(l) => {
                let path = |p: Option<WinId>| p.map(|p| rec.paths[&p].clone()).unwrap_or("-".into());
                s += &format!(
                    ",L{},{},{},{},{},{},{},{},w",
                    l.list_length,
                    l.columns,
                    l.total_height,
                    l.end_pos,
                    l.insert_pos,
                    l.select_pos,
                    l.display_height,
                    l.display_pos
                );
                for c in 0..l.columns {
                    s += &format!("{}.", l.column_width.get(c as usize).copied().unwrap_or(-1));
                }
                s += ",s";
                if l.multi_select {
                    for &v in l.selections.iter().take_while(|&&v| v >= 0) {
                        s += &format!("{v}.");
                    }
                }
                s += &format!(
                    ",p{};{};{}",
                    path(l.up_button),
                    path(l.down_button),
                    path(l.slider)
                );
                for (i, r) in l.rows.iter().enumerate() {
                    if i as i32 >= l.list_length || i as i32 >= l.end_pos + 2 {
                        break;
                    }
                    s += &format!(",r{}.{}", r.list_height, r.height);
                    if let Some(cells) = &r.cells {
                        for c in cells.iter().take(l.columns as usize) {
                            s += &format!(";{}.{:x}.{}.", c.cell_type, c.color, c.user_data);
                            if c.cell_type == LISTBOX_TEXT {
                                s += &text_hex(&c.text);
                            }
                        }
                    }
                }
            }
            UserData::Combo(c) => {
                let p = |p: Option<WinId>| rec.paths[&p.unwrap()].clone();
                s += &format!(
                    ",C{},{},{},{},{},{};{};{}",
                    c.is_editable as i32,
                    c.entry_count,
                    c.dont_hide as i32,
                    c.max_display,
                    c.max_chars,
                    p(c.drop_down_button),
                    p(c.edit_box),
                    p(c.list_box)
                );
            }
            UserData::Slider(d) if style & (GWS_VERT_SLIDER | GWS_HORZ_SLIDER) != 0 => {
                s += &format!(
                    ",S{},{},{},{:x}",
                    d.position,
                    d.min_val,
                    d.max_val,
                    d.num_ticks.to_bits()
                );
            }
            UserData::Radio { group, screen } if style & GWS_RADIO_BUTTON != 0 => {
                let n = match screens.iter().position(|x| x == screen) {
                    Some(n) => n,
                    None => {
                        screens.push(*screen);
                        screens.len() - 1
                    }
                };
                s += &format!(",R{group},{n}");
            }
            UserData::Progress(p) if style & GWS_PROGRESS_BAR != 0 => s += &format!(",P{p}"),
            UserData::Text(t) if style & GWS_STATIC_TEXT != 0 => {
                s += &format!(",T{}", text_hex(t));
            }
            UserData::Entry(e) if style & GWS_ENTRY_FIELD != 0 => {
                let t: String = e.text.iter().collect();
                s += &format!(
                    ",E{},{},{},{},{}",
                    text_hex(&t),
                    e.char_pos,
                    e.con_char_pos,
                    e.max_text_len,
                    e.secret.len()
                );
            }
            UserData::Tab(t) if style & GWS_TAB_CONTROL != 0 => {
                s += &format!(
                    ",B{},{},{},{},{}",
                    t.active_tab, t.tabs_left, t.tabs_right, t.tabs_top, t.tabs_bottom
                );
                for p in &t.sub_panes {
                    match p {
                        Some(p) => s += &format!(";{}", rec.paths[p]),
                        None => s += ";-",
                    }
                }
            }
            _ => {}
        }
        s.push('|');
    }
    s
}

struct Rng(u32);
impl Rng {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        self.0 >> 8
    }
}

const KEYS: [i32; 11] = [
    KEY_ENTER,
    KEY_SPACE,
    KEY_TAB,
    KEY_UP,
    KEY_DOWN,
    KEY_LEFT,
    KEY_RIGHT,
    KEY_BACKSPACE,
    KEY_ESC,
    KEY_KPENTER,
    KEY_A,
];
const TEXTS: [&str; 4] = ["", "abc", "42", "Hello World"];
const IME: [char; 5] = ['a', '1', 'Z', ' ', '9'];

fn fnv32(s: &str) -> u32 {
    let mut h = 2166136261u32;
    for b in s.bytes() {
        h = (h ^ b as u32).wrapping_mul(16777619);
    }
    h
}

fn mouse(mgr: &mut WindowManager, rec: &mut Recorder, msg: u32, x: i32, y: i32, dx: i32, dy: i32) {
    mgr.win_process_mouse_event(rec, msg, (x, y), (dx, dy));
}

/// A key press can send a list box into a loop that never ends when the list is too short
/// to scroll a row into view; while one is, keys are replaced by a mouse move.
fn keys_ok(mgr: &WindowManager, all: &[WinId]) -> bool {
    all.iter().all(|&w| match mgr.list_data(w) {
        Some(l) => l.display_height >= 40,
        None => true,
    })
}

const LTEXTS: [&str; 5] = ["", "abc", "42", "Hello World", "zebra"];

fn run_list_event(
    mgr: &mut WindowManager,
    rec: &mut Recorder,
    rng: &mut Rng,
    all: &[WinId],
    t: WinId,
    w_: i32,
    h_: i32,
) {
    let style = mgr.window(t).style;
    let (sx, sy) = mgr.win_get_screen_position(t);
    let (w, h) = mgr.window(t).size;
    let px = sx + (rng.next() % (w + 1) as u32) as i32;
    let py = sy + (rng.next() % (h + 1) as u32) as i32;
    match rng.next() % 13 {
        0 | 1 => mouse(mgr, rec, GWM_MOUSE_POS, px, py, 0, 0),
        2 | 3 => {
            mouse(mgr, rec, GWM_MOUSE_POS, px, py, 0, 0);
            mouse(mgr, rec, GWM_LEFT_DOWN, px, py, 0, 0);
            mouse(mgr, rec, GWM_LEFT_UP, px, py, 0, 0);
        }
        4 => {
            mouse(mgr, rec, GWM_MOUSE_POS, px, py, 0, 0);
            for _ in 0..2 {
                mouse(mgr, rec, GWM_LEFT_DOWN, px, py, 0, 0);
                mouse(mgr, rec, GWM_LEFT_UP, px, py, 0, 0);
            }
        }
        5 => {
            mouse(mgr, rec, GWM_MOUSE_POS, px, py, 0, 0);
            mouse(mgr, rec, GWM_RIGHT_DOWN, px, py, 0, 0);
            mouse(mgr, rec, GWM_RIGHT_UP, px, py, 0, 0);
        }
        6 => {
            let key = KEYS[(rng.next() % 7) as usize];
            let state = if rng.next() & 1 != 0 {
                KEY_STATE_DOWN
            } else {
                KEY_STATE_UP
            };
            if keys_ok(mgr, all) {
                mgr.win_set_focus_msg(rec, Some(t));
                mgr.win_process_key(rec, key, state);
            } else {
                mouse(mgr, rec, GWM_MOUSE_POS, px, py, 0, 0);
            }
        }
        7 => {
            mouse(mgr, rec, GWM_MOUSE_POS, px, py, 0, 0);
            let m = if rng.next() & 1 != 0 {
                GWM_WHEEL_UP
            } else {
                GWM_WHEEL_DOWN
            };
            mouse(mgr, rec, m, px, py, 0, 0);
        }
        8..=10 => {
            if style & GWS_SCROLL_LISTBOX != 0 {
                let l = mgr.list_data(t).unwrap().clone();
                let d = rng.next() % 8;
                let can_add = l.insert_pos < l.list_length - 1 && l.display_height >= 40;
                if d < 4 {
                    let text = LTEXTS[(rng.next() % 5) as usize];
                    let color = rng.next();
                    let mode = rng.next() % 4;
                    if can_add {
                        if mode == 2 && l.end_pos > 0 {
                            let row = (rng.next() % l.end_pos as u32) as i32;
                            let column = (rng.next() % l.columns as u32) as i32;
                            mgr.list_box_add_entry_text(rec, t, text, color, row, column, true);
                        } else if mode == 3 && l.end_pos > 0 {
                            let row = (rng.next() % l.end_pos as u32) as i32;
                            mgr.list_box_add_entry_text(rec, t, text, color, row, 0, false);
                        } else {
                            mgr.list_box_add_entry_text(rec, t, text, color, -1, 0, true);
                        }
                    }
                } else if d == 4 {
                    let idx = (rng.next() % (l.end_pos + 2) as u32) as i32 - 1;
                    mgr.list_box_set_selected(rec, t, idx);
                } else if d == 5 {
                    if l.end_pos > 0 {
                        let n = 1 + rng.next() % l.end_pos as u32;
                        mgr.send_system_msg(rec, Some(t), &mut Msg::new(GLM_SCROLL_BUFFER, n as isize, 0));
                    }
                } else if d == 6 {
                    let at = (rng.next() % (l.end_pos + 1) as u32) as i32;
                    mgr.list_box_set_top_visible_entry(rec, t, at);
                } else if rng.next() % 4 == 0 {
                    mgr.list_box_reset(rec, t);
                }
            } else {
                let entry_count = mgr.combo_data(t).unwrap().entry_count;
                let d = rng.next() % 6;
                if d < 3 {
                    let text = LTEXTS[(rng.next() % 5) as usize];
                    let color = rng.next();
                    if entry_count < 200 {
                        mgr.combo_box_add_entry(rec, t, text, color);
                    }
                } else if d == 3 {
                    let idx = (rng.next() % (entry_count + 2) as u32) as i32 - 1;
                    let flag = (rng.next() & 1) as isize;
                    mgr.send_system_msg(rec, Some(t), &mut Msg::new(GCM_SET_SELECTION, idx as isize, flag));
                } else if d == 4 {
                    mgr.combo_box_reset(rec, t);
                } else {
                    let mut m = Msg::new(GCM_SET_TEXT, 0, 0);
                    m.text = TEXTS[(rng.next() % 4) as usize].to_string();
                    mgr.send_system_msg(rec, Some(t), &mut m);
                }
            }
        }
        11 => {
            let qx = sx + (rng.next() % (w + 1) as u32) as i32;
            let qy = sy + (rng.next() % (h + 1) as u32) as i32;
            mouse(mgr, rec, GWM_MOUSE_POS, px, py, 0, 0);
            mouse(mgr, rec, GWM_LEFT_DOWN, px, py, 0, 0);
            mouse(mgr, rec, GWM_LEFT_DRAG, qx, qy, qx - px, qy - py);
            mouse(mgr, rec, GWM_LEFT_UP, qx, qy, 0, 0);
        }
        _ => {
            let x = (rng.next() % w_ as u32) as i32;
            let y = (rng.next() % h_ as u32) as i32;
            mouse(mgr, rec, GWM_MOUSE_POS, x, y, 0, 0);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_event(
    mgr: &mut WindowManager,
    rec: &mut Recorder,
    rng: &mut Rng,
    all: &[WinId],
    key_count: u32,
    t: WinId,
    w_: i32,
    h_: i32,
) {
    let style = mgr.window(t).style;
    let (sx, sy) = mgr.win_get_screen_position(t);
    let (w, h) = mgr.window(t).size;
    let px = sx + (rng.next() % (w + 1) as u32) as i32;
    let py = sy + (rng.next() % (h + 1) as u32) as i32;
    match rng.next() % 10 {
        0 | 1 => mouse(mgr, rec, GWM_MOUSE_POS, px, py, 0, 0),
        2 | 3 => {
            mouse(mgr, rec, GWM_MOUSE_POS, px, py, 0, 0);
            mouse(mgr, rec, GWM_LEFT_DOWN, px, py, 0, 0);
            mouse(mgr, rec, GWM_LEFT_UP, px, py, 0, 0);
        }
        4 => {
            let qx = sx + (rng.next() % (w + 1) as u32) as i32;
            let qy = sy + (rng.next() % (h + 1) as u32) as i32;
            mouse(mgr, rec, GWM_MOUSE_POS, px, py, 0, 0);
            mouse(mgr, rec, GWM_LEFT_DOWN, px, py, 0, 0);
            mouse(mgr, rec, GWM_LEFT_DRAG, qx, qy, qx - px, qy - py);
            mouse(mgr, rec, GWM_LEFT_UP, qx, qy, 0, 0);
        }
        5 => {
            mouse(mgr, rec, GWM_MOUSE_POS, px, py, 0, 0);
            mouse(mgr, rec, GWM_RIGHT_DOWN, px, py, 0, 0);
            mouse(mgr, rec, GWM_RIGHT_UP, px, py, 0, 0);
        }
        6 => {
            let key = KEYS[(rng.next() % key_count) as usize];
            let state = if rng.next() & 1 != 0 {
                KEY_STATE_DOWN
            } else {
                KEY_STATE_UP
            };
            if keys_ok(mgr, all) {
                mgr.win_set_focus_msg(rec, Some(t));
                mgr.win_process_key(rec, key, state);
            } else {
                mouse(mgr, rec, GWM_MOUSE_POS, px, py, 0, 0);
            }
        }
        7 => {
            if style & GWS_ENTRY_FIELD != 0 {
                let c = IME[(rng.next() % 5) as usize];
                mgr.send_input_msg(rec, Some(t), &mut Msg::new(GWM_IME_CHAR, c as isize, 0));
            } else {
                mouse(mgr, rec, GWM_MOUSE_POS, px, py, 0, 0);
            }
        }
        8 => {
            if style & (GWS_VERT_SLIDER | GWS_HORZ_SLIDER) != 0 && style & GWS_SCROLL_LISTBOX == 0 {
                let (mn, mx) = {
                    let s = match &mgr.window(t).user {
                        UserData::Slider(s) => s.clone(),
                        _ => unreachable!(),
                    };
                    (s.min_val, s.max_val)
                };
                let span = (mx - mn + 5) as u32;
                let v = mn - 2 + (rng.next() % span) as i32;
                mgr.send_system_msg(rec, Some(t), &mut Msg::new(GSM_SET_SLIDER, v as isize, 0));
            } else if style & GWS_RADIO_BUTTON != 0 {
                mgr.send_system_msg(rec, Some(t), &mut Msg::new(GBM_SET_SELECTION, 1, 0));
            } else if style & GWS_PROGRESS_BAR != 0 {
                let v = -10 + (rng.next() % 120) as i32;
                mgr.send_system_msg(rec, Some(t), &mut Msg::new(GPM_SET_PROGRESS, v as isize, 0));
            } else if style & GWS_ENTRY_FIELD != 0 {
                let mut m = Msg::new(GEM_SET_TEXT, 1, 0);
                m.text = TEXTS[(rng.next() % 4) as usize].to_string();
                mgr.send_system_msg(rec, Some(t), &mut m);
            } else if style & (GWS_PUSH_BUTTON | GWS_CHECK_BOX | GWS_STATIC_TEXT) != 0 {
                let mut m = Msg::new(GGM_SET_LABEL, 1, 0);
                m.text = TEXTS[(rng.next() % 4) as usize].to_string();
                mgr.send_system_msg(rec, Some(t), &mut m);
            } else {
                mouse(mgr, rec, GWM_MOUSE_POS, px, py, 0, 0);
            }
        }
        _ => {
            let x = (rng.next() % w_ as u32) as i32;
            let y = (rng.next() % h_ as u32) as i32;
            mouse(mgr, rec, GWM_MOUSE_POS, x, y, 0, 0);
        }
    }
}

#[test]
fn retail_gadgets_behave_as_the_reference() {
    let Some(dir) = game_dir() else {
        zh_common::retail_skip!("retail data absent");
        return;
    };
    let fs = mount_game_archives(&OsDiskFileHost, &dir);
    let lexicon = FunctionLexicon::engine_tables();
    let mut names = NameKeyGenerator::new();
    names.init();
    let (w_, h_) = (800, 600);
    let target_mask = GWS_PUSH_BUTTON
        | GWS_CHECK_BOX
        | GWS_RADIO_BUTTON
        | GWS_VERT_SLIDER
        | GWS_HORZ_SLIDER
        | GWS_PROGRESS_BAR
        | GWS_STATIC_TEXT
        | GWS_ENTRY_FIELD
        | GWS_TAB_CONTROL
        | GWS_SCROLL_LISTBOX
        | GWS_COMBO_BOX;

    let mut lines: Vec<String> = Vec::new();
    let (mut used, skipped, mut targets_total) = (0, 0, 0);
    let paths: Vec<String> = fs
        .get_file_list_in_directory("Window\\", "*.wnd")
        .into_iter()
        .map(|k| k.0)
        .collect();
    for path in paths {
        let data = fs
            .open_file(&path, 0, ArchiveFilter::All)
            .expect("listed file opens")
            .as_bytes()
            .to_vec();
        let file = wnd::parse(&data).unwrap_or_else(|e| panic!("{path}: {e}"));
        let lower = path.to_ascii_lowercase();
        let file_key = format!("{lower}@800x600");
        let mut mgr = WindowManager::new(w_, h_);
        create_from_script(&mut mgr, &file, &lexicon, &mut names)
            .unwrap_or_else(|e| panic!("{path}: {e}"));
        let mut rec = Recorder::default();
        let mut all = Vec::new();
        for (i, &top) in mgr.top_level().to_vec().iter().enumerate() {
            walk(&mgr, top, i.to_string(), &mut all, &mut rec);
        }
        let has_list = all
            .iter()
            .any(|&w| mgr.window(w).style & (GWS_SCROLL_LISTBOX | GWS_COMBO_BOX) != 0);
        let key_count = if has_list { 7 } else { 11 };
        used += 1;
        if let Ok(t) = std::env::var("GADGETS_TRACE") {
            if lower.contains(&t) {
                for &w in &all {
                    let g = mgr.window(w);
                    eprintln!(
                        "{} style {:x} status {:x} state {:x} {:?}/{:?} sys {:?} in {:?}",
                        rec.paths[&w],
                        g.style,
                        g.status,
                        g.state,
                        g.callbacks.system,
                        g.callbacks.input,
                        g.system,
                        g.input
                    );
                }
            }
        }
        let targets: Vec<WinId> = all
            .iter()
            .copied()
            .filter(|&w| mgr.window(w).style & target_mask != 0)
            .take(10)
            .collect();
        targets_total += targets.len();
        mgr.win_set_focus_msg(&mut rec, None);
        for (ti, &t) in targets.iter().enumerate() {
            let mut rng = Rng(fnv32(&lower) ^ (ti as u32).wrapping_mul(7919));
            for e in 0..20 {
                rec.msgs.clear();
                if mgr.window(t).style & (GWS_SCROLL_LISTBOX | GWS_COMBO_BOX) != 0 {
                    run_list_event(&mut mgr, &mut rec, &mut rng, &all, t, w_, h_);
                } else {
                    run_event(&mut mgr, &mut rec, &mut rng, &all, key_count, t, w_, h_);
                }
                let key = format!("{file_key}#{}#e{e}", rec.paths[&t]);
                lines.push(format!("State|{key}|All={}", state_line(&mgr, &all, &rec)));
                let m: String = rec.msgs.iter().map(|s| format!("{s};")).collect();
                lines.push(format!("Msgs|{key}|All={m}"));
            }
        }
    }
    eprintln!("{used} files used, {skipped} skipped, {targets_total} targets");

    lines.sort();
    if let Ok(path) = std::env::var("GADGETS_DUMP") {
        std::fs::write(path, lines.join("\n") + "\n").unwrap();
    }
    let mut sums: BTreeMap<(String, String), (u32, u64)> = BTreeMap::new();
    for l in &lines {
        let a = l.find('|').unwrap();
        let b = l[a + 1..].find('|').unwrap() + a + 1;
        let c = l[b + 1..].find('=').unwrap() + b + 1;
        let e = sums
            .entry((l[..a].to_owned(), l[b + 1..c].to_owned()))
            .or_insert((0, 0xcbf29ce484222325));
        e.0 += 1;
        for byte in format!("{l}\n").bytes() {
            e.1 = (e.1 ^ byte as u64).wrapping_mul(0x100000001b3);
        }
    }
    let mut bad = Vec::new();
    let mut rows = 0;
    for line in VECTORS.lines().filter(|l| l.starts_with("{\"cat\"")) {
        let key = (
            get_str(line, "cat").unwrap().to_owned(),
            get_str(line, "field").unwrap().to_owned(),
        );
        let count = get_u32(line, "count").unwrap();
        let fnv = u64::from_str_radix(get_str(line, "fnv").unwrap(), 16).unwrap();
        rows += 1;
        match sums.get(&key) {
            Some(&(n, sum)) if n == count && sum == fnv => {}
            Some(&(n, _)) if n == count => bad.push(format!("{}.{}: values differ", key.0, key.1)),
            other => bad.push(format!("{}.{}: count {other:?} != {count}", key.0, key.1)),
        }
    }
    assert_eq!(rows, sums.len(), "category and field set");
    assert!(
        bad.is_empty(),
        "fields differing from the reference: {bad:#?}"
    );
}
