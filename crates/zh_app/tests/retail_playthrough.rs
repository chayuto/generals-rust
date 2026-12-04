//! Playability smoke tests over the installed game: long games with nobody at the controls, and
//! what the computer players built by the end. Skips without the retail files.

use std::collections::BTreeMap;

use zh_app::app::{App, Logic, SessionLogic};
use zh_app::host::AppHost;
use zh_app::input_chain::InputEvent;
use zh_app::program::Program;
use zh_app::retail::Retail;
use zh_app::shell_menus::Kind;
use zh_app::skirmish::{AiLevel, SkirmishSetup, SlotSetup};
use zh_client_core::place_xlat::{PendingBuild, PlaceHost};
use zh_common::math::Coord3D;
use zh_common::types::ObjectId;
use zh_logic::gamelogic::message_stream::GameMessageType;
use zh_logic::player::build_assistant::LegalBuildCode;
use zh_logic::rules::command_button::GuiCommandType;
use zh_logic::rules::kind_of::KindOfType;
use zh_logic::rules::object_status_types::ObjectStatusType;
use zh_logic::sim::SimContext;

/// Per player index: how many live objects, and how many of them are structures.
fn census(sim: &SimContext) -> BTreeMap<i32, (usize, usize)> {
    let w = &sim.world;
    let mut out = BTreeMap::new();
    for raw in 1..w.next_object_id {
        let id = ObjectId(raw);
        let Some(rec) = w.objects.slot_by_id(id).and_then(|s| w.objects.get(s)) else {
            continue;
        };
        if rec.is_effectively_dead() != 0 {
            continue;
        }
        let Some(owner) = sim.player_of_team(rec.team_id) else {
            continue;
        };
        let template = rec.thing.get_template(&sim.rules.thing_factory);
        let e = out.entry(owner.index).or_insert((0, 0));
        e.0 += 1;
        if template.is_kind_of(zh_logic::rules::kind_of::KindOfType::Structure) != 0 {
            e.1 += 1;
        }
    }
    out
}

fn slot(template: i32, n: i32) -> SlotSetup {
    SlotSetup { player_template: template, color: n, start_pos: n, team: -1 }
}

/// Four players on a four-player map, three of them hard computer players and the human doing
/// nothing: 30,000 logic frames play without a panic, and the computer players build.
#[test]
fn three_hard_ais_play_thirty_thousand_frames() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let setup = SkirmishSetup {
        map: "Tournament Lake".into(),
        seed: 7,
        starting_cash: 10_000,
        human: slot(2, 0),
        ais: (0..3).map(|i| (slot(3 + i, 1 + i), AiLevel::Hard)).collect(),
    };
    let mut app = retail.start_skirmish(&setup, 640, 360, false).unwrap();
    let start = census(app.logic.sim().unwrap());
    {
        let w = &app.logic.sim().unwrap().world;
        for i in 0..w.players.player_count() {
            let p = w.players.player(i).unwrap();
            eprintln!("player {i}: {} side {} type {:?} dead {} start {}", p.name, p.side, p.player_type, p.is_dead, p.mp_start_index);
        }
    }
    let started = std::time::Instant::now();
    while app.logic.frame() < 30_000 {
        app.tick(1.0 / 30.0).unwrap();
    }
    let end = census(app.logic.sim().unwrap());
    eprintln!(
        "30000 frames in {:.1}s; census (objects, structures) {start:?} -> {end:?}",
        started.elapsed().as_secs_f64()
    );
    let grew = end
        .iter()
        .filter(|(p, (n, _))| start.get(p).is_some_and(|(s, _)| n > s))
        .count();
    assert!(grew >= 3, "the three computer players built up: {start:?} -> {end:?}");
}

// ---- a human game played through the control bar -------------------------------------------

type TestApp = App<SessionLogic<'static>>;
const DT: f32 = 1.0 / 30.0;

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

