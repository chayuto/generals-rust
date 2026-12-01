//! Gate V2 for slice N2 (packet `NetFrames`): the frame-ready decision, the connection's command
//! queue, the cushion minimum and the router's run-ahead arithmetic against
//! `docs/golden_vectors/NetFrames.json`, recorded by `tests/cpp_harness/gen_net_frames.cpp` from
//! the reference `FrameDataManager`, `Connection`, `FrameMetrics` and `ConnectionManager`.
//!
//! Parts A to C mirror the generator in the oracle; the order of the random draws is the
//! contract. Part D carries its inputs in the JSON. What the reference cannot be driven through
//! without the wall clock (`doPerFrameMetrics`, `processLatencyResponse`, `doSend`) is covered by
//! the virtual-network simulator in `lockstep_sim.rs`.
#![cfg(not(feature = "modern-networking"))]

use zh_common::golden_json::{get_i32, get_str, get_u32, get_u64};
use zh_common::io::recorder::ReplayArg;
use zh_net::command_list::NetCommandList;
use zh_net::command_msg::{NetCommandBody, NetCommandMsg, NetGameCommand};
use zh_net::connection::Connection;
use zh_net::frame_data::{FrameDataManager, FrameDataReturnType};
use zh_net::frame_metrics::FrameMetrics;
use zh_net::{CommandIdGenerator, ConnectionManager, NetConfig, Tick, User};

const JSON: &str = include_str!("../../../docs/golden_vectors/NetFrames.json");
const FNV0: u64 = 0xcbf2_9ce4_8422_2325;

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

/// A transcript: every value hashed as 8 bytes (little endian), and kept.
struct Transcript {
    h: u64,
    v: Vec<u64>,
}

impl Transcript {
    fn new() -> Transcript {
        Transcript {
            h: FNV0,
            v: Vec::new(),
        }
    }
    fn rec(&mut self, x: u64) {
        for b in x.to_le_bytes() {
            self.h ^= b as u64;
            self.h = self.h.wrapping_mul(0x100_0000_01b3);
        }
        self.v.push(x);
    }
}

fn mkcmd(sel: u32, a: u32, b: u32, player: u8, id: u16, frame: u32) -> NetCommandMsg {
    let body = match sel {
        0 => NetCommandBody::Game(NetGameCommand {
            game_message_type: (a % 2100) as i32,
            args: vec![ReplayArg::integer(b as i32)],
        }),
        1 => NetCommandBody::Frame {
            command_count: (a % 20) as u16,
        },
        2 => NetCommandBody::PlayerLeave {
            leaving_player_id: (a % 8) as u8,
        },
        _ => NetCommandBody::RunAhead {
            run_ahead: (a % 64) as u16,
            frame_rate: (b % 31) as u8,
        },
    };
    NetCommandMsg::with_header(body, player, frame, id)
}

fn rec_list(t: &mut Transcript, l: &NetCommandList) {
    let mut n = 0u64;
    for r in l.iter() {
        t.rec(r.command.command_type() as i32 as u64);
        t.rec(r.command.id as u64);
        t.rec(r.command.player_id as u64);
        t.rec(r.command.execution_frame as u64);
        t.rec(r.relay as u64);
        n += 1;
    }
    t.rec(n);
}

/// The lines of one section of the JSON (`"frame_data": [` and so on).
fn section<'a>(name: &str) -> Vec<&'a str> {
    let head = format!("\"{name}\": [");
    let mut out = Vec::new();
    let mut inside = false;
    for line in JSON.lines() {
        let t = line.trim();
        if t.contains(&head) {
            inside = true;
            continue;
        }
        if inside {
            if t.starts_with(']') {
                break;
            }
            out.push(t.trim_end_matches(','));
        }
    }
    out
}

fn transcript_of(line: &str) -> Option<Vec<u64>> {
    get_str(line, "transcript").map(|s| s.split(',').map(|x| x.parse().unwrap()).collect())
}

struct FdResult {
    t: Transcript,
    ready: i32,
    notready: i32,
    resend: i32,
}

