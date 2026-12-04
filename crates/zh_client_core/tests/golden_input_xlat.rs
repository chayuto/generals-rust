//! Keyboard, mouse and the first message translators of `zh_client_core::{input, xlat}` against the
//! reference (`docs/golden_vectors/InputXlat.json`, recorded by
//! `tests/cpp_harness/gen_input_xlat.cpp`): the retail `CommandMap` becomes a meta map (message,
//! key, transition, modifiers, usable-in per record), and 96 seeded scenarios of raw key and
//! mouse input (30 frames each: key down and up, lost focus, forced auto-repeat, mouse moves
//! absolute and relative, buttons, double clicks, the wheel, hint messages) run through
//! `Keyboard`, `Mouse` and the chain `MetaEventTranslator` (priority 20), `HintSpyTranslator` (100).
//! One line per message of the chain, per frame state and per hint call is hashed. The digests
//! hold counts and hashes only. The test needs the retail archives (`ZH_DIR`) and skips
//! cleanly without them; `INPUT_XLAT_DUMP=<file>` writes the lines for a diff against the oracle's
//! `ORACLE_DUMP`.

mod common;

use std::collections::{BTreeMap, BTreeSet};

use common::{fnv, game_dir, FNV_BASIS};
use zh_client_core::input::*;
use zh_client_core::xlat::*;
use zh_common::golden_json::{get_str, get_u32};
use zh_common::io::file::OsDiskFileHost;
use zh_common::math::ICoord2D;
use zh_logic::gamelogic::game_engine::{mount_game_archives, GameDataLoader};
use zh_logic::gamelogic::message_stream::{
    GameMessage, GameMessageArgumentDataType as Dt, GameMessageType as T,
};

const VECTORS: &str = include_str!("../../../docs/golden_vectors/InputXlat.json");

struct Gen(u32);

impl Gen {
    fn new(s: u32) -> Self {
        Gen((0x9E37_79B9u32 ^ s.wrapping_mul(2_654_435_761)) | 1)
    }
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
}

#[derive(Default)]
struct Digest {
    n: u64,
    h: u64,
}

impl Digest {
    fn new() -> Self {
        Self { n: 0, h: FNV_BASIS }
    }
    fn add(&mut self, s: &str) {
        self.h = fnv(self.h, s.as_bytes());
        self.h = fnv(self.h, b"\n");
        self.n += 1;
    }
}

#[derive(Default)]
struct Out {
    cats: BTreeMap<String, Digest>,
    lines: Vec<String>,
}

impl Out {
    fn put(&mut self, cat: &str, line: String) {
        self.cats
            .entry(cat.to_string())
            .or_insert_with(Digest::new)
            .add(&line);
        self.lines.push(format!("{cat}|{line}"));
    }
}

struct Host {
    local_active: bool,
    hints: Vec<String>,
}

impl zh_client_core::look_at::ViewHost for Host {}

impl zh_client_core::select_xlat::SelectionHost for Host {}
impl zh_client_core::place_xlat::PlaceHost for Host {}
impl zh_client_core::command_xlat::CommandHost for Host {}
impl ClientHost for Host {
    fn client_frame(&self) -> u32 {
        5
    }
    fn local_player_active(&self) -> bool {
        self.local_active
    }
    fn ui_hint(&mut self, hint: UiHint, msg: &GameMessage) {
        let k = match hint {
            UiHint::BeginAreaSelect => "begin",
            UiHint::EndAreaSelect => "end",
            UiHint::Move => "move",
            UiHint::Attack => "attack",
            UiHint::ForceAttack => "force",
            UiHint::Mouseover => "over",
            UiHint::Command => "command",
            UiHint::Garrison => "garrison",
        };
        self.hints
            .push(format!("{k}:{}", msg.message_type().as_i32()));
    }
}

fn dump_msg(m: &GameMessage) -> String {
    let mut s = format!("T{}(", m.message_type().as_i32());
    for i in 0..m.get_argument_count() as i32 {
        if i > 0 {
            s.push(',');
        }
        let a = m.get_argument(i);
        match m.get_argument_data_type(i) {
            Dt::Integer => s += &format!("i{}", a.integer),
            Dt::Real => s += &format!("r{:x}", a.real.to_bits()),
            Dt::Boolean => s += &format!("b{}", a.boolean),
            Dt::Pixel => s += &format!("p{}:{}", a.pixel.x, a.pixel.y),
            Dt::PixelRegion => {
                s += &format!(
                    "g{}:{}:{}:{}",
                    a.pixel_region.lo.x,
                    a.pixel_region.lo.y,
                    a.pixel_region.hi.x,
                    a.pixel_region.hi.y
                )
            }
            other => s += &format!("?{}", other as i32),
        }
    }
    s + ")"
}

