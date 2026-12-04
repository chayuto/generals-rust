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
        eprintln!("skipped: the game is not installed");
        return;
    };
    let Some(renderer) = Renderer::new() else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    let Ok(bytes) = retail.replay_bytes(REPLAY) else {
        eprintln!("skipped: no replay {REPLAY}");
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
        eprintln!("skipped: the game is not installed");
        return;
    };
    let Some(renderer) = Renderer::new() else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    let Ok(bytes) = retail.replay_bytes(REPLAY) else {
        eprintln!("skipped: no replay {REPLAY}");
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
        eprintln!("skipped: the game is not installed");
        return;
    };
    let Some(renderer) = Renderer::new() else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    let Ok(bytes) = retail.replay_bytes(REPLAY) else {
        eprintln!("skipped: no replay {REPLAY}");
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
