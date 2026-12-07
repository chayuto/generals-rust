//! The interface details of a skirmish, driven by scripted input with the retail data: the
//! default human is a playable faction, the observer's bar lists the players and clicking one
//! shows through that player's eyes (the shroud follows), the multi-select panel shows the common
//! commands and the portrait, and the shortcut column slides in. Skips without the retail files.
//! `ZH_OBS_PNG=<dir>` writes frames of the observer and the multi-select (look, then delete them).

use zh_app::app::{App, SessionLogic};
use zh_app::input_chain::InputEvent;
use zh_app::observer_ui::player_is_active;
use zh_app::retail::Retail;
use zh_app::skirmish::{AiLevel, SkirmishSetup, SlotSetup};
use zh_client_core::control_bar::ControlBarContext;
use zh_common::io::recorder::ReplayReader;
use zh_common::math::Coord3D;
use zh_common::types::ObjectId;
use zh_logic::gamelogic::game_logic::ReplayGameRules;
use zh_logic::rules::kind_of::KindOfType;
use zh_logic::sim::{prelude::*, SimContext};
use zh_logic::spatial::partition_shroud::CellShroudStatus;

const REPLAY: &str = "macos_2p_vanilla_map.rep";
const DT: f32 = 1.0 / 30.0;

type TestApp = App<SessionLogic<'static>>;

/// The replay's map and its two players' slots (faction, colour, start spot).
fn replay_slots(retail: &Retail) -> Option<(String, Vec<SlotSetup>)> {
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
    let slots = o
        .slots
        .iter()
        .filter(|s| s.is_human() || s.is_ai())
        .map(|s| SlotSetup {
            player_template: s.player_template,
            color: s.color,
            start_pos: s.start_pos,
            team: -1,
        })
        .collect();
    Some((name, slots))
}

fn observer_template(retail: &Retail) -> i32 {
    let loader = retail.loader();
    let store = &loader.stores.player_templates;
    (0..store.player_template_count())
        .find(|&i| {
            store
                .get_nth_player_template(i)
                .is_some_and(|t| t.is_observer() != 0)
        })
        .expect("the game has an observer faction")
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

fn position(sim: &SimContext, id: ObjectId) -> Coord3D {
    let rec = sim
        .world
        .objects
        .slot_by_id(id)
        .and_then(|s| sim.world.objects.get(s))
        .unwrap();
    let p = rec.thing.get_position();
    Coord3D::new(p.x, p.y, p.z)
}

fn start(setup: &SkirmishSetup, retail: &Retail, draw: bool) -> TestApp {
    let mut app = retail.start_skirmish(setup, 1280, 720, draw).unwrap();
    app.ui.alternate_mouse = true;
    app
}

fn slot(template: i32, color: i32, start_pos: i32) -> SlotSetup {
    SlotSetup {
        player_template: template,
        color,
        start_pos,
        team: -1,
    }
}

#[test]
fn the_default_human_is_a_playable_faction_not_the_observer() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let Some((map, slots)) = replay_slots(&retail) else {
        zh_common::retail_skip!("no replay {REPLAY}");
        return;
    };
    let template = retail.default_human_template();
    let loader = retail.loader();
    let t = loader
        .stores
        .player_templates
        .get_nth_player_template(template)
        .expect("a template");
    assert!(
        t.is_playable_side() != 0 && t.is_observer() == 0,
        "playable, not the observer"
    );
    assert_ne!(template, observer_template(&retail));
    // What `zh-app --skirmish MAP` sets up with no `--human`.
    let setup = SkirmishSetup {
        map,
        seed: 7,
        starting_cash: 10_000,
        human: slot(template, 0, 0),
        ais: vec![(slot(slots[1].player_template, 1, 1), AiLevel::Easy)],
    };
    let mut app = start(&setup, &retail, false);
    tick(&mut app, 10);
    let sim = &app.logic.session.state.sim;
    assert!(player_is_active(sim, app.local_player), "the human plays");
    assert!(
        !objects_of(sim, app.local_player).is_empty(),
        "the human has a base"
    );
    let bar = app.control_bar.as_ref().expect("the bar");
    assert!(
        !bar.observer.bar,
        "the bar is a player's, not the observer's"
    );
}

