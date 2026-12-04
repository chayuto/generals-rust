//! A LAN game between two instances of the program on `127.0.0.1`, over the installed game's
//! files: both open the LAN lobby from the main menu, one hosts, the other joins, both accept, the host starts. Both then run 500 frames in lockstep, each issuing orders
//! to its own unit, and their logic CRCs and executed commands agree. Then one leaves, and the
//! other goes on. Skips without the retail files. Nothing leaves the loopback interface: the
//! sockets are `LoopbackTransport`s.

use zh_app::app::Logic;
use zh_app::input_chain::InputEvent;
use zh_app::lan_net::{test_base_port, LanNet};
use zh_app::program::Program;
use zh_app::retail::Retail;
use zh_app::shell_menus::Kind;
use zh_common::math::Coord3D;
use zh_common::types::ObjectId;
use zh_logic::sim::SimContext;

/// The two games of each test talk over loopback against the reference's real-time join and
/// keep-alive limits; run side by side under a loaded machine, four copies miss them. One test
/// at a time.
static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(()); // determinism-ok: orders two tests, holds no game state

const DT: f32 = 1.0 / 30.0;

fn step(ps: &mut [&mut Program], n: usize) {
    for _ in 0..n {
        for p in ps.iter_mut() {
            p.tick(DT).unwrap();
        }
    }
}

/// Ticks both until `done`, at most `max` frames.
fn until(ps: &mut [&mut Program], max: usize, done: impl Fn(&[&mut Program]) -> bool) -> bool {
    for _ in 0..max {
        if done(ps) {
            return true;
        }
        step(ps, 1);
    }
    done(ps)
}

fn click(ps: &mut [&mut Program], who: usize, name: &str) {
    let p = &mut *ps[who];
    let w = p
        .shell
        .find_window(name)
        .unwrap_or_else(|| panic!("no window {name}"));
    let (x, y) = p.shell.centre_of(w);
    p.input(InputEvent::MouseMove { x, y });
    p.input(InputEvent::LeftDown { x, y });
    p.input(InputEvent::LeftUp { x, y });
    step(ps, 40);
}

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

fn position(sim: &SimContext, id: ObjectId) -> Option<Coord3D> {
    let w = &sim.world;
    let rec = w.objects.slot_by_id(id).and_then(|s| w.objects.get(s))?;
    let p = rec.thing.get_position();
    Some(Coord3D::new(p.x, p.y, p.z))
}

fn frame(p: &Program) -> u32 {
    p.game.as_ref().map_or(0, |g| g.logic.session.frame())
}

/// Selects the unit with a click and orders it to a spot beside itself with the right button.
fn order_a_move(p: &mut Program, id: ObjectId, at: Coord3D) {
    let app = p.game.as_mut().unwrap();
    app.ui.alternate_mouse = true;
    app.view.look_at(at);
    let (ux, uy) = app.view.world_to_screen(at).unwrap();
    app.input(InputEvent::LeftDown { x: ux, y: uy });
    app.input(InputEvent::LeftUp { x: ux, y: uy });
    for _ in 0..4 {
        app.tick(DT).unwrap();
    }
    assert_eq!(app.ui.selected, vec![id], "the click selected the unit");
    app.input(InputEvent::RightDown {
        x: ux + 140,
        y: uy + 40,
    });
    app.input(InputEvent::RightUp {
        x: ux + 140,
        y: uy + 40,
    });
}

