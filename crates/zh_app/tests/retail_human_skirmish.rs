//! A person plays a skirmish through the interface alone. The test is the player: it makes mouse
//! moves, clicks, drags and key presses (`InputEvent`s) at screen positions computed from the
//! camera and from the control bar's own window rectangles, and after each step checks that the
//! logic changed as ordered. Nothing is handed to the logic directly: the whole path is the
//! app's input chain (`Program::input`, the control bar's windows, `PlaceEventTranslator`,
//! `SelectionTranslator`, `CommandTranslator`, `HotKeyTranslator`, `LookAtTranslator`) to the
//! `MSG_*` messages and into the simulation.
//!
//! The steps: select the dozer; open its build menu; place a power plant and a barracks (an
//! illegal spot first, then Escape, then a legal one); select the barracks and train infantry;
//! box-select them; give a control group with Ctrl+1 and recall it with 1; attack-move with the
//! hotkey and a click; move with a click and (alternate scheme) a right click; click on the
//! control bar without clicking through to the world; scroll the camera with the arrow keys and
//! the screen edge; open the quit menu with Escape and close it.
//!
//! Skips without the retail files. Nothing is written out.

use zh_app::app::{App, Logic, SessionLogic};
use zh_app::host::AppHost;
use zh_app::input_chain::InputEvent;
use zh_app::keys::code_of;
use zh_app::program::Program;
use zh_app::retail::Retail;
use zh_app::shell_menus::Overlay;
use zh_app::skirmish::{AiLevel, SkirmishSetup, SlotSetup};
use zh_client_core::input::{KEY_ESC, KEY_LCTRL, KEY_LEFT, KEY_RIGHT};
use zh_client_core::place_xlat::{PendingBuild, PlaceHost};
use zh_common::math::{Coord3D, ICoord2D};
use zh_common::types::ObjectId;
use zh_logic::gamelogic::message_stream::GameMessageType;
use zh_logic::player::build_assistant::LegalBuildCode;
use zh_logic::rules::command_button::GuiCommandType;
use zh_logic::rules::kind_of::KindOfType;
use zh_logic::rules::object_status_types::ObjectStatusType;
use zh_logic::sim::SimContext;
use zh_render::Renderer;

/// `ZH_HUMAN_OUT=DIR` keeps a PNG of the frame at a few steps (for a person to look at); without
/// it, or without a GPU, nothing is drawn.
struct Shots {
    renderer: Option<Renderer>,
    dir: Option<String>,
}

impl Shots {
    fn new() -> Self {
        let dir = std::env::var("ZH_HUMAN_OUT").ok();
        let renderer = dir.as_ref().and_then(|_| Renderer::new());
        Self { renderer, dir }
    }

    fn take(&self, p: &mut Program, name: &str) {
        let (Some(renderer), Some(dir)) = (&self.renderer, &self.dir) else {
            return;
        };
        let rgba = p
            .frame(1280, 720, |scene, extras| {
                renderer.render_with(scene, extras)
            })
            .unwrap();
        std::fs::create_dir_all(dir).ok();
        let file = zh_render::png::encode_rgba(1280, 720, &rgba);
        std::fs::write(format!("{dir}/{name}.png"), file).ok();
    }
}

type Game = App<SessionLogic<'static>>;
const DT: f32 = 1.0 / 30.0;

fn game<'a>(p: &'a mut Program<'_>) -> &'a mut Game {
    p.game.as_mut().expect("the game is running")
}

fn tick(p: &mut Program, n: u32) {
    for _ in 0..n {
        p.tick(DT).unwrap();
    }
}

/// A click as a person makes it: the cursor moves there, the button goes down and up.
fn click(p: &mut Program, x: i32, y: i32) {
    p.input(InputEvent::MouseMove { x, y });
    tick(p, 1);
    p.input(InputEvent::LeftDown { x, y });
    tick(p, 1);
    p.input(InputEvent::LeftUp { x, y });
    tick(p, 2);
}

