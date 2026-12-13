//! `SkirmishGameInfo::xfer` against the blocks the reference engine wrote
//! (`docs/golden_vectors/SkirmishGameInfo.json`, from
//! `tests/cpp_harness/gen_skirmish_game_info.cpp`; packet `PKT-008`). The C++ sets the same
//! values as [`populated`] and names the slots as [`name_slots`] does.

use zh_common::golden_json::decode_hex_bytes;
use zh_common::io::recorder::slot_state;
use zh_common::xfer::game_state_map::MapDirs;
use zh_common::xfer::skirmish_game_info::{SavedSlot, SkirmishGameInfo, StartingCash};
use zh_common::xfer::{XferLoad, XferSave};

const GOLDEN: &str = include_str!("../../../docs/golden_vectors/SkirmishGameInfo.json");

/// A block as the reference wrote it, with `RETAIL_COMPATIBLE_XFER_SAVE` (`Money` version 1).
fn reference(name: &str) -> Vec<u8> {
    let key = format!("\"{name}\": \"");
    let start = GOLDEN.find(&key).expect("block") + key.len();
    let end = start + GOLDEN[start..].find('"').expect("end");
    decode_hex_bytes(&GOLDEN[start..end]).expect("hex")
}

/// The block this build writes: without `retail-xfer-save` the starting cash is a `Money` of
/// version 2, whose income buckets and current bucket follow the amount
/// (`docs/OPEN_DECISIONS.md` item 2). Every block here ends with the `Money`, whose buckets
/// `setStartingCash` emptied.
fn block(name: &str) -> Vec<u8> {
    let mut bytes = reference(name);
    if !cfg!(feature = "retail-xfer-save") {
        let at = bytes.len() - 5;
        assert_eq!(bytes[at], 1, "{name}: the reference's Money version");
        bytes[at] = 2;
        bytes.extend_from_slice(&[0; 60 * 4 + 4]);
    }
    bytes
}

const DIRS: MapDirs<'static> = MapDirs {
    save: "/home/Save/",
    maps: "Maps",
    user_maps: "/home/Maps",
};

/// `TheGlobalData->m_defaultStartingCash` of the retail data.
const DEFAULT_CASH: u32 = 10_000;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn name_slots(info: &mut SkirmishGameInfo) {
    let names = [
        "Tester",
        "Bot One",
        "Bot Two",
        "Bot Three",
        "Shut",
        "Watcher",
        "",
        "Z",
    ];
    for (slot, name) in info.slots.iter_mut().zip(names) {
        slot.name = wide(name);
    }
}

fn fresh() -> SkirmishGameInfo {
    let mut info = SkirmishGameInfo::fresh(0x1234, DEFAULT_CASH);
    name_slots(&mut info);
    info
}

#[allow(clippy::too_many_arguments)]
fn slot(state: i32, current: [i32; 4], orig: [i32; 3], accepted: bool, muted: bool) -> SavedSlot {
    SavedSlot {
        state,
        name: Vec::new(),
        accepted: u8::from(accepted),
        muted: u8::from(muted),
        color: current[0],
        start_pos: current[1],
        player_template: current[2],
        team_number: current[3],
        orig_color: orig[0],
        orig_start_pos: orig[1],
        orig_player_template: orig[2],
    }
}

/// What `populate` of the C++ leaves. `unAccept` changes only a human's slot, and `startGame`
/// replaces every slot nobody holds with a new closed one (`closeOpenSlots`), which is accepted
/// and has no choices. The observer's template takes its start positions away as it is set.
fn populated() -> SkirmishGameInfo {
    let mut info = SkirmishGameInfo {
        preorder_mask: 0b10_0001,
        crc_interval: 50,
        in_game: 1,
        in_progress: 1,
        surrendered: 0,
        game_id: 0,
        slots: [
            slot(slot_state::PLAYER, [3, 1, 5, 0], [2, 0, 4], true, true),
            slot(slot_state::EASY_AI, [4, 2, 6, 1], [4, 2, 6], true, false),
            slot(slot_state::MED_AI, [5, 3, 7, 1], [-1, -1, -1], true, false),
            slot(
                slot_state::BRUTAL_AI,
                [6, 4, 8, -1],
                [6, -1, -1],
                true,
                true,
            ),
            slot(slot_state::CLOSED, [-1; 4], [-1; 3], true, false),
            slot(
                slot_state::PLAYER,
                [7, -1, -2, -1],
                [7, 6, -2],
                false,
                false,
            ),
            slot(slot_state::CLOSED, [-1; 4], [-1; 3], true, false),
            slot(slot_state::CLOSED, [-1; 4], [-1; 3], true, false),
        ],
        local_ip: 0x0a00_0002,
        map_name: "Maps\\Tournament Desert\\Tournament Desert.map".into(),
        map_crc: 0x89ab_cdef,
        map_size: 123_456,
        map_mask: 7,
        seed: -98_765,
        superweapon_restriction: 1,
        starting_cash: StartingCash::new(25_000),
    };
    name_slots(&mut info);
    info
}

fn saved(info: &SkirmishGameInfo) -> Vec<u8> {
    let mut xfer = XferSave::with_wide_chars_32();
    info.save(&mut xfer, DIRS).expect("save");
    xfer.into_bytes()
}

fn first_difference(a: &[u8], b: &[u8]) -> Option<usize> {
    a.iter()
        .zip(b)
        .position(|(x, y)| x != y)
        .or((a.len() != b.len()).then(|| a.len().min(b.len())))
}

fn assert_bytes(name: &str, got: &[u8]) {
    let want = block(name);
    assert_eq!(
        first_difference(got, &want),
        None,
        "{name}: {} bytes, the reference's {}",
        got.len(),
        want.len()
    );
}

#[test]
fn a_populated_lobby_saves_as_the_reference_does() {
    assert_bytes("populated", &saved(&populated()));
}

#[test]
fn a_fresh_info_saves_as_the_reference_does() {
    assert_bytes("fresh", &saved(&fresh()));
}

#[test]
fn loading_sets_each_slot_as_the_reference_does() {
    let bytes = block("populated");
    let mut info = fresh();
    let mut load = XferLoad::with_wide_chars_32(&bytes);
    SkirmishGameInfo::load(&mut load, &mut info).expect("load");
    assert_eq!(load.position(), bytes.len());
    // The reference reads the portable name; this keeps it as read.
    assert_eq!(
        info.map_name,
        "maps\\tournament desert\\tournament desert.map"
    );
    assert_eq!(info.starting_cash, StartingCash::new(25_000));
    name_slots(&mut info);
    assert_bytes("reloaded", &saved(&info));
}
