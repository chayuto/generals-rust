//! Gate V2 for slice N1 (packet `NetPacket`): the packet codec, the command list, the wrapper
//! list and the transport's datagram format against `docs/golden_vectors/NetPacket.json`,
//! recorded by `tests/cpp_harness/gen_net_packet.cpp` from the reference `NetPacket`,
//! `NetCommandList`, `NetCommandWrapperList` and `Transport`.
//!
//! The generator below mirrors the one in the oracle; the order of the random draws is the
//! contract. The reference was recorded with 32-bit `WideChar`s, so the codec runs with
//! `WireFormat::WIDE32` here. The retail packet size is assumed (default features).
#![cfg(not(feature = "modern-networking"))]

use zh_common::golden_json::{get_i32, get_str, get_u32, get_u64};
use zh_common::io::recorder::{arg_type, ReplayArg};
use zh_net::command_list::NetCommandWrapperList;
use zh_net::command_msg::{
    NetAck, NetCommandBody, NetCommandMsg, NetCommandRef, NetGameCommand, NetWrapperCommand,
};
use zh_net::packet::{construct_big_command_list, construct_net_command_msg_from_raw_data};
use zh_net::transport::{decode_datagram, encode_datagram};
use zh_net::{CommandIdGenerator, NetPacket, WireFormat};

const JSON: &str = include_str!("../../../docs/golden_vectors/NetPacket.json");
const FMT: WireFormat = WireFormat::WIDE32;

struct Rng(u64);

impl Rng {
    fn seed(n: u64) -> Rng {
        Rng((n.wrapping_add(1)).wrapping_mul(0x9E37_79B9_7F4A_7C15))
    }
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 32) as u32
    }
    fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }
}

const KINDS: [i32; 26] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 14, 15, 16, 18, 19, 20, 21, 23, 24, 25, 26, 27, 28, 29,
];

fn gen_text(r: &mut Rng, small: bool) -> Vec<u32> {
    let x = r.below(100);
    let len = if small {
        r.below(41)
    } else if x < 90 {
        r.below(41)
    } else {
        100 + r.below(201)
    };
    (0..len).map(|_| 1 + r.below(65535)).collect()
}

fn gen_name(r: &mut Rng) -> Vec<u8> {
    const CH: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789_/.";
    let len = 1 + r.below(40);
    (0..len).map(|_| CH[r.below(39) as usize]).collect()
}

fn gen_real(r: &mut Rng) -> f32 {
    (r.below(2_000_001) as i32 - 1_000_000) as f32 / 1000.0f32
}

fn gen_arg(r: &mut Rng, kind: u8) -> ReplayArg {
    match kind {
        arg_type::INTEGER => ReplayArg::integer(r.next() as i32),
        arg_type::REAL => ReplayArg::real(gen_real(r)),
        arg_type::BOOLEAN => ReplayArg::boolean(r.below(2) != 0),
        arg_type::OBJECT_ID | arg_type::DRAWABLE_ID | arg_type::TEAM_ID | arg_type::TIMESTAMP => {
            ReplayArg::new(kind, &r.next().to_le_bytes())
        }
        arg_type::LOCATION => {
            let x = gen_real(r);
            let y = gen_real(r);
            let z = gen_real(r);
            ReplayArg::location(x, y, z)
        }
        arg_type::PIXEL => {
            let mut d = [0u8; 8];
            d[..4].copy_from_slice(&r.next().to_le_bytes());
            d[4..].copy_from_slice(&r.next().to_le_bytes());
            ReplayArg::new(kind, &d)
        }
        arg_type::PIXEL_REGION => {
            let mut d = [0u8; 16];
            for i in 0..4 {
                d[i * 4..i * 4 + 4].copy_from_slice(&r.next().to_le_bytes());
            }
            ReplayArg::new(kind, &d)
        }
        _ => ReplayArg::new(arg_type::WIDE_CHAR, &(r.next() & 0xFFFF).to_le_bytes()),
    }
}

