//! The attack priority set of every unit, against the running reference engine
//! (`tests/cpp_harness/gen_ai_priority.py`, `docs/golden_vectors/AiPriority.json`).
//!
//! In this game a script gives a computer team a set and units join the team
//! afterwards: `Object::setOrRestoreTeam` hands each of them the prototype's set.

use zh_common::io::file::OsDiskFileHost;
use zh_common::io::recorder::ReplayReader;
use zh_logic::gamelogic::game_engine::{mount_game_archives, GameDataLoader};
use zh_logic::gamelogic::game_logic::ReplayGameRules;
use zh_logic::gamelogic::session::GameSession;
use zh_logic::modules::update::ai_update::AiUpdate;

// The start comparison uses all of it; this one only part.
#[allow(dead_code)]
#[path = "game_start_support/mod.rs"]
mod support;

use support::{options_parms, percent_decode, retail_dirs};

const GOLDEN: &str = include_str!("../../../docs/golden_vectors/AiPriority.json");
/// The games and their options strings.
const STARTS: &str = include_str!("../../../docs/golden_vectors/GameStart.json");
/// Variants play the commands of this replay.
const VARIANT_COMMANDS: &str = "macos_2p_vanilla_map.rep";

/// The words of every quoted line of a golden file.
fn lines(text: &str) -> impl Iterator<Item = Vec<&str>> {
    text.lines().filter_map(|line| {
        let line = line.trim().trim_end_matches(',').strip_prefix('"')?;
        Some(line.strip_suffix('"')?.split(' ').collect())
    })
}

/// The low half of FNV-1a over a set's name; `-` for no set.
fn digest(name: &str) -> String {
    if name.is_empty() {
        return "-".to_owned();
    }
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in name.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{:08x}", hash as u32)
}

#[test]
fn golden_priority_lists_units_with_and_without_a_set() {
    let row = lines(GOLDEN).next().expect("a game");
    assert!(row[2..].iter().any(|w| w.ends_with(":-")), "{row:?}");
    assert!(row[2..].iter().any(|w| !w.ends_with(":-")), "{row:?}");
}

#[test]
fn units_joining_a_team_take_its_attack_priority_set() {
    let Some((game_dir, user_dir)) = retail_dirs() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    for row in lines(GOLDEN) {
        let game = row[0];
        let frame: u32 = row[1].parse().expect("frame");
        let options = lines(STARTS)
            .filter(|words| words[0] == game)
            .find_map(|words| words.iter().find_map(|w| w.strip_prefix("options=")))
            .map(percent_decode)
            .expect("a variant");
        let fs = mount_game_archives(&OsDiskFileHost, &game_dir);
        let mut loader = GameDataLoader::new();
        loader.load_startup(&fs);
        let parms = options_parms(&fs, &loader, &options, &game_dir, &user_dir).expect("map");
        let replay = std::path::Path::new(&user_dir)
            .join("Replays")
            .join(VARIANT_COMMANDS);
        let Ok(bytes) = std::fs::read(replay) else {
            zh_common::retail_skip!("{VARIANT_COMMANDS} is not installed");
            return;
        };
        let rules = ReplayGameRules::new(&loader);
        let commands = ReplayReader::open(&bytes, &rules).expect("replay");
        let mut session = GameSession::start(loader, parms, Some(commands)).expect("start");
        while session.frame() < frame {
            session.step_observed(|_| {});
        }

        let world = &session.state.sim.world;
        let mut units: Vec<(i32, String)> = world
            .objects
            .world_iter()
            .filter_map(|slot| {
                let ai = world.objects.get(slot)?.ai_slot?;
                let payload = world.modules.payload(ai)?.as_any()?;
                let name = payload
                    .downcast_ref::<AiUpdate>()
                    .map_or("", |ai| ai.attack_info.as_str());
                Some((world.objects.id_of(slot)?.0, digest(name)))
            })
            .collect();
        units.sort_by_key(|u| u.0);
        let found: Vec<String> = units.iter().map(|(id, d)| format!("{id}:{d}")).collect();
        assert_eq!(found, row[2..], "{game} frame {frame}");
    }
}
