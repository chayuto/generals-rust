//! The game-session bridge (`NetSession`): `GameMessage`s go in on one peer and come out, with
//! the player's index, on every peer for the same frame; a dropped peer becomes
//! `MSG_SELF_DESTRUCT`.

mod common;

use common::*;
use zh_common::math::{Coord3D, ICoord2D, IRegion2D};
use zh_common::types::{DrawableId, ObjectId};
use zh_logic::gamelogic::message_stream::{GameMessage, GameMessageType};
use zh_net::session::{
    game_message_to_net, is_message_type_within_network_range, net_to_game_message,
};
use zh_net::{CommandIdGenerator, ConnectionManager, NetSession, Network, User};

fn every_argument_kind(t: GameMessageType, player: i32) -> GameMessage {
    let mut m = GameMessage::new(t, player);
    m.append_integer_argument(-7);
    m.append_real_argument(2.5);
    m.append_boolean_argument(1);
    m.append_object_id_argument(ObjectId(4242));
    m.append_drawable_id_argument(DrawableId(17));
    m.append_team_id_argument(9);
    m.append_location_argument(Coord3D {
        x: 1.0,
        y: -2.0,
        z: 3.5,
    });
    m.append_pixel_argument(ICoord2D { x: 10, y: -20 });
    m.append_pixel_region_argument(IRegion2D {
        lo: ICoord2D { x: 1, y: 2 },
        hi: ICoord2D { x: 3, y: 4 },
    });
    m.append_timestamp_argument(123_456);
    m.append_wide_char_argument(0x20ac);
    m
}

#[test]
fn a_game_message_survives_the_wire_with_every_argument_kind() {
    let m = every_argument_kind(GameMessageType::MsgLogicCrc, 3);
    let cmd = game_message_to_net(&m);
    assert_eq!(cmd.game_message_type, 1095);
    assert_eq!(cmd.args.len(), 11);
    // Through the packet codec and back.
    let back = net_to_game_message(3, &cmd).unwrap();
    assert_eq!(back, m);
    assert_eq!(back.player_index(), 3);
    // A type this build does not know is not a message.
    let mut bad = cmd.clone();
    bad.game_message_type = 99_999;
    assert!(net_to_game_message(0, &bad).is_none());
}

#[test]
fn the_network_range_is_the_open_range_between_the_markers() {
    assert!(!is_message_type_within_network_range(1000));
    assert!(is_message_type_within_network_range(1001));
    assert!(is_message_type_within_network_range(1095));
    assert!(!is_message_type_within_network_range(1999));
    assert!(!is_message_type_within_network_range(27));
}

type SharedNet = std::rc::Rc<std::cell::RefCell<VirtualNet>>; // determinism-ok: test network shared between peers

fn two_sessions(faults: Faults) -> (Vec<NetSession>, SharedNet) {
    // determinism-ok: test network shared between peers, not simulation state
    let net = std::rc::Rc::new(std::cell::RefCell::new(VirtualNet::new(5, faults)));
    let users: Vec<Option<User>> = (0..8)
        .map(|i| (i < 2).then(|| User::new(&format!("p{i}"), LOCALHOST, BASE_PORT + i as u16)))
        .collect();
    let mut out = Vec::new();
    for slot in 0..2usize {
        let cfg = zh_net::NetConfig::default();
        let mut cm = ConnectionManager::new(cfg.clone(), CommandIdGenerator::new(0));
        cm.attach_transport(Box::new(VirtualTransport::new(net.clone(), slot)));
        cm.set_local_address(LOCALHOST, BASE_PORT + slot as u16);
        assert!(cm.parse_user_list(&users, slot));
        let mut n = Network::new(cfg, cm);
        n.start_game();
        out.push(NetSession::new(n));
    }
    (out, net)
}

#[test]
fn orders_made_on_one_peer_run_on_both_for_the_same_frame_with_the_players_index() {
    let (mut s, net) = two_sessions(Faults::NONE);
    let mut frame = [0u32; 2];
    let mut ran: Vec<Vec<(u32, i32, i32)>> = vec![Vec::new(), Vec::new()];
    let mut now = 1i64;
    let mut sent = 0;
    for _ in 0..6000 {
        now += 4;
        net.borrow_mut().now_ms = now;
        for p in 0..2 {
            let mut list = Vec::new();
            // Peer 0 and 1 each make an order every ten frames; a non-network message stays local.
            if frame[p] >= 2 && frame[p] % 10 == 0 && sent < 40 + p {
                let mut m = GameMessage::new(GameMessageType::MsgLogicCrc, p as i32);
                m.append_integer_argument(frame[p] as i32);
                list.push(m);
                sent += 1;
                list.push(GameMessage::new(GameMessageType::MsgFrameTick, p as i32));
            }
            let tick = s[p].update(frame[p], now * 1_000_000, 30.0, list, &|slot| {
                Some(slot as i32)
            });
            if frame[p] % 10 == 0 && frame[p] >= 2 {
                assert!(
                    tick.local
                        .iter()
                        .all(|m| m.message_type() == GameMessageType::MsgFrameTick)
                        || tick.local.is_empty()
                );
            }
            if tick.frame_ready {
                for m in &tick.messages {
                    ran[p].push((frame[p], m.player_index(), m.get_argument(0).integer));
                }
                frame[p] += 1;
            }
        }
        if frame.iter().all(|&f| f > 400) {
            break;
        }
    }
    assert!(frame.iter().all(|&f| f > 400), "frames {frame:?}");
    let upto = frame[0].min(frame[1]) - 5;
    let a: Vec<_> = ran[0].iter().filter(|r| r.0 < upto).collect();
    let b: Vec<_> = ran[1].iter().filter(|r| r.0 < upto).collect();
    assert!(a.len() >= 38, "only {} orders ran", a.len());
    assert_eq!(a, b, "the two peers ran different orders");
    // Both players' orders arrive on both peers, each tagged with its maker.
    assert!(a.iter().any(|r| r.1 == 0) && a.iter().any(|r| r.1 == 1));
    // The order a player made on frame f runs on f + run-ahead on both.
    for r in &a {
        assert!(r.0 > r.2 as u32, "order of frame {} ran on {}", r.2, r.0);
    }
}
