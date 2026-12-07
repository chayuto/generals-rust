//! The client update modules of the drawables in a running skirmish with the retail data
//! (`SwayClientUpdate`, `BeaconClientUpdate`, `AnimatedParticleSysBoneClientUpdate`): a tree takes
//! the breeze and leans, a beacon makes its smoke and pulses on the radar and is hidden when the
//! logic hides it, and an offscreen frame shows the tree moved. Skips without the retail files
//! (and the frame test without a GPU adapter). The pixels stay in memory: retail content is never
//! written out, except to the path of `ZH_CLIENT_UPDATE_FRAME` for a look.

use zh_app::app::{App, Logic, SessionLogic};
use zh_app::render;
use zh_app::retail::Retail;
use zh_app::skirmish::{AiLevel, SkirmishSetup, SlotSetup};
use zh_client_core::client_update::ClientUpdateModule;
use zh_client_core::radar::RadarEventType;
use zh_common::io::recorder::ReplayReader;
use zh_common::math::Coord3D;
use zh_common::types::ObjectId;
use zh_logic::arena::ThingTemplateId;
use zh_logic::gamelogic::game_logic::ReplayGameRules;
use zh_render::Renderer;
use zh_logic::sim::prelude::*;

const REPLAY: &str = "macos_2p_vanilla_map.rep";
const DT: f32 = 1.0 / 30.0;
const SIZE: (u32, u32) = (640, 360);

type TestApp = App<SessionLogic<'static>>;

fn setup_from_replay(retail: &Retail) -> Option<SkirmishSetup> {
    let bytes = retail.replay_bytes(REPLAY).ok()?;
    let loader = retail.loader();
    let rules = ReplayGameRules::new(&loader);
    let reader = ReplayReader::open(&bytes, &rules).ok()?;
    let o = &reader.options;
    let portable = String::from_utf8_lossy(&o.map).replace('\\', "/");
    let name = portable
        .rsplit('/')
        .next()?
        .trim_end_matches(".map")
        .to_owned();
    let slots: Vec<_> = o
        .slots
        .iter()
        .filter(|s| s.is_human() || s.is_ai())
        .collect();
    let pick = |i: usize| -> Option<SlotSetup> {
        let s = slots.get(i)?;
        Some(SlotSetup {
            player_template: s.player_template,
            color: s.color,
            start_pos: s.start_pos,
            team: -1,
        })
    };
    Some(SkirmishSetup {
        map: name,
        seed: 12345,
        starting_cash: 10_000,
        human: pick(0)?,
        ais: vec![(pick(1)?, AiLevel::Easy)],
    })
}

fn start() -> Option<TestApp> {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return None;
    };
    let Some(setup) = setup_from_replay(&retail) else {
        zh_common::retail_skip!("no replay {REPLAY}");
        return None;
    };
    Some(
        retail
            .start_skirmish(&setup, SIZE.0 as i32, SIZE.1 as i32, true)
            .unwrap(),
    )
}

fn tick(app: &mut TestApp, n: u32) {
    for _ in 0..n {
        app.tick(DT).unwrap();
    }
}

/// Puts an object of the template next to the human's first object and returns its id.
fn spawn_near_human(app: &mut TestApp, tmpl: ThingTemplateId, dx: f32, dy: f32) -> ObjectId {
    let player = app.local_player;
    let sim = &mut app.logic.session.state.sim;
    let w = &sim.world;
    let first = (1..w.next_object_id)
        .map(ObjectId)
        .find(|&id| {
            w.objects
                .slot_by_id(id)
                .and_then(|s| w.objects.get(s))
                .is_some_and(|rec| {
                    rec.is_effectively_dead() == 0
                        && sim.player_of_team(rec.team_id).map(|p| p.index) == Some(player)
                })
        })
        .expect("an object of the human");
    let at = *w
        .objects
        .get(w.objects.slot_by_id(first).unwrap())
        .unwrap()
        .thing
        .get_position();
    let team = w.players.player(player).unwrap().default_team.unwrap();
    let slot = sim.spawn_object(tmpl, team, Coord3D::new(at.x + dx, at.y + dy, at.z), 0.0);
    sim.world.objects.get(slot).unwrap().id
}

