//! Unit tests for `zh_net` that need no oracle: round trips of every command kind, the repeat
//! compression, fragmentation under loss and reordering, the command list order, fuzzing of the
//! decoder, and a UDP send and receive over the loopback interface (127.0.0.1 only).
#![cfg(not(feature = "modern-networking"))]

use std::net::UdpSocket;
use std::time::{Duration, Instant};

use zh_common::io::recorder::ReplayArg;
use zh_net::command_list::NetCommandList;
use zh_net::command_msg::{
    NetAck, NetCommandBody as B, NetCommandMsg, NetCommandRef, NetGameCommand, NetWrapperCommand,
};
use zh_net::defs::MAX_PACKET_SIZE;
use zh_net::packet::{construct_big_command_list, construct_net_command_msg_from_raw_data};
use zh_net::transport::{decode_datagram, decrypt_buf, encode_datagram, encrypt_buf};
use zh_net::{
    CommandIdGenerator, NetCommandType, NetCommandWrapperList, NetPacket, Transport, WireFormat,
};

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
    fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }
}

fn one_of_each() -> Vec<B> {
    vec![
        B::AckBoth(NetAck {
            command_id: 500,
            original_player_id: 2,
        }),
        B::AckStage1(NetAck {
            command_id: 501,
            original_player_id: 3,
        }),
        B::AckStage2(NetAck {
            command_id: 502,
            original_player_id: 4,
        }),
        B::Frame { command_count: 7 },
        B::Game(NetGameCommand {
            game_message_type: 1049,
            args: vec![
                ReplayArg::integer(-5),
                ReplayArg::real(1.5),
                ReplayArg::boolean(true),
                ReplayArg::object_id(77),
                ReplayArg::location(1.0, 2.0, 3.0),
                ReplayArg::new(
                    zh_common::io::recorder::arg_type::WIDE_CHAR,
                    &0x263au32.to_le_bytes(),
                ),
            ],
        }),
        B::PlayerLeave {
            leaving_player_id: 3,
        },
        B::RunAheadMetrics {
            average_latency: 0.25,
            average_fps: 29,
        },
        B::RunAhead {
            run_ahead: 20,
            frame_rate: 30,
        },
        B::DestroyPlayer { player_index: 6 },
        B::KeepAlive,
        B::DisconnectChat {
            text: "gg wp".chars().map(|c| c as u32).collect(),
        },
        B::Chat {
            text: "hello \u{263a}".chars().map(|c| c as u32).collect(),
            player_mask: 0x0f,
        },
        B::Progress { percentage: 64 },
        B::LoadComplete,
        B::TimeOutGameStart,
        B::Wrapper(NetWrapperCommand {
            wrapped_command_id: 9,
            chunk_number: 1,
            num_chunks: 3,
            total_data_length: 30,
            data_offset: 10,
            data: vec![1, 2, 3, 4],
        }),
        B::File {
            portable_filename: b"Maps/Test/Test.map".to_vec(),
            data: vec![9, 8, 7],
        },
        B::FileAnnounce {
            portable_filename: b"Maps/Test/Test.map".to_vec(),
            file_id: 12,
            player_mask: 0x06,
        },
        B::FileProgress {
            file_id: 12,
            progress: 75,
        },
        B::FrameResendRequest {
            frame_to_resend: 1200,
        },
        B::DisconnectKeepAlive,
        B::DisconnectPlayer {
            slot: 2,
            disconnect_frame: 4000,
        },
        B::PacketRouterQuery,
        B::PacketRouterAck,
        B::DisconnectVote {
            slot: 5,
            vote_frame: 4010,
        },
        B::DisconnectFrame {
            disconnect_frame: 4020,
        },
        B::DisconnectScreenOff { new_frame: 4030 },
    ]
}

fn fresh_ids(bodies: &[B]) -> Vec<NetCommandRef> {
    // Distinct ids, so that none is dropped as a duplicate; only commands that carry one use it.
    bodies
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let id = if b.command_type().requires_command_id() {
                100 + i as u16
            } else {
                0
            };
            NetCommandRef::with_relay(
                NetCommandMsg::with_header(b.clone(), 3, 900 + i as u32, id),
                0x0c,
            )
        })
        .collect()
}