#[test]
fn retail_command_map_and_input_chain_match_the_reference() {
    let Some(dir) = game_dir() else {
        zh_common::retail_skip!("retail data absent");
        return;
    };
    let fs = mount_game_archives(&OsDiskFileHost, &dir);
    let mut loader = GameDataLoader::new();
    loader.load_startup(&fs);
    let map = MetaMap::from_command_map(
        &loader.stores.client.command_map,
        &loader.stores.client.command_map_order,
    );

    let mut expected: BTreeMap<String, (u32, String)> = BTreeMap::new();
    let mut local_active = true;
    for line in VECTORS.lines() {
        let l = line.trim().trim_end_matches(',');
        if !l.starts_with('{') {
            continue;
        }
        let field = get_str(l, "field").unwrap().to_string();
        let count = get_u32(l, "count").unwrap();
        if field == "localPlayerActive" {
            local_active = count != 0;
        }
        expected.insert(field, (count, get_str(l, "fnv").unwrap().to_string()));
    }

    let mut out = Out::default();

    for (name, code) in zh_assets::client_ini::command_map::KEY_NAMES
        .iter()
        .zip(zh_client_core::meta_tables::KEY_CODES)
    {
        out.put("KeyCodes", format!("{name}={code}"));
    }
    let mut recs: Vec<&MetaMapRecord> = map.records().iter().collect();
    recs.sort_by_key(|r| r.meta.as_i32());
    let mut map_keys: BTreeSet<i32> = BTreeSet::new();
    for r in recs {
        out.put(
            "MetaMap",
            format!(
                "{} key={} tr={} mod={} use={:x}",
                r.meta.as_i32(),
                r.key,
                r.transition,
                r.mod_state,
                r.usable_in
            ),
        );
        if r.key != KEY_NONE {
            map_keys.insert(r.key as i32);
        }
    }
    let probe = Keyboard::new();
    for k in 0..256 {
        out.put(
            "Printable",
            format!(
                "{k}={},{},{}",
                probe.get_printable_key(k as u8, 0),
                probe.get_printable_key(k as u8, 1),
                probe.get_printable_key(k as u8, 2)
            ),
        );
    }

    let mut pool_set: BTreeSet<i32> = [
        KEY_LCTRL, KEY_RCTRL, KEY_LSHIFT, KEY_RSHIFT, KEY_LALT, KEY_RALT, KEY_CAPS, KEY_TAB,
        KEY_UP, KEY_DOWN, KEY_LEFT, KEY_RIGHT, KEY_A, KEY_Q, KEY_ENTER, KEY_SPACE, KEY_ESC, KEY_F1,
    ]
    .iter()
    .map(|k| *k as i32)
    .collect();
    pool_set.extend(map_keys);
    let pool: Vec<i32> = pool_set.into_iter().collect();
    let hint_types = [
        T::MsgMouseoverDrawableHint,
        T::MsgDoMovetoHint,
        T::MsgDoMoveto,
        T::MsgEnter,
        T::MsgDoAttackObject,
        T::MsgBeginAreaSelectionHint,
        T::MsgDoForceAttackGround,
        T::MsgSabotageHint,
        T::MsgEndAreaSelectionHint,
        T::MsgCreateSelectedGroup,
    ];

    const SCENARIOS: u32 = 96;
    const FRAMES: u32 = 30;
    for s in 0..SCENARIOS {
        let mut g = Gen::new(s);
        let relative = s % 3 == 2;
        let mut kb = Keyboard::new();
        let mut mouse = Mouse::new();
        mouse.min_x = 0;
        mouse.max_x = 799;
        mouse.min_y = 0;
        mouse.max_y = 599;
        mouse.input_moves_absolute = !relative;
        mouse.drag_tolerance = 8;
        let mut stream = ClientStream::new();
        stream.attach_translator(
            Box::new(MetaEventTranslator::new(map.clone(), 8)),
            PRIORITY_META_EVENT,
        );
        stream.attach_translator(Box::new(HintSpyTranslator), PRIORITY_HINT_SPY);
        let mut host = Host {
            local_active,
            hints: Vec::new(),
        };
        let mut held = [false; 256];
        let mut btn = [MouseButtonState::Up; 3];
        let mut now: u32 = 1000;
        let mut scen = Digest::new();
        for f in 0..FRAMES {
            let nk = g.next() % 4;
            for _ in 0..nk {
                let r = g.next();
                if r % 41 == 0 {
                    kb.push_device_key(KEY_LOST, 0);
                } else {
                    let key = pool[((r >> 8) as usize) % pool.len()] as usize;
                    if held[key] {
                        kb.push_device_key(key as u8, KEY_STATE_UP);
                        held[key] = false;
                    } else {
                        kb.push_device_key(key as u8, KEY_STATE_DOWN);
                        held[key] = true;
                    }
                }
            }
            if g.next() % 6 == 0 {
                kb.expire_repeat_timers();
            }
            let nm = g.next() % 4;
            for _ in 0..nm {
                let op = g.next() % 12;
                let mut io = MouseIO {
                    left_state: MouseButtonState::None,
                    right_state: MouseButtonState::None,
                    middle_state: MouseButtonState::None,
                    ..MouseIO::default()
                };
                if relative {
                    io.pos.x = (g.next() % 61) as i32 - 30;
                    io.pos.y = (g.next() % 61) as i32 - 30;
                } else {
                    io.pos.x = (g.next() % 841) as i32 - 20;
                    io.pos.y = (g.next() % 641) as i32 - 20;
                }
                now += g.next() % 90 + 1;
                io.time = now;
                if op < 3 {
                    let b = op as usize;
                    let new = if btn[b] == MouseButtonState::Up {
                        MouseButtonState::Down
                    } else {
                        MouseButtonState::Up
                    };
                    match b {
                        0 => io.left_state = new,
                        1 => io.middle_state = new,
                        _ => io.right_state = new,
                    }
                    btn[b] = new;
                } else if op == 3 {
                    io.left_state = MouseButtonState::DoubleClick;
                    btn[0] = MouseButtonState::DoubleClick;
                } else if op == 4 {
                    io.right_state = MouseButtonState::DoubleClick;
                    btn[2] = MouseButtonState::DoubleClick;
                } else if op == 5 {
                    io.wheel_pos = ((g.next() % 5) as i32 - 2) * 120;
                }
                mouse.push_device_event(io);
            }
            if g.next() % 5 == 0 {
                let t = hint_types[(g.next() as usize) % hint_types.len()];
                let mut hm = GameMessage::new(t, 0);
                let x = (g.next() % 800) as i32;
                let y = (g.next() % 600) as i32;
                hm.append_pixel_argument(ICoord2D { x, y });
                stream.list.append_message(hm);
            }
            kb.update(1_000_000, &mut stream.list);
            mouse.update();
            kb.create_stream_messages(&mut stream.list);
            mouse.create_stream_messages(kb.modifier_flags(), &mut stream.list);
            for m in stream.list.messages() {
                out.put("Raw", format!("{s}|F{f} {}", dump_msg(m)));
            }
            let chain = stream.propagate_messages(&kb, &mouse, &mut host);
            let fl = format!(
                "F{f} mods={} pos={}:{}",
                kb.modifier_flags(),
                mouse.position().x,
                mouse.position().y
            );
            scen.add(&fl);
            out.put("Chain", format!("{s}|{fl}"));
            for m in &chain {
                let ml = dump_msg(m);
                scen.add(&ml);
                out.put("Chain", format!("{s}|{ml}"));
            }
        }
        for h in host.hints.drain(..) {
            scen.add(&h);
            out.put("Hints", format!("{s}|{h}"));
        }
        out.cats.insert(format!("Scenario{s:02}"), scen);
    }

    if let Ok(path) = std::env::var("INPUT_XLAT_DUMP") {
        std::fs::write(path, out.lines.join("\n") + "\n").unwrap();
    }
    let mut bad = Vec::new();
    for (field, d) in &out.cats {
        let (count, digest) = &expected[field];
        if u64::from(*count) != d.n || *digest != format!("{:016x}", d.h) {
            bad.push(format!(
                "{field}: {} lines {:016x}, reference {count} {digest}",
                d.n, d.h
            ));
        }
    }
    assert!(
        bad.is_empty(),
        "digests differ from the reference:\n{}",
        bad.join("\n")
    );
}
