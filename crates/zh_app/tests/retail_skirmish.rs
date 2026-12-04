//! A skirmish game with no replay, driven by scripted input: select a unit, order it to move, and
//! see the unit move in the logic. Skips without the retail files. The setup (map and factions)
//! is taken from a corpus replay's game info so it is one the port plays.

use zh_app::input_chain::InputEvent;
use zh_app::retail::Retail;
use zh_app::skirmish::{AiLevel, SkirmishSetup, SlotSetup};
use zh_common::io::recorder::ReplayReader;
use zh_common::math::Coord3D;
use zh_common::types::ObjectId;
use zh_logic::gamelogic::game_logic::ReplayGameRules;
use zh_logic::gamelogic::message_stream::GameMessageType;
use zh_app::app::Logic;
use zh_logic::sim::SimContext;

const REPLAY: &str = "macos_2p_vanilla_map.rep";

/// A setup of the replay's map and its first two players: the first as the human, the second as an
/// easy AI.
fn setup_from_replay(retail: &Retail) -> Option<SkirmishSetup> {
    let bytes = retail.replay_bytes(REPLAY).ok()?;
    let loader = retail.loader();
    let rules = ReplayGameRules::new(&loader);
    let reader = ReplayReader::open(&bytes, &rules).ok()?;
    let o = &reader.options;
    let portable = String::from_utf8_lossy(&o.map).replace('\\', "/");
    let name = portable.rsplit('/').next()?.trim_end_matches(".map").to_owned();
    let slots: Vec<_> = o.slots.iter().filter(|s| s.is_human() || s.is_ai()).collect();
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

/// The first object of `player` that can move and is not a structure.
fn mobile_unit(sim: &SimContext, player: i32) -> Option<(ObjectId, Coord3D)> {
    let w = &sim.world;
    (1..w.next_object_id).find_map(|raw| {
        let id = ObjectId(raw);
        let rec = w.objects.slot_by_id(id).and_then(|s| w.objects.get(s))?;
        let owner = sim.player_of_team(rec.team_id)?;
        (owner.index == player && rec.physics.is_some() && rec.is_effectively_dead() == 0).then(
            || {
                let p = rec.thing.get_position();
                (id, Coord3D::new(p.x, p.y, p.z))
            },
        )
    })
}

fn position(sim: &SimContext, id: ObjectId) -> Coord3D {
    let w = &sim.world;
    let rec = w
        .objects
        .slot_by_id(id)
        .and_then(|s| w.objects.get(s))
        .expect("the unit is alive");
    let p = rec.thing.get_position();
    Coord3D::new(p.x, p.y, p.z)
}

fn distance(a: Coord3D, b: Coord3D) -> f32 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
}

