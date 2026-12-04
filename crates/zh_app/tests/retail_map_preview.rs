//! The map preview of the skirmish options screen over the installed game, offscreen: the map's
//! picture is drawn into the map window and the start spot buttons sit on it. Skips without the
//! retail files or a GPU adapter. `ZH_PREVIEW_DIR` names a folder to leave the frame in.

use zh_app::input_chain::InputEvent;
use zh_app::program::Program;
use zh_app::retail::Retail;
use zh_app::shell_menus::Kind;

const DT: f32 = 1.0 / 30.0;

fn frames(p: &mut Program, n: usize) {
    for _ in 0..n {
        p.tick(DT).unwrap();
    }
}

fn click(p: &mut Program, name: &str) {
    let w = p
        .shell
        .find_window(name)
        .unwrap_or_else(|| panic!("no window {name}"));
    let (x, y) = p.shell.centre_of(w);
    p.input(InputEvent::MouseMove { x, y });
    p.input(InputEvent::LeftDown { x, y });
    p.input(InputEvent::LeftUp { x, y });
    frames(p, 40);
}

fn pixels(p: &mut Program, renderer: &zh_render::Renderer) -> Vec<u8> {
    p.frame(800, 600, |scene, extras| {
        renderer.render_with(scene, extras)
    })
    .unwrap()
}

#[test]
fn the_skirmish_screen_draws_the_maps_picture_and_puts_the_start_spots_on_it() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let mut p = Program::new(&retail, 800, 600).unwrap();
    let dir = std::env::temp_dir().join(format!("zh_app_preview_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    p.shell.data.user_dir = dir.to_string_lossy().into_owned();
    frames(&mut p, 10);
    click(&mut p, "ButtonSinglePlayer");
    click(&mut p, "ButtonSkirmish");
    frames(&mut p, 10);
    assert_eq!(p.shell.top().unwrap().kind, Kind::Skirmish);

    let map = p.shell.menus.skirmish.map.clone();
    let info = p
        .shell
        .data
        .maps
        .iter()
        .find(|m| m.name == map)
        .cloned()
        .expect("the chosen map is listed");
    assert!(info.extent.0 > 0.0 && info.extent.1 > 0.0, "{info:?}");
    assert_eq!(info.spots.len() as i32, info.num_players, "{info:?}");

    // The scan found tech buildings and supply sources on the maps, and the window marks them.
    let maps = &p.shell.data.maps;
    assert!(maps.iter().any(|m| !m.tech.is_empty()), "no map has a tech building");
    assert!(maps.iter().any(|m| !m.supply.is_empty()), "no map has a supply source");

    // The window shows this map, and the buttons of its spots are on the window, apart.
    let win = p.shell.find_window("MapWindow").expect("the map window");
    assert_eq!(
        p.shell.data.previews.get(&win).map(|v| v.map.clone()),
        Some(map)
    );
    let view = p.shell.data.previews.get(&win).cloned().unwrap();
    assert_eq!(view.tech.len(), info.tech.len());
    assert_eq!(view.supply.len(), info.supply.len());
    let (wx, wy) = p.shell.mgr.win_get_screen_position(win);
    let (ww, wh) = p.shell.mgr.window(win).size;
    let mut seen = Vec::new();
    for i in 0..8 {
        let b = p
            .shell
            .find_window(&format!("ButtonMapStartPosition{i}"))
            .expect("a start spot button");
        assert_eq!(
            p.shell.is_shown(b),
            (i as i32) < info.num_players,
            "button {i}"
        );
        if p.shell.is_shown(b) {
            let (bx, by) = p.shell.mgr.win_get_screen_position(b);
            assert!(bx >= wx - 20 && bx <= wx + ww && by >= wy - 20 && by <= wy + wh);
            assert!(!seen.contains(&(bx, by)), "two buttons on one place");
            seen.push((bx, by));
        }
    }

    // The picture changes the window's pixels.
    let Some(renderer) = zh_render::Renderer::new() else {
        eprintln!("no GPU adapter: the picture is not compared");
        return;
    };
    let with = pixels(&mut p, &renderer);
    if let Ok(out) = std::env::var("ZH_PREVIEW_DIR") {
        let file = zh_render::png::encode_rgba(800, 600, &with);
        std::fs::write(
            std::path::Path::new(&out).join("skirmish_preview.png"),
            file,
        )
        .unwrap();
    }
    // A map with no picture shows the `UnknownMap` image, not a flat grey fill.
    for v in p.shell.data.previews.values_mut() {
        v.map = "NoSuchMapPicture".into();
        v.tech.clear();
        v.supply.clear();
    }
    let unknown = pixels(&mut p, &renderer);
    let (ul, lr) = zh_app::map_preview::find_draw_positions((wx, wy), (ww, wh), info.extent);
    let mut distinct = std::collections::BTreeSet::new();
    for y in ul.1.max(0)..lr.1.min(600) {
        for x in ul.0.max(0)..lr.0.min(800) {
            let at = ((y * 800 + x) * 4) as usize;
            distinct.insert([unknown[at], unknown[at + 1], unknown[at + 2]]);
        }
    }
    assert!(distinct.len() > 8, "the picture area holds {} colours", distinct.len());
    p.shell.data.previews.clear();
    let without = pixels(&mut p, &renderer);
    let mut changed = 0usize;
    for y in wy.max(0)..(wy + wh).min(600) {
        for x in wx.max(0)..(wx + ww).min(800) {
            let at = ((y * 800 + x) * 4) as usize;
            if with[at..at + 4] != without[at..at + 4] {
                changed += 1;
            }
        }
    }
    let area = (ww * wh) as usize;
    assert!(
        changed > area / 4,
        "the picture drew over {changed} of {area} pixels"
    );

    // The mouse over a marker shows its tooltip (`MapSelectorTooltip`).
    p.shell.data.previews.insert(win, view.clone());
    let (mx, my) = view
        .tech
        .first()
        .map(|&(x, y)| (x, y, "TOOLTIP:TechBuilding"))
        .or_else(|| view.supply.first().map(|&(x, y)| (x, y, "TOOLTIP:SupplyDock")))
        .map(|(x, y, _)| (wx + x + 7, wy + y + 7))
        .expect("the map has a marker");
    p.input(InputEvent::MouseMove { x: mx, y: my });
    frames(&mut p, 30);
    let _ = pixels(&mut p, &renderer);
    let tip = p.shell.tooltip_shown().expect("a tooltip over the marker");
    assert!(!tip.is_empty() && !tip.starts_with("TOOLTIP:"), "{tip}");
    p.input(InputEvent::MouseMove { x: wx + 1, y: wy + 1 });
    frames(&mut p, 5);
    assert_ne!(p.shell.tooltip_shown(), Some(tip));
    let _ = std::fs::remove_dir_all(&dir);
}