fn gen_body(kind: i32, r: &mut Rng, small: bool) -> NetCommandBody {
    use NetCommandBody as B;
    match kind {
        0 | 1 | 2 => {
            let command_id = (r.next() & 0xFFFF) as u16;
            let ack = NetAck {
                command_id,
                original_player_id: r.below(8) as u8,
            };
            match kind {
                0 => B::AckBoth(ack),
                1 => B::AckStage1(ack),
                _ => B::AckStage2(ack),
            }
        }
        3 => B::Frame {
            command_count: r.below(20) as u16,
        },
        4 => {
            let game_message_type = r.below(2100) as i32;
            let x = r.below(100);
            let n = if small {
                r.below(7)
            } else if x < 70 {
                r.below(7)
            } else if x < 97 {
                7 + r.below(24)
            } else {
                120 + r.below(81)
            };
            let mut prev = 0u8;
            let mut args = Vec::new();
            for i in 0..n {
                let k = if i > 0 && r.below(100) < 60 {
                    prev
                } else {
                    r.below(11) as u8
                };
                prev = k;
                args.push(gen_arg(r, k));
            }
            B::Game(NetGameCommand {
                game_message_type,
                args,
            })
        }
        5 => B::PlayerLeave {
            leaving_player_id: r.below(8) as u8,
        },
        6 => {
            let average_latency = gen_real(r);
            B::RunAheadMetrics {
                average_latency,
                average_fps: r.below(200) as i32,
            }
        }
        7 => {
            let run_ahead = (r.next() & 0xFFFF) as u16;
            B::RunAhead {
                run_ahead,
                frame_rate: r.below(256) as u8,
            }
        }
        8 => B::DestroyPlayer {
            player_index: r.next(),
        },
        9 => B::KeepAlive,
        10 => B::DisconnectChat {
            text: gen_text(r, true),
        },
        11 => {
            let text = gen_text(r, small);
            B::Chat {
                text,
                player_mask: r.next() as i32,
            }
        }
        14 => B::Progress {
            percentage: r.below(101) as u8,
        },
        15 => B::LoadComplete,
        16 => B::TimeOutGameStart,
        17 => {
            let wrapped_command_id = (r.next() & 0xFFFF) as u16;
            let chunk_number = r.below(10);
            let num_chunks = 10 + r.below(10);
            let total_data_length = r.next() % 100_000;
            let data_offset = r.next() % 100_000;
            let len = r.below(40);
            let data = (0..len).map(|_| (r.next() & 0xFF) as u8).collect();
            B::Wrapper(NetWrapperCommand {
                wrapped_command_id,
                chunk_number,
                num_chunks,
                total_data_length,
                data_offset,
                data,
            })
        }
        18 => {
            let portable_filename = gen_name(r);
            let x = r.below(100);
            let len = if small {
                r.below(61)
            } else if x < 85 {
                r.below(61)
            } else {
                400 + r.below(1101)
            };
            let data = (0..len).map(|_| (r.next() & 0xFF) as u8).collect();
            B::File {
                portable_filename,
                data,
            }
        }
        19 => {
            let portable_filename = gen_name(r);
            let file_id = (r.next() & 0xFFFF) as u16;
            B::FileAnnounce {
                portable_filename,
                file_id,
                player_mask: r.below(256) as u8,
            }
        }
        20 => {
            let file_id = (r.next() & 0xFFFF) as u16;
            B::FileProgress {
                file_id,
                progress: r.next() as i32,
            }
        }
        21 => B::FrameResendRequest {
            frame_to_resend: r.next(),
        },
        23 => B::DisconnectKeepAlive,
        24 => {
            let slot = r.below(8) as u8;
            B::DisconnectPlayer {
                slot,
                disconnect_frame: r.next(),
            }
        }
        25 => B::PacketRouterQuery,
        26 => B::PacketRouterAck,
        27 => {
            let slot = r.below(8) as u8;
            B::DisconnectVote {
                slot,
                vote_frame: r.next(),
            }
        }
        28 => B::DisconnectFrame {
            disconnect_frame: r.next(),
        },
        29 => B::DisconnectScreenOff {
            new_frame: r.next(),
        },
        _ => panic!("kind {kind}"),
    }
}