/// `(id, template name, is a structure, is under construction, is a builder)` of the player's
/// live objects.
fn mine(sim: &SimContext, player: i32) -> Vec<(ObjectId, String, bool, bool, bool)> {
    let w = &sim.world;
    (1..w.next_object_id)
        .map(ObjectId)
        .filter_map(|id| {
            let rec = w.objects.slot_by_id(id).and_then(|s| w.objects.get(s))?;
            if rec.is_effectively_dead() != 0 || sim.player_of_team(rec.team_id)?.index != player {
                return None;
            }
            let t = rec.thing.get_template(&sim.rules.thing_factory);
            let building = rec.status.test(ObjectStatusType::UnderConstruction.as_i32()) != 0;
            Some((
                id,
                t.get_name().to_owned(),
                t.is_kind_of(KindOfType::Structure) != 0,
                building,
                t.is_kind_of(KindOfType::Dozer) != 0,
            ))
        })
        .collect()
}

fn position(sim: &SimContext, id: ObjectId) -> Coord3D {
    let w = &sim.world;
    let p = w.objects.slot_by_id(id).and_then(|s| w.objects.get(s)).unwrap().thing.get_position();
    Coord3D::new(p.x, p.y, p.z)
}

fn pick_pixel(app: &TestApp, id: ObjectId) -> Option<(i32, i32)> {
    let sim = &app.logic.session.state.sim;
    let w = &sim.world;
    let rec = w.objects.slot_by_id(id).and_then(|s| w.objects.get(s))?;
    let p = rec.thing.get_position();
    let mid = Coord3D::new(p.x, p.y, p.z + rec.geometry.get_max_height_above_position() * 0.5);
    app.view.world_to_screen(mid)
}

fn select(app: &mut TestApp, id: ObjectId) -> bool {
    let at = position(&app.logic.session.state.sim, id);
    app.view.look_at(at);
    tick(app, 1);
    let Some((x, y)) = pick_pixel(app, id) else { return false };
    click(app, x, y);
    tick(app, 2);
    app.ui.selected.contains(&id)
}

/// A visible, enabled bar button of `command` whose object name contains `sub` (any when empty).
fn slot_with(app: &TestApp, command: GuiCommandType, sub: &str) -> Option<usize> {
    let ui = app.control_bar.as_ref()?;
    let sim = &app.logic.session.state.sim;
    (0..18).find(|&i| {
        let Some((shown, enabled)) = ui.command_button_state(i) else { return false };
        let Some(bid) = ui.bar.slots[i].command else { return false };
        let Some(b) = sim.rules.command_store.button(bid) else { return false };
        shown && enabled && b.command == command && b.object.contains(sub)
    })
}

fn click_slot(app: &mut TestApp, slot: usize) {
    let (x, y, w, h) = app.control_bar.as_ref().unwrap().command_button_rect(slot).unwrap();
    click(app, x + w / 2, y + h / 2);
}

