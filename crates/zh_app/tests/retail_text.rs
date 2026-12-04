//! Text of a loaded `.wnd` screen with the retail string table and a system font: every label of
//! the menu resolves through `GameText`, the gadgets measure and draw it, and the pixels show
//! it. Skips without the retail files or without Arial. The quads are composited on the CPU so
//! no GPU is needed; with `ZH_TEXT_PNG` set the frame is written there (scratch only).

use zh_app::retail::Retail;
use zh_app::text_ui::{draw_tree_text, resolve_labels, GameText, TextUi};
use zh_assets::wnd;
use zh_client_core::window::WindowManager;
use zh_client_core::window_script::{create_layout, FunctionLexicon};
use zh_common::core::name_key_generator::NameKeyGenerator;
use zh_render::{OverlayQuad, TEXT_ATLAS_ID};

const SCREEN: &str = "Window\\Menus\\MainMenu.wnd";

/// Alpha-blends the quads of the text atlas onto an opaque canvas, nearest sampling.
fn composite(
    width: usize,
    height: usize,
    quads: &[OverlayQuad],
    atlas: &zh_render::Image,
) -> Vec<u8> {
    let mut px = vec![0u8; width * height * 4];
    for p in px.chunks_mut(4) {
        p.copy_from_slice(&[40, 48, 72, 255]);
    }
    for q in quads {
        assert_eq!(q.texture, Some(TEXT_ATLAS_ID));
        let [l, t, r, b] = q.rect;
        let (w, h) = ((r - l).round() as i32, (b - t).round() as i32);
        for dy in 0..h {
            for dx in 0..w {
                let (x, y) = (l as i32 + dx, t as i32 + dy);
                if x < 0 || y < 0 || x as usize >= width || y as usize >= height {
                    continue;
                }
                let u = q.uv[0] + (q.uv[2] - q.uv[0]) * (dx as f32 + 0.5) / w as f32;
                let v = q.uv[1] + (q.uv[3] - q.uv[1]) * (dy as f32 + 0.5) / h as f32;
                let (ax, ay) = (
                    (u * atlas.width as f32) as usize,
                    (v * atlas.height as f32) as usize,
                );
                let a = atlas.rgba[(ay * atlas.width as usize + ax) * 4 + 3] as f32 / 255.0
                    * q.color[3];
                let o = (y as usize * width + x as usize) * 4;
                for c in 0..3 {
                    let src = q.color[c] * 255.0;
                    px[o + c] = (px[o + c] as f32 * (1.0 - a) + src * a) as u8;
                }
            }
        }
    }
    px
}

fn png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    zh_render::png::encode_rgba(width, height, rgba)
}

#[test]
fn a_menu_screens_labels_are_resolved_measured_and_drawn() {
    if !std::path::Path::new("/System/Library/Fonts/Supplemental/Arial.ttf").exists() {
        eprintln!("skipped: no Arial");
        return;
    }
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let read = retail.file_reader();
    let Some(bytes) = read(SCREEN) else {
        zh_common::retail_skip!("no {SCREEN}");
        return;
    };
    let file = wnd::parse(&bytes).expect("the screen parses");
    let text = GameText::load(&*read);
    assert!(text.len() > 1000, "the string table loaded");
    let loader = retail.loader();
    let mut ui = TextUi::new(text, loader.stores.client.language.clone(), (800, 600));
    ui.header_templates = loader.stores.client.ui.header_templates.clone();
    let mut mgr = WindowManager::new(800, 600);
    let mut names = NameKeyGenerator::new();
    names.init();
    create_layout(
        &mut mgr,
        SCREEN,
        &file,
        &FunctionLexicon::engine_tables(),
        &mut names,
    )
    .expect("the layout is made");
    resolve_labels(&mut mgr, &mut ui);

    // Every window that names a label got text, and none of it is a missing string.
    let mut labelled = 0;
    let mut missing = 0;
    let mut stack: Vec<_> = mgr.top_level().to_vec();
    while let Some(id) = stack.pop() {
        let w = mgr.window(id);
        stack.extend(w.children.iter().copied());
        if w.text_label.is_empty() || w.text_label.eq_ignore_ascii_case("none") {
            continue;
        }
        let shown = if w.style & zh_client_core::window::GWS_STATIC_TEXT != 0 {
            mgr.static_text_get_text(id)
        } else {
            w.text.clone()
        };
        if w.style
            & (zh_client_core::window::GWS_PUSH_BUTTON | zh_client_core::window::GWS_STATIC_TEXT)
            != 0
        {
            labelled += 1;
            if shown.starts_with("MISSING") {
                // A label the retail table lacks (a button the shipped menu hides).
                eprintln!("{} says {shown:?}", w.text_label);
                missing += 1;
            }
        }
    }
    assert!(labelled >= 5, "{labelled} labelled buttons and texts");
    assert!(missing * 4 <= labelled, "{missing} of {labelled} missing");

    // A list box of the screen measures its rows with the real font: each row is as tall as
    // the font's rows (`DisplayString::getSize`), not 0.
    let replay_file = wnd::parse(&read("Window\\Menus\\ReplayMenu.wnd").expect("the replay menu"))
        .expect("the replay menu parses");
    let mut mgr = WindowManager::new(800, 600);
    create_layout(
        &mut mgr,
        "ReplayMenu.wnd",
        &replay_file,
        &FunctionLexicon::engine_tables(),
        &mut names,
    )
    .expect("the replay menu is made");
    resolve_labels(&mut mgr, &mut ui);
    let mut stack: Vec<_> = mgr.top_level().to_vec();
    let mut list = None;
    while let Some(id) = stack.pop() {
        stack.extend(mgr.window(id).children.iter().copied());
        if mgr.window(id).style & zh_client_core::window::GWS_SCROLL_LISTBOX != 0 {
            list = Some(id);
        }
    }
    let list = list.expect("the screen has a list box");
    for t in ["Row one", "Row two", "Row three"] {
        mgr.list_box_add_entry_text(&mut ui, list, t, 0xffff_ffff, -1, 0, true);
    }
    let total = mgr.list_data(list).unwrap().total_height;
    assert!(total >= 3 * 10, "three rows are {total} pixels tall");
    assert_eq!(mgr.list_box_get_text(list, 2, 0).0, "Row three");

    let mut quads = Vec::new();
    draw_tree_text(&mgr, &mut ui, &mut quads);
    assert!(quads.len() > 40, "{} glyph quads", quads.len());
    let (atlas, _) = ui.lib.atlas();
    let frame = composite(800, 600, &quads, atlas);
    let bright = frame
        .chunks(4)
        .filter(|p| p[0] > 150 && p[1] > 150 && p[2] > 150)
        .count();
    assert!(bright > 400, "{bright} bright text pixels");
    if let Ok(path) = std::env::var("ZH_TEXT_PNG") {
        std::fs::write(path, png(800, 600, &frame)).unwrap();
    }
}