fn fnv(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    h
}

const FNV0: u64 = 0xcbf2_9ce4_8422_2325;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn text_codes(t: &[u32]) -> String {
    t.iter().map(|c| format!("{c},")).collect()
}

fn dump_arg(a: &ReplayArg) -> String {
    let w = |i| a.word(i);
    match a.kind {
        arg_type::INTEGER => format!("i{}", w(0) as i32),
        arg_type::REAL => format!("r{:08x}", w(0)),
        arg_type::BOOLEAN => format!("b{}", a.bytes[0]),
        arg_type::OBJECT_ID => format!("o{}", w(0)),
        arg_type::DRAWABLE_ID => format!("d{}", w(0)),
        arg_type::TEAM_ID => format!("t{}", w(0)),
        arg_type::LOCATION => format!("l{:08x}:{:08x}:{:08x}", w(0), w(1), w(2)),
        arg_type::PIXEL => format!("p{}:{}", w(0) as i32, w(1) as i32),
        arg_type::PIXEL_REGION => format!(
            "g{}:{}:{}:{}",
            w(0) as i32,
            w(1) as i32,
            w(2) as i32,
            w(3) as i32
        ),
        arg_type::TIMESTAMP => format!("s{}", w(0)),
        arg_type::WIDE_CHAR => format!("w{}", w(0)),
        _ => "?".to_string(),
    }
}

/// The oracle's `dumpCommand`.
fn dump_command(r: &NetCommandRef) -> String {
    use NetCommandBody as B;
    let m = &r.command;
    let mut s = format!(
        "type={} id={} player={} frame={} relay={}",
        m.command_type() as i32,
        m.id,
        m.player_id,
        m.execution_frame,
        r.relay
    );
    match &m.body {
        B::AckBoth(a) | B::AckStage1(a) | B::AckStage2(a) => {
            s += &format!(" ack={} orig={}", a.command_id, a.original_player_id)
        }
        B::Frame { command_count } => s += &format!(" count={command_count}"),
        B::Game(g) => {
            s += &format!(" msg={} args=", g.game_message_type);
            for a in &g.args {
                s += &dump_arg(a);
                s += ";";
            }
        }
        B::PlayerLeave { leaving_player_id } => s += &format!(" leaving={leaving_player_id}"),
        B::RunAheadMetrics {
            average_latency,
            average_fps,
        } => {
            s += &format!(
                " latency={:08x} fps={}",
                average_latency.to_bits(),
                average_fps
            )
        }
        B::RunAhead {
            run_ahead,
            frame_rate,
        } => s += &format!(" runahead={run_ahead} rate={frame_rate}"),
        B::DestroyPlayer { player_index } => s += &format!(" index={player_index}"),
        B::DisconnectChat { text } => s += &format!(" text={}", text_codes(text)),
        B::Chat { text, player_mask } => {
            s += &format!(" mask={} text={}", player_mask, text_codes(text))
        }
        B::Progress { percentage } => s += &format!(" pct={percentage}"),
        B::Wrapper(w) => {
            s += &format!(
                " wrapped={} chunk={} of={} total={} len={} offset={} data={:016x}",
                w.wrapped_command_id,
                w.chunk_number,
                w.num_chunks,
                w.total_data_length,
                w.data.len(),
                w.data_offset,
                fnv(FNV0, &w.data)
            );
        }
        B::File {
            portable_filename,
            data,
        } => {
            s += &format!(
                " name={} len={} data={:016x}",
                String::from_utf8_lossy(portable_filename),
                data.len(),
                fnv(FNV0, data)
            )
        }
        B::FileAnnounce {
            portable_filename,
            file_id,
            player_mask,
        } => {
            s += &format!(
                " name={} file={} mask={}",
                String::from_utf8_lossy(portable_filename),
                file_id,
                player_mask
            )
        }
        B::FileProgress { file_id, progress } => {
            s += &format!(" file={file_id} progress={progress}")
        }
        B::FrameResendRequest { frame_to_resend } => s += &format!(" resend={frame_to_resend}"),
        B::DisconnectPlayer {
            slot,
            disconnect_frame,
        } => s += &format!(" slot={slot} frame={disconnect_frame}"),
        B::DisconnectVote { slot, vote_frame } => s += &format!(" slot={slot} vote={vote_frame}"),
        B::DisconnectFrame { disconnect_frame } => s += &format!(" frame2={disconnect_frame}"),
        B::DisconnectScreenOff { new_frame } => s += &format!(" newframe={new_frame}"),
        B::KeepAlive
        | B::DisconnectKeepAlive
        | B::PacketRouterQuery
        | B::PacketRouterAck
        | B::LoadComplete
        | B::TimeOutGameStart => {}
    }
    s
}