#[test]
fn every_kind_round_trips_in_retail_format() {
    for fmt in [WireFormat::RETAIL, WireFormat::WIDE32] {
        for body in one_of_each() {
            let r = fresh_ids(std::slice::from_ref(&body)).remove(0);
            let mut pk = NetPacket::with_format(fmt);
            assert!(pk.add_command(&r), "{:?}", body.command_type());
            let back = NetPacket::from_bytes(pk.data(), 0, 0, fmt)
                .get_command_list()
                .unwrap();
            assert_eq!(back.length(), 1, "{:?}", body.command_type());
            let got = back.get(0).unwrap();
            assert_eq!(
                got.command.body,
                body,
                "{:?} via {:?}",
                body.command_type(),
                fmt
            );
            // An acknowledgement carries neither a relay nor a frame.
            if body.small_select().relay {
                assert_eq!(got.relay, r.relay);
            }
            assert_eq!(got.command.player_id, r.command.player_id);
            // The frame travels only with the commands whose layout has it.
            if body.small_select().frame {
                assert_eq!(got.command.execution_frame, r.command.execution_frame);
            }
            if body.command_type().requires_command_id() {
                assert_eq!(got.command.id, r.command.id);
            }
        }
    }
}

#[test]
fn every_kind_round_trips_through_the_full_layout() {
    for body in one_of_each() {
        let r = fresh_ids(std::slice::from_ref(&body)).remove(0);
        let mut bytes = Vec::new();
        let n = r
            .command
            .copy_bytes_for_net_packet(&mut bytes, r.relay, WireFormat::RETAIL);
        assert_eq!(n, r.command.size_for_net_packet(WireFormat::RETAIL));
        let back =
            construct_net_command_msg_from_raw_data(&bytes, bytes.len() as u16, WireFormat::RETAIL)
                .unwrap()
                .unwrap();
        assert_eq!(back.command.body, body);
        assert_eq!(back.command.player_id, r.command.player_id);
    }
}

#[test]
fn a_wide_character_is_two_bytes_in_the_retail_format() {
    let chat = B::Chat {
        text: vec![0x41, 0x263a],
        player_mask: 1,
    };
    let msg = NetCommandMsg::with_header(chat, 0, 0, 1);
    let mut b16 = Vec::new();
    let mut b32 = Vec::new();
    msg.copy_bytes_for_net_packet(&mut b16, 0, WireFormat::RETAIL);
    msg.copy_bytes_for_net_packet(&mut b32, 0, WireFormat::WIDE32);
    assert_eq!(b32.len() - b16.len(), 2 * 2);
}

#[test]
fn consecutive_frames_and_acks_collapse_into_repeat_bytes() {
    let mut pk = NetPacket::new();
    for i in 0..10u16 {
        let msg =
            NetCommandMsg::with_header(B::Frame { command_count: 0 }, 1, 100 + i as u32, 50 + i);
        assert!(pk.add_command(&NetCommandRef::with_relay(msg, 2)));
    }
    // The first command carries every field; the other nine are one `Z` each.
    let first = 2 + 2 + 5 + 2 + 3 + 1 + 2;
    assert_eq!(pk.length(), first + 9);
    assert_eq!(&pk.data()[first..], &[b'Z'; 9]);
    let list = pk.num_commands();
    assert_eq!(list, 10);
    let back = NetPacket::from_bytes(pk.data(), 0, 0, WireFormat::RETAIL)
        .get_command_list()
        .unwrap();
    assert_eq!(back.length(), 10);
    for (i, r) in back.iter().enumerate() {
        assert_eq!(r.command.execution_frame, 100 + i as u32);
        assert_eq!(r.command.id, 50 + i as u16);
        assert_eq!(r.relay, 2);
    }

    let mut pk = NetPacket::new();
    for i in 0..6u16 {
        let msg = NetCommandMsg::with_header(
            B::AckStage2(NetAck {
                command_id: 300 + i,
                original_player_id: 4,
            }),
            1,
            0,
            0,
        );
        assert!(pk.add_command(&NetCommandRef::with_relay(msg, 0)));
    }
    let back = NetPacket::from_bytes(pk.data(), 0, 0, WireFormat::RETAIL)
        .get_command_list()
        .unwrap();
    let ids: Vec<u16> = back
        .iter()
        .map(|r| match &r.command.body {
            B::AckStage2(a) => a.command_id,
            _ => panic!(),
        })
        .collect();
    assert_eq!(ids, vec![300, 301, 302, 303, 304, 305]);
}