/// The first template with a `ClientUpdate` of the name and a model draw module.
fn template_with_client_update(app: &TestApp, module: &str) -> Option<ThingTemplateId> {
    let sim = &app.logic.session.state.sim;
    sim.rules
        .thing_factory
        .find_template_id(&template_name(app, module)?)
}

fn template_name(app: &TestApp, module: &str) -> Option<String> {
    let sim = &app.logic.session.state.sim;
    let mut names: Vec<_> = sim
        .rules
        .thing_factory
        .templates_in_first_order()
        .filter(|t| {
            t.get_client_update_module_info()
                .nuggets()
                .iter()
                .any(|n| n.name == module)
                && t.get_draw_module_info().get_count() > 0
        })
        .map(|t| t.get_name().to_owned())
        .collect();
    names.sort();
    names.into_iter().next()
}

/// The retail templates name the modules; the client keeps the three it ports.
#[test]
fn the_retail_templates_name_the_client_update_modules_the_client_ports() {
    let Some(app) = start() else { return };
    let sim = &app.logic.session.state.sim;
    let mut seen = std::collections::BTreeMap::new();
    for t in sim.rules.thing_factory.templates_in_first_order() {
        for n in t.get_client_update_module_info().nuggets() {
            *seen.entry(n.name.clone()).or_insert(0u32) += 1;
        }
    }
    eprintln!("client update modules of the templates: {seen:?}");
    for name in [
        "SwayClientUpdate",
        "BeaconClientUpdate",
        "AnimatedParticleSysBoneClientUpdate",
    ] {
        assert!(seen.contains_key(name), "{name} is in the retail data");
    }
    // The beacon's module data holds the pulse timing the INI gives (1000 and 500 ms).
    let beacon = template_with_client_update(&app, "BeaconClientUpdate").unwrap();
    let t = sim
        .rules
        .thing_factory
        .find_template(&template_name(&app, "BeaconClientUpdate").unwrap())
        .unwrap();
    let nugget = t
        .get_client_update_module_info()
        .nuggets()
        .iter()
        .find(|n| n.name == "BeaconClientUpdate")
        .unwrap();
    let data = sim
        .rules
        .module_data_store
        .get(nugget.data_id)
        .and_then(|d| {
            d.as_any()
                .downcast_ref::<zh_logic::modules::module_factory::BeaconClientUpdateModuleData>()
        })
        .expect("the beacon's module data");
    assert_eq!(
        (data.frames_between_radar_pulses, data.radar_pulse_duration),
        (30, 15)
    );
}

