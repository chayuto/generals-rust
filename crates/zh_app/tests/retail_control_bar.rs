//! The control bar of a skirmish, driven by scripted clicks: select the command centre or the
//! construction yard, click a train button and see the unit built; select the dozer or worker,
//! click a build button, click a legal spot and see the structure start; and the buttons follow
//! the player's money. Skips without the retail files. Everything is offscreen: no window opens,
//! the bar's quads are only built.

use zh_app::app::{App, Logic, SessionLogic};
use zh_app::host::AppHost;
use zh_app::input_chain::InputEvent;
use zh_app::retail::Retail;
use zh_app::skirmish::{AiLevel, SkirmishSetup, SlotSetup};
use zh_client_core::control_bar::ControlBarContext;
use zh_client_core::place_xlat::{PendingBuild, PlaceHost};
use zh_common::io::recorder::ReplayReader;
use zh_common::math::Coord3D;
use zh_common::types::ObjectId;
use zh_logic::arena::ThingTemplateId;
use zh_logic::gamelogic::game_logic::ReplayGameRules;
use zh_logic::gamelogic::message_stream::GameMessageType;
use zh_logic::player::build_assistant::LegalBuildCode;
use zh_logic::rules::command_button::GuiCommandType;
use zh_logic::rules::kind_of::KindOfType;
use zh_logic::sim::{SimApi, SimContext};

const REPLAY: &str = "macos_2p_vanilla_map.rep";
const DT: f32 = 1.0 / 30.0;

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

type TestApp = App<SessionLogic<'static>>;

/// The player's objects, as ids.
fn objects_of(sim: &SimContext, player: i32) -> Vec<ObjectId> {
    let w = &sim.world;
    (1..w.next_object_id)
        .map(ObjectId)
        .filter(|&id| {
            w.objects
                .slot_by_id(id)
                .and_then(|s| w.objects.get(s))
                .is_some_and(|rec| {
                    rec.is_effectively_dead() == 0
                        && sim.player_of_team(rec.team_id).map(|p| p.index) == Some(player)
                })
        })
        .collect()
}

fn template_of(sim: &SimContext, id: ObjectId) -> (u32, String) {
    let w = &sim.world;
    let rec = w
        .objects
        .slot_by_id(id)
        .and_then(|s| w.objects.get(s))
        .unwrap();
    let t = rec.thing.get_template(&sim.rules.thing_factory);
    (u32::from(t.get_template_id()), t.get_name().to_owned())
}

fn is_kind(sim: &SimContext, id: ObjectId, kind: KindOfType) -> bool {
    let w = &sim.world;
    let rec = w
        .objects
        .slot_by_id(id)
        .and_then(|s| w.objects.get(s))
        .unwrap();
    rec.thing
        .get_template(&sim.rules.thing_factory)
        .is_kind_of(kind)
        != 0
}

fn position(sim: &SimContext, id: ObjectId) -> Coord3D {
    let w = &sim.world;
    let rec = w
        .objects
        .slot_by_id(id)
        .and_then(|s| w.objects.get(s))
        .unwrap();
    let p = rec.thing.get_position();
    Coord3D::new(p.x, p.y, p.z)
}

/// The pixel that picks an object: the middle of its body.
fn pick_pixel(app: &TestApp, id: ObjectId) -> (i32, i32) {
    let sim = &app.logic.session.state.sim;
    let w = &sim.world;
    let rec = w
        .objects
        .slot_by_id(id)
        .and_then(|s| w.objects.get(s))
        .unwrap();
    let p = rec.thing.get_position();
    let mid = Coord3D::new(
        p.x,
        p.y,
        p.z + rec.geometry.get_max_height_above_position() * 0.5,
    );
    app.view
        .world_to_screen(mid)
        .expect("the object is in view")
}

fn tick(app: &mut TestApp, n: u32) {
    for _ in 0..n {
        app.tick(DT).unwrap();
    }
}

fn click(app: &mut TestApp, x: i32, y: i32) {
    app.input(InputEvent::LeftDown { x, y });
    tick(app, 1);
    app.input(InputEvent::LeftUp { x, y });
    tick(app, 2);
}

/// Looks at the object, clicks it, and says whether it is the selection.
fn select(app: &mut TestApp, id: ObjectId) -> bool {
    let at = position(&app.logic.session.state.sim, id);
    app.view.look_at(at);
    tick(app, 1);
    let (x, y) = pick_pixel(app, id);
    click(app, x, y);
    app.ui.selected == vec![id]
}

