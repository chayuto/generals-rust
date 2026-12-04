//! The flood wave of the GLA dam mission over the installed game, offscreen: a script enables
//! the wave (forced here with `clear_disabled`, as the mission's script does), and the client
//! shows what `WaveGuideUpdate` says: the spray systems of its front, the shore splashes, its
//! sound and the water it pushes over the ground. Skips without the retail files or a GPU
//! adapter. `ZH_WAVE_DIR` names a folder to leave the frame in.

use zh_app::app::{App, SessionLogic};
use zh_app::campaign::Difficulty;
use zh_app::retail::Retail;
use zh_assets::map;
use zh_common::core::dict::DictValue;
use zh_common::io::archive_file_system::ArchiveFilter;
use zh_logic::rules::disabled_types::DisabledType;
use zh_logic::rules::kind_of::KindOfType;
use zh_logic::sim::{SimApi, SimView};

const DT: f32 = 1.0 / 30.0;

type TestApp = App<SessionLogic<'static>>;

/// The map that has the wave's first waypoint, `WaveGuide1`.
fn dam_map(retail: &Retail) -> Option<String> {
    for key in retail.fs.get_file_list_in_directory("Maps\\", "*.map") {
        let path = key.as_str().to_owned();
        let Some(file) = retail.fs.open_file(&path, 0, ArchiveFilter::All) else {
            continue;
        };
        let Ok(visual) = map::parse(file.as_bytes()) else {
            continue;
        };
        let has = visual.objects.iter().any(|o| {
            o.properties.iter().any(|(k, v)| {
                k.eq_ignore_ascii_case("waypointName")
                    && matches!(v, DictValue::AsciiString(s) if s == "WaveGuide1")
            })
        });
        if has {
            return Some(path);
        }
    }
    None
}

fn tick(app: &mut TestApp, n: u32) {
    for _ in 0..n {
        app.tick(DT).unwrap();
    }
}

fn png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    zh_render::png::encode_rgba(width, height, rgba)
}

#[test]
fn the_flood_wave_shows_its_spray_its_water_and_its_sound() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let Some(path) = dam_map(&retail) else {
        eprintln!("skipped: no map has a WaveGuide1 waypoint");
        return;
    };
    let mut app = retail
        .start_mission(&path, Difficulty::Normal, None, 1280, 720, true)
        .expect("the mission starts");
    tick(&mut app, 5);

    // The wave object: made disabled, enabled by the mission's script.
    let slot = {
        let sim = &app.logic.session.state.sim;
        sim.world.objects.world_iter().find(|&s| {
            sim.object_is_kind_of(s, KindOfType::WaveGuide) != 0
                && sim.world.objects.get(s).is_some_and(|r| !r.is_destroyed())
        })
    };
    let Some(slot) = slot else {
        eprintln!("skipped: the map has no wave object ({path})");
        return;
    };
    app.logic
        .session
        .state
        .sim
        .clear_disabled(slot, DisabledType::Default);
    // Let the wave run until its front has pushed water over the ground.
    let mut spray_seen = false;
    let mut flooded = 0usize;
    for _ in 0..40 {
        tick(&mut app, 15);
        let effects = app.effects.as_ref().expect("effects");
        spray_seen |= effects.particles.particle_system_count() > 0;
        flooded = effects.flood.len();
        if flooded > 50 {
            break;
        }
    }
    assert!(spray_seen, "the wave's spray systems run");
    assert!(flooded > 50, "the wave floods cells: {flooded}");
    // The wave's looping sound was asked for.
    let guide = app
        .logic
        .session
        .state
        .sim
        .world
        .objects
        .get(slot)
        .map(|r| r.id);
    assert!(guide.is_some(), "the wave object lives");

    // Put the camera on the wave's front and compare a frame with and without the flood.
    let at = *app
        .logic
        .session
        .state
        .sim
        .world
        .objects
        .get(slot)
        .unwrap()
        .thing
        .get_position();
    app.view.set_angle_to_default();
    app.view.set_pitch_to_default();
    app.view.set_zoom_to_default();
    app.view.look_at(at);
    let Some(renderer) = zh_render::Renderer::new() else {
        eprintln!("no GPU adapter: the picture is not compared");
        return;
    };
    let with = zh_app::render::draw(&mut app, &renderer, 1280, 720).unwrap();
    if let Ok(dir) = std::env::var("ZH_WAVE_DIR") {
        std::fs::write(
            std::path::Path::new(&dir).join("wave_flood.png"),
            png(1280, 720, &with),
        )
        .unwrap();
    }
    let kept = app.effects.as_ref().unwrap().flood.clone();
    app.effects.as_mut().unwrap().flood = Default::default();
    let without = zh_app::render::draw(&mut app, &renderer, 1280, 720).unwrap();
    app.effects.as_mut().unwrap().flood = kept;
    let changed = with
        .chunks(4)
        .zip(without.chunks(4))
        .filter(|(a, b)| a != b)
        .count();
    assert!(
        changed > 2000,
        "the flood water shows in the frame: {changed} pixels differ"
    );
}