fn run_frame_data(seed: u32) -> FdResult {
    let mut out = FdResult {
        t: Transcript::new(),
        ready: 0,
        notready: 0,
        resend: 0,
    };
    let mut r = Rng::seed(seed as u64);
    let cfg = NetConfig::default();
    let mut m = FrameDataManager::new(seed & 1 != 0, &cfg);
    m.init();
    let base = r.below(1000);
    for _ in 0..120 {
        let a = r.below(100);
        let frame = base + r.below(48);
        let b = r.next();
        let c = r.next();
        let t = &mut out.t;
        if a < 40 {
            let msg = mkcmd(
                b % 4,
                c,
                b >> 8,
                (c % 8) as u8,
                ((b >> 4) % 30) as u16,
                frame,
            );
            m.add_net_command_msg(&msg);
            t.rec(m.command_count(frame) as u64);
            t.rec(m.frame_command_count(frame) as u64);
        } else if a < 60 {
            m.set_frame_command_count(frame, b % 5);
            t.rec(m.frame_command_count(frame) as u64);
        } else if a < 80 {
            let ret = m.all_commands_ready(frame);
            t.rec(ret as i32 as u64);
            match ret {
                FrameDataReturnType::Ready => out.ready += 1,
                FrameDataReturnType::Resend => out.resend += 1,
                FrameDataReturnType::NotReady => out.notready += 1,
            }
            t.rec(m.command_count(frame) as u64);
            t.rec(m.frame_command_count(frame) as u64);
        } else if a < 85 {
            m.reset_frame(frame, b & 1 != 0);
            t.rec(m.command_count(frame) as u64);
            t.rec(m.frame_command_count(frame) as u64);
        } else if a < 90 {
            let n = b % 6;
            m.zero_frames(frame, n);
            for i in 0..n {
                t.rec(m.command_count(frame + i) as u64);
                t.rec(m.frame_command_count(frame + i) as u64);
            }
        } else if a < 93 {
            m.set_quit_frame(frame);
            t.rec(m.is_quitting() as u64);
            t.rec(m.quit_frame() as u64);
        } else if a < 98 {
            rec_list(t, m.frame_command_list(frame));
        } else {
            m.init();
            t.rec(m.command_count(frame) as u64);
            t.rec(m.frame_command_count(frame) as u64);
            t.rec(m.is_quitting() as u64);
        }
    }
    out
}

struct ConnResult {
    t: Transcript,
    sent: i32,
    acked: i32,
}

fn run_connection(seed: u32, ids: &mut CommandIdGenerator) -> ConnResult {
    let mut out = ConnResult {
        t: Transcript::new(),
        sent: 0,
        acked: 0,
    };
    let mut r = Rng::seed(seed as u64);
    let mut c = Connection::new();
    c.init();
    let mut sent: Vec<(u16, u8)> = Vec::new();
    let mut next_id: u16 = 100;
    for _ in 0..60 {
        let a = r.below(100);
        let b = r.next();
        let d = r.next();
        let t = &mut out.t;
        if a < 50 {
            let player = (b % 8) as u8;
            let id = next_id;
            next_id = next_id.wrapping_add(1);
            let sel = if (b >> 8) & 1 != 0 { 0 } else { (b >> 9) % 4 };
            let msg = mkcmd(sel, d, b >> 12, player, id, 200 + (d >> 20) % 60);
            c.send_net_command_msg(&msg, (d & 0xff) as u8, ids);
            sent.push((id, player));
            out.sent += 1;
        } else if a < 60 {
            let player = (b % 8) as u8;
            let id = next_id;
            next_id = next_id.wrapping_add(1);
            let n = 100 + (b >> 20) % 100;
            let args: Vec<ReplayArg> = (0..n)
                .map(|i| ReplayArg::integer(b.wrapping_mul(2_654_435_761).wrapping_add(i) as i32))
                .collect();
            let msg = NetCommandMsg::with_header(
                NetCommandBody::Game(NetGameCommand {
                    game_message_type: (d % 2100) as i32,
                    args,
                }),
                player,
                300 + d % 50,
                id,
            );
            c.send_net_command_msg(&msg, ((d >> 8) & 0xff) as u8, ids);
            sent.push((id, player));
            out.sent += 1;
        } else if a < 85 {
            if !sent.is_empty() {
                let (sid, splayer) = sent[(b as usize) % sent.len()];
                let id = if d & 1 != 0 {
                    sid
                } else {
                    sid.wrapping_add(1000)
                };
                let acked = c.process_ack(id, splayer, 0);
                t.rec(acked.is_some() as u64);
                if let Some(a) = acked {
                    t.rec(a.command.id as u64);
                    out.acked += 1;
                }
            } else {
                t.rec(7777);
            }
        } else if a < 92 {
            c.clear_commands_except_from((b % 8) as i32);
        } else {
            t.rec(c.is_queue_empty() as u64);
        }
        t.rec(c.is_queue_empty() as u64);
        rec_list(t, c.queue());
    }
    out
}

