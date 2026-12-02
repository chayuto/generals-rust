//! Gate V2 for slice N4: the wire layout of `LANMessage` against `docs/golden_vectors/LanLobby.json`,
//! recorded by `tests/cpp_harness/gen_lan_message.cpp` from the reference struct in `LANAPI.h`
//! (`sizeof`, the member offsets, and a hash of each of 800 seeded messages).
//!
//! The generator below mirrors the one in the oracle; the order of the random draws is the
//! contract. The options string writer and parser are checked against the reference by
//! `crates/zh_common/tests/golden_pkt461_recorder.rs`; what this slice adds to them (cutting
//! player names to fit a message) is covered by `lan_lobby_sim.rs`.

use zh_common::golden_json::{extract_vector_lines, get_i32, get_str};
use zh_net::lan::game_info::WStr;
use zh_net::lan::{ChatType, LanMessage, MessageType, LAN_MESSAGE_SIZE};

const JSON: &str = include_str!("../../../docs/golden_vectors/LanLobby.json");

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

fn fnv(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    h
}

fn wide(r: &mut Rng, cap: u32) -> WStr {
    let len = r.below(cap + 1);
    (0..len).map(|_| 1 + r.below(0xD000)).collect()
}

fn chars(r: &mut Rng, cap: u32) -> Vec<u8> {
    let len = r.below(cap + 1);
    (0..len).map(|_| b'a' + r.below(26) as u8).collect()
}

fn flag(r: &mut Rng) -> bool {
    r.below(2) != 0
}

fn generate(seed: u64) -> (i32, LanMessage) {
    let mut r = Rng::seed(seed);
    let kind = r.below(16) as i32;
    let mut m = LanMessage::new(MessageType::from_i32(kind).unwrap());
    let name = wide(&mut r, 12);
    m.set_player_name(&name);
    let user = b'a' + r.below(26) as u8;
    let host = b'a' + r.below(26) as u8;
    m.set_login_host(&[user], &[host]);
    match MessageType::from_i32(kind).unwrap() {
        MessageType::GameStartTimer => m.set_start_timer_seconds(r.next() as i32),
        MessageType::RequestGameLeave | MessageType::RequestGameInfo => {
            let ip = r.next();
            let n = wide(&mut r, 12);
            m.set_player_info(ip, &n);
        }
        MessageType::GameAnnounce => {
            let n = wide(&mut r, 16);
            let in_progress = flag(&mut r);
            let options = chars(&mut r, 400);
            let direct = flag(&mut r);
            m.set_game_info(&n, in_progress, &options, direct);
        }
        MessageType::RequestJoin => {
            let (ip, exe, ini) = (r.next(), r.next(), r.next());
            let serial = chars(&mut r, 22);
            m.set_game_to_join(ip, exe, ini, &serial);
        }
        MessageType::JoinAccept => {
            let n = wide(&mut r, 16);
            let (gip, pip) = (r.next(), r.next());
            let slot = r.below(8) as i32;
            m.set_game_joined(&n, gip, pip, slot);
        }
        MessageType::JoinDeny => {
            let n = wide(&mut r, 16);
            let (gip, pip) = (r.next(), r.next());
            let reason = r.below(11) as i32;
            m.set_game_joined(&n, gip, pip, reason);
        }
        MessageType::SetAccept => {
            let n = wide(&mut r, 16);
            let accepted = flag(&mut r);
            m.set_accept(&n, accepted);
        }
        MessageType::MapAvailability => {
            let n = wide(&mut r, 16);
            let crc = r.next();
            let has = flag(&mut r);
            m.set_map_status(&n, crc, has);
        }
        MessageType::Chat => {
            let n = wide(&mut r, 16);
            let kind = ChatType::from_i32(r.below(3) as i32);
            let text = wide(&mut r, 100);
            m.set_chat(&n, kind, &text);
        }
        MessageType::GameOptions => {
            let options = chars(&mut r, 400);
            m.set_game_options(&options);
        }
        _ => {}
    }
    (kind, m)
}

#[test]
fn the_lan_message_has_the_reference_layout() {
    let head = JSON.lines().take(12).collect::<Vec<_>>().join("\n");
    let field = |k: &str| get_i32(&head.replace('\n', " "), k).unwrap_or_else(|| panic!("{k}"));
    assert_eq!(field("bool_size"), 1);
    assert_eq!(field("enum_size"), 4);
    assert_eq!(field("sizeof_lan_message") as usize, LAN_MESSAGE_SIZE);
    assert_eq!(field("max_options_length"), 400);
    // The offsets the accessors use, read back from a message that has only that member set.
    let mut m = LanMessage::new(MessageType::GameAnnounce);
    m.set_game_info(&[], true, b"x", true);
    let bytes = m.to_bytes();
    assert_eq!(bytes[field("gameInfo_inProgress") as usize], 1);
    assert_eq!(bytes[field("gameInfo_options") as usize], b'x');
    assert_eq!(bytes[field("gameInfo_isDirectConnect") as usize], 1);
    assert_eq!(field("name"), 4);
    assert_eq!(field("body"), 34);
}

#[test]
fn every_seeded_lan_message_hashes_as_the_reference_struct_does() {
    let lines = extract_vector_lines(JSON);
    assert_eq!(lines.len(), 800);
    let mut kinds = [0u32; 16];
    for line in lines {
        let seed = get_i32(line, "seed").unwrap() as u64;
        let want_kind = get_i32(line, "type").unwrap();
        let want = get_str(line, "hash").unwrap();
        let (kind, msg) = generate(seed);
        assert_eq!(kind, want_kind, "seed {seed}");
        kinds[kind as usize] += 1;
        let bytes = msg.to_bytes();
        assert_eq!(bytes.len(), LAN_MESSAGE_SIZE);
        assert_eq!(
            format!("{:016x}", fnv(&bytes)),
            want,
            "seed {seed} kind {kind}"
        );
        // And the bytes decode to the same message.
        assert_eq!(LanMessage::from_bytes(&bytes).unwrap(), msg);
    }
    assert!(
        kinds.iter().all(|&n| n > 0),
        "every kind is covered: {kinds:?}"
    );
}