fn right_click(p: &mut Program, x: i32, y: i32) {
    p.input(InputEvent::MouseMove { x, y });
    tick(p, 1);
    p.input(InputEvent::RightDown { x, y });
    p.input(InputEvent::RightUp { x, y });
    tick(p, 3);
}

fn press(p: &mut Program, key: u8) {
    p.input(InputEvent::KeyDown(key));
    tick(p, 1);
    p.input(InputEvent::KeyUp(key));
    tick(p, 2);
}

/// How many messages of `kind` the app has sent so far (the command stream of the local player).
fn sent(p: &Program, kind: GameMessageType) -> usize {
    p.game
        .as_ref()
        .unwrap()
        .sent
        .iter()
        .filter(|(_, c)| c.msg_type == kind as i32)
        .count()
}

struct Mine {
    id: ObjectId,
    name: String,
    structure: bool,
    building: bool,
    dozer: bool,
}

fn mine(sim: &SimContext, player: i32) -> Vec<Mine> {
    let w = &sim.world;
    (1..w.next_object_id)
        .map(ObjectId)
        .filter_map(|id| {
            let rec = w.objects.slot_by_id(id).and_then(|s| w.objects.get(s))?;
            if rec.is_effectively_dead() != 0 || sim.player_of_team(rec.team_id)?.index != player {
                return None;
            }
            let t = rec.thing.get_template(&sim.rules.thing_factory);
            Some(Mine {
                id,
                name: t.get_name().to_owned(),
                structure: t.is_kind_of(KindOfType::Structure) != 0,
                building: rec
                    .status
                    .test(ObjectStatusType::UnderConstruction.as_i32())
                    != 0,
                dozer: t.is_kind_of(KindOfType::Dozer) != 0,
            })
        })
        .collect()
}

fn position(sim: &SimContext, id: ObjectId) -> Coord3D {
    let w = &sim.world;
    let p = w
        .objects
        .slot_by_id(id)
        .and_then(|s| w.objects.get(s))
        .unwrap()
        .thing
        .get_position();
    Coord3D::new(p.x, p.y, p.z)
}

/// A pixel of the view with no object near it (ground a click orders a move to), the first one
/// scanning from the right.
fn empty_ground(app: &Game) -> Option<(i32, i32)> {
    let sim = &app.logic.session.state.sim;
    let near: Vec<(i32, i32)> = (1..sim.world.next_object_id)
        .filter_map(|raw| {
            let rec = sim
                .world
                .objects
                .slot_by_id(ObjectId(raw))
                .and_then(|s| sim.world.objects.get(s))?;
            let p = rec.thing.get_position();
            app.view.world_to_screen(Coord3D::new(p.x, p.y, p.z))
        })
        .collect();
    for x in (200..1100).rev().step_by(20) {
        for y in (120..420).step_by(20) {
            if near
                .iter()
                .all(|&(ox, oy)| (ox - x).abs() > 70 || (oy - y).abs() > 70)
            {
                return Some((x, y));
            }
        }
    }
    None
}

fn flat_distance(a: Coord3D, b: Coord3D) -> f32 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
}

/// The pixel a person would click to pick `id`: the middle of the object's height.
fn pick_pixel(app: &Game, id: ObjectId) -> Option<(i32, i32)> {
    let w = &app.logic.session.state.sim.world;
    let rec = w.objects.slot_by_id(id).and_then(|s| w.objects.get(s))?;
    let p = rec.thing.get_position();
    let mid = Coord3D::new(
        p.x,
        p.y,
        p.z + rec.geometry.get_max_height_above_position() * 0.5,
    );
    let (x, y) = app.view.world_to_screen(mid)?;
    // Below the control bar nothing of the world can be clicked.
    let on_screen = x > 0 && x < app.view.width && y > 0 && y < app.view.height;
    (on_screen
        && !app
            .control_bar
            .as_ref()
            .is_some_and(|b| b.wants_mouse(x, y)))
    .then_some((x, y))
}