#[derive(Default)]
struct Scenario {
    packets: Vec<Vec<u8>>,
    lines: Vec<String>,
    reassembled: Vec<String>,
    commands: i32,
    fragments: i32,
}

#[derive(Clone, Copy)]
struct Last {
    kind: i32,
    player: u32,
    relay: u32,
    frame: u32,
    id: u32,
    ack: u32,
}

fn run_scenario(seed: u32, id_base: u16) -> Scenario {
    let mut sc = Scenario::default();
    let mut ids = CommandIdGenerator::new(id_base.wrapping_add(1));
    let mut r = Rng::seed(seed as u64);
    let mut player = r.below(8);
    let mut relay = r.below(256);
    let mut frame = r.below(100_000);
    let mut cur_id = r.below(65536);
    let n = 1 + r.below(40);
    let mut cmds: Vec<NetCommandRef> = Vec::new();
    let mut last = Last {
        kind: -1,
        player: 0,
        relay: 0,
        frame: 0,
        id: 0,
        ack: 0,
    };
    while (cmds.len() as u32) < n {
        if r.below(100) >= 70 {
            player = r.below(8);
        }
        if r.below(100) >= 80 {
            relay = r.below(256);
        }
        let fx = r.below(100);
        if fx >= 75 {
            frame = r.next();
        } else if fx >= 50 {
            frame = frame.wrapping_add(1);
        }
        let px = r.below(100);
        let kind = if px < 25 {
            4
        } else if px < 45 {
            3
        } else if px < 55 {
            r.below(3) as i32
        } else {
            KINDS[r.below(26) as usize]
        };
        let mut body = gen_body(kind, &mut r, false);
        let cx = r.below(100);
        let frame_chain = kind == 3 && last.kind == 3 && cx < 60;
        let ack_chain = kind <= 2 && last.kind == kind && cx < 60;
        if frame_chain {
            body = NetCommandBody::Frame { command_count: 0 };
            frame = last.frame.wrapping_add(1);
            player = last.player;
            relay = last.relay;
        }
        if ack_chain {
            if let NetCommandBody::AckBoth(a)
            | NetCommandBody::AckStage1(a)
            | NetCommandBody::AckStage2(a) = &mut body
            {
                a.command_id = last.ack.wrapping_add(1) as u16;
                a.original_player_id = last.id as u8;
            }
            player = last.player;
            relay = last.relay;
        }
        let (ack_id, orig) = match &body {
            NetCommandBody::AckBoth(a)
            | NetCommandBody::AckStage1(a)
            | NetCommandBody::AckStage2(a) => (a.command_id as u32, a.original_player_id as u32),
            _ => (0, 0),
        };
        let mut id = 0u32;
        if zh_net::NetCommandType::from_i32(kind).requires_command_id() {
            let ix = r.below(100);
            if frame_chain {
                id = last.id.wrapping_add(1) & 0xFFFF;
                cur_id = id;
            } else if ix < 80 {
                cur_id = (cur_id + 1) & 0xFFFF;
                id = cur_id;
            } else {
                cur_id = r.next() & 0xFFFF;
                id = cur_id;
            }
        }
        let msg = NetCommandMsg::with_header(body, player as u8, frame, id as u16);
        cmds.push(NetCommandRef::with_relay(msg, relay as u8));
        last = Last {
            kind,
            player,
            relay,
            frame,
            id: if kind <= 2 { orig } else { id },
            ack: ack_id,
        };
    }
    sc.commands = cmds.len() as i32;

    let mut pk = NetPacket::with_format(FMT);
    let flush = |pk: &mut NetPacket, packets: &mut Vec<Vec<u8>>| {
        if pk.length() > 0 {
            packets.push(pk.data().to_vec());
        }
        pk.reset();
    };
    for c in &cmds {
        if pk.add_command(c) {
            continue;
        }
        flush(&mut pk, &mut sc.packets);
        if pk.add_command(c) {
            continue;
        }
        let Some(big) = construct_big_command_list(c, FMT, &mut ids) else {
            continue;
        };
        for ch in big.iter() {
            sc.fragments += 1;
            if !pk.add_command(ch) {
                flush(&mut pk, &mut sc.packets);
                assert!(pk.add_command(ch));
            }
        }
    }
    flush(&mut pk, &mut sc.packets);

    let mut wl = NetCommandWrapperList::new();
    for bytes in &sc.packets {
        let dp = NetPacket::from_bytes(bytes, 0, 0, FMT);
        let list = dp.get_command_list().expect("packet decodes");
        for r in list.iter() {
            sc.lines.push(dump_command(r));
            if matches!(r.command.body, NetCommandBody::Wrapper(_)) {
                wl.process_wrapper(r);
            }
        }
        for r in wl.get_ready_commands(FMT).iter() {
            sc.reassembled.push(dump_command(r));
        }
    }
    sc
}