#[test]
fn a_packet_never_exceeds_the_packet_size() {
    let mut pk = NetPacket::new();
    let mut n = 0;
    loop {
        let body = B::Chat {
            text: vec![0x61; 40],
            player_mask: n,
        };
        let msg = NetCommandMsg::with_header(body, 1, 5, 10 + n as u16);
        if !pk.add_command(&NetCommandRef::with_relay(msg, 1)) {
            break;
        }
        n += 1;
        assert!(pk.length() <= MAX_PACKET_SIZE);
    }
    assert!(n > 3);
    let back = NetPacket::from_bytes(pk.data(), 0, 0, WireFormat::RETAIL)
        .get_command_list()
        .unwrap();
    assert_eq!(back.length(), n as usize);
}

fn big_file(len: usize, id: u16) -> NetCommandRef {
    let data: Vec<u8> = (0..len).map(|i| (i * 7 + 3) as u8).collect();
    let body = B::File {
        portable_filename: b"Maps/Big/Big.map".to_vec(),
        data,
    };
    NetCommandRef::with_relay(NetCommandMsg::with_header(body, 2, 0, id), 0x03)
}

fn fragments_as_packets(r: &NetCommandRef, ids: &mut CommandIdGenerator) -> Vec<Vec<u8>> {
    let list = construct_big_command_list(r, WireFormat::RETAIL, ids).expect("wrappable");
    list.iter()
        .map(|ch| {
            let mut pk = NetPacket::new();
            assert!(pk.add_command(ch), "a fragment fits an empty packet");
            pk.data().to_vec()
        })
        .collect()
}

#[test]
fn an_oversize_command_fragments_and_reassembles() {
    let original = big_file(3000, 41);
    let mut ids = CommandIdGenerator::new(1000);
    let packets = fragments_as_packets(&original, &mut ids);
    assert!(packets.len() > 6);
    assert!(packets.iter().all(|p| p.len() <= MAX_PACKET_SIZE));
    let mut wl = NetCommandWrapperList::new();
    for (i, p) in packets.iter().enumerate() {
        let list = NetPacket::from_bytes(p, 0, 0, WireFormat::RETAIL)
            .get_command_list()
            .unwrap();
        for r in list.iter() {
            wl.process_wrapper(r);
        }
        let ready = wl.get_ready_commands(WireFormat::RETAIL);
        if i + 1 < packets.len() {
            assert!(ready.is_empty());
            assert!(wl.percent_complete(41) < 100);
        } else {
            assert_eq!(ready.length(), 1);
            let got = ready.get(0).unwrap();
            assert_eq!(got.command.body, original.command.body);
            assert_eq!(got.command.id, 41);
            assert_eq!(got.relay, 0x03);
        }
    }
    // Fragment ids come from the generator, in order.
    assert_eq!(ids.next_id(), 1000 + packets.len() as u16);
}

