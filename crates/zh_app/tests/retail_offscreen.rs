//! A frame of a replay drawn offscreen through the app: the pixels are not blank, they change when
//! scripted input moves the camera, and the same frame is drawn twice the same. Skips without the
//! retail files or a GPU adapter. The pixels stay in memory: retail content is never written out.

use zh_app::input_chain::InputEvent;
use zh_app::render;
use zh_app::retail::Retail;
use zh_client_core::input::KEY_RIGHT;
use zh_render::Renderer;

const REPLAY: &str = "macos_2p_vanilla_map.rep";
const SIZE: (u32, u32) = (640, 360);

fn distinct_colours(rgba: &[u8]) -> usize {
    let mut seen = std::collections::BTreeSet::new();
    for px in rgba.chunks_exact(4).step_by(7) {
        seen.insert([px[0] >> 4, px[1] >> 4, px[2] >> 4]);
    }
    seen.len()
}

#[test]
fn a_replay_frame_draws_and_the_camera_input_changes_it() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let Some(renderer) = Renderer::new() else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    let Ok(bytes) = retail.replay_bytes(REPLAY) else {
        zh_common::retail_skip!("no replay {REPLAY}");
        return;
    };
    let (mut app, _) = retail
        .start_replay(&bytes, SIZE.0 as i32, SIZE.1 as i32, true)
        .unwrap();
    app.run_logic_frames(90, 1.0 / 30.0, 10_000).unwrap();

    let first = render::draw(&mut app, &renderer, SIZE.0, SIZE.1).unwrap();
    assert_eq!(first.len(), (SIZE.0 * SIZE.1 * 4) as usize);
    let colours = distinct_colours(&first);
    assert!(colours > 20, "the frame has {colours} colours: it is blank");
    let again = render::draw(&mut app, &renderer, SIZE.0, SIZE.1).unwrap();
    assert_eq!(first, again, "the same frame draws the same");

    // Scroll right with the arrow key: the view moves, and the picture with it.
    let before = app.view.pos;
    app.input(InputEvent::KeyDown(KEY_RIGHT));
    for _ in 0..15 {
        app.tick(1.0 / 30.0).unwrap();
    }
    app.input(InputEvent::KeyUp(KEY_RIGHT));
    app.tick(1.0 / 30.0).unwrap();
    assert!(app.view.pos.x > before.x + 5.0, "{before:?} -> {:?}", app.view.pos);
    let moved = render::draw(&mut app, &renderer, SIZE.0, SIZE.1).unwrap();
    let differing = first.iter().zip(&moved).filter(|(a, b)| a != b).count();
    assert!(differing > first.len() / 20, "{differing} bytes differ");
    eprintln!("{colours} colours; the scrolled frame differs in {differing} bytes");
}

/// The control bar's layout is read from the game's archives and drawn over the frame: its quads
/// exist, and a frame with the bar differs from one without it, along the bottom of the picture.
#[test]
fn the_control_bar_draws_over_the_frame() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let Some(renderer) = Renderer::new() else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    let Ok(bytes) = retail.replay_bytes(REPLAY) else {
        zh_common::retail_skip!("no replay {REPLAY}");
        return;
    };
    let (mut app, _) = retail
        .start_replay(&bytes, SIZE.0 as i32, SIZE.1 as i32, true)
        .unwrap();
    app.run_logic_frames(30, 1.0 / 30.0, 10_000).unwrap();
    let bar = app.control_bar.as_mut().expect("ControlBar.wnd loads");
    assert!(bar.window_count() > 0, "the layout has windows");
    let quads = bar.quads(SIZE.0 as i32, SIZE.1 as i32);
    let textured = quads.iter().filter(|q| q.texture.is_some()).count();
    assert!(!quads.is_empty(), "the bar has something to draw");
    eprintln!("control bar: {} quads, {textured} textured", quads.len());

    let with_bar = render::draw(&mut app, &renderer, SIZE.0, SIZE.1).unwrap();
    app.control_bar = None;
    let without = render::draw(&mut app, &renderer, SIZE.0, SIZE.1).unwrap();
    let (mut bottom, mut elsewhere) = (0, 0);
    for (i, (a, b)) in with_bar.chunks_exact(4).zip(without.chunks_exact(4)).enumerate() {
        if a != b {
            if (i as u32 / SIZE.0) * 10 >= SIZE.1 * 6 {
                bottom += 1;
            } else {
                elsewhere += 1;
            }
        }
    }
    eprintln!("the bar changes {bottom} pixels in the lower part and {elsewhere} above");
    assert!(textured == 0 || bottom > 500, "the bar's images show: {bottom} pixels");
}