/// Has a dozer or worker place `sub` through the bar and waits for it to finish. Returns the
/// structure, or why not.
fn build(app: &mut TestApp, sub: &str) -> Result<ObjectId, String> {
    let player = app.local_player;
    let builder = mine(&app.logic.session.state.sim, player)
        .into_iter()
        .find(|o| o.4 && !o.2)
        .map(|o| o.0)
        .ok_or("no builder")?;
    if !select(app, builder) {
        return Err("the builder cannot be selected".into());
    }
    tick(app, 3);
    let slot = slot_with(app, GuiCommandType::DozerConstruct, sub)
        .ok_or_else(|| format!("no enabled build button for {sub}"))?;
    click_slot(app, slot);
    let pending = app.ui.pending_build.ok_or("the button started no placement")?;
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
        let build = PendingBuild { template_id: pending.template_id, is_line_build: false };
        let angle = host.place_angle();
        let mut found = None;
        'scan: for y in (100..440).step_by(10) {
            for x in (100..1180).step_by(10) {
                let px = zh_common::math::ICoord2D { x, y };
                let Some(pos) =
                    zh_client_core::select_xlat::SelectionHost::view_screen_to_terrain(&host, px)
                else {
                    continue;
                };
                // The ghost sits at the building's own placement angle, as the click will place it.
                if host.place_is_location_legal(builder, build, pos, angle) == LegalBuildCode::Ok {
                    found = Some((x, y));
                    break 'scan;
                }
            }
        }
        found.ok_or("no legal place in view")?
    };
    app.input(InputEvent::MouseMove { x: spot.0, y: spot.1 });
    tick(app, 2);
    click(app, spot.0, spot.1);
    if app.ui.pending_build.is_some() {
        return Err("the placement did not end".into());
    }
    // It starts, then the dozer builds it.
    let mut seen = false;
    for _ in 0..400 {
        tick(app, 36);
        let sim = &app.logic.session.state.sim;
        if let Some(o) = mine(sim, player).into_iter().find(|o| o.2 && o.1.contains(sub)) {
            seen = true;
            if !o.3 {
                return Ok(o.0);
            }
        }
    }
    Err(format!("{sub} {} in 14,400 frames", if seen { "was not finished" } else { "never started" }))
}