/// The slot of a visible, enabled command button of a command, with its thing template.
fn slot_of(app: &TestApp, command: GuiCommandType) -> Option<(usize, u32)> {
    let ui = app.control_bar.as_ref()?;
    let sim = &app.logic.session.state.sim;
    (0..18).find_map(|i| {
        let (shown, enabled) = ui.command_button_state(i)?;
        let bid = ui.bar.slots[i].command?;
        let b = sim.rules.command_store.button(bid)?;
        if !(shown && enabled && b.command == command && !b.object.is_empty()) {
            return None;
        }
        let t = sim.rules.thing_factory.find_template(&b.object)?;
        Some((i, u32::from(t.get_template_id())))
    })
}

fn click_slot(app: &mut TestApp, slot: usize) {
    let (x, y, w, h) = app
        .control_bar
        .as_ref()
        .unwrap()
        .command_button_rect(slot)
        .unwrap();
    click(app, x + w / 2, y + h / 2);
}

fn start() -> Option<TestApp> {
    let Ok(retail) = Retail::open() else {
        eprintln!("skipped: the game is not installed");
        return None;
    };
    let Some(setup) = setup_from_replay(&retail) else {
        eprintln!("skipped: no replay {REPLAY}");
        return None;
    };
    let mut app = retail.start_skirmish(&setup, 1280, 720, false).unwrap();
    // Left selects, right orders: the clicks on the bar and the map are left clicks.
    app.ui.alternate_mouse = true;
    assert!(app.control_bar.is_some(), "the control bar's layout loaded");
    Some(app)
}