/// Selecting a unit flashes it (`Drawable::onSelected`): the same frame drawn while the flash is
/// at its peak is brighter than once it has decayed, where the unit stands and nowhere else.
#[test]
fn a_selected_unit_flashes_and_the_flash_dies_away() {
    use zh_app::app::Logic;
    use zh_common::types::ObjectId;
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let Some(renderer) = Renderer::new() else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    let Ok(bytes) = retail.replay_bytes(REPLAY) else {
        zh_common::retail_skip!("no replay {REPLAY}");
        return;
    };
    let (mut app, _) = retail
        .start_replay(&bytes, SIZE.0 as i32, SIZE.1 as i32, true)
        .unwrap();
    app.run_logic_frames(90, 1.0 / 30.0, 10_000).unwrap();
    // The unit with a drawable that stands nearest to where the camera looks.
    let look = app.view.pos;
    let sim = app.logic.sim().expect("a simulation");
    let id = (1..sim.world.next_object_id)
        .map(ObjectId)
        .filter(|&id| app.client.drawables().get(id).is_some())
        .filter_map(|id| {
            let rec = sim.world.objects.get(sim.world.objects.slot_by_id(id)?)?;
            let p = rec.thing.get_position();
            Some((((p.x - look.x).powi(2) + (p.y - look.y).powi(2)) as i64, id))
        })
        .min()
        .map(|(_, id)| id)
        .expect("a drawable");
    app.ui.selected.push(id);
    app.ui.newly_selected.push(id);
    // The tick makes the flash and takes its first step: the peak.
    app.tick(1.0 / 30.0).unwrap();
    let at = app.client.drawables().get(id).and_then(|d| d.selection_color());
    assert!(at.is_some_and(|c| c[0] > 0.2), "flashing: {at:?}");
    let flashing = render::draw(&mut app, &renderer, SIZE.0, SIZE.1).unwrap();
    // The decay, without the logic or the camera moving.
    for _ in 0..12 {
        app.client.update_tints(1.0);
    }
    assert!(app.client.drawables().get(id).and_then(|d| d.selection_color()).is_none());
    let rested = render::draw(&mut app, &renderer, SIZE.0, SIZE.1).unwrap();
    let (mut brighter, mut darker) = (0, 0);
    for (a, b) in flashing.chunks_exact(4).zip(rested.chunks_exact(4)) {
        let (sa, sb): (u32, u32) = (
            a[..3].iter().map(|&c| u32::from(c)).sum(),
            b[..3].iter().map(|&c| u32::from(c)).sum(),
        );
        brighter += u32::from(sa > sb);
        darker += u32::from(sa < sb);
    }
    eprintln!("the flash brightens {brighter} pixels and darkens {darker}");
    assert!(brighter > 20, "the unit is brighter while it flashes: {brighter}");
    assert!(darker == 0, "nothing darkens: {darker}");
}