fn lines_hash(lines: &[String]) -> u64 {
    let mut h = FNV0;
    for l in lines {
        h = fnv(h, l.as_bytes());
        h = fnv(h, b"\n");
    }
    h
}

fn json_lines<'a>(prefix: &str) -> Vec<&'a str> {
    JSON.lines()
        .map(|l| l.trim().trim_end_matches(','))
        .filter(|l| l.starts_with(prefix))
        .collect()
}

#[test]
fn header_matches_the_recording_build() {
    assert!(JSON.contains("\"widechar_size\": 4"));
    assert!(JSON.contains("\"retail_compatible_networking\": 1"));
    assert!(JSON.contains(&format!(
        "\"max_packet_size\": {}",
        zh_net::defs::MAX_PACKET_SIZE
    )));
}

#[test]
fn every_command_kind_matches_in_both_layouts() {
    let lines = json_lines("{\"kind\"");
    assert_eq!(lines.len(), 27);
    for line in lines {
        let kind = get_i32(line, "kind").unwrap();
        let mut r = Rng::seed(5000 + kind as u64);
        let body = gen_body(kind, &mut r, true);
        let id = if zh_net::NetCommandType::from_i32(kind).requires_command_id() {
            77
        } else {
            0
        };
        let msg = NetCommandMsg::with_header(body, 3, 1234, id);
        let cref = NetCommandRef::with_relay(msg.clone(), 5);

        let mut pk = NetPacket::with_format(FMT);
        assert!(pk.add_command(&cref));
        assert_eq!(
            hex(pk.data()),
            get_str(line, "small").unwrap(),
            "small layout of kind {kind}"
        );

        let mut full = Vec::new();
        msg.copy_bytes_for_net_packet(&mut full, 5, FMT);
        assert_eq!(
            hex(&full),
            get_str(line, "full").unwrap(),
            "full layout of kind {kind}"
        );
        assert_eq!(
            msg.size_for_net_packet(FMT) as i32,
            get_i32(line, "size_full").unwrap()
        );

        let back = construct_net_command_msg_from_raw_data(&full, full.len() as u16, FMT)
            .unwrap()
            .unwrap();
        assert_eq!(
            dump_command(&back),
            get_str(line, "full_decoded").unwrap(),
            "decoded full layout of kind {kind}"
        );
    }
}