#[test]
fn a_selected_unit_given_a_move_order_moves_in_the_logic() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let Some(setup) = setup_from_replay(&retail) else {
        zh_common::retail_skip!("no replay {REPLAY}");
        return;
    };
    let mut app = retail.start_skirmish(&setup, 1280, 720, false).unwrap();
    assert!(!app.logic.is_replay());
    // Orders are given with the right button (the alternate scheme: left selects, right orders).
    app.ui.alternate_mouse = true;
    let player = app.local_player;
    assert_ne!(player, 0, "the human slot is the local player");

    // Let the game start its units, then find one that moves.
    let mut unit = None;
    for _ in 0..300 {
        app.tick(1.0 / 30.0).unwrap();
        unit = mobile_unit(&app.logic.session.state.sim, player);
        if unit.is_some() {
            break;
        }
    }
    let (id, start) = unit.expect("the human player has a unit that can move");
    assert_eq!(app.logic.session.frame() > 0, true);

    // Look at the unit, and click on it.
    app.view.look_at(start);
    let (cx, cy) = (app.view.width / 2, app.view.height / 2);
    let (ux, uy) = app.view.world_to_screen(start).unwrap();
    assert!((ux - cx).abs() < 80 && (uy - cy).abs() < 80, "{ux},{uy}");
    app.input(InputEvent::LeftDown { x: ux, y: uy });
    app.input(InputEvent::LeftUp { x: ux, y: uy });
    app.tick(1.0 / 30.0).unwrap();
    app.tick(1.0 / 30.0).unwrap();
    assert_eq!(app.ui.selected, vec![id], "the click selected the unit");
    assert!(
        app.sent
            .iter()
            .any(|(_, c)| c.msg_type == GameMessageType::MsgCreateSelectedGroup as i32),
        "the selection went to the logic as a group"
    );

    // Right click on the ground to the right of it.
    let before = position(&app.logic.session.state.sim, id);
    let (tx, ty) = (ux + 140, uy + 40);
    app.input(InputEvent::RightDown { x: tx, y: ty });
    app.input(InputEvent::RightUp { x: tx, y: ty });
    app.tick(1.0 / 30.0).unwrap();
    app.tick(1.0 / 30.0).unwrap();
    let order = app
        .sent
        .iter()
        .find(|(_, c)| c.msg_type == GameMessageType::MsgDoMoveto as i32)
        .map(|(_, c)| c.clone())
        .expect("the right click made a move order");
    assert_eq!(order.player_index, player);
    let l = order.args[0].as_location();
    let target = Coord3D::new(l[0], l[1], l[2]);
    assert!(distance(target, before) > 20.0, "the target is away from the unit");

    // The logic carries it out: the unit moves toward the target.
    app.run_logic_frames(120, 1.0 / 30.0, 1000).unwrap();
    let after = position(&app.logic.session.state.sim, id);
    let moved = distance(before, after);
    assert!(moved > 5.0, "the unit moved {moved} units");
    assert!(
        distance(after, target) < distance(before, target),
        "it moved toward the target: {before:?} -> {after:?}, target {target:?}"
    );
    eprintln!("unit {} moved {moved:.0} units toward the target in 120 frames", id.0);
}

/// Selecting a unit by a scripted click draws its health bar over it: two frames of the same
/// state, one with the selection and one without, differ near the unit and nowhere else. (The
/// reference draws no circle under selected units in Zero Hour, only the health bar.) The pixels
/// stay in memory: retail content is never written out.
#[test]
fn a_selected_unit_shows_its_health_bar_in_the_frame() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let Some(renderer) = zh_render::Renderer::new() else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    let Some(setup) = setup_from_replay(&retail) else {
        zh_common::retail_skip!("no replay {REPLAY}");
        return;
    };
    const SIZE: (u32, u32) = (640, 360);
    let mut app = retail
        .start_skirmish(&setup, SIZE.0 as i32, SIZE.1 as i32, true)
        .unwrap();
    app.ui.alternate_mouse = true;
    let player = app.local_player;
    assert_eq!(app.shroud_player, Some(player), "a skirmish shows the human's view");
    let mut unit = None;
    for _ in 0..300 {
        app.tick(1.0 / 30.0).unwrap();
        unit = mobile_unit(&app.logic.session.state.sim, player);
        if unit.is_some() {
            break;
        }
    }
    let (id, at) = unit.expect("the human player has a unit that can move");
    app.view.look_at(at);
    let (ux, uy) = app.view.world_to_screen(at).unwrap();
    app.input(InputEvent::LeftDown { x: ux, y: uy });
    app.input(InputEvent::LeftUp { x: ux, y: uy });
    app.tick(1.0 / 30.0).unwrap();
    app.tick(1.0 / 30.0).unwrap();
    assert_eq!(app.ui.selected, vec![id], "the click selected the unit");

    let selected = zh_app::render::draw(&mut app, &renderer, SIZE.0, SIZE.1).unwrap();
    app.ui.selected.clear();
    app.ui.hovered = None;
    let plain = zh_app::render::draw(&mut app, &renderer, SIZE.0, SIZE.1).unwrap();
    let mut inside = 0;
    let mut outside = 0;
    for (i, (a, b)) in selected.chunks_exact(4).zip(plain.chunks_exact(4)).enumerate() {
        if a == b {
            continue;
        }
        let (x, y) = ((i as u32 % SIZE.0) as i32, (i as u32 / SIZE.0) as i32);
        // The bar is over the unit's top: within its width and a little above the click.
        if (x - ux).abs() < 100 && y < uy + 10 && y > uy - 120 {
            inside += 1;
        } else {
            outside += 1;
        }
    }
    assert!(inside >= 20, "the health bar shows near the unit: {inside} pixels");
    assert_eq!(outside, 0, "nothing else changed");
}