/// The human plays a whole skirmish through the control bar against a computer player: builds
/// power, barracks, supply and a war factory, trains from both, orders the army to attack-move
/// to the enemy's base, and saves and loads on the way. What does not work is printed.
#[test]
fn a_human_builds_trains_attacks_and_saves_through_the_bar() {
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
    let dir = std::env::temp_dir().join(format!("zh_app_playthrough_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut app = retail.start_skirmish(&setup, 1280, 720, false).unwrap();
    app.save_dir = Some(dir.clone());
    app.ui.alternate_mouse = true;
    tick(&mut app, 60);
    let player = app.local_player;
    let enemy = 3;
    let mut notes = Vec::new();
    let mut structures = Vec::new();
    for sub in ["PowerPlant", "Barracks", "SupplyCenter", "WarFactory"] {
        match build(&mut app, sub) {
            Ok(id) => structures.push((sub, id)),
            Err(e) => notes.push(format!("build {sub}: {e}")),
        }
    }
    eprintln!("frame {}: built {structures:?}; notes {notes:?}", app.logic.frame());
    assert!(structures.len() >= 2, "the human built structures: {notes:?}");

    // Train from each production structure.
    for (sub, id) in &structures {
        if !matches!(*sub, "Barracks" | "WarFactory") {
            continue;
        }
        if !select(&mut app, *id) {
            notes.push(format!("cannot select {sub}"));
            continue;
        }
        tick(&mut app, 3);
        let Some(slot) = slot_with(&app, GuiCommandType::UnitBuild, "") else {
            notes.push(format!("{sub}: no train button"));
            continue;
        };
        for _ in 0..4 {
            click_slot(&mut app, slot);
        }
    }
    tick(&mut app, 1500);
    let army: Vec<_> = mine(&app.logic.session.state.sim, player)
        .into_iter()
        .filter(|o| !o.2)
        .collect();
    eprintln!("frame {}: units {}", app.logic.frame(), army.len());
    assert!(army.len() >= 3, "units were trained: {notes:?}");

    // Save, play on, load: the game returns to the saved moment.
    let saved_frame = app.logic.frame();
    app.input(InputEvent::KeyDown(zh_app::saves::KEY_QUICK_SAVE));
    eprintln!("save message: {:?}", app.save_message);

    // Select the army with a box around where it stands, and attack-move to the enemy base.
    let leader = army[0].0;
    app.view.look_at(position(&app.logic.session.state.sim, leader));
    tick(&mut app, 2);
    app.input(InputEvent::MouseMove { x: 100, y: 100 });
    tick(&mut app, 1);
    app.input(InputEvent::LeftDown { x: 100, y: 100 });
    tick(&mut app, 1);
    for step in 1..=8 {
        app.input(InputEvent::MouseMove { x: 100 + step * 140, y: 100 + step * 37 });
        tick(&mut app, 1);
    }
    app.input(InputEvent::LeftUp { x: 1220, y: 396 });
    tick(&mut app, 3);
    assert!(app.ui.selected.len() >= 5, "the box selected the army: {}", app.ui.selected.len());
    eprintln!("selected {:?}; attack-move slot {:?}; enemy structures {}", app.ui.selected, slot_with(&app, GuiCommandType::AttackMove, ""), mine(&app.logic.session.state.sim, enemy).iter().filter(|o| o.2).count());
    let target = mine(&app.logic.session.state.sim, enemy)
        .into_iter()
        .find(|o| o.2)
        .map(|o| position(&app.logic.session.state.sim, o.0));
    match (target, slot_with(&app, GuiCommandType::AttackMove, "")) {
        (Some(at), Some(slot)) => {
            click_slot(&mut app, slot);
            app.view.look_at(at);
            tick(&mut app, 2);
            let before = app.sent.len();
            let (cx, cy) = (app.view.width / 2, app.view.height / 3);
            click(&mut app, cx, cy);
            let ordered = app.sent[before..]
                .iter()
                .any(|(_, c)| c.msg_type == GameMessageType::MsgDoAttackmoveto as i32);
            eprintln!("attack-move ordered: {ordered}");
            assert!(ordered, "the click after the attack-move button ordered the move");
        }
        _ => notes.push("no attack-move button or no enemy structure".into()),
    }
    tick(&mut app, 2400);
    let mine_now = mine(&app.logic.session.state.sim, player).len();
    let theirs = mine(&app.logic.session.state.sim, enemy).len();
    eprintln!("frame {}: mine {mine_now}, enemy {theirs}, notes {notes:?}", app.logic.frame());

    // Quick load returns to the saved frame, and the game plays on.
    app.input(InputEvent::KeyDown(zh_app::saves::KEY_QUICK_LOAD));
    eprintln!("loaded: frame {} (saved at {saved_frame}) {:?}", app.logic.frame(), app.save_message);
    assert_eq!(app.logic.frame(), saved_frame, "the load went back to the saved moment");
    tick(&mut app, 300);
    let _ = std::fs::remove_dir_all(&dir);
}

// ---- the first mission of each campaign -----------------------------------------------------

fn shell_click(p: &mut Program, name: &str) -> Result<(), String> {
    let w = p.shell.find_window(name).ok_or(format!("no window {name}"))?;
    if !p.shell.is_shown(w) {
        return Err(format!("{name} is not shown"));
    }
    let (x, y) = p.shell.centre_of(w);
    p.input(InputEvent::MouseMove { x, y });
    p.input(InputEvent::LeftDown { x, y });
    p.input(InputEvent::LeftUp { x, y });
    for _ in 0..40 {
        p.tick(DT)?;
    }
    Ok(())
}

/// Plays one campaign's first mission from the menus: the briefing (and its movie, skipped by
/// Escape), the mission's scripts for `frames` logic frames, a forced win, the score screen and
/// the next briefing. Returns what happened, or what broke.
fn play_campaign(retail: &Retail, button: &str, frames: usize) -> Result<String, String> {
    let user = std::env::temp_dir().join(format!("zh_playthrough_{button}_{}", std::process::id()));
    std::fs::create_dir_all(&user).map_err(|e| e.to_string())?;
    let mut log = String::new();
    let mut p = Program::new(retail, 800, 600)?;
    p.draw_game = false;
    p.shell.data.user_dir = user.to_string_lossy().into_owned();
    for _ in 0..10 {
        p.tick(DT)?;
    }
    shell_click(&mut p, "ButtonSinglePlayer")?;
    shell_click(&mut p, button)?;
    shell_click(&mut p, "ButtonMedium")?;

    // Up to 400 client frames of briefing: a movie that plays is skipped with Escape.
    let mut movie_frames = 0;
    for _ in 0..400 {
        if p.movie_up() {
            movie_frames += 1;
            if movie_frames % 30 == 5 {
                p.input(InputEvent::KeyDown(zh_client_core::input::KEY_ESC));
                p.input(InputEvent::KeyUp(zh_client_core::input::KEY_ESC));
            }
        }
        p.tick(DT)?;
        if p.shell.top().is_some_and(|t| t.kind == Kind::Briefing) && !p.movie_up() {
            break;
        }
    }
    log += &format!("{button}: briefing movie frames {movie_frames}; ");
    if p.shell.top().map(|t| t.kind) != Some(Kind::Briefing) {
        return Err(format!("{log}no briefing, shell stack {:?}", p.shell.stack_files()));
    }
    p.skip_briefing();
    if p.game.is_none() {
        return Err(format!("{log}the mission did not start"));
    }
    let name = p.shell.data.campaign.current_mission().map(|m| m.name.clone());
    for i in 0..frames {
        p.tick(DT).map_err(|e| format!("{log}frame {i} of {name:?}: {e}"))?;
    }
    let frame = p.game.as_ref().and_then(|g| g.logic.sim()).map_or(0, |s| s.world.frame);
    log += &format!("{name:?} ran to logic frame {frame}; ");
    // The scripts' victory, or a forced one, ends it.
    p.force_campaign_end(true);
    for _ in 0..5 {
        p.tick(DT)?;
    }
    if p.game.is_some() || p.shell.top().map(|t| t.kind) != Some(Kind::Score) {
        return Err(format!("{log}no score screen after the win, stack {:?}", p.shell.stack_files()));
    }
    shell_click(&mut p, "ButtonContinue")?;
    for _ in 0..60 {
        p.tick(DT)?;
        if p.movie_up() {
            p.input(InputEvent::KeyDown(zh_client_core::input::KEY_ESC));
            p.input(InputEvent::KeyUp(zh_client_core::input::KEY_ESC));
        }
    }
    if p.shell.top().map(|t| t.kind) != Some(Kind::Briefing) {
        return Err(format!("{log}no next briefing, stack {:?}", p.shell.stack_files()));
    }
    p.skip_briefing();
    for i in 0..600 {
        p.tick(DT).map_err(|e| format!("{log}next mission frame {i}: {e}"))?;
    }
    log += &format!("next {:?} ran", p.shell.data.campaign.current_mission().map(|m| m.name.clone()));
    let _ = std::fs::remove_dir_all(&user);
    Ok(log)
}

/// The first mission of the USA, China and GLA campaigns, through the menus.
#[test]
fn the_first_mission_of_each_campaign_plays_through_to_the_next_briefing() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    // `ZH_CAMPAIGN_FRAMES=N` runs each first mission's scripts longer.
    let frames = std::env::var("ZH_CAMPAIGN_FRAMES").ok().and_then(|v| v.parse().ok()).unwrap_or(3000);
    let mut failures = Vec::new();
    for button in ["ButtonUSA", "ButtonChina", "ButtonGLA"] {
        match play_campaign(&retail, button, frames) {
            Ok(log) => eprintln!("OK {log}"),
            Err(e) => {
                eprintln!("BROKEN {button}: {e}");
                failures.push(e);
            }
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}

// ---- replays from the replay screen ---------------------------------------------------------

/// Plays the replay from the replay screen to its end; returns the frames played.
fn play_replay_to_the_end(retail: &Retail, name: &str) -> Result<u32, String> {
    let bytes = retail.replay_bytes(name)?;
    let dir = std::env::temp_dir().join(format!("zh_playthrough_replay_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("Replays")).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("Replays").join("Test.rep"), &bytes).map_err(|e| e.to_string())?;
    let mut p = Program::new(retail, 800, 600)?;
    p.draw_game = false;
    p.shell.data.user_dir = dir.to_string_lossy().into_owned();
    for _ in 0..10 {
        p.tick(DT)?;
    }
    shell_click(&mut p, "ButtonLoadReplay")?;
    shell_click(&mut p, "ButtonReplay")?;
    if p.shell.top().map(|t| t.kind) != Some(Kind::Replay) {
        return Err(format!("no replay screen: {:?}", p.shell.stack_files()));
    }
    if p.shell.list_rows("ListboxReplayFiles") != Some(1) {
        return Err("the replay is not listed (map missing?)".into());
    }
    // Pick the row, then Load.
    let w = p.shell.find_window("ButtonLoadReplay").ok_or("no load button")?;
    let (x, y) = p.shell.centre_of(w);
    p.input(InputEvent::MouseMove { x, y });
    p.input(InputEvent::LeftDown { x, y });
    p.input(InputEvent::LeftUp { x, y });
    let installed = p.shell.menus.replay.files.first().is_some_and(|e| e.map_installed);
    if !installed {
        // The corpus' custom maps are not in the installed game: the screen refuses the load.
        let _ = std::fs::remove_dir_all(&dir);
        return Ok(0);
    }
    let mut frames = 0;
    for _ in 0..200_000 {
        p.tick(DT).map_err(|e| format!("client frame error after {frames} logic frames: {e}"))?;
        if let Some(g) = p.game.as_ref() {
            frames = g.logic.frame();
        } else if frames > 0 {
            break;
        }
    }
    let ended = p.game.is_none();
    let top = p.shell.top().map(|t| t.kind);
    let _ = std::fs::remove_dir_all(&dir);
    if !ended {
        return Err(format!("the replay did not end in {frames} frames"));
    }
    if top != Some(Kind::Score) {
        return Err(format!("after {frames} frames the top screen is {top:?}, not the score screen"));
    }
    Ok(frames)
}

#[test]
fn replays_play_to_the_end_and_show_the_score_screen() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let mut failures = Vec::new();
    for name in ["macos_2p_vanilla_map.rep", "linux_6p_custom_map.rep"] {
        let started = std::time::Instant::now();
        match play_replay_to_the_end(&retail, name) {
            // A custom map is not part of the retail install, so its absence is no retail gap.
            Ok(0) => eprintln!("not run: {name}: its custom map is missing"),
            Ok(frames) => eprintln!("OK {name}: {frames} frames in {:.1}s", started.elapsed().as_secs_f64()),
            Err(e) => {
                eprintln!("BROKEN {name}: {e}");
                failures.push(format!("{name}: {e}"));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}

/// The generals' powers shortcut column is a see-through window the height of the right edge of
/// the screen: a drag that ends there still ends (it used to be eaten by the column, which left
/// the box selection hanging and selected nothing), and the box selects what is inside it.
#[test]
fn a_box_drag_that_ends_at_the_right_edge_selects_the_units_in_it() {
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
    let mut app = retail.start_skirmish(&setup, 1280, 720, false).unwrap();
    app.ui.alternate_mouse = true;
    tick(&mut app, 60);
    let dozer = mine(&app.logic.session.state.sim, app.local_player)
        .into_iter()
        .find(|o| o.4)
        .expect("a dozer")
        .0;
    app.view.look_at(position(&app.logic.session.state.sim, dozer));
    tick(&mut app, 2);
    let bar = app.control_bar.as_ref().unwrap();
    assert!(!bar.wants_mouse(1220, 300), "the empty shortcut column is not a click target");
    app.input(InputEvent::MouseMove { x: 100, y: 100 });
    tick(&mut app, 1);
    app.input(InputEvent::LeftDown { x: 100, y: 100 });
    tick(&mut app, 1);
    for step in 1..=8 {
        app.input(InputEvent::MouseMove { x: 100 + step * 140, y: 100 + step * 37 });
        tick(&mut app, 1);
    }
    app.input(InputEvent::LeftUp { x: 1220, y: 396 });
    tick(&mut app, 3);
    assert_eq!(app.ui.selected, vec![dozer], "the box selected the dozer in it");
}