#[test]
fn the_bar_trains_a_unit_builds_a_structure_and_follows_the_money() {
    let Some(mut app) = start() else { return };
    let player = app.local_player;
    tick(&mut app, 60);

    // ---- train: the factory is a structure of the player with a unit build button.
    let sim = &app.logic.session.state.sim;
    let factory = objects_of(sim, player)
        .into_iter()
        .find(|&id| {
            is_kind_of_structure(sim, id)
                && sim
                    .world
                    .objects
                    .slot_by_id(id)
                    .and_then(|s| sim.production_module(s))
                    .is_some()
        })
        .expect("the human has a structure that produces");
    let (_, factory_name) = template_of(sim, factory);
    assert!(
        select(&mut app, factory),
        "the click selected {factory_name}"
    );
    tick(&mut app, 3);
    let bar = app.control_bar.as_ref().unwrap();
    assert_eq!(
        bar.bar.context,
        ControlBarContext::Command,
        "{factory_name}"
    );
    let (slot, unit_template) =
        slot_of(&app, GuiCommandType::UnitBuild).expect("an enabled train button");
    let image = app
        .control_bar
        .as_ref()
        .unwrap()
        .command_button_image(slot)
        .map(str::to_owned);
    assert!(image.is_some(), "the train button has an image of its own");
    let owned_before = objects_of(&app.logic.session.state.sim, player)
        .into_iter()
        .filter(|&id| template_of(&app.logic.session.state.sim, id).0 == unit_template)
        .count();
    let money_before = app.control_bar.as_ref().unwrap().readout.money;
    eprintln!("factory {factory_name}, train slot {slot} template {unit_template} image {image:?}, money {money_before}");
    assert!(money_before > 0, "the money readout is the player's");

    click_slot(&mut app, slot);
    assert!(
        app.sent
            .iter()
            .any(|(_, c)| c.msg_type == GameMessageType::MsgQueueUnitCreate as i32),
        "the click made a queue-unit command: {:?}",
        app.ui.messages
    );
    tick(&mut app, 3);
    {
        let sim = &app.logic.session.state.sim;
        let fslot = sim.world.objects.slot_by_id(factory).unwrap();
        let queued = sim.production_module(fslot).unwrap().production_count();
        assert!(queued > 0, "the logic's production queue gained the unit");
    }
    // The queue shows on the bar.
    assert!(app.control_bar.as_ref().unwrap().bar.parents.build_queue);
    // Some frames later the unit exists (and the money was paid).
    let mut built = false;
    for _ in 0..40 {
        tick(&mut app, 30);
        let sim = &app.logic.session.state.sim;
        let now = objects_of(sim, player)
            .into_iter()
            .filter(|&id| template_of(sim, id).0 == unit_template)
            .count();
        if now > owned_before {
            built = true;
            break;
        }
    }
    assert!(built, "the trained unit exists");
    assert!(app.control_bar.as_ref().unwrap().readout.money < money_before);

    // ---- the buttons follow the money.
    assert!(select(&mut app, factory) || app.ui.selected.contains(&factory));
    tick(&mut app, 3);
    let (slot, _) = slot_of(&app, GuiCommandType::UnitBuild).expect("affordable again");
    let team = {
        let sim = &app.logic.session.state.sim;
        sim.world
            .players
            .player(player)
            .unwrap()
            .default_team
            .unwrap()
    };
    let have = app
        .logic
        .session
        .state
        .sim
        .world
        .players
        .player(player)
        .unwrap()
        .money
        .count_money();
    app.logic
        .session
        .state
        .sim
        .withdraw_player_money(team, have);
    tick(&mut app, 3);
    let (shown, enabled) = app
        .control_bar
        .as_ref()
        .unwrap()
        .command_button_state(slot)
        .unwrap();
    assert!(
        shown && !enabled,
        "with no money the train button is disabled"
    );
    app.logic
        .session
        .state
        .sim
        .deposit_player_money(team, 5000, 0);
    tick(&mut app, 3);
    let (shown, enabled) = app
        .control_bar
        .as_ref()
        .unwrap()
        .command_button_state(slot)
        .unwrap();
    assert!(shown && enabled, "with money it is enabled again");

    // ---- build: a dozer or worker, a build button, a legal spot.
    let sim = &app.logic.session.state.sim;
    let builder = objects_of(sim, player)
        .into_iter()
        .find(|&id| is_kind(sim, id, KindOfType::Dozer))
        .expect("the human has a dozer or a worker");
    assert!(select(&mut app, builder), "the click selected the builder");
    tick(&mut app, 3);
    let (slot, template) = slot_of(&app, GuiCommandType::DozerConstruct).expect("a build button");
    click_slot(&mut app, slot);
    let pending = app
        .ui
        .pending_build
        .expect("the build button started a placement");
    assert_eq!(pending.template_id as u32, template);
    assert_eq!(pending.source, builder);
    assert!(
        !app.sent
            .iter()
            .any(|(_, c)| c.msg_type == GameMessageType::MsgDozerConstruct as i32),
        "nothing is sent before the place is chosen"
    );

    // A pixel of the map above the bar where the structure may be placed, found with the
    // placement translator's own host questions.
    let spot = {
        let sim = &app.logic.session.state.sim;
        let mut ui = app.ui.clone();
        let mut view = app.view.clone();
        let mut host = AppHost {
            sim: Some(sim),
            ui: &mut ui,
            view: &mut view,
            time_ms: 0,
            edge_scroll: false,
            base_over_update_fps_ratio: 1.0,
            in_replay: false,
        };
        let build = PendingBuild {
            template_id: pending.template_id,
            is_line_build: false,
        };
        let mut found = None;
        'scan: for y in (120..440).step_by(20) {
            for x in (120..1160).step_by(20) {
                let px = zh_common::math::ICoord2D { x, y };
                let Some(pos) =
                    zh_client_core::select_xlat::SelectionHost::view_screen_to_terrain(&host, px)
                else {
                    continue;
                };
                if host.place_is_location_legal(builder, build, pos, 0.0) == LegalBuildCode::Ok {
                    found = Some((x, y, pos));
                    break 'scan;
                }
            }
        }
        found.expect("a legal place is in view")
    };
    let (sx, sy, target) = spot;
    let before = objects_of(&app.logic.session.state.sim, player).len();
    click(&mut app, sx, sy);
    assert!(
        app.sent
            .iter()
            .any(|(_, c)| c.msg_type == GameMessageType::MsgDozerConstruct as i32),
        "the click on the map made a construct command: {:?}",
        app.ui.messages
    );
    assert!(app.ui.pending_build.is_none(), "the placement is over");

    // The logic starts the structure at that spot.
    let mut started = None;
    for _ in 0..60 {
        tick(&mut app, 30);
        let sim = &app.logic.session.state.sim;
        started = objects_of(sim, player).into_iter().find(|&id| {
            template_of(sim, id).0 == template && {
                let p = position(sim, id);
                (p.x - target.x).abs() < 25.0 && (p.y - target.y).abs() < 25.0
            }
        });
        if started.is_some() {
            break;
        }
    }
    let id = started.expect("a structure of the template started at the chosen spot");
    eprintln!(
        "builder {:?} placed template {template} at {target:?}; structure {:?}",
        template_of(&app.logic.session.state.sim, builder).1,
        template_of(&app.logic.session.state.sim, id).1
    );
    assert!(objects_of(&app.logic.session.state.sim, player).len() > before);
    let _ = id;
}

fn is_kind_of_structure(sim: &SimContext, id: ObjectId) -> bool {
    is_kind(sim, id, KindOfType::Structure)
}

#[allow(dead_code)]
fn unused(_: ThingTemplateId, _: &dyn Logic) {}