/// The named timers of the scripts (`DISPLAY_COUNTDOWN_TIMER`, `DISPLAY_COUNTER`) are drawn at
/// `NamedTimerCountdownPosition` of the display, lines going up: the frame differs from the same
/// frame without them at the right of the screen, over the control bar, and a hide
/// action takes them away again. `ZH_TIMER_FRAME=file.bmp` writes the frame for a look.
#[test]
fn script_timers_and_counters_are_drawn_and_hidden() {
    use zh_logic::scripts::script_engine::ScriptUiCommand;
    use zh_logic::scripts::script_types::action_type as at;
    use zh_logic::scripts::scripts::{Parameter, ParameterType};
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let Some(renderer) = Renderer::new() else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    let Ok(bytes) = retail.replay_bytes(REPLAY) else {
        zh_common::retail_skip!("no replay {REPLAY}");
        return;
    };
    let (mut app, _) = retail
        .start_replay(&bytes, SIZE.0 as i32, SIZE.1 as i32, true)
        .unwrap();
    app.run_logic_frames(60, 1.0 / 30.0, 10_000).unwrap();
    let before = render::draw(&mut app, &renderer, SIZE.0, SIZE.1).unwrap();
    let parms = |a: &str, b: &str| {
        let mut p = vec![Parameter::new(ParameterType::Script, 0); 2];
        p[0].string_val = a.to_owned();
        p[1].string_val = b.to_owned();
        p
    };
    {
        let scripts = &mut app.logic.session.state.scripts;
        let wave = scripts.engine.allocate_counter("WaveTimer") as usize;
        scripts.engine.counters[wave].value = 30 * 125;
        scripts.engine.counters[wave].is_countdown_timer = true;
        let kills = scripts.engine.allocate_counter("Kills") as usize;
        scripts.engine.counters[kills].value = 7;
        scripts.ui.push(ScriptUiCommand::Action(
            at::DISPLAY_COUNTDOWN_TIMER,
            parms("WaveTimer", "GUI:Ok"),
        ));
        scripts.ui.push(ScriptUiCommand::Action(
            at::DISPLAY_COUNTER,
            parms("Kills", "GUI:Cancel"),
        ));
    }
    app.run_logic_frames(2, 1.0 / 30.0, 10_000).unwrap();
    let shown = render::draw(&mut app, &renderer, SIZE.0, SIZE.1).unwrap();
    if let Ok(path) = std::env::var("ZH_TIMER_FRAME") {
        let (w, h) = (SIZE.0 as usize, SIZE.1 as usize);
        let mut bmp = vec![0u8; 54];
        bmp[0..2].copy_from_slice(b"BM");
        let size = 54 + w * h * 3;
        bmp[2..6].copy_from_slice(&(size as u32).to_le_bytes());
        bmp[10..14].copy_from_slice(&54u32.to_le_bytes());
        bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
        bmp[18..22].copy_from_slice(&(w as u32).to_le_bytes());
        bmp[22..26].copy_from_slice(&(h as u32).to_le_bytes());
        bmp[26..28].copy_from_slice(&1u16.to_le_bytes());
        bmp[28..30].copy_from_slice(&24u16.to_le_bytes());
        for y in (0..h).rev() {
            for x in 0..w {
                let i = (y * w + x) * 4;
                bmp.extend_from_slice(&[shown[i + 2], shown[i + 1], shown[i]]);
            }
        }
        std::fs::write(path, bmp).unwrap();
    }
    let lines: Vec<String> = app
        .control_bar
        .as_ref()
        .map(|b| b.in_game_ui.named_timers.values().map(|t| t.line.clone()).collect())
        .unwrap_or_default();
    eprintln!("timer lines: {lines:?}");
    if let Some(b) = app.control_bar.as_ref() {
        let c = &b.in_game_ui.config;
        eprintln!("timer config: {:?} {} {:?} {:08x}", c.named_timer_position, c.named_timer_flash_duration, c.named_timer_normal_font, c.named_timer_normal_color);
    }
    assert_eq!(lines.len(), 2);
    assert!(lines.iter().any(|l| l.ends_with(" 7")), "the counter's value: {lines:?}");
    assert!(lines.iter().any(|l| l.contains(':')), "the countdown: {lines:?}");
    // Changed pixels: the retail INI puts the first line at (0.9, 0.666) of the display, the lines
    // end at that x and go up; the control bar starts a little lower.
    let (w, h) = (SIZE.0 as usize, SIZE.1 as usize);
    let mut changed = 0;
    for y in h * 55 / 100..h * 68 / 100 {
        for x in w * 6 / 10..w {
            let i = (y * w + x) * 4;
            if before[i..i + 3] != shown[i..i + 3] {
                changed += 1;
            }
        }
    }
    eprintln!("timers change {changed} pixels");
    assert!(changed > 100, "the timers are drawn on the right: {changed}");
    {
        let scripts = &mut app.logic.session.state.scripts;
        scripts
            .ui
            .push(ScriptUiCommand::Action(at::HIDE_COUNTDOWN_TIMER, parms("WaveTimer", "")));
        scripts
            .ui
            .push(ScriptUiCommand::Action(at::HIDE_COUNTER, parms("Kills", "")));
    }
    app.run_logic_frames(2, 1.0 / 30.0, 10_000).unwrap();
    assert!(app.control_bar.as_ref().unwrap().in_game_ui.named_timers.is_empty());
}