/// An observer game of the replay's map: the human is the observer and two computers play.
fn observer_game(retail: &Retail, draw: bool) -> Option<TestApp> {
    let (map, slots) = replay_slots(retail)?;
    let setup = SkirmishSetup {
        map,
        seed: 11,
        starting_cash: 10_000,
        human: slot(observer_template(retail), 2, -1),
        ais: vec![
            (slot(slots[0].player_template, 0, 0), AiLevel::Easy),
            (slot(slots[1].player_template, 1, 1), AiLevel::Easy),
        ],
    };
    Some(start(&setup, retail, draw))
}

#[test]
fn the_observer_lists_the_players_and_a_click_sees_through_one_players_eyes() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let Some(mut app) = observer_game(&retail, true) else {
        zh_common::retail_skip!("no replay {REPLAY}");
        return;
    };
    tick(&mut app, 20);
    let observer = app.local_player;
    assert!(
        !player_is_active(&app.logic.session.state.sim, observer),
        "the human observes"
    );
    {
        let bar = app.control_bar.as_ref().unwrap();
        assert!(bar.observer.bar && bar.bar.context == ControlBarContext::ObserverList);
        assert!(
            bar.bar.parents.observer_list
                && !bar.bar.parents.observer_info
                && !bar.bar.parents.command
        );
        assert_eq!(bar.observer.list.len(), 2, "the two computers are listed");
    }
    assert_eq!(
        app.shroud_player,
        Some(observer),
        "first the observer's own view"
    );
    let (a, b) = {
        let l = &app.control_bar.as_ref().unwrap().observer.list;
        (l[0], l[1])
    };
    // Where each one's base is.
    let (pa, pb) = {
        let sim = &app.logic.session.state.sim;

        let at = |p: i32| position(sim, objects_of(sim, p)[0]);
        (at(a), at(b))
    };
    let status = |app: &TestApp, viewer: i32, p: Coord3D| {
        app.logic
            .session
            .state
            .sim
            .world
            .partition
            .shroud_status_at(viewer, &p)
    };
    assert_eq!(
        status(&app, a, pa),
        CellShroudStatus::Clear,
        "a sees its own base"
    );
    assert_ne!(
        status(&app, a, pb),
        CellShroudStatus::Clear,
        "a does not see b's base"
    );

    // Click the first player's button.
    let (x, y, w, h) = app
        .control_bar
        .as_ref()
        .unwrap()
        .observer_button_rect(0)
        .expect("button 0 shows");
    click(&mut app, x + w / 2, y + h / 2);
    {
        let bar = app.control_bar.as_ref().unwrap();
        assert_eq!(bar.observer.observed, Some(a));
        assert!(bar.bar.parents.observer_info && !bar.bar.parents.observer_list);
        let info = bar.observer_info_text().expect("the info shows");
        assert!(
            info[0].parse::<i32>().unwrap() >= 0 && !info[4].is_empty(),
            "{info:?}"
        );
    }
    assert_eq!(app.shroud_player, Some(a), "the frame shows a's shroud");
    // Back with the cancel button: the list and the observer's own view.
    let (x, y, w, h) = app
        .control_bar
        .as_ref()
        .unwrap()
        .observer_cancel_rect()
        .expect("cancel shows");
    click(&mut app, x + w / 2, y + h / 2);
    let bar = app.control_bar.as_ref().unwrap();
    assert!(bar.bar.parents.observer_list && bar.observer.observed.is_none());
    assert_eq!(app.shroud_player, Some(observer));

    // The second player's eyes: b's base is seen, a's is not.
    let (x, y, w, h) = app
        .control_bar
        .as_ref()
        .unwrap()
        .observer_button_rect(1)
        .expect("button 1 shows");
    click(&mut app, x + w / 2, y + h / 2);
    assert_eq!(app.shroud_player, Some(b));
    assert_eq!(status(&app, b, pb), CellShroudStatus::Clear);
    assert_ne!(status(&app, b, pa), CellShroudStatus::Clear);
    // The toggle key (`MSG_META_TOGGLE_PLAYER_OBSERVER`, M in the command map) goes to the
    // observer's view and back.
    const KEY_M: u8 = 43;
    app.input(InputEvent::KeyDown(KEY_M));
    app.input(InputEvent::KeyUp(KEY_M));
    tick(&mut app, 2);
    assert_eq!(app.shroud_player, Some(observer));
    app.input(InputEvent::KeyDown(KEY_M));
    app.input(InputEvent::KeyUp(KEY_M));
    tick(&mut app, 2);
    assert_eq!(app.shroud_player, Some(b));
}

