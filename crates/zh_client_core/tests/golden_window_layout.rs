//! The window tree `zh_client_core::window_script` builds from every retail `Window\*.wnd`
//! layout, against `GameWindowManager::winCreateFromScript` of the reference
//! (`docs/golden_vectors/WindowLayout.json`, recorded by
//! `tests/cpp_harness/gen_window_layout.cpp`): for each file at 800x600 and 1024x768, per
//! script-named window its tree position, status, style, rectangle, screen position,
//! text label, tooltip, font, draw data and text colours, the layout callbacks, and a grid
//! of 192 hit tests. The digests hold counts and hashes only. The test needs the retail
//! archives (`ZH_DIR`, default `$HOME/Games/generalszh`) and skips cleanly without them;
//! `WINDOW_LAYOUT_DUMP=<file>` writes the lines for a diff against the oracle's
//! `ORACLE_DUMP`.

mod common;

use std::collections::{BTreeMap, BTreeSet};

use common::game_dir;
use zh_assets::client_ini::image::ImageCollection;
use zh_assets::wnd::{self, Field};
use zh_client_core::window::{DrawData, WinId, WindowManager, GWS_COMBO_BOX};
use zh_client_core::window_script::{create_from_script, FunctionLexicon};
use zh_common::core::name_key_generator::NameKeyGenerator;
use zh_common::golden_json::{get_str, get_u32};
use zh_common::io::archive_file_system::ArchiveFilter;
use zh_common::io::file::OsDiskFileHost;
use zh_logic::gamelogic::game_engine::{mount_game_archives, GameDataLoader};

const VECTORS: &str = include_str!("../../../docs/golden_vectors/WindowLayout.json");

fn hex(c: i32) -> String {
    format!("{:08x}", c as u32)
}

fn image_name(images: &ImageCollection, image: &Option<String>) -> String {
    match image.as_deref().and_then(|n| images.find(n)) {
        Some(i) => i.name.clone(),
        None => "-".to_string(),
    }
}

fn draw_row(images: &ImageCollection, d: &[DrawData]) -> String {
    d.iter()
        .map(|e| {
            format!(
                "{},{},{};",
                image_name(images, &e.image),
                hex(e.color),
                hex(e.border_color)
            )
        })
        .collect()
}

struct Emitter<'a> {
    mgr: &'a WindowManager,
    images: &'a ImageCollection,
    key: String,
    lines: &'a mut Vec<String>,
    paths: BTreeMap<WinId, String>,
    combos: BTreeSet<String>,
}

impl Emitter<'_> {
    fn put(&mut self, cat: &str, path: &str, field: &str, value: String) {
        self.lines
            .push(format!("{cat}|{}#{path}|{field}={value}", self.key));
    }

    fn named(&self, w: WinId) -> bool {
        !self.mgr.window(w).name.is_empty()
    }

    fn emit(&mut self, id: WinId, path: String) {
        let mgr = self.mgr;
        let w = mgr.window(id);
        self.paths.insert(id, path.clone());
        if w.style & GWS_COMBO_BOX != 0 {
            self.combos.insert(path.clone());
        }
        let (sx, sy) = mgr.win_get_screen_position(id);
        let named = w.children.iter().filter(|&&c| self.named(c)).count();
        self.put(
            "Window",
            &path,
            "Shape",
            format!(
                "{:08x},{:08x},{},{},{},{},{},{},{}",
                w.status, w.style, w.region.0 .0, w.region.0 .1, w.size.0, w.size.1, sx, sy, named
            ),
        );
        self.put("Window", &path, "Name", w.name.clone());
        let font = match &w.font {
            Some(f) => format!("{},{},{}", f.name, f.size, i32::from(f.bold != 0)),
            None => "-".to_string(),
        };
        self.put(
            "Window",
            &path,
            "Text",
            format!(
                "{}|{}|{}|{}|{}",
                w.text_label, w.tooltip_label, w.tooltip_delay, w.header_template, font
            ),
        );
        let t = |a: &zh_client_core::window::TextDraw| {
            format!("{},{}", hex(a.color), hex(a.border_color))
        };
        self.put(
            "Window",
            &path,
            "Draw",
            format!(
                "{}|{}|{}|{},{},{}|{},{}",
                draw_row(self.images, &w.enabled_draw),
                draw_row(self.images, &w.disabled_draw),
                draw_row(self.images, &w.hilite_draw),
                t(&w.enabled_text),
                t(&w.disabled_text),
                t(&w.hilite_text),
                w.image_offset.0,
                w.image_offset.1
            ),
        );
        let mut idx = 0;
        for &c in &w.children {
            if self.named(c) {
                self.emit(c, format!("{path}/{idx}"));
                idx += 1;
            }
        }
    }

    /// The path of the nearest script-named window at or above `w`; a combo box, and
    /// anything in one, is `combo`: the windows a combo box builds inside itself decide
    /// what a click on it finds, and they are gadget behaviour (slice U2).
    fn path_of(&self, mut w: Option<WinId>) -> String {
        while let Some(id) = w {
            if let Some(p) = self.paths.get(&id) {
                return if self.combos.contains(p) {
                    "combo".to_string()
                } else {
                    p.clone()
                };
            }
            w = self.mgr.window(id).parent;
        }
        "-".to_string()
    }
}

