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
    start_sized(1280, 720, false)
}

fn start_sized(width: i32, height: i32, draw: bool) -> Option<TestApp> {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return None;
    };
    let Some(setup) = setup_from_replay(&retail) else {
        zh_common::retail_skip!("no replay {REPLAY}");
        return None;
    };
    let mut app = retail.start_skirmish(&setup, width, height, draw).unwrap();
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
    // A second unit queued and then cancelled through the queue's second button leaves the
    // first one in the logic's queue.
    click_slot(&mut app, slot);
    tick(&mut app, 3);
    let count = |app: &TestApp| {
        let sim = &app.logic.session.state.sim;
        let fslot = sim.world.objects.slot_by_id(factory).unwrap();
        sim.production_module(fslot).unwrap().production_count()
    };
    assert_eq!(count(&app), 2, "the second click queued a second unit");
    {
        let (x, y, w, h) = app
            .control_bar
            .as_ref()
            .unwrap()
            .queue_button_rect(1)
            .unwrap();
        click(&mut app, x + w / 2, y + h / 2);
        assert!(
            app.sent
                .iter()
                .any(|(_, c)| c.msg_type == GameMessageType::MsgCancelUnitCreate as i32),
            "the click on the queue button made a cancel command"
        );
        assert_eq!(count(&app), 1, "the cancelled unit left the logic's queue");
    }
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