#[test]
fn the_observer_bar_draws_the_list_over_the_frame() {
    let Some(renderer) = zh_render::Renderer::new() else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let Some(mut app) = observer_game(&retail, true) else {
        return;
    };
    tick(&mut app, 20);
    let list = zh_app::render::draw(&mut app, &renderer, 1280, 720).unwrap();
    let (x, y, w, h) = app
        .control_bar
        .as_ref()
        .unwrap()
        .observer_button_rect(0)
        .unwrap();
    // The player's icon in the button (`SSObserverUSA` and the like) comes from the language
    // folder's texture; the main folder's has a blank spot there, which drew a dark square.
    let (bx, by, bw, bh) = (x as usize, y as usize, w as usize, h as usize);
    let bright = (by..by + bh)
        .flat_map(|py| (bx..bx + bw).map(move |px| (py * 1280 + px) * 4))
        .filter(|&i| list[i..i + 3].iter().map(|&c| u32::from(c)).sum::<u32>() > 300)
        .count();
    assert!(
        bright > bw * bh / 10,
        "the button's icon is drawn, not a dark square: {bright} of {} pixels are light",
        bw * bh
    );
    click(&mut app, x + w / 2, y + h / 2);
    tick(&mut app, 2);
    let info = zh_app::render::draw(&mut app, &renderer, 1280, 720).unwrap();
    let differing = list.iter().zip(&info).filter(|(a, b)| a != b).count();
    assert!(
        differing > 4000,
        "the list and the info look different: {differing}"
    );
    if let Ok(dir) = std::env::var("ZH_OBS_PNG") {
        std::fs::write(format!("{dir}/obs_list.png"), png(1280, 720, &list)).unwrap();
        std::fs::write(format!("{dir}/obs_info.png"), png(1280, 720, &info)).unwrap();
    }
}

#[test]
fn the_multi_select_panel_shows_the_common_commands_and_the_portrait() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let Some((map, slots)) = replay_slots(&retail) else {
        return;
    };
    let setup = SkirmishSetup {
        map,
        seed: 5,
        starting_cash: 10_000,
        human: slot(slots[0].player_template, 0, slots[0].start_pos),
        ais: vec![(
            slot(slots[1].player_template, 1, slots[1].start_pos),
            AiLevel::Easy,
        )],
    };
    let renderer = zh_render::Renderer::new();
    let mut app = start(&setup, &retail, renderer.is_some());
    tick(&mut app, 60);
    let me = app.local_player;
    // Two mobile units of the human's.
    let units: Vec<ObjectId> = {
        let sim = &app.logic.session.state.sim;
        objects_of(sim, me)
            .into_iter()
            .filter(|&id| {
                let rec = sim
                    .world
                    .objects
                    .slot_by_id(id)
                    .and_then(|s| sim.world.objects.get(s))
                    .unwrap();
                rec.physics.is_some()
                    && rec
                        .thing
                        .get_template(&sim.rules.thing_factory)
                        .is_kind_of(KindOfType::Structure)
                        == 0
            })
            .take(2)
            .collect()
    };
    let units: Vec<ObjectId> = {
        // The faction starts with a worker or none: put two of a combat unit next to the base.
        let tmpl = {
            let sim = &app.logic.session.state.sim;
            let mut names: Vec<String> = sim
                .rules
                .thing_factory
                .templates_in_first_order()
                .filter(|t| {
                    t.is_kind_of(KindOfType::Infantry) != 0
                        && t.is_kind_of(KindOfType::CanAttack) != 0
                        && t.get_name().starts_with("America")
                        && !t.selected_portrait_image_name.is_empty()
                        && !t.selected_portrait_image_name.eq_ignore_ascii_case("None")
                })
                .map(|t| t.get_name().to_owned())
                .collect();
            names.sort();
            sim.rules
                .thing_factory
                .find_template_id(&names[0])
                .expect("an infantry template")
        };
        let at = {
            let sim = &app.logic.session.state.sim;
            position(sim, objects_of(sim, me)[0])
        };
        let team = app
            .logic
            .session
            .state
            .sim
            .world
            .players
            .player(me)
            .unwrap()
            .default_team
            .unwrap();
        let sim = &mut app.logic.session.state.sim;
        (0..2)
            .map(|i| {
                let slot = sim.spawn_object(
                    tmpl,
                    team,
                    Coord3D::new(at.x + 40.0 + 12.0 * i as f32, at.y, at.z),
                    0.0,
                );
                sim.world.objects.get(slot).unwrap().id
            })
            .collect()
    };
    app.ui.selected = units.clone();
    tick(&mut app, 3);
    let bar = app.control_bar.as_ref().unwrap();
    assert_eq!(bar.bar.context, ControlBarContext::MultiSelect);
    assert!(bar.bar.parents.command && !bar.bar.parents.observer_list);
    let common = bar
        .bar
        .common_commands
        .iter()
        .filter(|c| c.is_some())
        .count();
    assert!(common > 0, "the units share a command");
    let shown: Vec<usize> = (0..18)
        .filter(|&i| bar.command_button_state(i).is_some_and(|(shown, _)| shown))
        .collect();
    assert_eq!(shown.len(), common, "exactly the common commands are shown");
    assert!(
        shown
            .iter()
            .all(|&i| bar.bar.common_commands[i].is_some() && bar.command_button_image(i).is_some()),
        "each shown button has its art"
    );
    assert!(bar.portrait.is_some(), "the first unit's portrait shows");
    if let (Some(r), Ok(dir)) = (renderer.as_ref(), std::env::var("ZH_OBS_PNG")) {
        let many = zh_app::render::draw(&mut app, r, 1280, 720).unwrap();
        std::fs::write(format!("{dir}/multi.png"), png(1280, 720, &many)).unwrap();
    }
}