#[test]
fn seeded_scenarios_match_bytes_decoding_and_reassembly() {
    let lines = zh_common::golden_json::extract_vector_lines(JSON);
    assert_eq!(lines.len(), 1000);
    let (mut packets, mut fragments, mut reassembled) = (0, 0, 0);
    for line in lines {
        let seed = get_i32(line, "seed").unwrap() as u32;
        let id_base = get_u32(line, "id_base").unwrap() as u16;
        let sc = run_scenario(seed, id_base);
        let mut bytes_hash = FNV0;
        for p in &sc.packets {
            bytes_hash = fnv(bytes_hash, &(p.len() as u32).to_le_bytes());
            bytes_hash = fnv(bytes_hash, p);
        }
        assert_eq!(
            sc.commands,
            get_i32(line, "commands").unwrap(),
            "seed {seed}"
        );
        assert_eq!(
            sc.fragments,
            get_i32(line, "fragments").unwrap(),
            "seed {seed}"
        );
        assert_eq!(
            sc.packets.len() as i32,
            get_i32(line, "packets").unwrap(),
            "seed {seed}: packet count"
        );
        assert_eq!(
            bytes_hash,
            get_u64(line, "bytes_hash").unwrap(),
            "seed {seed}: packet bytes"
        );
        assert_eq!(
            sc.lines.len() as i32,
            get_i32(line, "decoded").unwrap(),
            "seed {seed}: decoded count"
        );
        assert_eq!(
            lines_hash(&sc.lines),
            get_u64(line, "decoded_hash").unwrap(),
            "seed {seed}: decoded commands"
        );
        assert_eq!(
            sc.reassembled.len() as i32,
            get_i32(line, "reassembled").unwrap(),
            "seed {seed}: reassembled count"
        );
        assert_eq!(
            lines_hash(&sc.reassembled),
            get_u64(line, "reassembled_hash").unwrap(),
            "seed {seed}: reassembled commands"
        );
        packets += sc.packets.len();
        fragments += sc.fragments;
        reassembled += sc.reassembled.len();
    }
    // The scenarios must reach the interesting paths, not just agree.
    assert!(
        packets > 2000 && fragments > 500 && reassembled > 150,
        "{packets} {fragments} {reassembled}"
    );
}

#[test]
fn detail_seeds_match_in_the_clear() {
    for line in json_lines("{\"detail_seed\"") {
        let seed = get_i32(line, "detail_seed").unwrap() as u32;
        let id_base = get_u32(line, "id_base").unwrap() as u16;
        let sc = run_scenario(seed, id_base);
        let packets: Vec<String> = sc.packets.iter().map(|p| hex(p)).collect();
        let want_packets =
            &line[line.find("\"packets\": [").unwrap() + 12..line.find("], \"lines\"").unwrap()];
        let got_packets = packets
            .iter()
            .map(|p| format!("\"{p}\""))
            .collect::<Vec<_>>()
            .join(", ");
        assert_eq!(got_packets, want_packets, "seed {seed}");
        let want_lines = &line[line.find("\"lines\": [").unwrap() + 10..line.rfind("]}").unwrap()];
        let got_lines = sc
            .lines
            .iter()
            .map(|l| format!("\"{l}\""))
            .collect::<Vec<_>>()
            .join(", ");
        assert_eq!(got_lines, want_lines, "seed {seed}");
    }
}

#[test]
fn datagram_bytes_match_transport_queue_send() {
    let lines = json_lines("{\"wire_seed\"");
    assert_eq!(lines.len(), 300);
    for line in lines {
        let i = get_i32(line, "wire_seed").unwrap() as u64;
        let mut r = Rng::seed(9000 + i);
        let len = 1 + r.below(476);
        let payload: Vec<u8> = (0..len).map(|_| (r.next() & 0xFF) as u8).collect();
        let wire = encode_datagram(&payload);
        assert_eq!(wire.len() as u32, len + 6);
        assert_eq!(
            fnv(FNV0, &wire),
            get_u64(line, "hash").unwrap(),
            "wire seed {i}"
        );
        // The oracle prints 12 bytes even of a shorter datagram; what lies past it is not ours.
        assert!(get_str(line, "head")
            .unwrap()
            .starts_with(&hex(&wire[..wire.len().min(12)])));
        assert_eq!(decode_datagram(&wire).as_deref(), Some(&payload[..]));
    }
}