#[test]
fn a_tree_leans_in_the_breeze_and_a_frame_shows_it() {
    let Some(mut app) = start() else { return };
    let Some(tree) = template_with_client_update(&app, "SwayClientUpdate") else {
        eprintln!("no template has SwayClientUpdate");
        return;
    };
    tick(&mut app, 5);
    // Every tree template of the data in a row, so that one of them is in the frame.
    let names: Vec<String> = {
        let sim = &app.logic.session.state.sim;
        sim.rules
            .thing_factory
            .templates_in_first_order()
            .filter(|t| {
                t.get_client_update_module_info()
                    .nuggets()
                    .iter()
                    .any(|n| n.name == "SwayClientUpdate")
                    && t.get_draw_module_info().get_count() > 0
            })
            .map(|t| t.get_name().to_owned())
            .collect()
    };
    eprintln!("trees: {names:?}");
    for (i, name) in names.iter().enumerate() {
        let t = app
            .logic
            .session
            .state
            .sim
            .rules
            .thing_factory
            .find_template_id(name);
        if let Some(t) = t {
            spawn_near_human(&mut app, t, 60.0 + 25.0 * i as f32, 50.0);
        }
    }
    let id = spawn_near_human(&mut app, tree, 40.0, 0.0);
    let at = *app
        .logic
        .sim()
        .unwrap()
        .world
        .objects
        .get(
            app.logic
                .sim()
                .unwrap()
                .world
                .objects
                .slot_by_id(id)
                .unwrap(),
        )
        .unwrap()
        .thing
        .get_position();
    app.view.look_at(at);
    tick(&mut app, 2);
    let d = app
        .client
        .drawables()
        .get(id)
        .expect("the tree has a drawable");
    let sway = d
        .client_updates
        .iter()
        .find_map(|m| match m {
            ClientUpdateModule::Sway(s) => Some(s.clone()),
            _ => None,
        })
        .expect("the drawable owns a SwayClientUpdate");
    assert_eq!(sway.cur_version, 0, "it took the script engine's breeze");
    assert!(sway.swaying && sway.cur_angle_limit > 0.0);
    assert!(
        !d.is_instance_identity(),
        "the tree is swung about its instance matrix"
    );
    let before = d.instance_matrix();
    tick(&mut app, 20);
    let after = app.client.drawables().get(id).unwrap().instance_matrix();
    assert_ne!(before, after, "the sway goes on");

    // Two frames of the same tree, a second apart, differ where the tree stands; a frame is
    // written for a look when asked.
    let Some(renderer) = Renderer::new() else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    let a = render::draw(&mut app, &renderer, SIZE.0, SIZE.1).unwrap();
    tick(&mut app, 15);
    let b = render::draw(&mut app, &renderer, SIZE.0, SIZE.1).unwrap();
    let differing = a.iter().zip(&b).filter(|(x, y)| x != y).count();
    eprintln!("the tree frames differ in {differing} bytes");
    assert!(differing > 0, "the swaying tree changes the frame");
    write_frame(&b);
}