#[test]
fn fragments_survive_reordering_duplication_and_loss_with_resend() {
    let mut rng = Lcg(7);
    for round in 0..40 {
        let len = 500 + rng.below(6000) as usize;
        let original = big_file(len, 100 + round);
        let mut ids = CommandIdGenerator::new(rng.below(65536) as u16);
        let packets = fragments_as_packets(&original, &mut ids);
        // First delivery: shuffled, about a third dropped, some duplicated.
        let mut order: Vec<usize> = (0..packets.len()).collect();
        for i in (1..order.len()).rev() {
            order.swap(i, rng.below(i as u32 + 1) as usize);
        }
        let mut wl = NetCommandWrapperList::new();
        let mut delivered = vec![false; packets.len()];
        let mut done = None;
        let deliver =
            |idx: usize, wl: &mut NetCommandWrapperList, done: &mut Option<NetCommandRef>| {
                let list = NetPacket::from_bytes(&packets[idx], 0, 0, WireFormat::RETAIL)
                    .get_command_list()
                    .unwrap();
                for r in list.iter() {
                    wl.process_wrapper(r);
                }
                let ready = wl.get_ready_commands(WireFormat::RETAIL);
                if let Some(r) = ready.get(0) {
                    assert!(done.is_none(), "a command completes once");
                    *done = Some(r.clone());
                }
            };
        for &idx in &order {
            if rng.below(3) == 0 {
                continue;
            }
            deliver(idx, &mut wl, &mut done);
            delivered[idx] = true;
            if rng.below(4) == 0 {
                deliver(idx, &mut wl, &mut done);
            }
        }
        let all = delivered.iter().all(|&d| d);
        assert_eq!(done.is_some(), all, "complete only if nothing was lost");
        // Resend what was lost, as the sender does until it is acknowledged.
        for idx in 0..packets.len() {
            if !delivered[idx] {
                deliver(idx, &mut wl, &mut done);
            }
        }
        let got = done.expect("complete after the resend");
        assert_eq!(got.command.body, original.command.body);
    }
}

#[test]
fn a_command_without_an_id_cannot_be_wrapped() {
    let body = B::DisconnectChat {
        text: vec![0x61; 200],
    };
    let r = NetCommandRef::new(NetCommandMsg::with_header(body, 1, 0, 0));
    let mut ids = CommandIdGenerator::default();
    assert!(construct_big_command_list(&r, WireFormat::RETAIL, &mut ids).is_none());
    assert!(!NetCommandType::DisconnectChat.requires_command_id());
}

#[test]
fn the_command_list_orders_by_type_player_and_id_and_drops_duplicates() {
    let mut list = NetCommandList::new();
    let mk = |body: B, player: u8, id: u16| NetCommandMsg::with_header(body, player, 0, id);
    let adds = [
        mk(B::Frame { command_count: 0 }, 2, 12),
        mk(B::Game(NetGameCommand::default()), 1, 30),
        mk(B::Frame { command_count: 0 }, 1, 11),
        mk(B::Game(NetGameCommand::default()), 1, 29),
        mk(B::Frame { command_count: 0 }, 2, 12),
        mk(B::Game(NetGameCommand::default()), 3, 5),
        mk(
            B::AckBoth(NetAck {
                command_id: 8,
                original_player_id: 1,
            }),
            1,
            0,
        ),
        mk(
            B::AckBoth(NetAck {
                command_id: 8,
                original_player_id: 1,
            }),
            1,
            0,
        ),
        mk(B::Frame { command_count: 0 }, 1, 10),
    ];
    let mut added = 0;
    for m in &adds {
        if list.add_message(m, 0).is_some() {
            added += 1;
        }
    }
    assert_eq!(added, 7, "two duplicates were dropped");
    let keys: Vec<(i32, u8, i32)> = list
        .iter()
        .map(|r| {
            (
                r.command.command_type() as i32,
                r.command.player_id,
                r.command.sort_number(),
            )
        })
        .collect();
    let mut sorted = keys.clone();
    sorted.sort();
    assert_eq!(keys, sorted);
    assert_eq!(keys[0].0, 0, "acknowledgements first");
    assert_eq!(
        list.find_message_by_id(29, 1),
        Some(list.iter().position(|r| r.command.id == 29).unwrap())
    );
    // Remove keeps the list consistent.
    let idx = list.find_message_by_id(11, 1).unwrap();
    assert!(list.remove_message(idx).is_some());
    assert_eq!(list.length(), 6);
    assert!(list
        .add_message(&mk(B::Frame { command_count: 0 }, 1, 11), 0)
        .is_some());
}