/// Two programs through the lobby to a started game: the host (instance `shift`) and the guest.
fn start_lan_game<'a>(
    retail: &'a Retail,
    net_config: zh_net::NetConfig,
    shift: u16,
) -> (Program<'a>, Program<'a>) {
    let base = test_base_port() + shift;
    let mut host = Program::new(retail, 800, 600).unwrap();
    let mut guest = Program::new(retail, 800, 600).unwrap();
    for (p, i, name) in [(&mut host, 0u8, "Hosty"), (&mut guest, 1u8, "Guesty")] {
        p.net_config = net_config.clone();
        p.shell.data.lan_net = Some(LanNet::Loopback { index: i, base });
        p.shell.data.lan_name = name.to_owned();
        p.draw_game = false;
    }
    {
        let mut ps = [&mut host, &mut guest];
        step(&mut ps, 10);

        // Both open the LAN lobby from the main menu.
        for who in 0..2 {
            click(&mut ps, who, "ButtonMultiplayer");
            click(&mut ps, who, "ButtonNetwork");
            assert_eq!(ps[who].shell.top().unwrap().kind, Kind::LanLobby);
            assert!(ps[who].shell.data.lan.is_some(), "the lobby opened");
        }
        // Each sees the other in the lobby.
        assert!(
            until(&mut ps, 400, |ps| ps
                .iter()
                .all(|p| { p.shell.list_rows("ListboxPlayers") == Some(2) })),
            "the lobby players: {:?} {:?}",
            ps[0].shell.list_rows("ListboxPlayers"),
            ps[1].shell.list_rows("ListboxPlayers")
        );

        // The host makes a game; the guest hears of it and joins it.
        click(&mut ps, 0, "ButtonHost");
        assert_eq!(ps[0].shell.top().unwrap().kind, Kind::LanGame);
        assert!(
            until(&mut ps, 900, |ps| ps[1].shell.list_rows("ListboxGames")
                == Some(1)),
            "the guest does not see the game"
        );
        assert!(ps[1].shell.select_list_row("ListboxGames", 0));
        click(&mut ps, 1, "ButtonJoin");
        assert!(
            until(&mut ps, 400, |ps| ps[1].shell.top().unwrap().kind
                == Kind::LanGame),
            "the guest did not join: {:?} / host {:?} pending {:?} host {:?}",
            ps[1].shell.menus.lan.chat,
            ps[0].shell.menus.lan.chat,
            ps[1].shell.data.lan.as_ref().map(|s| (
                s.api.pending_action(),
                zh_net::lan::game_info::wstr_to_string(s.api.my_name())
            )),
            ps[0].shell.data.lan.as_ref().map(|s| (
                zh_net::lan::game_info::wstr_to_string(s.api.my_name()),
                s.api.my_game().map(|g| g
                    .opts
                    .slots
                    .iter()
                    .map(|s| zh_net::lan::game_info::wstr_to_string(&s.name))
                    .collect::<Vec<_>>())
            ))
        );
        step(&mut ps, 30);

        // The host sees the guest in slot 1 (the map has two start spots: no room for an AI).
        let slot1 = ps[0]
            .shell
            .combo_text("ComboBoxPlayer1")
            .unwrap_or_default();
        assert_eq!(slot1, "Guesty", "the host sees the guest by name");
        step(&mut ps, 30);
        // The map is shown on both.
        let shown = ps[1].shell.find_window("TextEntryMapDisplay").is_some();
        assert!(shown);

        // The guest accepts, then the host starts.
        click(&mut ps, 1, "ButtonStart");
        step(&mut ps, 60);
        click(&mut ps, 0, "ButtonStart");
        assert!(
            until(&mut ps, 600, |ps| ps.iter().all(|p| p.game.is_some())),
            "the game did not start: {:?} chat {:?} {:?} slots {:?}",
            ps[0].shell.data.lan_error,
            ps[0].shell.menus.lan.chat,
            ps[1].shell.menus.lan.chat,
            ps[0]
                .shell
                .data
                .lan
                .as_ref()
                .and_then(|s| s.api.my_game().map(|g| g
                    .opts
                    .slots
                    .iter()
                    .map(|s| (s.state, s.accepted))
                    .collect::<Vec<_>>()))
        );
        assert!(ps[0].game.as_ref().unwrap().logic.networked());
        let slots: Vec<i32> = ps
            .iter()
            .map(|p| {
                p.game
                    .as_ref()
                    .unwrap()
                    .logic
                    .net
                    .as_ref()
                    .unwrap()
                    .local_slot
            })
            .collect();
        assert_eq!(slots, [0, 1]);
        let players: Vec<i32> = ps
            .iter()
            .map(|p| p.game.as_ref().unwrap().local_player)
            .collect();
        assert_ne!(players[0], players[1]);
    }
    (host, guest)
}