#[test]
fn a_beacon_makes_its_smoke_pulses_on_the_radar_and_hides_for_other_players() {
    let Some(mut app) = start() else { return };
    let Some(beacon) = template_with_client_update(&app, "BeaconClientUpdate") else {
        eprintln!("no template has BeaconClientUpdate");
        return;
    };
    tick(&mut app, 5);
    let id = spawn_near_human(&mut app, beacon, 40.0, 0.0);
    tick(&mut app, 2);
    let drawable = app
        .client
        .drawables()
        .get(id)
        .expect("the beacon has a drawable");
    let module = drawable
        .client_updates
        .iter()
        .find_map(|m| match m {
            ClientUpdateModule::Beacon(b) => Some(b.clone()),
            _ => None,
        })
        .expect("the drawable owns a BeaconClientUpdate");
    // The smoke of its colour (or the failsafe) is attached to it.
    let smoke = module.particle_system.expect("the beacon made its smoke");
    let effects = app.effects.as_ref().expect("effects");
    let system = effects.particles.system(smoke).expect("the system lives");
    assert_eq!(system.attached_to_drawable, id.0 as u32);
    assert!(!system.is_stopped);

    // A pulse on the radar once the frequency has passed (30 frames), and again after.
    let pulses = |app: &TestApp| {
        app.radar
            .as_ref()
            .map(|r| {
                r.radar
                    .events
                    .iter()
                    .filter(|e| e.active && e.kind == RadarEventType::BeaconPulse)
                    .count()
            })
            .unwrap_or(0)
    };
    tick(&mut app, 40);
    if app.radar.is_some() {
        assert!(pulses(&app) >= 1, "the radar shows the beacon's pulse");
    }

    let live = app.effects.as_ref().unwrap();
    assert!(
        live.particles.system_particle_count(smoke) > 0,
        "the smoke has particles"
    );
    // One frame of the beacon and its smoke, for a look when asked.
    if let Some(renderer) = Renderer::new() {
        let at = *app
            .logic
            .sim()
            .unwrap()
            .world
            .objects
            .get(
                app.logic
                    .sim()
                    .unwrap()
                    .world
                    .objects
                    .slot_by_id(id)
                    .unwrap(),
            )
            .unwrap()
            .thing
            .get_position();
        app.view.look_at(at);
        tick(&mut app, 2);
        let shown = render::draw(&mut app, &renderer, SIZE.0, SIZE.1).unwrap();
        write_frame(&shown);
    }

    // The logic told the client the beacon was placed (an ally's): the radar's information event
    // and, through the sound step, the announcer and the sound.
    let at = *app
        .logic
        .sim()
        .unwrap()
        .world
        .objects
        .get(
            app.logic
                .sim()
                .unwrap()
                .world
                .objects
                .slot_by_id(id)
                .unwrap(),
        )
        .unwrap()
        .thing
        .get_position();
    let player = app.local_player;
    app.logic
        .session
        .state
        .sim
        .world
        .beacon_events
        .push(zh_logic::sim::BeaconEvent::Placed {
            player,
            beacon: id,
            pos: at,
            eva: true,
        });
    tick(&mut app, 1);
    if let Some(r) = app.radar.as_ref() {
        assert!(
            r.radar
                .events
                .iter()
                .any(|e| e.active && e.kind == RadarEventType::Information),
            "a placed beacon is a radar information event"
        );
    }

    // The logic hides it from the local player: hidden, no shadow, the smoke stopped, not drawn.
    app.logic.session.state.sim.world.hidden_beacons.insert(id);
    tick(&mut app, 2);
    let d = app.client.drawables().get(id).unwrap();
    assert!(d.is_effectively_hidden() && !d.shadows_enabled);
    let effects = app.effects.as_ref().unwrap();
    assert!(effects.particles.system(smoke).is_none_or(|s| s.is_stopped));
    let was = pulses(&app);
    tick(&mut app, 60);
    // A hidden beacon sends no more pulses: the ones there die away.
    assert!(
        pulses(&app) <= was,
        "no new pulses while hidden: {was} -> {}",
        pulses(&app)
    );
}

/// Drawables with `AnimatedParticleSysBoneClientUpdate` keep their bone particle systems on the
/// animated bones: the module is owned and the systems are moved each client frame.
#[test]
fn the_animated_bone_update_moves_the_bone_particle_systems() {
    let Some(mut app) = start() else { return };
    tick(&mut app, 5);
    let names: Vec<String> = {
        let sim = &app.logic.session.state.sim;
        sim.rules
            .thing_factory
            .templates_in_first_order()
            .filter(|t| {
                t.get_client_update_module_info()
                    .nuggets()
                    .iter()
                    .any(|n| n.name == "AnimatedParticleSysBoneClientUpdate")
                    && t.get_draw_module_info().get_count() > 0
            })
            .map(|t| t.get_name().to_owned())
            .collect()
    };
    assert!(!names.is_empty());
    let mut ids = Vec::new();
    for (i, name) in names.iter().enumerate() {
        let t = app
            .logic
            .session
            .state
            .sim
            .rules
            .thing_factory
            .find_template_id(name);
        if let Some(t) = t {
            ids.push(spawn_near_human(
                &mut app,
                t,
                60.0 + 30.0 * (i % 8) as f32,
                80.0 + 30.0 * (i / 8) as f32,
            ));
        }
    }
    tick(&mut app, 5);
    for id in &ids {
        let d = app.client.drawables().get(*id);
        assert!(
            d.is_none_or(|d| d.has_animated_bone_updates()),
            "{id:?} owns the module"
        );
    }
    let owned = ids
        .iter()
        .filter(|id| {
            app.client
                .drawables()
                .get(**id)
                .is_some_and(|d| d.has_animated_bone_updates())
        })
        .count();
    assert!(
        owned > 0,
        "some of the {} templates have drawables",
        ids.len()
    );
    // `moved` counts the systems of those drawables put on their bones this frame.
    let sim = &app.logic.session.state.sim;
    let models = app.models.as_mut().expect("models");
    let effects = app.effects.as_mut().expect("effects");
    let moved = effects.update_animated_bone_systems(sim, &app.client, &mut models.assets);
    eprintln!("{owned} drawables own the module; {moved} bone systems moved");
    assert!(moved > 0, "bone systems follow their animated bones");
}

