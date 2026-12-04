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
use zh_app::selection_ui::placement_ghosts;
use zh_client_core::placement_ghost::Ghost;
use zh_app::shell_menus::Overlay;
use zh_app::skirmish::{AiLevel, SkirmishSetup, SlotSetup};
use zh_client_core::input::{KEY_ESC, KEY_LALT, KEY_LCTRL, KEY_LEFT, KEY_RIGHT};
use zh_client_core::place_xlat::{PendingBuild, PlaceHost};
use zh_common::math::{Coord3D, ICoord2D};
use zh_common::types::ObjectId;
use zh_logic::gamelogic::message_stream::GameMessageType;
use zh_logic::player::build_assistant::LegalBuildCode;
use zh_logic::rules::command_button::GuiCommandType;
use zh_logic::rules::kind_of::KindOfType;
use zh_logic::rules::object_status_types::ObjectStatusType;
use zh_logic::sim::{SimApi, SimContext, SimView};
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

/// The place icons the frame would draw now (`InGameUI::m_placeIcon`).
fn ghosts(p: &mut Program) -> Vec<Ghost> {
    let app = game(p);
    let sim = &app.logic.session.state.sim;
    placement_ghosts(sim, &app.ui, &app.view, app.input.mouse.position())
}

/// What `ProductionExitInterface::getRallyPoint` holds for `id`.
fn rally_of(sim: &SimContext, id: ObjectId) -> Option<Coord3D> {
    let w = &sim.world;
    let rec = w.objects.slot_by_id(id).and_then(|s| w.objects.get(s))?;
    let module = rec.exit_slot.or(rec.contain_slot)?;
    w.modules
        .payload(module)?
        .as_exit()?
        .get_rally_point()
        .copied()
}

fn health_of(sim: &SimContext, id: ObjectId) -> f32 {
    let slot = sim.world.objects.slot_by_id(id).unwrap();
    sim.object_health(slot)
}

fn money_of(sim: &SimContext, player: i32) -> u32 {
    sim.world.players.player(player).unwrap().money.count_money()
}

/// The `ScienceType` a purchase button names first.
fn button_science(app: &Game, button: usize) -> Option<i32> {
    let bar = app.control_bar.as_ref()?;
    let sim = &app.logic.session.state.sim;
    let name = &sim.rules.command_store.button(button)?.name;
    let first = bar.art().sciences(name).first()?;
    sim.rules.name_keys.lookup_key(first).map(|k| k.0 as i32)
}

/// The sciences the shortcut command set of the player's template needs for its powers.
fn shortcut_sciences(app: &Game) -> Vec<i32> {
    let sim = &app.logic.session.state.sim;
    let p = sim.world.players.player(app.local_player).unwrap();
    let name = sim.rules.name_keys.key_to_name(p.template_name_key.unwrap());
    let t = app
        .control_bar
        .as_ref()
        .unwrap()
        .art()
        .template(name)
        .unwrap()
        .clone();
    let mut out = Vec::new();
    if let Some(set) = sim.rules.command_store.find_command_set(&t.shortcut_set) {
        for &b in set.buttons.iter().flatten() {
            let Some(b) = sim.rules.command_store.button(b) else {
                continue;
            };
            if let Some(tmpl) = b.special_power_id.and_then(|id| {
                sim.rules
                    .special_power_store
                    .find_special_power_template_by_id(id)
            }) {
                out.push(tmpl.required_science());
            }
        }
    }
    out
}

/// A pixel of the view whose ground a man on foot can walk to from `from` (a rally point is
/// refused on a cliff, in water or behind a wall of them).
fn walkable_ground(app: &Game, from: Coord3D) -> Option<(i32, i32)> {
    let sim = &app.logic.session.state.sim;
    let finder = sim.world.pathfinder.as_ref()?;
    let surfaces = sim
        .rules
        .locomotor_store
        .find_by_name("BasicHumanLocomotor")?
        .surfaces;
    for y in (150..420).step_by(20) {
        for x in (200..1100).step_by(20) {
            let at = app.view.screen_to_ground(x, y, app.view.pos.z)?;
            let to = Coord3D::new(at.x, at.y, at.z);
            if flat_distance(from, to) > 60.0
                && finder.quick_path_exists(sim.terrain.as_ref(), surfaces, &from, &to)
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
            // A legal spot stays legal when the angle is dragged (a turn of about 40 degrees).
            let turned = host.place_is_location_legal(builder, build, pos, 0.7);
            let ok = code == LegalBuildCode::Ok && turned == LegalBuildCode::Ok;
            if ok == legal && (legal || code != LegalBuildCode::Ok) {
                return Some((x, y));
            }
        }
    }
    None
}

/// Selects the player's dozer, opens its build menu, takes the `sub` button and places it where
/// the ghost is legal. Waits for the structure to stand finished. Returns it.
fn build(p: &mut Program, shots: &Shots, sub: &str, rotate: bool) -> Result<ObjectId, String> {
    build_to(p, shots, sub, rotate, true)
}