#[test]
fn two_instances_host_and_join_start_and_run_in_lockstep_and_one_leaves() {
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let (mut host, mut guest) = start_lan_game(&retail, zh_net::NetConfig::default(), 0);
    let mut ps = [&mut host, &mut guest];
    let players: Vec<i32> = ps
        .iter()
        .map(|p| p.game.as_ref().unwrap().local_player)
        .collect();
    assert_ne!(players[0], players[1]);

    // Each finds a unit of its own and orders it to move.
    assert!(until(&mut ps, 600, |ps| ps.iter().all(|p| {
        let g = p.game.as_ref().unwrap();
        g.logic.session.frame() > 5
            && mobile_unit(&g.logic.session.state.sim, g.local_player).is_some()
    })));
    let mut units = Vec::new();
    for p in ps.iter() {
        let g = p.game.as_ref().unwrap();
        units.push(mobile_unit(&g.logic.session.state.sim, g.local_player).unwrap());
    }
    // The host's order, then the guest's: each goes through the network, never straight in.
    let sent_before: Vec<usize> = ps
        .iter()
        .map(|p| {
            p.game
                .as_ref()
                .unwrap()
                .logic
                .net
                .as_ref()
                .unwrap()
                .executed
                .len()
        })
        .collect();
    for who in 0..2 {
        let (id, at) = units[who];
        // The guest's view is a different map position: its unit is found in its own world.
        order_a_move(&mut *ps[who], id, at);
        step_pair(&mut ps, 30);
    }
    // Both run on until 500 frames (`ZH_LAN_FRAMES=N` for a longer game).
    let target: u32 = std::env::var("ZH_LAN_FRAMES").ok().and_then(|v| v.parse().ok()).unwrap_or(500);
    assert!(
        until(&mut ps, target as usize * 8, |ps| ps.iter().all(|p| frame(p) >= target)),
        "frames: {} {}",
        frame(&*ps[0]),
        frame(&*ps[1])
    );

    let gates: Vec<_> = ps
        .iter()
        .map(|p| p.game.as_ref().unwrap().logic.net.as_ref().unwrap())
        .collect();
    let upto = frame(&*ps[0]).min(frame(&*ps[1]));
    // The commands that ran, by frame, are the same on both, and include both players' orders.
    let ran = |g: &zh_app::net_game::NetGate| -> Vec<(u32, i32, i32)> {
        g.executed
            .iter()
            .filter(|(f, _)| *f < upto)
            .map(|(f, c)| (*f, c.msg_type, c.player_index))
            .collect()
    };
    assert_eq!(ran(gates[0]), ran(gates[1]), "the commands differ");
    let move_orders = |who: i32| {
        ran(gates[0])
            .iter()
            .filter(|c| {
                c.1 == zh_logic::gamelogic::message_stream::GameMessageType::MsgDoMoveto as i32
                    && c.2 == who
            })
            .count()
    };
    assert!(move_orders(players[0]) >= 1 && move_orders(players[1]) >= 1);
    assert!(gates[0].executed.len() > sent_before[0]);
    // The CRCs at each checkpoint are equal, and every check of all players' CRCs matched.
    let crcs = |g: &zh_app::net_game::NetGate| -> Vec<(u32, u32)> {
        g.crcs.iter().copied().filter(|(f, _)| *f < upto).collect()
    };
    assert_eq!(crcs(gates[0]), crcs(gates[1]), "the logic CRCs differ");
    assert!(
        crcs(gates[0]).len() >= 4,
        "only {} checkpoints",
        crcs(gates[0]).len()
    );
    for g in &gates {
        assert!(
            !g.saw_crc_mismatch(),
            "mismatch at {:?}",
            g.mismatch_frame()
        );
        assert!(g.crc_checks.len() >= 3);
    }
    // Each unit moved, in both worlds, to the same place.
    for who in 0..2 {
        let (id, start) = units[who];
        let a = position(&ps[0].game.as_ref().unwrap().logic.session.state.sim, id).unwrap();
        let b = position(&ps[1].game.as_ref().unwrap().logic.session.state.sim, id).unwrap();
        assert_eq!((a.x, a.y), (b.x, b.y), "the unit is in two places");
        let moved = ((a.x - start.x).powi(2) + (a.y - start.y).powi(2)).sqrt();
        assert!(moved > 5.0, "the unit of player {who} moved {moved}");
    }

    // The guest leaves; the host runs on.
    let at = frame(&*ps[0]);
    ps[1].leave_game();
    assert!(
        until(&mut ps, 600, |ps| ps[1].game.is_none()),
        "the guest did not get out"
    );
    for _ in 0..400 {
        ps[0].tick(DT).unwrap();
    }
    assert!(
        frame(&*ps[0]) > at + 100,
        "the host stopped at {}",
        frame(&*ps[0])
    );
    let notices = &ps[0].game.as_ref().unwrap().notices;
    assert!(
        notices.iter().any(|n| n.contains("has left")),
        "no notice: {notices:?} at {at} now {} mismatch {:?} checks {:?} left {:?}",
        frame(&*ps[0]),
        ps[0]
            .game
            .as_ref()
            .unwrap()
            .logic
            .net
            .as_ref()
            .unwrap()
            .mismatch_frame(),
        ps[0]
            .game
            .as_ref()
            .unwrap()
            .logic
            .net
            .as_ref()
            .unwrap()
            .crc_checks
            .iter()
            .rev()
            .take(4)
            .collect::<Vec<_>>(),
        ps[0]
            .game
            .as_ref()
            .unwrap()
            .logic
            .net
            .as_ref()
            .unwrap()
            .left_slots
    );
    assert!(!ps[0]
        .game
        .as_ref()
        .unwrap()
        .logic
        .net
        .as_ref()
        .unwrap()
        .saw_crc_mismatch());
}