/// An uncompressed PNG of RGBA pixels, for looking at a frame by hand (`ZH_BAR_PNG=<path>`).
fn png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    fn crc(data: &[u8]) -> u32 {
        let mut c = 0xffff_ffffu32;
        for &b in data {
            c ^= u32::from(b);
            for _ in 0..8 {
                c = if c & 1 != 0 {
                    0xedb8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
            }
        }
        !c
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend((data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend(data);
        out.extend(&body);
        out.extend(crc(&body).to_be_bytes());
    }
    let mut raw = Vec::new();
    for row in rgba.chunks((width * 4) as usize) {
        raw.push(0);
        raw.extend(row);
    }
    let mut z = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65535).collect();
    for (i, b) in blocks.iter().enumerate() {
        z.push(u8::from(i + 1 == blocks.len()));
        z.extend((b.len() as u16).to_le_bytes());
        z.extend((!(b.len() as u16)).to_le_bytes());
        z.extend(*b);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + u32::from(x)) % 65521;
        b = (b + a) % 65521;
    }
    z.extend(((b << 16) | a).to_be_bytes());
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let mut ihdr = Vec::new();
    ihdr.extend(width.to_be_bytes());
    ihdr.extend(height.to_be_bytes());
    ihdr.extend([8, 6, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

/// With the command centre selected the bar's buttons are drawn: the pixels where the first
/// train button is differ from the frame with nothing selected, and show more than one colour.
#[test]
fn the_selected_factorys_buttons_draw_over_the_frame() {
    let Some(renderer) = zh_render::Renderer::new() else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    let Some(mut app) = start_sized(1280, 720, true) else {
        return;
    };
    let player = app.local_player;
    tick(&mut app, 60);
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
        .expect("a producing structure");
    let none = zh_app::render::draw(&mut app, &renderer, 1280, 720).unwrap();
    assert!(select(&mut app, factory));
    tick(&mut app, 3);
    let selected = zh_app::render::draw(&mut app, &renderer, 1280, 720).unwrap();
    let (x, y, w, h) = app
        .control_bar
        .as_ref()
        .unwrap()
        .command_button_rect(0)
        .unwrap();
    let mut differing = 0;
    let mut colours = std::collections::BTreeSet::new();
    for py in y.max(0)..(y + h).min(720) {
        for px in x.max(0)..(x + w).min(1280) {
            let i = ((py * 1280 + px) * 4) as usize;
            if none[i..i + 4] != selected[i..i + 4] {
                differing += 1;
            }
            colours.insert([selected[i] >> 4, selected[i + 1] >> 4, selected[i + 2] >> 4]);
        }
    }
    assert!(
        differing > (w * h / 3) as usize,
        "{differing} of {} pixels of the first button changed",
        w * h
    );
    assert!(
        colours.len() > 6,
        "the button shows its art: {} colours",
        colours.len()
    );
    if let Ok(path) = std::env::var("ZH_BAR_PNG") {
        std::fs::write(path, png(1280, 720, &selected)).unwrap();
    }
}

// ---- the buttons that need a target, and the rally point ----

use zh_logic::object::thing_template::BuildableStatus;

/// The side prefix of the human's templates (`America`, `China`, `GLA`).
fn side_prefix(app: &TestApp) -> &'static str {
    let sim = &app.logic.session.state.sim;
    let any = objects_of(sim, app.local_player)[0];
    let name = template_of(sim, any).1;
    ["America", "China", "GLA", "Air", "Lazr", "Infa", "Boss", "Chem", "Demo", "Nuke", "Slth", "Supw", "Tank"]
        .into_iter()
        .find(|p| name.starts_with(p))
        .unwrap_or("America")
}

/// The first template (by name) of the human's side for which `pred` holds.
fn find_template(
    app: &TestApp,
    pred: impl Fn(&zh_logic::object::thing_template::ThingTemplate, &SimContext) -> bool,
) -> Option<ThingTemplateId> {
    let sim = &app.logic.session.state.sim;
    let prefix = side_prefix(app);
    let mut names: Vec<_> = sim
        .rules
        .thing_factory
        .templates_in_first_order()
        .filter(|t| t.get_name().starts_with(prefix) && pred(t, sim))
        .map(|t| t.get_name().to_owned())
        .collect();
    names.sort();
    let first = names.first()?;
    sim.rules.thing_factory.find_template_id(first)
}

fn has_command(
    sim: &SimContext,
    t: &zh_logic::object::thing_template::ThingTemplate,
    c: GuiCommandType,
) -> bool {
    sim.rules
        .command_store
        .find_command_set(t.friend_get_command_set_string())
        .is_some_and(|set| {
            set.buttons.iter().flatten().any(|&b| {
                sim.rules
                    .command_store
                    .button(b)
                    .is_some_and(|b| b.command == c)
            })
        })
}

/// Puts an object of `tmpl` next to the human's first object and returns its id.
fn spawn_for_human(app: &mut TestApp, tmpl: ThingTemplateId, dx: f32, dy: f32) -> ObjectId {
    let player = app.local_player;
    let at = {
        let sim = &app.logic.session.state.sim;
        position(sim, objects_of(sim, player)[0])
    };
    let team = app
        .logic
        .session
        .state
        .sim
        .world
        .players
        .player(player)
        .unwrap()
        .default_team
        .unwrap();
    let sim = &mut app.logic.session.state.sim;
    let slot = sim.spawn_object(tmpl, team, Coord3D::new(at.x + dx, at.y + dy, at.z), 0.0);
    sim.world.objects.get(slot).unwrap().id
}

fn slot_cmd(app: &TestApp, command: GuiCommandType) -> Option<usize> {
    let ui = app.control_bar.as_ref()?;
    let sim = &app.logic.session.state.sim;
    (0..18).find(|&i| {
        let Some((shown, enabled)) = ui.command_button_state(i) else {
            return false;
        };
        let Some(bid) = ui.bar.slots[i].command else {
            return false;
        };
        shown
            && enabled
            && sim
                .rules
                .command_store
                .button(bid)
                .is_some_and(|b| b.command == command)
    })
}

fn ground_pixel(app: &TestApp) -> (i32, i32) {
    (app.view.width / 2 + 380, app.view.height / 3)
}

fn terrain_at(app: &TestApp, x: i32, y: i32) -> Coord3D {
    let sim = &app.logic.session.state.sim;
    let mut ui = app.ui.clone();
    let mut view = app.view.clone();
    let host = AppHost {
        sim: Some(sim),
        ui: &mut ui,
        view: &mut view,
        time_ms: 0,
        edge_scroll: false,
        base_over_update_fps_ratio: 1.0,
        in_replay: false,
    };
    zh_client_core::select_xlat::SelectionHost::view_screen_to_terrain(
        &host,
        zh_common::math::ICoord2D { x, y },
    )
    .expect("the pixel shows the ground")
}

fn right_click(app: &mut TestApp, x: i32, y: i32) {
    app.input(InputEvent::RightDown { x, y });
    app.input(InputEvent::RightUp { x, y });
    tick(app, 3);
}

fn dist2d(a: Coord3D, b: Coord3D) -> f32 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
}

#[test]
fn attack_move_and_guard_buttons_take_the_next_world_click() {
    let Some(mut app) = start() else { return };
    tick(&mut app, 30);
    let Some(tmpl) = find_template(&app, |t, sim| {
        t.is_kind_of(KindOfType::Vehicle) != 0
            && t.is_kind_of(KindOfType::Dozer) == 0
            && t.is_kind_of(KindOfType::Aircraft) == 0
            && t.get_buildable(None) == BuildableStatus::Yes
            && has_command(sim, t, GuiCommandType::AttackMove)
            && has_command(sim, t, GuiCommandType::Guard)
    }) else {
        eprintln!("skipped: no template with attack move and guard");
        return;
    };
    let unit = spawn_for_human(&mut app, tmpl, 60.0, 0.0);
    tick(&mut app, 5);
    assert!(select(&mut app, unit), "the unit is selected");
    tick(&mut app, 3);

    // ---- attack move: the button sets the mode, the next ground click is the order.
    let slot = slot_cmd(&app, GuiCommandType::AttackMove).expect("an attack move button");
    click_slot(&mut app, slot);
    assert!(app.ui.gui_command.is_some(), "the button waits for a target");
    let (gx, gy) = ground_pixel(&app);
    let spot = terrain_at(&app, gx, gy);
    let before = app.sent.len();
    click(&mut app, gx, gy);
    let order = app.sent[before..]
        .iter()
        .find(|(_, c)| c.msg_type == GameMessageType::MsgDoAttackmoveto as i32)
        .expect("the click became an attack move order");
    let at = order.1.arg(0).as_location();
    assert!(
        (at[0] - spot.x).abs() < 1.0 && (at[1] - spot.y).abs() < 1.0,
        "{at:?} vs {spot:?}"
    );
    assert!(app.ui.gui_command.is_none(), "the mode ended");
    assert_eq!(app.ui.selected, vec![unit], "the unit is still selected");
    let start_pos = position(&app.logic.session.state.sim, unit);
    tick(&mut app, 60);
    let now = position(&app.logic.session.state.sim, unit);
    assert!(
        dist2d(start_pos, now) > 5.0,
        "the logic moved the unit toward the spot"
    );

    // ---- guard: the same, with a guard message.
    if let Some(slot) = slot_cmd(&app, GuiCommandType::Guard) {
        click_slot(&mut app, slot);
        assert!(app.ui.gui_command.is_some());
        let before = app.sent.len();
        click(&mut app, gx - 80, gy);
        assert!(
            app.sent[before..].iter().any(|(_, c)| {
                c.msg_type == GameMessageType::MsgDoGuardPosition as i32
                    || c.msg_type == GameMessageType::MsgDoGuardObject as i32
            }),
            "the click became a guard order"
        );
        assert!(app.ui.gui_command.is_none());
    }

    // ---- right click cancels the mode, and the unit stays selected.
    let slot = slot_cmd(&app, GuiCommandType::AttackMove).expect("an attack move button");
    click_slot(&mut app, slot);
    assert!(app.ui.gui_command.is_some());
    right_click(&mut app, gx, gy);
    assert!(
        app.ui.gui_command.is_none(),
        "a right click cancelled the mode"
    );
    assert_eq!(app.ui.selected, vec![unit]);
    // Escape cancels it too.
    click_slot(&mut app, slot);
    assert!(app.ui.gui_command.is_some());
    app.input(InputEvent::KeyDown(zh_client_core::input::KEY_ESC));
    tick(&mut app, 1);
    app.input(InputEvent::KeyUp(zh_client_core::input::KEY_ESC));
    tick(&mut app, 1);
    assert!(app.ui.gui_command.is_none(), "Escape cancelled the mode");
}

#[test]
fn a_right_click_on_the_ground_sets_a_factory_rally_point() {
    let Some(mut app) = start() else { return };
    tick(&mut app, 30);
    let Some(tmpl) = find_template(&app, |t, sim| {
        t.is_kind_of(KindOfType::AutoRallyPoint) != 0
            && t.is_kind_of(KindOfType::Structure) != 0
            && t.get_buildable(None) == BuildableStatus::Yes
            && has_command(sim, t, GuiCommandType::UnitBuild)
    }) else {
        eprintln!("skipped: no factory template");
        return;
    };
    let factory = spawn_for_human(&mut app, tmpl, 90.0, 0.0);
    tick(&mut app, 5);
    assert!(select(&mut app, factory), "the factory is selected");
    tick(&mut app, 3);
    let (gx, gy) = ground_pixel(&app);
    let spot = terrain_at(&app, gx, gy);
    let before = app.sent.len();
    right_click(&mut app, gx, gy);
    eprintln!(
        "sent {:?}; selected {:?}; factory {:?}",
        app.sent[before..].iter().map(|(_, c)| c.msg_type).collect::<Vec<_>>(),
        app.ui.selected,
        factory
    );
    let order = app.sent[before..]
        .iter()
        .find(|(_, c)| c.msg_type == GameMessageType::MsgSetRallyPoint as i32)
        .expect("the right click became a rally point order");
    assert_eq!(order.1.arg(0).as_object_id() as i32, factory.0 as i32);
    let at = order.1.arg(1).as_location();
    assert!((at[0] - spot.x).abs() < 1.0 && (at[1] - spot.y).abs() < 1.0);
    tick(&mut app, 3);
    // The logic took it where a man could walk there.
    let sim = &app.logic.session.state.sim;
    let rec = sim
        .world
        .objects
        .slot_by_id(factory)
        .and_then(|s| sim.world.objects.get(s))
        .unwrap();
    let exit = rec.exit_slot.or(rec.contain_slot);
    let got = exit
        .and_then(|m| sim.world.modules.payload(m))
        .and_then(|p| p.as_exit())
        .and_then(|e| e.get_rally_point().copied());
    eprintln!("rally point in the logic: {got:?}");
    if let Some(p) = got {
        assert!((p.x - spot.x).abs() < 1.0 && (p.y - spot.y).abs() < 1.0);
    }
    assert_eq!(app.ui.selected, vec![factory]);
}

/// A template (any side) with a special power button that needs a location, with the button.
fn location_power_template(app: &TestApp) -> Option<(ThingTemplateId, String)> {
    let sim = &app.logic.session.state.sim;
    let mut found: Vec<(String, String)> = Vec::new();
    for t in sim.rules.thing_factory.templates_in_first_order() {
        if t.get_buildable(None) != BuildableStatus::Yes
            || t.is_kind_of(KindOfType::Structure) != 0
            || t.is_kind_of(KindOfType::Aircraft) != 0
        {
            continue;
        }
        let Some(set) = sim
            .rules
            .command_store
            .find_command_set(t.friend_get_command_set_string())
        else {
            continue;
        };
        for &b in set.buttons.iter().flatten() {
            let Some(b) = sim.rules.command_store.button(b) else {
                continue;
            };
            if b.command == GuiCommandType::SpecialPower
                && b.options & (1 << 5) != 0
                && b.options & 7 == 0
                && b.special_power_id.is_some()
            {
                found.push((t.get_name().to_owned(), b.name.clone()));
            }
        }
    }
    found.sort();
    let (name, button) = found.into_iter().next()?;
    Some((sim.rules.thing_factory.find_template_id(&name)?, button))
}

#[test]
fn a_location_special_power_button_orders_the_next_world_click() {
    let Some(mut app) = start() else { return };
    tick(&mut app, 30);
    let Some((tmpl, button)) = location_power_template(&app) else {
        eprintln!("skipped: no unit with a location special power");
        return;
    };
    let unit = spawn_for_human(&mut app, tmpl, 60.0, 0.0);
    tick(&mut app, 5);
    assert!(select(&mut app, unit), "the unit is selected");
    tick(&mut app, 3);
    let slot = {
        let ui = app.control_bar.as_ref().unwrap();
        let sim = &app.logic.session.state.sim;
        (0..18).find(|&i| {
            ui.bar.slots[i]
                .command
                .and_then(|b| sim.rules.command_store.button(b))
                .is_some_and(|b| b.name == button)
        })
    }
    .expect("the power's button is on the bar");
    eprintln!(
        "button {button} slot {slot} state {:?}",
        app.control_bar.as_ref().unwrap().command_button_state(slot)
    );
    click_slot(&mut app, slot);
    assert!(app.ui.gui_command.is_some(), "the button waits for a target");
    let (gx, gy) = ground_pixel(&app);
    let spot = terrain_at(&app, gx, gy);
    let before = app.sent.len();
    click(&mut app, gx, gy);
    let order = app.sent[before..]
        .iter()
        .find(|(_, c)| c.msg_type == GameMessageType::MsgDoSpecialPowerAtLocation as i32)
        .expect("the click became a special power order");
    let at = order.1.arg(1).as_location();
    assert!((at[0] - spot.x).abs() < 1.0 && (at[1] - spot.y).abs() < 1.0);
    assert_eq!(order.1.argument_count(), 6);
    assert!(app.ui.gui_command.is_none(), "the mode ended");
    tick(&mut app, 30);
}

// ---- the radar ----

/// A skirmish starts without radar (`Player::addRadar` is called by a radar module of a
/// building); the tests give the player one, as the building would.
fn give_radar(app: &mut TestApp) {
    let p = app.local_player;
    app.logic
        .session
        .state
        .sim
        .world
        .players
        .player_mut(p)
        .unwrap()
        .radar_count = 1;
}

#[test]
fn a_click_on_the_radar_moves_the_camera_and_a_right_click_orders_the_selection() {
    let Some(mut app) = start() else { return };
    tick(&mut app, 60);
    let window = app
        .control_bar
        .as_ref()
        .unwrap()
        .radar_rect()
        .expect("the radar window shows");
    assert!(app.radar.is_some(), "the radar was made with the map");
    give_radar(&mut app);
    let sim = &app.logic.session.state.sim;
    assert!(
        zh_app::radar_ui::RadarUi::player_has_radar(sim),
        "the command centre gives the player a radar"
    );
    // A pixel on the picture of the map: the middle of the window.
    let (px, py) = (window.0 + window.2 / 2 + 20, window.1 + window.3 / 2 - 10);
    let want = {
        app.radar
            .as_ref()
            .unwrap()
            .pixel_to_world(sim, app.scene.as_ref(), window, (px, py))
            .expect("the pixel is on the map")
    };
    let before = app.view.pos;
    app.input(InputEvent::LeftDown { x: px, y: py });
    app.input(InputEvent::LeftUp { x: px, y: py });
    tick(&mut app, 2);
    let after = app.view.pos;
    assert!(
        dist2d(after, want) < 30.0 && dist2d(after, before) > 30.0,
        "the camera went from {before:?} to {after:?}, the radar point is {want:?}"
    );
    assert!(app.ui.selected.is_empty(), "the click did not select anything");

    // A right click with the dozer selected is a move order to that point.
    let player = app.local_player;
    let sim = &app.logic.session.state.sim;
    let builder = objects_of(sim, player)
        .into_iter()
        .find(|&id| is_kind(sim, id, KindOfType::Dozer))
        .expect("a dozer or worker");
    assert!(select(&mut app, builder));
    let (qx, qy) = (window.0 + window.2 / 2 - 30, window.1 + window.3 / 2 + 15);
    let want = {
        let sim = &app.logic.session.state.sim;
        app.radar
            .as_ref()
            .unwrap()
            .pixel_to_world(sim, app.scene.as_ref(), window, (qx, qy))
            .unwrap()
    };
    let before = app.sent.len();
    app.input(InputEvent::RightDown { x: qx, y: qy });
    app.input(InputEvent::RightUp { x: qx, y: qy });
    tick(&mut app, 3);
    let order = app.sent[before..]
        .iter()
        .find(|(_, c)| c.msg_type == GameMessageType::MsgDoMoveto as i32)
        .expect("the right click on the radar became a move order");
    let at = order.1.arg(0).as_location();
    assert!((at[0] - want.x).abs() < 1.0 && (at[1] - want.y).abs() < 1.0);
    assert_eq!(app.ui.selected, vec![builder]);
}

#[test]
fn the_radar_draws_the_map_and_its_view_box_moves_with_the_camera() {
    let Some(renderer) = zh_render::Renderer::new() else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    let Some(mut app) = start_sized(1280, 720, true) else {
        return;
    };
    tick(&mut app, 60);
    give_radar(&mut app);
    tick(&mut app, 2);
    let window = app.control_bar.as_ref().unwrap().radar_rect().unwrap();
    let first = zh_app::render::draw(&mut app, &renderer, 1280, 720).unwrap();
    let colours_in = |img: &[u8]| {
        let mut set = std::collections::BTreeSet::new();
        for y in window.1..window.1 + window.3 {
            for x in window.0..window.0 + window.2 {
                let i = ((y * 1280 + x) * 4) as usize;
                set.insert([img[i] >> 3, img[i + 1] >> 3, img[i + 2] >> 3]);
            }
        }
        set
    };
    let n = colours_in(&first).len();
    assert!(n > 12, "the radar window shows a map: {n} colours");
    // The camera moves; the yellow box and so the pixels of the window change.
    let at = app.view.pos;
    app.view
        .look_at(Coord3D::new(at.x + 300.0, at.y + 200.0, at.z));
    tick(&mut app, 2);
    let second = zh_app::render::draw(&mut app, &renderer, 1280, 720).unwrap();
    let mut differing = 0;
    for y in window.1..window.1 + window.3 {
        for x in window.0..window.0 + window.2 {
            let i = ((y * 1280 + x) * 4) as usize;
            if first[i..i + 4] != second[i..i + 4] {
                differing += 1;
            }
        }
    }
    assert!(differing > 10, "{differing} pixels of the radar changed");
    if let Ok(path) = std::env::var("ZH_BAR_PNG") {
        std::fs::write(path, png(1280, 720, &second)).unwrap();
    }
}

#[test]
fn the_selected_units_portrait_draws_in_the_portrait_window() {
    let Some(renderer) = zh_render::Renderer::new() else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    let Some(mut app) = start_sized(1280, 720, true) else {
        return;
    };
    tick(&mut app, 60);
    let none = zh_app::render::draw(&mut app, &renderer, 1280, 720).unwrap();
    let player = app.local_player;
    let sim = &app.logic.session.state.sim;
    let builder = objects_of(sim, player)
        .into_iter()
        .find(|&id| is_kind(sim, id, KindOfType::Dozer))
        .expect("a dozer or worker");
    assert!(select(&mut app, builder));
    tick(&mut app, 3);
    let portrait = app.control_bar.as_ref().unwrap().portrait.clone();
    assert!(portrait.is_some(), "the selected unit has a portrait image");
    let selected = zh_app::render::draw(&mut app, &renderer, 1280, 720).unwrap();
    let (x, y, w, h) = app.control_bar.as_ref().unwrap().portrait_rect().unwrap();
    let mut differing = 0;
    let mut colours = std::collections::BTreeSet::new();
    for py in y.max(0)..(y + h).min(720) {
        for px in x.max(0)..(x + w).min(1280) {
            let i = ((py * 1280 + px) * 4) as usize;
            if none[i..i + 4] != selected[i..i + 4] {
                differing += 1;
            }
            colours.insert([selected[i] >> 4, selected[i + 1] >> 4, selected[i + 2] >> 4]);
        }
    }
    eprintln!(
        "portrait {portrait:?}: {differing} of {} pixels changed, {} colours",
        w * h,
        colours.len()
    );
    assert!(differing > (w * h / 3) as usize);
    assert!(colours.len() > 6);
}

// ---- text ----

/// The money shows as text from the string table in the font of its window, and a command
/// button under the mouse has a tooltip over it. With `ZH_BAR_PNG` set, the frame is written
/// there (scratch only).
#[test]
fn the_money_shows_as_text_and_a_hovered_button_has_a_tooltip() {
    let Some(renderer) = zh_render::Renderer::new() else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    if !std::path::Path::new("/System/Library/Fonts/Supplemental/Arial.ttf").exists() {
        eprintln!("skipped: no Arial");
        return;
    }
    let Some(mut app) = start_sized(1280, 720, true) else {
        return;
    };
    let player = app.local_player;
    tick(&mut app, 60);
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
        .expect("a producing structure");
    assert!(select(&mut app, factory));
    tick(&mut app, 3);
    let plain = zh_app::render::draw(&mut app, &renderer, 1280, 720).unwrap();
    {
        let bar = app.control_bar.as_ref().unwrap();
        assert!(bar.text.text.len() > 1000, "the string table loaded");
        let (_, money) = bar.money_display().expect("the money window");
        assert!(money.contains("10000"), "the money text: {money:?}");
        assert!(!money.contains("MISSING"), "{money:?}");
        assert!(bar.text.lib.atlas().1 > 0, "glyphs were rasterised");
    }
    // Over the first command button: its tooltip.
    let (x, y, w, h) = app
        .control_bar
        .as_ref()
        .unwrap()
        .command_button_rect(0)
        .unwrap();
    app.input(InputEvent::MouseMove {
        x: x + w / 2,
        y: y + h / 2,
    });
    tick(&mut app, 2);
    // The tooltip waits its delay: the first frame over the button only starts the wait, and
    // the next one (the retail buttons' `TOOLTIPDELAY` is -1) shows it.
    let waiting = zh_app::render::draw(&mut app, &renderer, 1280, 720).unwrap();
    tick(&mut app, 2);
    let hovered = zh_app::render::draw(&mut app, &renderer, 1280, 720).unwrap();
    let shown = waiting
        .chunks(4)
        .zip(hovered.chunks(4))
        .filter(|(a, b)| a != b)
        .count();
    assert!(shown > 800, "the tooltip came {shown} pixels after the first frame");
    let changed = plain
        .chunks(4)
        .zip(hovered.chunks(4))
        .filter(|(a, b)| a != b)
        .count();
    assert!(changed > 800, "the tooltip changed {changed} pixels");
    if let Ok(path) = std::env::var("ZH_BAR_PNG") {
        std::fs::write(path, png(1280, 720, &hovered)).unwrap();
    }
}

// ---- the general: promotions, the shortcut bar, sell, idle workers, upgrade cameos ----

/// The `ScienceType` a purchase or other button names first.
fn button_science(app: &TestApp, name: &str) -> Option<i32> {
    let bar = app.control_bar.as_ref()?;
    let sim = &app.logic.session.state.sim;
    let first = bar.art().sciences(name).first()?;
    sim.rules.name_keys.lookup_key(first).map(|k| k.0 as i32)
}

fn button_name(app: &TestApp, id: usize) -> String {
    app.logic
        .session
        .state
        .sim
        .rules
        .command_store
        .button(id)
        .unwrap()
        .name
        .clone()
}

fn player_points(app: &TestApp) -> (i32, i32, usize) {
    let sim = &app.logic.session.state.sim;
    let p = sim.world.players.player(app.local_player).unwrap();
    (p.rank_level, p.science_purchase_points, p.sciences.len())
}

/// The sciences the shortcut command set of the player's template needs for its powers.
fn shortcut_sciences(app: &TestApp) -> Vec<i32> {
    let sim = &app.logic.session.state.sim;
    let p = sim.world.players.player(app.local_player).unwrap();
    let name = sim.rules.name_keys.key_to_name(p.template_name_key.unwrap());
    let t = app.control_bar.as_ref().unwrap().art().template(name).unwrap().clone();
    let mut out = Vec::new();
    if let Some(set) = sim.rules.command_store.find_command_set(&t.shortcut_set) {
        for &b in set.buttons.iter().flatten() {
            let Some(b) = sim.rules.command_store.button(b) else {
                continue;
            };
            if let Some(tmpl) = b
                .special_power_id
                .and_then(|id| sim.rules.special_power_store.find_special_power_template_by_id(id))
            {
                out.push(tmpl.required_science());
            }
        }
    }
    out
}

#[test]
fn the_promotions_window_buys_a_science_and_its_power_joins_the_shortcut_bar() {
    let Some(mut app) = start() else { return };
    tick(&mut app, 30);
    let p = app.local_player;
    let before = player_points(&app);
    // The test hook: skill points for the human, which the logic turns into ranks.
    app.logic
        .session
        .state
        .sim
        .add_player_skill_points(p, 100_000);
    tick(&mut app, 3);
    let after = player_points(&app);
    assert!(after.0 > before.0 && after.1 > 0, "ranks and points came: {before:?} {after:?}");
    assert!(
        app.control_bar.as_ref().unwrap().general_button_flashing(),
        "the general's button flashes after a rank"
    );
    // The window opens from the general's button.
    let (x, y, w, h) = app.control_bar.as_ref().unwrap().general_button_rect().unwrap();
    assert!(!app.control_bar.as_ref().unwrap().purchase_science_shown());
    click(&mut app, x + w / 2, y + h / 2);
    tick(&mut app, 2);
    let ui = app.control_bar.as_ref().unwrap();
    assert!(ui.purchase_science_shown(), "the click opened the window");
    assert!(!ui.general_button_flashing(), "opening it ends the flash");
    let entries = ui.purchase_entries().to_vec();
    let shown = entries.iter().filter(|e| !e.hidden).count();
    let enabled = entries.iter().filter(|e| !e.hidden && e.enabled).count();
    eprintln!("purchase buttons: {shown} shown, {enabled} enabled");
    assert!(shown >= 3 && enabled >= 1);
    // Buy a rank 1 science.
    let e = entries
        .iter()
        .find(|e| e.rank == 0 && !e.hidden && e.enabled)
        .expect("a rank 1 science can be bought")
        .clone();
    let science = button_science(&app, &button_name(&app, e.button.unwrap())).unwrap();
    let (x, y, w, h) = app
        .control_bar
        .as_ref()
        .unwrap()
        .purchase_window_rect(e.rank, e.index)
        .unwrap();
    let points = player_points(&app);
    click(&mut app, x + w / 2, y + h / 2);
    tick(&mut app, 4);
    let now = player_points(&app);
    let player = app
        .logic
        .session
        .state
        .sim
        .world
        .players
        .player(p)
        .unwrap();
    assert!(player.has_science(science), "the logic records the science");
    assert!(now.1 < points.1 && now.2 == points.2 + 1, "{points:?} -> {now:?}");
    let owned = app
        .control_bar
        .as_ref()
        .unwrap()
        .purchase_entries()
        .iter()
        .find(|x| x.rank == e.rank && x.index == e.index)
        .unwrap()
        .owned;
    assert!(owned, "the bought button shows as owned");

    // A power from a science: buy one a shortcut button needs.
    let wanted = shortcut_sciences(&app);
    let entries = app.control_bar.as_ref().unwrap().purchase_entries().to_vec();
    let pick = entries.iter().find(|e| {
        !e.hidden
            && e.enabled
            && e.button.is_some_and(|b| {
                button_science(&app, &button_name(&app, b)).is_some_and(|s| wanted.contains(&s))
            })
    });
    let Some(pick) = pick.cloned() else {
        eprintln!("no affordable science with a shortcut power for this side");
        return;
    };
    let (x, y, w, h) = app
        .control_bar
        .as_ref()
        .unwrap()
        .purchase_window_rect(pick.rank, pick.index)
        .unwrap();
    click(&mut app, x + w / 2, y + h / 2);
    tick(&mut app, 40);
    let buttons = app.control_bar.as_ref().unwrap().shortcut_buttons();
    eprintln!("shortcut buttons: {buttons:?}");
    let shown: Vec<_> = buttons.iter().filter(|b| b.2).collect();
    assert!(!shown.is_empty(), "the power is on the shortcut bar");
    let (i, bid, _, enabled) = *shown[0];
    assert!(enabled, "a fresh power is ready");
    let (x, y, w, h) = app.control_bar.as_ref().unwrap().shortcut_button_rect(i).unwrap();
    let before = app.sent.len();
    click(&mut app, x + w / 2, y + h / 2);
    let btn = app
        .logic
        .session
        .state
        .sim
        .rules
        .command_store
        .button(bid)
        .unwrap()
        .clone();
    if btn.options & 7 != 0 || btn.options & (1 << 5) != 0 {
        assert!(app.ui.gui_command.is_some(), "the power waits for a target");
        let (gx, gy) = ground_pixel(&app);
        click(&mut app, gx, gy);
    }
    let sent: Vec<_> = app.sent[before..].iter().map(|(_, c)| c.msg_type).collect();
    eprintln!("sent {sent:?}");
    assert!(
        sent.iter().any(|&t| t == GameMessageType::MsgDoSpecialPower as i32
            || t == GameMessageType::MsgDoSpecialPowerAtLocation as i32
            || t == GameMessageType::MsgDoSpecialPowerAtObject as i32),
        "using the shortcut issued the power's order"
    );
}

#[test]
fn a_structure_is_sold_from_its_button() {
    let Some(mut app) = start() else { return };
    tick(&mut app, 30);
    let p = app.local_player;
    let structure = {
        let sim = &app.logic.session.state.sim;
        objects_of(sim, p)
            .into_iter()
            .find(|&o| is_kind(sim, o, KindOfType::Structure) && is_kind(sim, o, KindOfType::CommandCenter))
    }
    .expect("the human has a command center");
    assert!(select(&mut app, structure));
    tick(&mut app, 3);
    let slot = slot_cmd(&app, GuiCommandType::Sell).expect("a sell button is on the bar");
    click_slot(&mut app, slot);
    tick(&mut app, 5);
    let sim = &app.logic.session.state.sim;
    let rec = sim
        .world
        .objects
        .slot_by_id(structure)
        .and_then(|s| sim.world.objects.get(s));
    let sold = rec.map_or(true, |r| {
        r.status.test(zh_logic::rules::object_status_types::ObjectStatusType::Sold.as_i32()) != 0
    });
    assert!(sold, "the logic started selling the structure");
}

#[test]
fn the_idle_worker_button_selects_an_idle_dozer_and_the_cameos_show_upgrades() {
    let Some(mut app) = start() else { return };
    tick(&mut app, 60);
    let ui = app.control_bar.as_ref().unwrap();
    assert!(ui.idle_worker_count() >= 1, "a fresh dozer stands idle");
    assert!(ui.idle_worker_enabled());
    let (x, y, w, h) = ui.idle_worker_rect().unwrap();
    click(&mut app, x + w / 2, y + h / 2);
    tick(&mut app, 2);
    let sim = &app.logic.session.state.sim;
    assert_eq!(app.ui.selected.len(), 1, "one worker is selected");
    assert!(is_kind(sim, app.ui.selected[0], KindOfType::Dozer));
    // The upgrade cameos of a selected object whose template names upgrades.
    let tmpl = find_template(&app, |t, _| {
        !t.get_upgrade_cameo_name(0).is_empty() && t.is_kind_of(KindOfType::Structure) == 0
    })
    .or_else(|| find_template(&app, |t, _| !t.get_upgrade_cameo_name(0).is_empty()));
    let Some(tmpl) = tmpl else {
        eprintln!("no template of the human's side names upgrade cameos");
        return;
    };
    let o = spawn_for_human(&mut app, tmpl, 60.0, 0.0);
    tick(&mut app, 5);
    app.ui.selected = vec![o];
    tick(&mut app, 3);
    let cameos = app.control_bar.as_ref().unwrap().upgrade_cameos();
    eprintln!("upgrade cameos {cameos:?}");
    assert!(!cameos.is_empty(), "the selected object shows its upgrade slots");
}

#[test]
fn a_structure_under_construction_shows_its_percent_and_a_cancel_button() {
    let Some(mut app) = start() else { return };
    tick(&mut app, 30);
    let p = app.local_player;
    let tmpl = find_template(&app, |t, _| {
        t.is_kind_of(KindOfType::Structure) != 0 && t.get_buildable(None) == BuildableStatus::Yes
    })
    .expect("a structure template");
    let o = spawn_for_human(&mut app, tmpl, 90.0, 0.0);
    {
        let w = &mut app.logic.session.state.sim.world;
        let slot = w.objects.slot_by_id(o).unwrap();
        let rec = w.objects.get_mut(slot).unwrap();
        rec.status
            .set(zh_logic::rules::object_status_types::ObjectStatusType::UnderConstruction.as_i32(), 1);
        rec.construction_percent = 40.0;
    }
    app.ui.selected = vec![o];
    tick(&mut app, 3);
    let ui = app.control_bar.as_ref().unwrap();
    assert_eq!(ui.bar.context, ControlBarContext::UnderConstruction);
    let text = ui.construction_text().unwrap_or("").to_owned();
    eprintln!("construction text: {text:?}");
    assert!(text.contains("40"), "the percent shows: {text:?}");
    let (x, y, w, h) = ui.cancel_construction_rect().expect("the cancel button shows");
    let before = app.sent.len();
    click(&mut app, x + w / 2, y + h / 2);
    let sent: Vec<_> = app.sent[before..].iter().map(|(_, c)| c.msg_type).collect();
    eprintln!("sent {sent:?} for player {p}");
    assert!(
        sent.contains(&(GameMessageType::MsgDozerCancelConstruct as i32)),
        "cancelling is the dozer's cancel message"
    );
}

#[test]
fn a_superweapon_structure_lists_its_countdown() {
    let Some(mut app) = start() else { return };
    tick(&mut app, 30);
    let p = app.local_player;
    let tmpl = {
        let sim = &app.logic.session.state.sim;
        [
            "ChinaNuclearMissileLauncher",
            "AmericaParticleCannonUplink",
            "GLAScudStorm",
        ]
        .into_iter()
        .find_map(|n| sim.rules.thing_factory.find_template_id(n))
    };
    let Some(tmpl) = tmpl else {
        eprintln!("skipped: no superweapon structure template");
        return;
    };
    let _o = spawn_for_human(&mut app, tmpl, 120.0, 0.0);
    {
        // The science of every public timer power, as a purchase would have given it.
        let sim = &mut app.logic.session.state.sim;
        let n = sim.rules.special_power_store.get_num_special_powers() as u32;
        let sciences: Vec<i32> = (0..n)
            .filter_map(|i| {
                sim.rules
                    .special_power_store
                    .get_special_power_template_by_index(i)
            })
            .filter(|t| t.has_public_timer() != 0 && t.is_shared_n_sync() != 0)
            .map(|t| t.required_science())
            .filter(|&s| s != -1)
            .collect();
        let player = sim.world.players.player_mut(p).unwrap();
        for s in sciences {
            player.push_science(s);
        }
    }
    tick(&mut app, 60);
    let igu = &app.control_bar.as_ref().unwrap().in_game_ui;
    let entries: Vec<_> = igu.superweapons[p as usize].values().flatten().collect();
    eprintln!(
        "superweapons {:?}",
        entries.iter().map(|e| (&e.name, &e.time)).collect::<Vec<_>>()
    );
    assert!(
        entries
            .iter()
            .any(|e| !e.hidden_by_science && !e.time.is_empty()),
        "the structure's countdown is listed"
    );
    // When it becomes ready, the announcer says the line for the owner's own power (the
    // structure is the local player's); other powers have none.
    let sim = &app.logic.session.state.sim;
    for (power, want) in [
        ("SuperweaponNeutronMissile", Some("SUPERWEAPONREADY_OWN_NUKE")),
        ("SuperweaponParticleUplinkCannon", Some("SUPERWEAPONREADY_OWN_PARTICLECANNON")),
        ("SuperweaponScudStorm", Some("SUPERWEAPONREADY_OWN_SCUDSTORM")),
        ("SuperweaponNapalmStrike", None),
    ] {
        let message = zh_app::general_ui::superweapon_ready_message(sim, power, _o);
        assert_eq!(message.as_deref(), want, "{power}");
    }
}

#[test]
fn a_cash_the_logic_showed_floats_over_the_world_and_fades() {
    let Some(mut app) = start_sized(1280, 720, true) else {
        return;
    };
    tick(&mut app, 30);
    let p = app.local_player;
    let (id, pos) = {
        let sim = &app.logic.session.state.sim;
        let id = objects_of(sim, p)[0];
        let rec = sim
            .world
            .objects
            .slot_by_id(id)
            .and_then(|s| sim.world.objects.get(s))
            .unwrap();
        (id, *rec.thing.get_position())
    };
    app.logic
        .session
        .state
        .sim
        .world
        .floating_money_texts
        .push((id, pos, 50));
    tick(&mut app, 3);
    let bar = app.control_bar.as_mut().unwrap();
    assert_eq!(bar.in_game_ui.floating_text.len(), 1);
    let text = bar.in_game_ui.floating_text[0].text.clone();
    assert!(text.contains("50"), "{text}");
    // Drawn over the world: it has quads while the world position is on the screen.
    let mut quads = Vec::new();
    bar.floating_text_quads(&app.view, &mut quads);
    assert!(!quads.is_empty(), "the floating text is drawn");
    // It lives its timeout and then fades away.
    tick(&mut app, 300);
    let bar = app.control_bar.as_ref().unwrap();
    assert!(bar.in_game_ui.floating_text.is_empty(), "it faded");
}

#[test]
fn the_promotions_window_and_shortcut_bar_draw_over_the_frame() {
    let Some(renderer) = zh_render::Renderer::new() else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    let Some(mut app) = start_sized(1280, 720, true) else {
        return;
    };
    let p = app.local_player;
    tick(&mut app, 60);
    let closed = zh_app::render::draw(&mut app, &renderer, 1280, 720).unwrap();
    app.logic
        .session
        .state
        .sim
        .add_player_skill_points(p, 100_000);
    tick(&mut app, 3);
    let (x, y, w, h) = app.control_bar.as_ref().unwrap().general_button_rect().unwrap();
    click(&mut app, x + w / 2, y + h / 2);
    tick(&mut app, 2);
    // Give a science with a shortcut power so the bar shows too.
    let wanted = shortcut_sciences(&app);
    let entries = app.control_bar.as_ref().unwrap().purchase_entries().to_vec();
    if let Some(e) = entries.iter().find(|e| {
        !e.hidden
            && e.enabled
            && e.button.is_some_and(|b| {
                button_science(&app, &button_name(&app, b)).is_some_and(|s| wanted.contains(&s))
            })
    }) {
        let (x, y, w, h) = app
            .control_bar
            .as_ref()
            .unwrap()
            .purchase_window_rect(e.rank, e.index)
            .unwrap();
        click(&mut app, x + w / 2, y + h / 2);
        tick(&mut app, 40);
    }
    let open = zh_app::render::draw(&mut app, &renderer, 1280, 720).unwrap();
    let differing = closed
        .chunks(4)
        .zip(open.chunks(4))
        .filter(|(a, b)| a != b)
        .count();
    assert!(
        differing > 1280 * 720 / 10,
        "the open window changes the frame: {differing} pixels"
    );
    if let Ok(path) = std::env::var("ZH_GEN_PNG") {
        std::fs::write(path, png(1280, 720, &open)).unwrap();
    }
}

#[test]
fn a_radar_event_the_logic_raised_is_drawn_with_its_message_and_the_space_bar_looks_at_it() {
    use zh_client_core::radar::{RadarReaction, UnderAttackReaction};
    use zh_logic::sim::{RadarEventCall, SimApi};
    let Some(renderer) = zh_render::Renderer::new() else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    let Some(mut app) = start_sized(1280, 720, true) else {
        return;
    };
    tick(&mut app, 60);
    give_radar(&mut app);
    tick(&mut app, 2);
    let window = app.control_bar.as_ref().unwrap().radar_rect().unwrap();
    let red_pixels = |img: &[u8]| {
        let mut n = 0;
        for y in window.1..window.1 + window.3 {
            for x in window.0..window.0 + window.2 {
                let i = ((y * 1280 + x) * 4) as usize;
                if img[i] > 200 && img[i + 1] < 80 && img[i + 2] < 80 {
                    n += 1;
                }
            }
        }
        n
    };
    let before = zh_app::render::draw(&mut app, &renderer, 1280, 720).unwrap();

    // The logic's under attack call for one of the player's own objects.
    let player = app.local_player;
    let victim = objects_of(&app.logic.session.state.sim, player)[0];
    let at = position(&app.logic.session.state.sim, victim);
    {
        let sim = &mut app.logic.session.state.sim;
        let slot = sim.world.objects.slot_by_id(victim).expect("the object");
        assert_eq!(
            sim.radar_event(RadarEventCall::UnderAttack(slot)),
            zh_common::types::TRUE
        );
        assert_eq!(sim.world.radar_feedback.len(), 1);
    }
    tick(&mut app, 1);
    // The client took the logic's event and the message and sound that go with it.
    let radar = app.radar.as_ref().unwrap();
    assert!(
        radar.reactions.iter().any(|(r, p)| {
            matches!(r, RadarReaction::UnderAttack(k) if *k != UnderAttackReaction::None)
                && dist2d(*p, at) < 1.0
        }),
        "reactions: {:?}",
        radar.reactions
    );
    assert!(
        radar.reactions.iter().any(|(r, _)| *r == RadarReaction::EventDrawn),
        "the first drawing of an event plays RadarEvent"
    );
    let after = zh_app::render::draw(&mut app, &renderer, 1280, 720).unwrap();
    assert!(
        red_pixels(&after) > red_pixels(&before) + 5,
        "the event marker is red: {} against {}",
        red_pixels(&after),
        red_pixels(&before)
    );
    if let Ok(path) = std::env::var("ZH_BAR_PNG") {
        std::fs::write(path, png(1280, 720, &after)).unwrap();
    }

    // The space bar: the camera goes back to the event from wherever it is.
    let here = app.view.pos;
    app.view
        .look_at(Coord3D::new(here.x + 600.0, here.y + 600.0, here.z));
    let away = app.view.pos;
    assert!(dist2d(away, at) > 300.0);
    app.input(InputEvent::KeyDown(zh_client_core::input::KEY_SPACE));
    app.input(InputEvent::KeyUp(zh_client_core::input::KEY_SPACE));
    tick(&mut app, 2);
    assert!(
        dist2d(app.view.pos, at) < 5.0,
        "the camera is at {:?}, the event at {at:?}",
        app.view.pos
    );
}