#[test]
fn the_shortcut_column_slides_in_from_the_right_and_stops_at_rest() {
    use zh_app::general_ui::{ShortcutSlide, SlidePhase};
    let mut s = ShortcutSlide::default();
    s.begin_in((1000, 100), 1280);
    assert!(s.cur_x > 2000.0, "it starts a display width to the right");
    let mut last = f32::MAX;
    let mut done = false;
    for _ in 0..200 {
        let (x, finished) = s.step(1.0, 1280);
        assert!((x as f32) <= last, "it only moves left");
        last = x as f32;
        if finished {
            assert_eq!(x, 1000);
            done = true;
            break;
        }
    }
    assert!(done && s.phase == SlidePhase::Idle, "it comes to rest");
    s.begin_out();
    let mut gone = false;
    for _ in 0..200 {
        let (x, finished) = s.step(1.0, 1280);
        if finished {
            assert_eq!(x, 1000 + 1280);
            gone = true;
            break;
        }
    }
    assert!(gone, "and goes back out");
}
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

#[test]
fn the_beacon_text_is_typed_into_its_entry_and_sent_when_done() {
    use zh_logic::gamelogic::message_stream::GameMessageType;
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let Some(mut app) = observer_game(&retail, false) else {
        zh_common::retail_skip!("no replay {REPLAY}");
        return;
    };
    tick(&mut app, 5);
    let player = app.local_player;
    let bar = app.control_bar.as_mut().unwrap();
    bar.clear_beacon_text();
    assert_eq!(bar.beacon_text(), "");
    // `KEY_H` and `KEY_I` are 38 and 39 in the keyboard's table; backspace takes one off.
    for key in [38u8, 39, 39] {
        assert!(bar.beacon_key(key, false, true, player).is_empty());
    }
    assert_eq!(bar.beacon_text(), "hii");
    bar.beacon_key(zh_client_core::input::KEY_BACKSPACE, false, true, player);
    assert_eq!(bar.beacon_text(), "hi");
    // Enter sends the text, with a null after it, for one selected beacon only.
    assert!(bar
        .beacon_key(zh_client_core::input::KEY_ENTER, false, false, player)
        .is_empty());
    let sent = bar.beacon_key(zh_client_core::input::KEY_ENTER, false, true, player);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].message_type(), GameMessageType::MsgSetBeaconText);
    assert_eq!(sent[0].get_argument_count(), 3, "h, i and the null");
}