/// `Drawable::onSelected`: selecting an Overlord flashes its portable structure too.
#[test]
fn selecting_an_overlord_flashes_its_portable_structure() {
    use zh_logic::rules::kind_of::KindOfType;
    let Some(mut app) = start() else { return };
    tick(&mut app, 5);
    let (overlord, portable) = {
        let sim = &app.logic.session.state.sim;
        let f = &sim.rules.thing_factory;
        let overlord = f
            .templates_in_first_order()
            .find(|t| {
                t.get_behavior_module_info()
                    .nuggets()
                    .iter()
                    .any(|n| n.name == "OverlordContain")
                    && t.get_draw_module_info().get_count() > 0
            })
            .map(|t| t.get_name().to_owned());
        let portable = f
            .templates_in_first_order()
            .find(|t| {
                t.is_kind_of(KindOfType::PortableStructure) != 0
                    && t.get_draw_module_info().get_count() > 0
            })
            .map(|t| t.get_name().to_owned());
        (overlord, portable)
    };
    let (Some(overlord), Some(portable)) = (overlord, portable) else {
        eprintln!("no overlord or portable structure template");
        return;
    };
    let f = &app.logic.session.state.sim.rules.thing_factory;
    let (o, p) = (
        f.find_template_id(&overlord).unwrap(),
        f.find_template_id(&portable).unwrap(),
    );
    let o = spawn_near_human(&mut app, o, 50.0, 0.0);
    let p = spawn_near_human(&mut app, p, 80.0, 0.0);
    tick(&mut app, 2);
    {
        let sim = &mut app.logic.session.state.sim;
        let slot = |id| sim.world.objects.slot_by_id(id).unwrap();
        let (os, ps) = (slot(o), slot(p));
        sim.contain_add(os, ps);
    }
    let sim = app.logic.sim().unwrap();
    assert_eq!(zh_app::app::contained_flash_targets(sim, o), vec![p]);
    // A container that is not one of those flashes nothing.
    assert!(zh_app::app::contained_flash_targets(sim, p).is_empty());
    app.ui.newly_selected.push(o);
    app.tick(DT).unwrap();
    let flashing = |app: &TestApp, id| {
        app.client
            .drawables()
            .get(id)
            .and_then(|d| d.selection_color())
            .is_some()
    };
    assert!(flashing(&app, o), "the selected overlord flashes");
    assert!(flashing(&app, p), "and so does its portable structure");
}

fn write_frame(rgba: &[u8]) {
    let Ok(path) = std::env::var("ZH_CLIENT_UPDATE_FRAME") else {
        return;
    };
    let (w, h) = (SIZE.0 as usize, SIZE.1 as usize);
    let mut bmp = vec![0u8; 54];
    bmp[0..2].copy_from_slice(b"BM");
    bmp[2..6].copy_from_slice(&((54 + w * h * 3) as u32).to_le_bytes());
    bmp[10..14].copy_from_slice(&54u32.to_le_bytes());
    bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
    bmp[18..22].copy_from_slice(&(w as u32).to_le_bytes());
    bmp[22..26].copy_from_slice(&(h as u32).to_le_bytes());
    bmp[26..28].copy_from_slice(&1u16.to_le_bytes());
    bmp[28..30].copy_from_slice(&24u16.to_le_bytes());
    for y in (0..h).rev() {
        for x in 0..w {
            let p = (y * w + x) * 4;
            bmp.extend_from_slice(&[rgba[p + 2], rgba[p + 1], rgba[p]]);
        }
    }
    std::fs::write(path, bmp).unwrap();
}