#[test]
fn the_decoder_never_panics_on_garbage() {
    let mut rng = Lcg(99);
    let markers = *b"TRFPCDZ";
    for _ in 0..20000 {
        let len = rng.below(80) as usize;
        let data: Vec<u8> = (0..len)
            .map(|_| {
                if rng.below(3) == 0 {
                    markers[rng.below(7) as usize]
                } else {
                    rng.next() as u8
                }
            })
            .collect();
        for fmt in [WireFormat::RETAIL, WireFormat::WIDE32] {
            let _ = NetPacket::from_bytes(&data, 0, 0, fmt).get_command_list();
            let _ = construct_net_command_msg_from_raw_data(&data, len as u16, fmt);
        }
    }
    // Wrapper fragments that lie about their sizes.
    let mut wl = NetCommandWrapperList::new();
    for i in 0..200u32 {
        let w = NetWrapperCommand {
            wrapped_command_id: (i % 5) as u16,
            chunk_number: rng.next() % 8,
            num_chunks: rng.below(8),
            total_data_length: if i % 7 == 0 { u32::MAX } else { rng.below(300) },
            data_offset: rng.next() % 400,
            data: vec![1; rng.below(50) as usize],
        };
        let r = NetCommandRef::new(NetCommandMsg::with_header(B::Wrapper(w), 0, 0, i as u16));
        wl.process_wrapper(&r);
        let _ = wl.get_ready_commands(WireFormat::RETAIL);
    }
}

#[test]
fn the_obfuscation_leaves_the_tail_and_inverts() {
    let mut rng = Lcg(5);
    for len in 0..64usize {
        let original: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
        let mut buf = original.clone();
        encrypt_buf(&mut buf);
        let whole = len / 4 * 4;
        assert_eq!(
            &buf[whole..],
            &original[whole..],
            "the bytes after the last word are not touched"
        );
        if whole > 0 {
            assert_ne!(&buf[..whole], &original[..whole]);
        }
        decrypt_buf(&mut buf);
        assert_eq!(buf, original);
    }
}

#[test]
fn a_datagram_with_a_flipped_bit_or_a_wrong_size_is_not_ours() {
    let payload: Vec<u8> = (0..100u8).collect();
    let wire = encode_datagram(&payload);
    assert_eq!(decode_datagram(&wire).as_deref(), Some(&payload[..]));
    for i in 0..wire.len() {
        let mut bad = wire.clone();
        bad[i] ^= 0x10;
        assert_eq!(decode_datagram(&bad), None, "flipped bit in byte {i}");
    }
    assert_eq!(decode_datagram(&wire[..6]), None);
    assert_eq!(decode_datagram(&[]), None);
}

const LOOPBACK: u32 = 0x7F00_0001;