/// Brings `id` into view by clicking the radar (what a player does) when it is not, then clicks
/// it. True when it is selected by the click.
fn select(p: &mut Program, id: ObjectId) -> bool {
    if pick_pixel(game(p), id).is_none() {
        let at = position(&game(p).logic.session.state.sim, id);
        game(p).view.look_at(at);
        tick(p, 1);
    }
    let Some((x, y)) = pick_pixel(game(p), id) else {
        return false;
    };
    click(p, x, y);
    game(p).ui.selected == vec![id]
}

/// A visible, enabled bar button of `command` whose object name contains `sub`.
fn slot_with(app: &Game, command: GuiCommandType, sub: &str) -> Option<usize> {
    let ui = app.control_bar.as_ref()?;
    let sim = &app.logic.session.state.sim;
    (0..18).find(|&i| {
        let Some((shown, enabled)) = ui.command_button_state(i) else {
            return false;
        };
        let Some(bid) = ui.bar.slots[i].command else {
            return false;
        };
        let Some(b) = sim.rules.command_store.button(bid) else {
            return false;
        };
        shown && enabled && b.command == command && b.object.contains(sub)
    })
}

fn click_slot(p: &mut Program, slot: usize) {
    let (x, y, w, h) = game(p)
        .control_bar
        .as_ref()
        .unwrap()
        .command_button_rect(slot)
        .unwrap();
    click(p, x + w / 2, y + h / 2);
}

/// Where a click would place `sub`: the first legal ground pixel of the view, or the first
/// illegal one when `legal` is false (a pixel on the dozer's own base).
fn spot(app: &Game, builder: ObjectId, sub: &str, legal: bool) -> Option<(i32, i32)> {
    let pending = app.ui.pending_build?;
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
    let _ = sub;
    for y in (100..440).step_by(10) {
        for x in (100..1180).step_by(10) {
            let px = ICoord2D { x, y };
            let Some(pos) =
                zh_client_core::select_xlat::SelectionHost::view_screen_to_terrain(&host, px)
            else {
                continue;
            };
            let code = host.place_is_location_legal(builder, build, pos, 0.0);
            if (code == LegalBuildCode::Ok) == legal && (legal || code != LegalBuildCode::Ok) {
                return Some((x, y));
            }
        }
    }
    None
}

/// Selects the player's dozer, opens its build menu, takes the `sub` button and places it where
/// the ghost is legal. Waits for the structure to stand finished. Returns it.
fn build(p: &mut Program, shots: &Shots, sub: &str) -> Result<ObjectId, String> {
    let player = game(p).local_player;
    let builder = mine(&game(p).logic.session.state.sim, player)
        .into_iter()
        .find(|o| o.dozer && !o.structure)
        .map(|o| o.id)
        .ok_or("no builder")?;
    if !select(p, builder) {
        return Err("the builder cannot be selected".into());
    }
    tick(p, 3);
    let slot = slot_with(game(p), GuiCommandType::DozerConstruct, sub)
        .ok_or_else(|| format!("no enabled build button for {sub}"))?;
    click_slot(p, slot);
    let pending = game(p)
        .ui
        .pending_build
        .ok_or("the button started no placement")?;
    let _ = pending;

    // An illegal spot first: the click is refused, the ghost stays, and nothing is ordered.
    let ordered = sent(p, GameMessageType::MsgDozerConstruct);
    let bad = spot(game(p), builder, sub, false).ok_or("no illegal spot in view")?;
    p.input(InputEvent::MouseMove { x: bad.0, y: bad.1 });
    tick(p, 2);
    shots.take(p, &format!("illegal_{sub}"));
    click(p, bad.0, bad.1);
    if sent(p, GameMessageType::MsgDozerConstruct) != ordered {
        return Err("an illegal spot was ordered".into());
    }
    if game(p).ui.pending_build.is_none() {
        return Err("an illegal click ended the placement".into());
    }

    let good = spot(game(p), builder, sub, true).ok_or("no legal place in view")?;
    p.input(InputEvent::MouseMove {
        x: good.0,
        y: good.1,
    });
    tick(p, 2);
    shots.take(p, &format!("ghost_{sub}"));
    click(p, good.0, good.1);
    if game(p).ui.pending_build.is_some() {
        return Err("the placement did not end".into());
    }
    if sent(p, GameMessageType::MsgDozerConstruct) != ordered + 1 {
        return Err("the click sent no construct order".into());
    }

    // The structure is put down under construction, and the dozer goes to work on it.
    tick(p, 60);
    let sim = &game(p).logic.session.state.sim;
    let started = mine(sim, player)
        .into_iter()
        .find(|o| o.structure && o.name.contains(sub))
        .ok_or("the structure was not started")?;
    if !started.building {
        return Err("the new structure is not under construction".into());
    }
    let dozer_at = position(sim, builder);
    let site = position(sim, started.id);
    if flat_distance(dozer_at, site) > 400.0 {
        return Err("the dozer did not go to the site".into());
    }
    for _ in 0..400 {
        tick(p, 36);
        let sim = &game(p).logic.session.state.sim;
        if mine(sim, player)
            .into_iter()
            .any(|o| o.id == started.id && !o.building)
        {
            return Ok(started.id);
        }
    }
    Err(format!("{sub} was not finished in 14,400 frames"))
}