/// Ticks both programs, the host first.
fn step_pair(ps: &mut [&mut Program], n: usize) {
    step(ps, n);
}

#[test]
fn a_peer_that_goes_silent_brings_up_the_disconnect_screen_and_the_game_goes_on() {
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    // The reference's waits, shortened: the screen after a second, a player gone after four.
    let cfg = zh_net::NetConfig {
        disconnect_time_ms: 1000,
        player_timeout_ms: 4000,
        disconnect_screen_notify_ms: 2000,
        ..zh_net::NetConfig::default()
    };
    let (mut host, mut guest) = start_lan_game(&retail, cfg, 64);
    {
        let mut ps = [&mut host, &mut guest];
        assert!(until(&mut ps, 600, |ps| ps
            .iter()
            .all(|p| frame(&**p) >= 60)));
    }
    // The guest's program stops (it is not ticked again); the host stalls and the screen comes up.
    let at = frame(&host);
    let mut up = false;
    for _ in 0..400 {
        host.tick(DT).unwrap();
        if host
            .shell
            .overlay_open(zh_app::shell_menus::Overlay::Disconnect)
        {
            up = true;
            break;
        }
    }
    assert!(up, "no disconnect screen at frame {}", frame(&host));
    assert!(frame(&host) <= at + 40, "the game ran on without the guest");
    host.tick(DT).unwrap();
    // It names the silent player and offers a kick button for them.
    let name = host
        .shell
        .find_window("StaticPlayer1Name")
        .expect("a name row");
    assert!(host.shell.is_shown(name));
    assert!(host
        .shell
        .is_shown(host.shell.find_window("ButtonKickPlayer1").unwrap()));
    // The host votes the guest out; the game runs again and the screen goes away.
    let w = host.shell.find_window("ButtonKickPlayer1").unwrap();
    let (x, y) = host.shell.centre_of(w);
    host.input(InputEvent::MouseMove { x, y });
    host.input(InputEvent::LeftDown { x, y });
    host.input(InputEvent::LeftUp { x, y });
    let mut resumed = false;
    for _ in 0..1500 {
        host.tick(DT).unwrap();
        if frame(&host) > at + 90 {
            resumed = true;
            break;
        }
    }
    assert!(
        resumed,
        "the game did not go on: frame {} from {at}",
        frame(&host)
    );
    assert!(!host
        .shell
        .overlay_open(zh_app::shell_menus::Overlay::Disconnect));
    let notices = &host.game.as_ref().unwrap().notices;
    assert!(
        notices.iter().any(|n| n.contains("has left")),
        "{notices:?}"
    );
}