fn pump(
    a: &mut Transport,
    b: &mut Transport,
    mut done: impl FnMut(&mut Transport, &mut Transport) -> bool,
) {
    let start = Instant::now();
    let mut now = 0u32;
    while !done(a, b) {
        assert!(start.elapsed() < Duration::from_secs(5), "timed out");
        a.update(now);
        b.update(now);
        now += 10;
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn packets_travel_over_the_loopback_interface() {
    let mut a = Transport::new();
    let mut b = Transport::new();
    a.init(LOOPBACK, 0, 0).unwrap();
    b.init(LOOPBACK, 0, 0).unwrap();
    assert!(a.is_open() && b.is_open());
    assert_ne!(a.port(), b.port());

    // A real packet from the codec, there and back.
    let mut pk = NetPacket::new();
    let msg = NetCommandMsg::with_header(
        B::Chat {
            text: "ping".chars().map(|c| c as u32).collect(),
            player_mask: 3,
        },
        1,
        0,
        1,
    );
    assert!(pk.add_command(&NetCommandRef::with_relay(msg, 1)));
    assert!(a.queue_send(LOOPBACK, b.port(), pk.data()));
    assert!(
        !a.queue_send(LOOPBACK, b.port(), &[]),
        "empty packets are refused"
    );
    assert!(
        !a.queue_send(LOOPBACK, b.port(), &vec![0u8; MAX_PACKET_SIZE + 1]),
        "oversize packets are refused"
    );

    pump(&mut a, &mut b, |_, b| {
        b.in_buffer.iter().any(|s| s.is_some())
    });
    let got = b.take_incoming().expect("a packet arrived");
    assert_eq!(got.data, pk.data());
    assert_eq!(got.addr, LOOPBACK);
    assert_eq!(got.port, a.port());
    assert!(b.take_incoming().is_none());
    assert!(
        a.out_buffer.iter().all(|s| s.is_none()),
        "sent packets leave the queue"
    );
    let back = NetPacket::from_bytes(&got.data, got.addr, got.port, WireFormat::RETAIL)
        .get_command_list()
        .unwrap();
    assert_eq!(back.length(), 1);

    // Many packets, in order of arrival of the queue slots.
    for i in 0..50u8 {
        assert!(b.queue_send(LOOPBACK, a.port(), &[i, i, i, i, i]));
    }
    pump(&mut a, &mut b, |a, _| {
        a.in_buffer.iter().filter(|s| s.is_some()).count() == 50
    });
    let mut seen: Vec<u8> = Vec::new();
    while let Some(m) = a.take_incoming() {
        seen.push(m.data[0]);
    }
    seen.sort();
    assert_eq!(seen, (0..50u8).collect::<Vec<_>>());

    // Fragments of a command, across the socket, reassembled.
    let original = big_file(2500, 7);
    let mut ids = CommandIdGenerator::new(0);
    for p in fragments_as_packets(&original, &mut ids) {
        assert!(a.queue_send(LOOPBACK, b.port(), &p));
    }
    let mut wl = NetCommandWrapperList::new();
    let mut result = None;
    pump(&mut a, &mut b, |_, b| {
        while let Some(m) = b.take_incoming() {
            let list = NetPacket::from_bytes(&m.data, m.addr, m.port, WireFormat::RETAIL)
                .get_command_list()
                .unwrap();
            for r in list.iter() {
                wl.process_wrapper(r);
            }
            if let Some(r) = wl.get_ready_commands(WireFormat::RETAIL).get(0) {
                result = Some(r.clone());
            }
        }
        result.is_some()
    });
    assert_eq!(result.unwrap().command.body, original.command.body);
}

#[test]
fn datagrams_that_are_not_ours_are_counted_and_dropped() {
    let mut b = Transport::new();
    b.init(LOOPBACK, 0, 0).unwrap();
    let stranger = UdpSocket::bind("127.0.0.1:0").unwrap();
    let dest = format!("127.0.0.1:{}", b.port());
    stranger.send_to(b"hello, who is this", &dest).unwrap();
    let mut bad_crc = encode_datagram(&[1, 2, 3, 4, 5, 6, 7, 8]);
    bad_crc[9] ^= 0x01;
    stranger.send_to(&bad_crc, &dest).unwrap();
    stranger
        .send_to(&encode_datagram(&[1, 2, 3, 4, 5, 6, 7, 8]), &dest)
        .unwrap();

    let start = Instant::now();
    let mut now = 0u32;
    // Statistics are per second, so move the clock on to roll the slot over after receiving.
    while b.in_buffer.iter().all(|s| s.is_none()) {
        assert!(start.elapsed() < Duration::from_secs(5), "timed out");
        b.update(now);
        now += 10;
        std::thread::sleep(Duration::from_millis(2));
    }
    let good = b.take_incoming().unwrap();
    assert_eq!(good.data, vec![1, 2, 3, 4, 5, 6, 7, 8]);
    assert!(
        b.take_incoming().is_none(),
        "the two bad datagrams were dropped"
    );
    b.update(2000);
    assert!(b.unknown_packets_per_second() > 0.0);
    assert!(b.incoming_packets_per_second() > 0.0);
}