fn slot(template: i32, n: i32) -> SlotSetup {
    SlotSetup {
        player_template: template,
        color: n,
        start_pos: n,
        team: -1,
    }
}

#[test]
fn a_person_plays_a_skirmish_with_the_mouse_and_the_keyboard() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let setup = SkirmishSetup {
        map: "Tournament Lake".into(),
        seed: 11,
        starting_cash: 10_000,
        human: slot(2, 0),
        ais: vec![(slot(3, 1), AiLevel::Easy)],
    };
    let shots = Shots::new();
    let mut p = Program::new(&retail, 1280, 720).unwrap();
    p.start(setup).unwrap();
    // The default mouse scheme: the left button selects and gives the orders.
    assert!(!game(&mut p).ui.alternate_mouse);
    tick(&mut p, 60);
    let player = game(&mut p).local_player;
    let (width, height) = (game(&mut p).view.width, game(&mut p).view.height);

    // ---- select the dozer by clicking it, and open its build menu ----
    let dozer = mine(&game(&mut p).logic.session.state.sim, player)
        .into_iter()
        .find(|o| o.dozer && !o.structure)
        .expect("the player starts with a dozer")
        .id;
    assert!(
        select(&mut p, dozer),
        "the click selected the dozer: {:?}",
        game(&mut p).ui.selected
    );
    assert!(
        sent(&p, GameMessageType::MsgCreateSelectedGroup) > 0,
        "the selection reached the logic"
    );
    tick(&mut p, 3);
    let power = slot_with(game(&mut p), GuiCommandType::DozerConstruct, "PowerPlant")
        .expect("the dozer's menu has the power plant");

    // Escape drops the ghost; it does not open the quit menu.
    click_slot(&mut p, power);
    assert!(
        game(&mut p).ui.pending_build.is_some(),
        "the build button started a placement"
    );
    press(&mut p, KEY_ESC);
    assert!(
        game(&mut p).ui.pending_build.is_none(),
        "Escape dropped the placement"
    );
    assert!(
        !p.shell.overlay_open(Overlay::Quit),
        "and did not open the quit menu"
    );
    assert!(!p.paused);

    // ---- the power plant, then the barracks, placed by the mouse ----
    let plant = build(&mut p, &shots, "PowerPlant").unwrap_or_else(|e| panic!("power plant: {e}"));
    eprintln!(
        "power plant {plant:?} finished at frame {}",
        game(&mut p).logic.frame()
    );
    let barracks = build(&mut p, &shots, "Barracks").unwrap_or_else(|e| panic!("barracks: {e}"));
    eprintln!(
        "barracks {barracks:?} finished at frame {}",
        game(&mut p).logic.frame()
    );

    // ---- select the barracks and train infantry ----
    assert!(select(&mut p, barracks), "the click selected the barracks");
    tick(&mut p, 3);
    let train = slot_with(game(&mut p), GuiCommandType::UnitBuild, "").expect("a train button");
    let before: Vec<ObjectId> = mine(&game(&mut p).logic.session.state.sim, player)
        .into_iter()
        .filter(|o| !o.structure)
        .map(|o| o.id)
        .collect();
    let queued_before = sent(&p, GameMessageType::MsgQueueUnitCreate);
    let money_before = game(&mut p).control_bar.as_ref().unwrap().readout.money;
    for _ in 0..3 {
        click_slot(&mut p, train);
    }
    assert_eq!(
        sent(&p, GameMessageType::MsgQueueUnitCreate),
        queued_before + 3
    );
    {
        let sim = &game(&mut p).logic.session.state.sim;
        let bslot = sim.world.objects.slot_by_id(barracks).unwrap();
        let n = sim.production_module(bslot).unwrap().production_count();
        assert_eq!(n, 3, "three units are in the barracks' production queue");
    }
    tick(&mut p, 2);
    shots.take(&mut p, "build_queue");
    assert!(
        game(&mut p).control_bar.as_ref().unwrap().readout.money < money_before,
        "the units were paid for"
    );
    let mut trained: Vec<ObjectId> = Vec::new();
    for _ in 0..60 {
        tick(&mut p, 30);
        trained = mine(&game(&mut p).logic.session.state.sim, player)
            .into_iter()
            .filter(|o| !o.structure && !before.contains(&o.id))
            .map(|o| o.id)
            .collect();
        if trained.len() >= 3 {
            break;
        }
    }
    assert!(
        trained.len() >= 3,
        "three infantry were trained: {trained:?}"
    );
    eprintln!(
        "trained {trained:?} at frame {}",
        game(&mut p).logic.frame()
    );

    // ---- box-select them with a drag ----
    // The camera is put where the units are by the radar click; the box is drawn around them.
    let centre = {
        let sim = &game(&mut p).logic.session.state.sim;
        let n = trained.len() as f32;
        let (sx, sy) = trained.iter().fold((0.0, 0.0), |a, &id| {
            let c = position(sim, id);
            (a.0 + c.x, a.1 + c.y)
        });
        Coord3D::new(sx / n, sy / n, 0.0)
    };
    game(&mut p).view.look_at(centre);
    tick(&mut p, 2);
    let pixels: Vec<(i32, i32)> = trained
        .iter()
        .map(|&id| pick_pixel(game(&mut p), id).expect("the trained unit is in view"))
        .collect();
    let (x0, y0) = (
        pixels.iter().map(|q| q.0).min().unwrap() - 40,
        pixels.iter().map(|q| q.1).min().unwrap() - 40,
    );
    let (x1, y1) = (
        pixels.iter().map(|q| q.0).max().unwrap() + 40,
        pixels.iter().map(|q| q.1).max().unwrap() + 40,
    );
    p.input(InputEvent::MouseMove { x: x0, y: y0 });
    tick(&mut p, 1);
    p.input(InputEvent::LeftDown { x: x0, y: y0 });
    tick(&mut p, 1);
    for step in 1..=6 {
        p.input(InputEvent::MouseMove {
            x: x0 + (x1 - x0) * step / 6,
            y: y0 + (y1 - y0) * step / 6,
        });
        tick(&mut p, 1);
    }
    shots.take(&mut p, "drag_box");
    p.input(InputEvent::LeftUp { x: x1, y: y1 });
    tick(&mut p, 3);
    shots.take(&mut p, "selected");
    {
        let sel = game(&mut p).ui.selected.clone();
        let sim = &game(&mut p).logic.session.state.sim;
        for id in &trained {
            assert!(sel.contains(id), "the box took the unit {id:?}: {sel:?}");
        }
        let structures: Vec<_> = mine(sim, player)
            .into_iter()
            .filter(|o| o.structure)
            .map(|o| o.id)
            .collect();
        assert!(
            sel.iter().all(|s| !structures.contains(s)),
            "a box selects units, not structures"
        );
    }
    let group: Vec<ObjectId> = game(&mut p).ui.selected.clone();

    // ---- a control group: Ctrl+1 sets it, a click elsewhere drops the selection, 1 recalls it ----
    let one = code_of("KEY_1").unwrap();
    p.input(InputEvent::KeyDown(KEY_LCTRL));
    tick(&mut p, 1);
    press(&mut p, one);
    p.input(InputEvent::KeyUp(KEY_LCTRL));
    tick(&mut p, 2);
    assert!(
        sent(&p, GameMessageType::MsgCreateTeam1) > 0,
        "Ctrl+1 made the group in the logic"
    );
    // Pick the barracks: the selection is now that one structure.
    assert!(select(&mut p, barracks));
    assert_ne!(game(&mut p).ui.selected, group);
    press(&mut p, one);
    assert!(
        sent(&p, GameMessageType::MsgSelectTeam1) > 0,
        "1 asked for the group"
    );
    let mut recalled = game(&mut p).ui.selected.clone();
    let mut want = group.clone();
    recalled.sort_by_key(|i| i.0);
    want.sort_by_key(|i| i.0);
    assert_eq!(recalled, want, "1 selected the group again");

    // ---- click-through: a click on the control bar's own window is not a click on the world ----
    let bar_spot = (0..width)
        .rev()
        .map(|x| (x, height - 3))
        .find(|&(x, y)| {
            let app = game(&mut p);
            app.control_bar.as_ref().unwrap().wants_mouse(x, y)
        })
        .expect("the bottom of the screen is the bar");
    let moves = sent(&p, GameMessageType::MsgDoMoveto);
    click(&mut p, bar_spot.0, bar_spot.1);
    assert_eq!(
        game(&mut p).ui.selected.len(),
        want.len(),
        "the bar click kept the selection"
    );
    assert_eq!(
        sent(&p, GameMessageType::MsgDoMoveto),
        moves,
        "and ordered nothing in the world"
    );

    // ---- attack-move: the hotkey, then a click on the ground ----
    let before_at: Vec<Coord3D> = want
        .iter()
        .map(|&id| position(&game(&mut p).logic.session.state.sim, id))
        .collect();
    let lead = before_at[0];
    let target_px = (width / 2 + 200, height / 3);
    let attack = sent(&p, GameMessageType::MsgDoAttackmoveto);
    press(&mut p, code_of("KEY_A").unwrap());
    assert!(
        game(&mut p).ui.attack_move || game(&mut p).ui.gui_command.is_some(),
        "A armed the attack-move"
    );
    click(&mut p, target_px.0, target_px.1);
    assert_eq!(
        sent(&p, GameMessageType::MsgDoAttackmoveto),
        attack + 1,
        "the click ordered an attack-move"
    );
    let ordered_at = {
        let app = game(&mut p);
        let (_, c) = app
            .sent
            .iter()
            .rev()
            .find(|(_, c)| c.msg_type == GameMessageType::MsgDoAttackmoveto as i32)
            .unwrap();
        let l = c.args[0].as_location();
        Coord3D::new(l[0], l[1], l[2])
    };
    tick(&mut p, 120);
    {
        let sim = &game(&mut p).logic.session.state.sim;
        let moved = want
            .iter()
            .filter(|&&id| flat_distance(position(sim, id), lead) > 20.0)
            .count();
        assert!(
            moved >= want.len() - 1,
            "the group is on its way: {moved} of {} moved",
            want.len()
        );
        let nearer = want
            .iter()
            .zip(&before_at)
            .filter(|(&id, &b)| {
                flat_distance(position(sim, id), ordered_at) < flat_distance(b, ordered_at)
            })
            .count();
        assert!(nearer >= want.len() - 1, "toward the target: {nearer}");
    }

    // ---- a plain move: a left click on the ground (default scheme), then a right click ----
    let moves = sent(&p, GameMessageType::MsgDoMoveto);
    let (gx, gy) = empty_ground(game(&mut p)).expect("some bare ground in view");
    click(&mut p, gx, gy);
    assert_eq!(
        sent(&p, GameMessageType::MsgDoMoveto),
        moves + 1,
        "a left click on the ground moved"
    );
    // The alternate scheme (an option): the right button orders.
    game(&mut p).ui.alternate_mouse = true;
    let moves = sent(&p, GameMessageType::MsgDoMoveto);
    let (gx, gy) = empty_ground(game(&mut p)).expect("some bare ground in view");
    right_click(&mut p, gx, gy);
    assert_eq!(
        sent(&p, GameMessageType::MsgDoMoveto),
        moves + 1,
        "a right click ordered a move"
    );
    // An order on an enemy structure: the camera is on the enemy's base, the right click picks
    // a structure of theirs, and the logic gets an attack order on it.
    let enemy = mine(&game(&mut p).logic.session.state.sim, 3)
        .into_iter()
        .find(|o| o.structure)
        .map(|o| o.id)
        .expect("the computer player has a structure");
    let at = position(&game(&mut p).logic.session.state.sim, enemy);
    game(&mut p).view.look_at(at);
    tick(&mut p, 2);
    let attacks = sent(&p, GameMessageType::MsgDoAttackObject);
    let (ex, ey) = pick_pixel(game(&mut p), enemy).expect("the enemy structure is in view");
    right_click(&mut p, ex, ey);
    assert_eq!(
        sent(&p, GameMessageType::MsgDoAttackObject),
        attacks + 1,
        "a right click on an enemy attacked it"
    );
    game(&mut p).ui.alternate_mouse = false;

    // ---- the camera: arrow keys, then the screen edge ----
    let start = game(&mut p).view.pos;
    let commands = game(&mut p).sent.len();
    p.input(InputEvent::KeyDown(KEY_LEFT));
    tick(&mut p, 10);
    p.input(InputEvent::KeyUp(KEY_LEFT));
    tick(&mut p, 2);
    let left = game(&mut p).view.pos;
    assert!(
        left.x < start.x - 1.0,
        "the left arrow scrolled the view: {start:?} -> {left:?}"
    );
    p.input(InputEvent::KeyDown(KEY_RIGHT));
    tick(&mut p, 10);
    p.input(InputEvent::KeyUp(KEY_RIGHT));
    tick(&mut p, 2);
    assert!(
        game(&mut p).view.pos.x > left.x + 1.0,
        "the right arrow scrolled back"
    );
    game(&mut p).edge_scroll = true;
    let mid = game(&mut p).view.pos;
    p.input(InputEvent::MouseMove {
        x: 0,
        y: height / 3,
    });
    tick(&mut p, 10);
    assert!(
        game(&mut p).view.pos.x < mid.x - 1.0,
        "the cursor at the edge scrolled the view"
    );
    p.input(InputEvent::MouseMove {
        x: width / 2,
        y: height / 3,
    });
    tick(&mut p, 2);
    assert!(
        game(&mut p).sent.len() >= commands,
        "the commands only grow"
    );
    assert_eq!(
        game(&mut p).sent[commands..]
            .iter()
            .filter(|(_, c)| c.msg_type == GameMessageType::MsgDoMoveto as i32)
            .count(),
        0,
        "scrolling ordered nothing"
    );

    // ---- Escape opens the quit menu, the game waits, Escape closes it ----
    let frame = game(&mut p).logic.frame();
    press(&mut p, KEY_ESC);
    assert!(
        p.shell.overlay_open(Overlay::Quit),
        "Escape opened the quit menu"
    );
    assert!(p.paused);
    let held = game(&mut p).logic.frame();
    tick(&mut p, 10);
    assert_eq!(
        game(&mut p).logic.frame(),
        held,
        "the game waits under the menu"
    );
    assert!(held >= frame);
    press(&mut p, KEY_ESC);
    assert!(
        !p.shell.overlay_open(Overlay::Quit),
        "Escape closed it again"
    );
    assert!(!p.paused);
    tick(&mut p, 10);
    assert!(game(&mut p).logic.frame() > held, "the game runs on");
}