fn run_cushion(seed: u32) -> Transcript {
    let mut t = Transcript::new();
    let mut r = Rng::seed(seed as u64);
    let mut m = FrameMetrics::new(&NetConfig::default());
    m.init();
    t.rec(m.average_fps() as u64);
    t.rec(m.minimum_cushion() as i64 as u64);
    let calls = 40 + r.below(60);
    for _ in 0..calls {
        let base = r.below(40) as i32;
        let cushion = base - if r.below(10) == 0 { 5 } else { 0 };
        m.add_cushion(cushion);
        t.rec(m.minimum_cushion() as i64 as u64);
    }
    t
}

fn dump_queue(l: &NetCommandList) -> String {
    let mut parts: Vec<String> = Vec::new();
    for r in l.iter() {
        let m = &r.command;
        parts.push(match &m.body {
            NetCommandBody::RunAhead {
                run_ahead,
                frame_rate,
            } => format!(
                "RA(id={},pl={},fr={},relay={},ra={},rate={})",
                m.id, m.player_id, m.execution_frame, r.relay, run_ahead, frame_rate
            ),
            NetCommandBody::RunAheadMetrics {
                average_latency,
                average_fps,
            } => format!(
                "RM(id={},pl={},relay={},lat={},fps={})",
                m.id,
                m.player_id,
                r.relay,
                average_latency.to_bits(),
                average_fps
            ),
            _ => format!("T{}", m.command_type() as i32),
        });
    }
    parts.join(";")
}

#[test]
fn header_matches_the_recording_build() {
    let cfg = NetConfig::default();
    let head = JSON.lines().take(8).collect::<Vec<_>>().join("\n");
    assert_eq!(
        get_i32(&head, "max_frames_ahead"),
        Some(cfg.max_frames_ahead)
    );
    assert_eq!(
        get_i32(&head, "frame_data_length"),
        Some(cfg.frame_data_length())
    );
    assert_eq!(get_u32(&head, "frames_to_keep"), Some(cfg.frames_to_keep()));
    assert_eq!(get_i32(&head, "min_runahead"), Some(cfg.min_runahead));
    assert_eq!(
        get_i32(&head, "min_logic_frames"),
        Some(cfg.min_logic_frames)
    );
    assert_eq!(
        get_i32(&head, "fps_limit"),
        Some(cfg.frames_per_second_limit)
    );
    assert_eq!(get_i32(&head, "slack"), Some(cfg.run_ahead_slack));
}

#[test]
fn frame_ready_decision_matches_the_reference() {
    let lines = section("frame_data");
    assert_eq!(lines.len(), 300);
    let (mut ready, mut notready, mut resend) = (0, 0, 0);
    for line in lines {
        let seed = get_i32(line, "seed").unwrap() as u32;
        let r = run_frame_data(seed);
        if let Some(tr) = transcript_of(line) {
            assert_eq!(r.t.v, tr, "seed {seed} transcript");
        }
        assert_eq!(
            r.t.v.len(),
            get_u64(line, "values").unwrap() as usize,
            "seed {seed}"
        );
        assert_eq!(r.ready, get_i32(line, "ready").unwrap(), "seed {seed}");
        assert_eq!(
            r.notready,
            get_i32(line, "notready").unwrap(),
            "seed {seed}"
        );
        assert_eq!(r.resend, get_i32(line, "resend").unwrap(), "seed {seed}");
        assert_eq!(r.t.h, get_u64(line, "hash").unwrap(), "seed {seed} hash");
        ready += r.ready;
        notready += r.notready;
        resend += r.resend;
    }
    // The scripts reach all three answers.
    assert!(ready > 1000 && notready > 1000 && resend > 10);
}