fn collect_callbacks(w: &wnd::Window, out: &mut BTreeSet<String>) {
    for f in &w.fields {
        match f {
            Field::SystemCallback(n) => out.insert(format!("SYSTEMCALLBACK:{n}")),
            Field::InputCallback(n) => out.insert(format!("INPUTCALLBACK:{n}")),
            Field::TooltipCallback(n) => out.insert(format!("TOOLTIPCALLBACK:{n}")),
            Field::DrawCallback(n) => out.insert(format!("DRAWCALLBACK:{n}")),
            _ => false,
        };
    }
    w.windows().for_each(|c| collect_callbacks(c, out));
}

#[test]
fn retail_layouts_build_the_trees_of_the_reference() {
    let Some(dir) = game_dir() else {
        eprintln!("retail data absent: skipped");
        return;
    };
    let fs = mount_game_archives(&OsDiskFileHost, &dir);
    let mut loader = GameDataLoader::new();
    loader.load_startup(&fs);
    let images = &loader.stores.client.images;
    let lexicon = FunctionLexicon::engine_tables();
    let mut names = NameKeyGenerator::new();
    names.init();

    let mut lines: Vec<String> = Vec::new();
    let mut callbacks = BTreeSet::new();
    let (mut files, mut windows, mut hits) = (0, 0, 0);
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
        file.windows()
            .for_each(|w| collect_callbacks(w, &mut callbacks));
        files += 1;
        let lower = path.to_ascii_lowercase();
        for (w, h) in [(800, 600), (1024, 768)] {
            let key = format!("{lower}@{w}x{h}");
            let mut mgr = WindowManager::new(w, h);
            let info = create_from_script(&mut mgr, &file, &lexicon, &mut names)
                .unwrap_or_else(|e| panic!("{path}: {e}"));
            lines.push(format!(
                "Layout|{key}|Callbacks={},{}|{},{}|{},{}",
                info.init,
                u8::from(info.init_resolved),
                info.update,
                u8::from(info.update_resolved),
                info.shutdown,
                u8::from(info.shutdown_resolved)
            ));
            let mut em = Emitter {
                mgr: &mgr,
                images,
                key: key.clone(),
                lines: &mut lines,
                paths: BTreeMap::new(),
                combos: BTreeSet::new(),
            };
            let mut idx = 0;
            for &top in mgr.top_level() {
                if em.named(top) {
                    em.emit(top, idx.to_string());
                    idx += 1;
                }
            }
            for j in 0..12 {
                for i in 0..16 {
                    let (px, py) = (i * w / 16 + 3, j * h / 12 + 5);
                    let hit = mgr.get_window_under_cursor(px, py, false);
                    let p = em.path_of(hit);
                    em.put("Hit", "", "Grid", format!("{px},{py}={p}"));
                    hits += 1;
                }
            }
            windows += em.paths.len();
        }
    }
    for c in &callbacks {
        let (kind, name) = c.split_once(':').unwrap();
        let resolved = match kind {
            "SYSTEMCALLBACK" => lexicon.system.contains(name),
            "INPUTCALLBACK" => lexicon.input.contains(name),
            "TOOLTIPCALLBACK" => lexicon.tooltip.contains(name),
            _ => lexicon.has_draw(name),
        };
        lines.push(format!("Callback|{c}|Resolved={}", u8::from(resolved)));
    }
    eprintln!("{files} files, {windows} windows (two sizes), {hits} hit tests");

    // The grid lines carry the file in their key: `Hit|<key>#|Grid=`; the oracle's carry
    // the same without the `#`.
    for l in lines.iter_mut() {
        if l.starts_with("Hit|") {
            *l = l.replacen("#|", "|", 1);
        }
    }
    lines.sort();
    if let Ok(path) = std::env::var("WINDOW_LAYOUT_DUMP") {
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

/// Every retail `WindowTransition` group loads into the handler, and the share of its
/// transition windows in a ported style is reported (the other styles are not ported).
#[test]
fn retail_transition_groups_load_into_the_handler() {
    use zh_client_core::transitions::{TransitionStyle, TransitionsHandler};
    let Some(dir) = game_dir() else {
        eprintln!("retail data absent: skipped");
        return;
    };
    let fs = mount_game_archives(&OsDiskFileHost, &dir);
    let mut loader = GameDataLoader::new();
    loader.load_startup(&fs);
    let blocks = &loader.stores.client.ui.window_transitions;
    let mut handler = TransitionsHandler::new();
    handler.load(blocks);
    let (mut windows, mut ported) = (0, 0);
    for g in blocks.values() {
        assert!(handler.find_group(&g.name).is_some(), "{}", g.name);
        for w in &g.windows {
            windows += 1;
            assert!((0..15).contains(&w.style), "{}: style {}", g.name, w.style);
            if !matches!(
                TransitionStyle::from_number(w.style),
                TransitionStyle::Unported(_)
            ) {
                ported += 1;
            }
        }
    }
    eprintln!(
        "{} groups, {windows} transition windows, {ported} in a ported style",
        blocks.len()
    );
    assert!(!blocks.is_empty());
}