/// [`build`], optionally stopping once the structure stands under construction with the dozer
/// at it.
fn build_to(
    p: &mut Program,
    shots: &Shots,
    sub: &str,
    rotate: bool,
    finish: bool,
) -> Result<ObjectId, String> {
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
    // The ghost is the building itself at the cursor, red where it may not stand.
    let at = ghosts(p);
    if at.len() != 1 || !at[0].illegal {
        return Err(format!("the ghost at an illegal spot is not red: {at:?}"));
    }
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
    let at = ghosts(p);
    if at.len() != 1 || at[0].illegal {
        return Err(format!("the ghost at a legal spot is red: {at:?}"));
    }
    let first_angle = at[0].angle;
    shots.take(p, &format!("ghost_{sub}"));
    // The angle is dragged: the button goes down at the spot and the mouse moves away from it.
    // The ghost stays at the anchor and turns toward the mouse.
    let turned = if rotate {
        p.input(InputEvent::LeftDown {
            x: good.0,
            y: good.1,
        });
        tick(p, 1);
        for step in 1..=4 {
            p.input(InputEvent::MouseMove {
                x: good.0 + 12 * step,
                y: good.1 - 4 * step,
            });
            tick(p, 1);
        }
        let g = ghosts(p);
        if g.len() != 1 || (g[0].angle - first_angle).abs() < 0.1 {
            return Err(format!("the drag did not turn the ghost: {g:?}"));
        }
        if flat_distance(g[0].position, at[0].position) > 0.5 {
            return Err("the ghost left the anchor".into());
        }
        if g[0].illegal {
            return Err(format!("the turned ghost is not legal: {g:?}"));
        }
        shots.take(p, &format!("turned_{sub}"));
        p.input(InputEvent::LeftUp {
            x: good.0 + 48,
            y: good.1 - 16,
        });
        tick(p, 3);
        Some(g[0].angle)
    } else {
        click(p, good.0, good.1);
        None
    };
    if game(p).ui.pending_build.is_some() {
        return Err("the placement did not end".into());
    }
    if sent(p, GameMessageType::MsgDozerConstruct) != ordered + 1 {
        return Err("the click sent no construct order".into());
    }
    if let Some(angle) = turned {
        let app = game(p);
        let (_, c) = app
            .sent
            .iter()
            .rev()
            .find(|(_, c)| c.msg_type == GameMessageType::MsgDozerConstruct as i32)
            .unwrap();
        if (c.args[2].as_real() - angle).abs() > 0.01 {
            return Err(format!("the order's angle is not the drag's: {angle}"));
        }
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
    if !finish {
        return Ok(started.id);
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
    let plant = build(&mut p, &shots, "PowerPlant", true).unwrap_or_else(|e| panic!("power plant: {e}"));
    eprintln!(
        "power plant {plant:?} finished at frame {}",
        game(&mut p).logic.frame()
    );
    let barracks = build(&mut p, &shots, "Barracks", false).unwrap_or_else(|e| panic!("barracks: {e}"));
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

    // ---- a rally point: the button, then a click on the ground ----
    assert!(select(&mut p, barracks), "the barracks is picked again");
    tick(&mut p, 3);
    assert_eq!(rally_of(&game(&mut p).logic.session.state.sim, barracks), None);
    let rally = slot_with(game(&mut p), GuiCommandType::SetRallyPoint, "")
        .expect("the barracks has a rally point button");
    click_slot(&mut p, rally);
    assert!(
        game(&mut p).ui.gui_command.is_some(),
        "the rally button waits for a point"
    );
    let sets = sent(&p, GameMessageType::MsgSetRallyPoint);
    let (gx, gy) = {
        let from = position(&game(&mut p).logic.session.state.sim, barracks);
        walkable_ground(game(&mut p), from).expect("ground a man can walk to")
    };
    click(&mut p, gx, gy);
    assert_eq!(
        sent(&p, GameMessageType::MsgSetRallyPoint),
        sets + 1,
        "the click set the rally point"
    );
    tick(&mut p, 3);
    let rally_at = rally_of(&game(&mut p).logic.session.state.sim, barracks)
        .expect("the barracks' exit holds the rally point");
    let ordered = {
        let (_, c) = game(&mut p)
            .sent
            .iter()
            .rev()
            .find(|(_, c)| c.msg_type == GameMessageType::MsgSetRallyPoint as i32)
            .unwrap();
        let l = c.args[1].as_location();
        Coord3D::new(l[0], l[1], l[2])
    };
    assert!(
        flat_distance(rally_at, ordered) < 1.0,
        "{rally_at:?} {ordered:?}"
    );
    assert!(game(&mut p).ui.gui_command.is_none(), "the mode ended");
    // A unit made now walks to the rally point.
    let made_before = mine(&game(&mut p).logic.session.state.sim, player).len();
    let train = slot_with(game(&mut p), GuiCommandType::UnitBuild, "").expect("a train button");
    click_slot(&mut p, train);
    let mut walker = None;
    for _ in 0..40 {
        tick(&mut p, 30);
        let sim = &game(&mut p).logic.session.state.sim;
        let all = mine(sim, player);
        if all.len() > made_before {
            walker = all.last().map(|o| o.id);
            break;
        }
    }
    let walker = walker.expect("the barracks made another unit");
    let born = position(&game(&mut p).logic.session.state.sim, walker);
    tick(&mut p, 600);
    let now = position(&game(&mut p).logic.session.state.sim, walker);
    assert!(
        flat_distance(now, rally_at) < 120.0,
        "the new unit went to the rally point: born {born:?}, now {now:?}, rally {rally_at:?}"
    );

    // ---- researching an upgrade at the barracks ----
    assert!(select(&mut p, barracks));
    tick(&mut p, 3);
    let upgrade = slot_with(game(&mut p), GuiCommandType::PlayerUpgrade, "")
        .or_else(|| slot_with(game(&mut p), GuiCommandType::ObjectUpgrade, ""))
        .expect("the barracks offers an upgrade");
    let queued = sent(&p, GameMessageType::MsgQueueUpgrade);
    let money = money_of(&game(&mut p).logic.session.state.sim, player);
    let done_before = game(&mut p)
        .logic
        .session
        .state
        .sim
        .world
        .players
        .player(player)
        .unwrap()
        .upgrades_completed
        .clone();
    click_slot(&mut p, upgrade);
    tick(&mut p, 3);
    assert_eq!(sent(&p, GameMessageType::MsgQueueUpgrade), queued + 1);
    {
        let sim = &game(&mut p).logic.session.state.sim;
        assert!(money_of(sim, player) < money, "the upgrade was paid for");
        let bslot = sim.world.objects.slot_by_id(barracks).unwrap();
        assert!(
            sim.production_module(bslot).unwrap().production_count() >= 1,
            "the upgrade is in the production queue"
        );
    }
    let completed = |p: &mut Program| {
        game(p)
            .logic
            .session
            .state
            .sim
            .world
            .players
            .player(player)
            .unwrap()
            .upgrades_completed
            .clone()
    };
    for _ in 0..60 {
        tick(&mut p, 30);
        if completed(&mut p) != done_before {
            break;
        }
    }
    assert_ne!(
        completed(&mut p),
        done_before,
        "the upgrade finished for the player"
    );

    // ---- repairing a structure with a dozer: a click on the damaged power plant ----
    {
        let app = game(&mut p);
        let sim = &mut app.logic.session.state.sim;
        let slot = sim.world.objects.slot_by_id(plant).unwrap();
        let mut dmg = zh_logic::combat::damage::DamageInfo::default();
        dmg.input.damage_type = zh_logic::rules::combat_types::DamageType::Unresistable;
        dmg.input.death_type = zh_logic::rules::combat_types::DeathType::Normal;
        dmg.input.amount = sim.object_health(slot) * 0.4;
        sim.attempt_damage(slot, &mut dmg);
    }
    let hurt = health_of(&game(&mut p).logic.session.state.sim, plant);
    assert!(select(&mut p, dozer), "the dozer is picked");
    tick(&mut p, 3);
    {
        let at = position(&game(&mut p).logic.session.state.sim, plant);
        game(&mut p).view.look_at(at);
        tick(&mut p, 2);
    }
    let repairs = sent(&p, GameMessageType::MsgDoRepair);
    let (rx, ry) = pick_pixel(game(&mut p), plant).expect("the power plant is in view");
    click(&mut p, rx, ry);
    assert_eq!(
        sent(&p, GameMessageType::MsgDoRepair),
        repairs + 1,
        "a click on the hurt structure ordered a repair"
    );
    tick(&mut p, 600);
    let mended = health_of(&game(&mut p).logic.session.state.sim, plant);
    assert!(mended > hurt + 1.0, "the dozer mended it: {hurt} -> {mended}");

    // ---- selling a structure: the power plant ----
    assert!(select(&mut p, plant), "the power plant is picked");
    tick(&mut p, 3);
    let sell = slot_with(game(&mut p), GuiCommandType::Sell, "").expect("a sell button");
    let sells = sent(&p, GameMessageType::MsgSell);
    let money = money_of(&game(&mut p).logic.session.state.sim, player);
    click_slot(&mut p, sell);
    assert_eq!(sent(&p, GameMessageType::MsgSell), sells + 1);
    tick(&mut p, 5);
    {
        let sim = &game(&mut p).logic.session.state.sim;
        let rec = sim
            .world
            .objects
            .slot_by_id(plant)
            .and_then(|s| sim.world.objects.get(s));
        assert!(
            rec.is_none_or(|r| r.status.test(ObjectStatusType::Sold.as_i32()) != 0),
            "the structure is being sold"
        );
    }
    for _ in 0..40 {
        tick(&mut p, 30);
        let sim = &game(&mut p).logic.session.state.sim;
        if !mine(sim, player).iter().any(|o| o.id == plant) {
            break;
        }
    }
    {
        let sim = &game(&mut p).logic.session.state.sim;
        assert!(
            !mine(sim, player).iter().any(|o| o.id == plant),
            "the sold structure is gone"
        );
        assert!(money_of(sim, player) > money, "the refund was paid");
    }

    // ---- waypoint mode: Alt held, two clicks queue two moves, the group walks both ----
    press(&mut p, one);
    let team = game(&mut p).ui.selected.clone();
    assert!(!team.is_empty(), "1 recalled the group");
    {
        let at = position(&game(&mut p).logic.session.state.sim, team[0]);
        game(&mut p).view.look_at(at);
        tick(&mut p, 2);
    }
    let (lx, ly) = pick_pixel(game(&mut p), team[0]).expect("the leader is in view");
    // A plain move first: the waypoints are added to the path the group is on (the group was
    // last ordered to attack, which a waypoint does not interrupt).
    click(&mut p, lx - 60, ly);
    tick(&mut p, 20);
    let start_at = position(&game(&mut p).logic.session.state.sim, team[0]);
    let waypoints = sent(&p, GameMessageType::MsgAddWaypoint);
    p.input(InputEvent::KeyDown(KEY_LALT));
    tick(&mut p, 2);
    assert!(game(&mut p).ui.waypoint_mode, "Alt began waypoint mode");
    click(&mut p, lx + 150, ly + 10);
    click(&mut p, lx + 150, ly - 90);
    p.input(InputEvent::KeyUp(KEY_LALT));
    tick(&mut p, 2);
    assert!(!game(&mut p).ui.waypoint_mode, "releasing Alt ended it");
    assert_eq!(
        sent(&p, GameMessageType::MsgAddWaypoint),
        waypoints + 2,
        "two clicks queued two waypoints"
    );
    let last = {
        let (_, c) = game(&mut p)
            .sent
            .iter()
            .rev()
            .find(|(_, c)| c.msg_type == GameMessageType::MsgAddWaypoint as i32)
            .unwrap();
        let l = c.args[0].as_location();
        Coord3D::new(l[0], l[1], l[2])
    };
    tick(&mut p, 700);
    {
        let sim = &game(&mut p).logic.session.state.sim;
        let end = position(sim, team[0]);
        assert!(flat_distance(end, start_at) > 40.0, "the leader walked");
        assert!(
            flat_distance(end, last) < 120.0,
            "the group walked both waypoints and stands at the second: {end:?} {last:?}"
        );
    }

    // ---- the promotion panel buys a science, and its power is used from the shortcut bar ----
    {
        // The test hook the control bar's test uses: skill points the logic turns into ranks.
        let sim = &mut game(&mut p).logic.session.state.sim;
        sim.add_player_skill_points(player, 100_000);
    }
    tick(&mut p, 3);
    let (gx, gy, gw, gh) = game(&mut p)
        .control_bar
        .as_ref()
        .unwrap()
        .general_button_rect()
        .expect("the general's button");
    assert!(game(&mut p)
        .control_bar
        .as_ref()
        .unwrap()
        .general_button_flashing());
    click(&mut p, gx + gw / 2, gy + gh / 2);
    tick(&mut p, 2);
    assert!(
        game(&mut p)
            .control_bar
            .as_ref()
            .unwrap()
            .purchase_science_shown(),
        "the general's button opened the promotion panel"
    );
    let wanted = shortcut_sciences(game(&mut p));
    let entries = game(&mut p)
        .control_bar
        .as_ref()
        .unwrap()
        .purchase_entries()
        .to_vec();
    let pick = entries
        .iter()
        .find(|e| {
            !e.hidden
                && e.enabled
                && e.button
                    .and_then(|b| button_science(game(&mut p), b))
                    .is_some_and(|s| wanted.contains(&s))
        })
        .cloned()
        .expect("a science with a shortcut power can be bought");
    let science = button_science(game(&mut p), pick.button.unwrap()).unwrap();
    let points = game(&mut p)
        .logic
        .session
        .state
        .sim
        .world
        .players
        .player(player)
        .unwrap()
        .science_purchase_points;
    let (sx, sy, sw, sh) = game(&mut p)
        .control_bar
        .as_ref()
        .unwrap()
        .purchase_window_rect(pick.rank, pick.index)
        .unwrap();
    click(&mut p, sx + sw / 2, sy + sh / 2);
    tick(&mut p, 40);
    {
        let pl = game(&mut p)
            .logic
            .session
            .state
            .sim
            .world
            .players
            .player(player)
            .unwrap();
        assert!(pl.has_science(science), "the logic records the science");
        assert!(pl.science_purchase_points < points, "the points were spent");
    }
    // The panel is closed by its button again, and the power is on the shortcut bar.
    click(&mut p, gx + gw / 2, gy + gh / 2);
    tick(&mut p, 2);
    assert!(!game(&mut p)
        .control_bar
        .as_ref()
        .unwrap()
        .purchase_science_shown());
    let buttons = game(&mut p).control_bar.as_ref().unwrap().shortcut_buttons();
    let (slot_i, button, _, enabled) = *buttons
        .iter()
        .find(|b| b.2)
        .expect("the power is on the shortcut bar");
    assert!(enabled, "a fresh power is ready");
    let power_name = game(&mut p)
        .logic
        .session
        .state
        .sim
        .rules
        .command_store
        .button(button)
        .unwrap()
        .name
        .clone();
    let (bx, by, bw, bh) = game(&mut p)
        .control_bar
        .as_ref()
        .unwrap()
        .shortcut_button_rect(slot_i)
        .unwrap();
    let powers = |p: &Program| {
        sent(p, GameMessageType::MsgDoSpecialPower)
            + sent(p, GameMessageType::MsgDoSpecialPowerAtLocation)
            + sent(p, GameMessageType::MsgDoSpecialPowerAtObject)
    };
    let before_powers = powers(&p);
    click(&mut p, bx + bw / 2, by + bh / 2);
    if game(&mut p).ui.gui_command.is_some() {
        // The power needs a target: a click on the ground gives it.
        let (gx, gy) = empty_ground(game(&mut p)).expect("ground for the power");
        click(&mut p, gx, gy);
    }
    assert_eq!(
        powers(&p),
        before_powers + 1,
        "the shortcut {power_name} ordered its power"
    );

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

// ---- the actions between units and objects, ordered with the mouse ----

use zh_logic::modules::update::supply_truck_ai_update::truck_boxes;

fn start_game(retail: &'static Retail, map: &str, human: i32, ai: i32) -> Program<'static> {
    let setup = SkirmishSetup {
        map: map.into(),
        seed: 11,
        starting_cash: 10_000,
        human: slot(human, 0),
        ais: vec![(slot(ai, 1), AiLevel::Easy)],
    };
    let mut p = Program::new(retail, 1280, 720).unwrap();
    p.start(setup).unwrap();
    tick(&mut p, 60);
    // A person sees the whole map in this test: nothing here is about fog.
    let sim = &mut game(&mut p).logic.session.state.sim;
    let team = sim
        .world
        .players
        .player(sim.world.players.local_player())
        .unwrap()
        .default_team
        .unwrap();
    sim.reveal_map_for_player_permanently(team);
    tick(&mut p, 2);
    p
}

fn owner_of(sim: &SimContext, id: ObjectId) -> Option<i32> {
    let w = &sim.world;
    let rec = w.objects.slot_by_id(id).and_then(|s| w.objects.get(s))?;
    Some(sim.player_of_team(rec.team_id)?.index)
}

/// The first object of the template, owned by the neutral player (0).
fn neutral_named(sim: &SimContext, name: &str) -> Option<ObjectId> {
    let w = &sim.world;
    (1..w.next_object_id).map(ObjectId).find(|&id| {
        let rec = w.objects.slot_by_id(id).and_then(|s| w.objects.get(s));
        rec.is_some_and(|r| {
            r.thing.get_template(&sim.rules.thing_factory).get_name() == name
                && owner_of(sim, id) == Some(0)
        })
    })
}

/// Puts an object of `name`, owned by `player`, `dx` east of `near`.
fn spawn_for(p: &mut Program, name: &str, player: i32, near: ObjectId, dx: f32) -> ObjectId {
    let sim = &mut game(p).logic.session.state.sim;
    let at = position(sim, near);
    let tmpl = sim.rules.thing_factory.find_template_id(name).expect(name);
    let team = sim.world.players.player(player).unwrap().default_team.unwrap();
    let ground = sim.terrain.get_ground_height(at.x + dx, at.y, None);
    let slot = sim.spawn_object(tmpl, team, Coord3D::new(at.x + dx, at.y, ground), 0.0);
    sim.world.objects.get(slot).unwrap().id
}

fn show(p: &mut Program, id: ObjectId) {
    let at = position(&game(p).logic.session.state.sim, id);
    game(p).view.look_at(at);
    tick(p, 2);
}

/// Hovers the target with the unit selected: the hint the cursor is over.
fn hover(p: &mut Program, target: ObjectId) -> Option<GameMessageType> {
    show(p, target);
    let (x, y) = pick_pixel(game(p), target).expect("the target is in view");
    game(p).ui.hint = None;
    p.input(InputEvent::MouseMove { x, y });
    tick(p, 3);
    game(p).ui.hint
}

fn frames_until(p: &mut Program, max: u32, done: impl Fn(&SimContext) -> bool) -> bool {
    for _ in 0..max / 5 {
        if done(&game(p).logic.session.state.sim) {
            return true;
        }
        tick(p, 5);
    }
    done(&game(p).logic.session.state.sim)
}

/// Selects `unit` with a click, hovers `target` (the hint the cursor shows), clicks it and
/// returns the hint.
fn order_on(p: &mut Program, unit: ObjectId, target: ObjectId) -> Option<GameMessageType> {
    show(p, unit);
    assert!(select(p, unit), "the click selected the unit");
    let hint = hover(p, target);
    let (x, y) = pick_pixel(game(p), target).unwrap();
    click(p, x, y);
    hint
}

fn contained_by(sim: &SimContext, id: ObjectId) -> Option<ObjectId> {
    let w = &sim.world;
    let rec = w.objects.slot_by_id(id).and_then(|s| w.objects.get(s))?;
    w.objects.id_of(rec.contained_by?)
}

fn retail_files() -> Option<&'static Retail> {
    Retail::open().ok().map(|r| &*Box::leak(Box::new(r)))
}

#[test]
fn a_person_garrisons_boards_unloads_and_resumes_with_the_mouse() {
    let Some(retail) = retail_files() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let mut p = start_game(retail, "Tournament Lake", 2, 3);
    let player = game(&mut p).local_player;

    // ---- the cursor over empty ground is the move cursor ----
    let ranger = {
        let first = mine(&game(&mut p).logic.session.state.sim, player)[0].id;
        spawn_for(&mut p, "AmericaInfantryRanger", player, first, 90.0)
    };
    show(&mut p, ranger);
    assert!(select(&mut p, ranger));
    let (gx, gy) = empty_ground(game(&mut p)).expect("empty ground");
    game(&mut p).ui.hint = None;
    p.input(InputEvent::MouseMove { x: gx, y: gy });
    tick(&mut p, 3);
    assert_eq!(game(&mut p).ui.hint, Some(GameMessageType::MsgDoMovetoHint));

    // ---- garrison a civilian building ----
    let shack = neutral_named(&game(&mut p).logic.session.state.sim, "Shack").expect("a shack");
    let man = spawn_for(&mut p, "AmericaInfantryRanger", player, shack, 40.0);
    let hint = order_on(&mut p, man, shack);
    assert_eq!(hint, Some(GameMessageType::MsgEnterHint), "the garrison cursor");
    assert!(sent(&p, GameMessageType::MsgEnter) >= 1, "the order was sent");
    assert!(
        frames_until(&mut p, 600, |sim| contained_by(sim, man) == Some(shack)),
        "the ranger is in the shack"
    );
    let sim = &game(&mut p).logic.session.state.sim;
    assert_eq!(
        sim.contain_count(sim.world.objects.slot_by_id(shack).unwrap()),
        1
    );
    // A garrisoned neutral building is the garrisoner's while it holds him.
    assert_eq!(owner_of(sim, shack), Some(player));

    // ---- a transport takes a unit in, and lets it out ----
    let humvee = spawn_for(&mut p, "AmericaVehicleHumvee", player, shack, -120.0);
    let rider = spawn_for(&mut p, "AmericaInfantryRanger", player, humvee, 35.0);
    let hint = order_on(&mut p, rider, humvee);
    assert_eq!(hint, Some(GameMessageType::MsgEnterHint), "the enter cursor");
    assert!(
        frames_until(&mut p, 600, |sim| contained_by(sim, rider) == Some(humvee)),
        "the rider boarded"
    );
    show(&mut p, humvee);
    let ok = select(&mut p, humvee);
    assert!(ok, "the transport is selected: {:?} want {humvee:?}", game(&mut p).ui.selected);
    tick(&mut p, 3);
    let unload = slot_with(game(&mut p), GuiCommandType::Evacuate, "").unwrap_or_else(|| {
        let app = game(&mut p);
        let ui = app.control_bar.as_ref().unwrap();
        let sim = &app.logic.session.state.sim;
        let shown: Vec<String> = (0..18)
            .filter_map(|i| {
                let (s, e) = ui.command_button_state(i)?;
                let b = sim.rules.command_store.button(ui.bar.slots[i].command?)?;
                Some(format!("{i}:{}:{s}:{e}", b.name))
            })
            .collect();
        panic!("an unload button among {shown:?}")
    });
    let sent_before = sent(&p, GameMessageType::MsgEvacuate);
    click_slot(&mut p, unload);
    assert_eq!(sent(&p, GameMessageType::MsgEvacuate), sent_before + 1);
    assert!(
        frames_until(&mut p, 600, |sim| contained_by(sim, rider).is_none()),
        "the rider got out"
    );

    // ---- resume the construction of a structure the dozer left half built ----
    let shots = Shots::new();
    let dozer = mine(&game(&mut p).logic.session.state.sim, player)
        .into_iter()
        .find(|o| o.dozer && !o.structure)
        .unwrap()
        .id;
    show(&mut p, dozer);
    let plant = build_to(&mut p, &shots, "PowerPlant", false, false).expect("a plant was started");
    // The dozer is sent away: the structure stands unfinished.
    let (gx, gy) = empty_ground(game(&mut p)).expect("empty ground");
    assert!(select(&mut p, dozer));
    click(&mut p, gx, gy);
    tick(&mut p, 90);
    {
        let sim = &game(&mut p).logic.session.state.sim;
        let building = mine(sim, player)
            .into_iter()
            .any(|o| o.id == plant && o.building);
        assert!(building, "the plant is still under construction");
    }
    let hint = order_on(&mut p, dozer, plant);
    assert_eq!(
        hint,
        Some(GameMessageType::MsgResumeConstructionHint),
        "the resume cursor"
    );
    assert!(sent(&p, GameMessageType::MsgResumeConstruction) >= 1);
    assert!(
        frames_until(&mut p, 14_400, |sim| {
            mine(sim, player)
                .into_iter()
                .any(|o| o.id == plant && !o.building)
        }),
        "the plant was finished"
    );
}

#[test]
fn a_person_docks_a_supply_truck_at_a_warehouse_with_the_mouse() {
    let Some(retail) = retail_files() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let mut p = start_game(retail, "Tournament Lake", 3, 2);
    let player = game(&mut p).local_player;
    let dock = neutral_named(&game(&mut p).logic.session.state.sim, "SupplyDock").expect("a dock");
    let truck = spawn_for(&mut p, "ChinaVehicleSupplyTruck", player, dock, 60.0);
    let hint = order_on(&mut p, truck, dock);
    assert_eq!(hint, Some(GameMessageType::MsgDockHint), "the dock cursor");
    assert!(sent(&p, GameMessageType::MsgDock) >= 1);
    assert!(
        frames_until(&mut p, 1800, |sim| {
            let slot = sim.world.objects.slot_by_id(truck).unwrap();
            truck_boxes(sim, slot).is_some_and(|(boxes, _)| boxes > 0)
        }),
        "the truck loaded boxes at the warehouse"
    );
}

#[test]
fn a_person_hijacks_an_enemy_vehicle_with_the_mouse() {
    let Some(retail) = retail_files() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let mut p = start_game(retail, "Tournament Desert", 4, 3);
    let player = game(&mut p).local_player;
    let enemy = {
        let sim = &game(&mut p).logic.session.state.sim;
        (0..8)
            .find(|&i| sim.world.player_relation(player, i) == Some(zh_common::types::Relationship::Enemies))
            .expect("an enemy computer")
    };
    let first = mine(&game(&mut p).logic.session.state.sim, player)[0].id;
    let truck = spawn_for(&mut p, "ChinaVehicleSupplyTruck", enemy, first, 120.0);
    let hijacker = spawn_for(&mut p, "GLAInfantryHijacker", player, truck, 35.0);
    let hint = order_on(&mut p, hijacker, truck);
    assert_eq!(hint, Some(GameMessageType::MsgHijackHint), "the hijack cursor");
    assert!(
        frames_until(&mut p, 1200, |sim| owner_of(sim, truck) == Some(player)),
        "the truck is the player's"
    );
}

/// A Ranger captures a derrick once the barracks upgrade has reached the player and the power has
/// charged (15 seconds from creation).
#[test]
fn a_person_captures_a_building_with_infantry_with_the_mouse() {
    let Some(retail) = retail_files() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let mut p = start_game(retail, "Tournament Lake", 2, 3);
    let player = game(&mut p).local_player;
    // ---- capture a building with infantry ----
    let derrick = neutral_named(&game(&mut p).logic.session.state.sim, "TechOilDerrick")
        .expect("an oil derrick");
    // The barracks' "Capture Building" upgrade, as its research leaves the player.
    {
        let sim = &mut game(&mut p).logic.session.state.sim;
        let team = sim.world.players.player(player).unwrap().default_team.unwrap();
        sim.grant_player_upgrade(team, "Upgrade_InfantryCaptureBuilding");
    }
    let capturer = spawn_for(&mut p, "AmericaInfantryRanger", player, derrick, 35.0);
    // The power recharges from the unit's creation (`SpecialPowerModule` constructor, then
    // `UnpauseSpecialPowerUpgrade` clears the pause without a ready frame): its reload time is
    // 15000 ms, so a fresh Ranger can capture only after 450 frames.
    assert!(
        frames_until(&mut p, 600, |sim| {
            use zh_logic::sim::SimView;
            let Some(slot) = sim.world.objects.slot_by_id(capturer) else {
                return false;
            };
            sim.find_special_power_module_of_type(
                slot,
                zh_logic::rules::special_power_types::SpecialPowerType::InfantryCaptureBuilding,
            )
            .is_some_and(|m| sim.special_power_percent_ready_peek(m) >= 1.0)
        }),
        "the capture power charges"
    );
    let hint = order_on(&mut p, capturer, derrick);
    assert_eq!(
        hint,
        Some(GameMessageType::MsgCapturebuildingHint),
        "the capture cursor"
    );
    assert!(
        sent(&p, GameMessageType::MsgDoSpecialPowerAtObject) >= 1,
        "the capture is a special power order"
    );
    assert!(
        frames_until(&mut p, 1200, |sim| owner_of(sim, derrick) == Some(player)),
        "the derrick is the player's now"
    );

}

/// The first computer player the human counts as an enemy.
fn enemy_of(p: &mut Program, player: i32) -> i32 {
    let sim = &game(p).logic.session.state.sim;
    (0..8)
        .find(|&i| sim.world.player_relation(player, i) == Some(zh_common::types::Relationship::Enemies))
        .expect("an enemy computer")
}

#[test]
fn a_person_sabotages_an_enemy_building_with_a_saboteur_with_the_mouse() {
    let Some(retail) = retail_files() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let mut p = start_game(retail, "Tournament Desert", 4, 3);
    let player = game(&mut p).local_player;
    let enemy = enemy_of(&mut p, player);
    let first = mine(&game(&mut p).logic.session.state.sim, player)[0].id;
    // The sabotage that pays: a supply center hands the saboteur's player 1000 of the enemy's cash.
    let center = spawn_for(&mut p, "AmericaSupplyCenter", enemy, first, 150.0);
    let saboteur = spawn_for(&mut p, "GLAInfantrySaboteur", player, center, 40.0);
    let (mine_before, theirs_before) = {
        let sim = &game(&mut p).logic.session.state.sim;
        (money_of(sim, player), money_of(sim, enemy))
    };
    let hint = order_on(&mut p, saboteur, center);
    assert_eq!(hint, Some(GameMessageType::MsgSabotageHint), "the sabotage cursor");
    assert!(
        frames_until(&mut p, 1200, |sim| {
            sim.world.objects.slot_by_id(saboteur).is_none()
                && money_of(sim, player) >= mine_before + 1000
        }),
        "the saboteur went in and took the cash"
    );
    let sim = &game(&mut p).logic.session.state.sim;
    // The 1000 came from the enemy's side of the ledger (they may have earned a little since).
    assert!(
        money_of(sim, enemy) < theirs_before + 500,
        "the enemy lost the cash"
    );
}

#[test]
fn a_person_hacks_with_a_black_lotus_with_the_mouse() {
    use zh_logic::rules::disabled_types::DisabledType;
    let Some(retail) = retail_files() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let mut p = start_game(retail, "Tournament Desert", 4, 3);
    let player = game(&mut p).local_player;
    let enemy = enemy_of(&mut p, player);
    let first = mine(&game(&mut p).logic.session.state.sim, player)[0].id;

    // ---- steal cash from an enemy supply center, from the bar: a right click would capture ----
    let center = spawn_for(&mut p, "AmericaSupplyCenter", enemy, first, 150.0);
    let lotus = spawn_for(&mut p, "ChinaInfantryBlackLotus", player, center, 60.0);
    // The power charges for two seconds from the Lotus's creation.
    tick(&mut p, 90);
    let before = money_of(&game(&mut p).logic.session.state.sim, player);
    show(&mut p, lotus);
    assert!(select(&mut p, lotus));
    tick(&mut p, 3);
    let steal = {
        let app = game(&mut p);
        let ui = app.control_bar.as_ref().unwrap();
        let sim = &app.logic.session.state.sim;
        (0..18).find(|&i| {
            ui.command_button_state(i).is_some_and(|(shown, enabled)| shown && enabled)
                && ui.bar.slots[i]
                    .command
                    .and_then(|b| sim.rules.command_store.button(b))
                    .is_some_and(|b| b.name.contains("CashHack"))
        })
    }
    .unwrap_or_else(|| {
        let app = game(&mut p);
        let ui = app.control_bar.as_ref().unwrap();
        let sim = &app.logic.session.state.sim;
        let shown: Vec<String> = (0..18)
            .filter_map(|i| {
                let (s, e) = ui.command_button_state(i)?;
                let b = sim.rules.command_store.button(ui.bar.slots[i].command?)?;
                Some(format!("{i}:{}:{s}:{e}", b.name))
            })
            .collect();
        panic!("a steal cash button among {shown:?}")
    });
    click_slot(&mut p, steal);
    show(&mut p, center);
    let (x, y) = pick_pixel(game(&mut p), center).expect("the center is in view");
    click(&mut p, x, y);
    assert!(
        sent(&p, GameMessageType::MsgDoSpecialPowerAtObject) >= 1,
        "the hack is a special power order"
    );
    assert!(
        frames_until(&mut p, 1200, |sim| money_of(sim, player) >= before + 1000),
        "the Lotus took the cash"
    );

    // ---- disable an enemy vehicle ----
    let truck = spawn_for(&mut p, "AmericaTankCrusader", enemy, center, 120.0);
    let sent_before = sent(&p, GameMessageType::MsgDoSpecialPowerAtObject);
    let hint = order_on(&mut p, lotus, truck);
    assert_eq!(hint, Some(GameMessageType::MsgHackHint), "the hack cursor over a vehicle");
    assert!(sent(&p, GameMessageType::MsgDoSpecialPowerAtObject) > sent_before);
    assert!(
        frames_until(&mut p, 1200, |sim| {
            let slot = sim.world.objects.slot_by_id(truck).unwrap();
            sim.world.objects.get(slot).unwrap().is_disabled_by_type(DisabledType::Hacked) != 0
        }),
        "the vehicle is hacked"
    );

    // ---- capture the enemy building ----
    let sent_before = sent(&p, GameMessageType::MsgDoSpecialPowerAtObject);
    let hint = order_on(&mut p, lotus, center);
    assert_eq!(hint, Some(GameMessageType::MsgHackHint), "the hack cursor over a building to capture");
    assert!(sent(&p, GameMessageType::MsgDoSpecialPowerAtObject) > sent_before);
    assert!(
        frames_until(&mut p, 2400, |sim| owner_of(sim, center) == Some(player)),
        "the Lotus captured the building"
    );
}

#[test]
fn a_person_hacks_with_a_hacker_with_the_mouse() {
    use zh_logic::rules::disabled_types::DisabledType;
    let Some(retail) = retail_files() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let mut p = start_game(retail, "Tournament Desert", 4, 3);
    let player = game(&mut p).local_player;
    let enemy = enemy_of(&mut p, player);
    let first = mine(&game(&mut p).logic.session.state.sim, player)[0].id;

    // ---- disable an enemy building ----
    let center = spawn_for(&mut p, "AmericaSupplyCenter", enemy, first, 150.0);
    let hacker = spawn_for(&mut p, "ChinaInfantryHacker", player, center, 60.0);
    // The power charges for half a second from the hacker's creation.
    tick(&mut p, 30);
    let hint = order_on(&mut p, hacker, center);
    assert_eq!(hint, Some(GameMessageType::MsgHackHint), "the hack hint over an enemy building");
    assert!(
        sent(&p, GameMessageType::MsgDoSpecialPowerAtObject) >= 1,
        "the hack is a special power order"
    );
    assert!(
        frames_until(&mut p, 1500, |sim| {
            let slot = sim.world.objects.slot_by_id(center).unwrap();
            sim.world.objects.get(slot).unwrap().is_disabled_by_type(DisabledType::Hacked) != 0
        }),
        "the building is hacked"
    );

    // ---- the hacker works the internet for cash, from the bar ----
    let hacker = spawn_for(&mut p, "ChinaInfantryHacker", player, first, 90.0);
    tick(&mut p, 5);
    show(&mut p, hacker);
    assert!(select(&mut p, hacker));
    tick(&mut p, 3);
    let internet = {
        let app = game(&mut p);
        let ui = app.control_bar.as_ref().unwrap();
        let sim = &app.logic.session.state.sim;
        (0..18).find(|&i| {
            ui.command_button_state(i).is_some_and(|(shown, enabled)| shown && enabled)
                && ui.bar.slots[i]
                    .command
                    .and_then(|b| sim.rules.command_store.button(b))
                    .is_some_and(|b| b.name.contains("InternetHack"))
        })
    }
    .unwrap_or_else(|| {
        let app = game(&mut p);
        let ui = app.control_bar.as_ref().unwrap();
        let sim = &app.logic.session.state.sim;
        let shown: Vec<String> = (0..18)
            .filter_map(|i| {
                let (s, e) = ui.command_button_state(i)?;
                let b = sim.rules.command_store.button(ui.bar.slots[i].command?)?;
                Some(format!("{i}:{}:{s}:{e}", b.name))
            })
            .collect();
        panic!("a hack internet button among {shown:?}")
    });
    let before = money_of(&game(&mut p).logic.session.state.sim, player);
    click_slot(&mut p, internet);
    assert!(
        frames_until(&mut p, 1500, |sim| money_of(sim, player) > before),
        "the hacker earned cash from the internet"
    );

    // ---- and from inside an internet center ----
    let hall = spawn_for(&mut p, "ChinaInternetCenter", player, first, 200.0);
    let inside = spawn_for(&mut p, "ChinaInfantryHacker", player, hall, 70.0);
    tick(&mut p, 5);
    let hint = order_on(&mut p, inside, hall);
    assert_eq!(hint, Some(GameMessageType::MsgEnterHint), "the enter hint over an internet center");
    assert!(
        frames_until(&mut p, 900, |sim| contained_by(sim, inside) == Some(hall)),
        "the hacker went into the internet center"
    );
    let before = money_of(&game(&mut p).logic.session.state.sim, player);
    assert!(
        frames_until(&mut p, 1500, |sim| money_of(sim, player) > before),
        "the hacker inside earned cash"
    );
}