#[test]
fn connection_queue_matches_the_reference() {
    let lines = section("connection");
    assert_eq!(lines.len(), 300);
    let mut ids = CommandIdGenerator::new(0);
    let (mut sent, mut acked) = (0, 0);
    for line in lines {
        let seed = get_i32(line, "seed").unwrap() as u32;
        let r = run_connection(seed, &mut ids);
        if let Some(tr) = transcript_of(line) {
            assert_eq!(r.t.v, tr, "seed {seed} transcript");
        }
        assert_eq!(
            r.t.v.len(),
            get_u64(line, "values").unwrap() as usize,
            "seed {seed}"
        );
        assert_eq!(r.sent, get_i32(line, "sent").unwrap(), "seed {seed}");
        assert_eq!(r.acked, get_i32(line, "acked").unwrap(), "seed {seed}");
        assert_eq!(r.t.h, get_u64(line, "hash").unwrap(), "seed {seed} hash");
        sent += r.sent;
        acked += r.acked;
    }
    assert!(sent > 10_000 && acked > 500);
}

#[test]
fn cushion_minimum_matches_the_reference() {
    let lines = section("cushion");
    assert_eq!(lines.len(), 300);
    for line in lines {
        let seed = get_i32(line, "seed").unwrap() as u32;
        let t = run_cushion(seed);
        if let Some(tr) = transcript_of(line) {
            assert_eq!(t.v, tr, "seed {seed} transcript");
        }
        assert_eq!(t.h, get_u64(line, "hash").unwrap(), "seed {seed} hash");
    }
}

#[test]
fn router_run_ahead_arithmetic_matches_the_reference() {
    // The reference's command id counter has run through part B by then.
    let mut ids = CommandIdGenerator::new(0);
    for line in section("connection") {
        run_connection(get_i32(line, "seed").unwrap() as u32, &mut ids);
    }
    let cases = section("run_ahead");
    assert_eq!(cases.len(), 120);
    let cfg = NetConfig::default();
    let mut routers = 0;
    for line in cases {
        let case = get_i32(line, "case").unwrap();
        let local = get_i32(line, "local").unwrap() as usize;
        let n = get_i32(line, "n").unwrap() as usize;
        let game_frame = get_u32(line, "game_frame").unwrap();
        let old_ra = get_i32(line, "old_run_ahead").unwrap();
        let frame_rate = get_i32(line, "frame_rate").unwrap();
        let next_exec = get_i32(line, "next_exec").unwrap();
        let own_lat = f32::from_bits(get_u32(line, "own_lat").unwrap());
        let own_fps = get_i32(line, "own_fps").unwrap();
        let lat = zh_common::golden_json::get_u32_array::<8>(line, "lat").unwrap();
        let fps = zh_common::golden_json::get_i32_array::<8>(line, "fps").unwrap();

        let users: Vec<Option<User>> = (0..8)
            .map(|i| {
                if i < n {
                    Some(User::new("n", 0x7f00_0001, 9000 + i as u16))
                } else {
                    None
                }
            })
            .collect();
        let mut cm = ConnectionManager::new(cfg.clone(), ids);
        assert!(cm.parse_user_list(&users, local));
        cm.set_clock(Tick {
            now_ms: 1000,
            game_frame,
            display_fps: 0.0,
        });
        for i in 0..n {
            cm.set_reported_metrics(i, f32::from_bits(lat[i]), fps[i]);
        }
        cm.frame_metrics_mut().set_averages(own_fps as f32, own_lat);
        cm.update_run_ahead(old_ra, frame_rate, false, next_exec);

        let mut res = String::new();
        for i in 0..8 {
            if let Some(c) = cm.connection(i) {
                res += &format!("c{i}=[{}] ", dump_queue(c.queue()));
            }
        }
        let exec = if next_exec > game_frame as i32 + old_ra {
            next_exec
        } else {
            game_frame as i32 + old_ra
        } as u32;
        let local_list = cm
            .frame_data_manager(local)
            .unwrap()
            .frame_command_list(exec);
        res += &format!("local=[{}]", dump_queue(local_list));
        assert_eq!(res, get_str(line, "result").unwrap(), "case {case}");
        if local == 0 {
            routers += 1;
        }
    }
    assert_eq!(routers, 60);
}
