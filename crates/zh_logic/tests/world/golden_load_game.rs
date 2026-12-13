//! Loading a saved game: a game saved at frame 300 is loaded into one just started
//! on the same map, saved again, and the loaded blocks compared byte for byte with
//! the file they came from. `golden_save_game` holds the port's blocks to the
//! reference engine's.
//!
//! A `retail-xfer-save` build also loads `CHUNK_GameLogic`; the loader compares
//! each object and module it loaded, and lists the classes that differ.
//!
//! `LOAD_GAME_REF=<dir>` loads the reference engine's own files instead,
//! `<dir>/<game>/f0300.sav` as `gen_save_game.py` leaves them in its scratch folder.
//! They hold game data and are not committed. Only a `retail-xfer-save` build writes
//! their versions again.
//!
//! The retail test needs the game (`ZH_DIR`, default `$HOME/Games/generalszh`) and
//! the replays of the user data directory (`ZH_USER_DIR`); without them it does
//! nothing. A retail CRC build writes other bytes.

use crate::game_start_support as support;

use crate::load_game_support;
use load_game_support::set_what_the_file_does_not_hold;

use std::collections::{BTreeMap, BTreeSet};

use support::{options_parms, percent_decode, replay_parms, retail_dirs};
use zh_common::io::big_file_system::BigFileSystem;
use zh_common::io::file::OsDiskFileHost;
use zh_common::io::recorder::ReplayReader;
use zh_common::types::{DrawableId, ObjectId};
use zh_common::xfer::game_state::{read_blocks, CampaignState, SaveDate};
use zh_common::xfer::game_state_map::MapDirs;
use zh_common::xfer::{Snapshot, XferSave};
use zh_logic::modules::update::ai_update::AiUpdate;
use zh_logic::gamelogic::game_crc::{game_crc, CrcStrings};
use zh_logic::gamelogic::game_engine::{mount_game_archives, GameDataLoader};
use zh_logic::gamelogic::game_logic::ReplayGameRules;
use zh_logic::gamelogic::load_game::{load_blocks, load_game, LoadError, CLIENT_STATE};
use zh_logic::gamelogic::save_game::SaveInputs;
use zh_logic::gamelogic::session::GameSession;
use zh_logic::player::player::Player;
use zh_logic::player::player_list::PlayerList;

const GOLDEN: &str = include_str!("../../../../docs/golden_vectors/SaveGame.json");
const FRAME: u32 = 300;
/// A frame of `defcon6` at which units are attacking.
const ATTACKING: (&str, u32) = ("defcon6.rep", 11000);
const GAME_REPLAY: i32 = 3;
const PRIORITY_SET: &str = "ZhLoadTest";

/// The blocks that carry no objects, which is what loads.
const LOADED: [&str; 10] = [
    "CHUNK_GameState",
    "CHUNK_Campaign",
    "CHUNK_GameStateMap",
    "CHUNK_TerrainLogic",
    "CHUNK_TeamFactory",
    "CHUNK_Players",
    "CHUNK_Radar",
    "CHUNK_ScriptEngine",
    "CHUNK_SidesList",
    "CHUNK_Partition",
];

/// The save vectors of later frames, with units whose derived AI classes the three
/// games at frame 300 lack: jets and chinooks, jets under an order to guard an area,
/// missiles in flight. With each, the classes that do not save again as loaded.
/// The first has units guarding in an attacking state.
const LATER: [(&str, u32, &[&str]); 3] = [
    ("defcon6.rep", 9000, &[]),
    ("dark_night.rep", 9000, &[]),
    ("bitter_winter.rep", 9000, &[]),
];
const STARTS: &str = include_str!("../../../../docs/golden_vectors/GameStart.json");

/// The options of a variant game of `GameStart.json`.
fn variant_options(name: &str) -> String {
    STARTS
        .lines()
        .filter_map(|line| line.trim().strip_prefix('"'))
        .map(|line| line.split(' ').collect::<Vec<_>>())
        .filter(|words| words[0] == name && words.get(1) == Some(&"stage=end"))
        .find_map(|words| words.iter().find_map(|w| w.strip_prefix("options=")))
        .map(percent_decode)
        .expect("a variant game")
}

/// The games of the save vectors and the options of those that have a variant.
fn games() -> BTreeMap<&'static str, Option<String>> {
    let mut games = BTreeMap::new();
    for line in GOLDEN.lines() {
        let Some(row) = line.trim().strip_prefix('"') else {
            continue;
        };
        let words: Vec<&'static str> = row
            .trim_end_matches(',')
            .trim_end_matches('"')
            .split(' ')
            .collect();
        if !words[0].ends_with(".rep") {
            continue;
        }
        let options = games.entry(words[0]).or_insert(None);
        if words[1] == "options" {
            *options = Some(percent_decode(words[2]));
        }
    }
    games
}

struct Started<'a> {
    session: GameSession<'a>,
    map_path: String,
    map: Vec<u8>,
    user_save: String,
    user_maps: String,
}

/// Starts a game as `golden_save_game` does and hands it to `f`; `None` without the
/// replay.
fn with_started(
    fs: &BigFileSystem,
    name: &str,
    options: Option<&str>,
    (game_dir, user_dir): (&str, &str),
    f: impl FnOnce(&mut Started<'_>),
) -> Option<()> {
    let replay_file = if options.is_some() {
        "macos_2p_vanilla_map.rep"
    } else {
        name
    };
    let path = std::path::Path::new(user_dir)
        .join("Replays")
        .join(replay_file);
    let mut bytes = std::fs::read(&path).ok()?;
    if let Some(options) = options {
        // `gen_game_start.write_variant`: the same replay with other options.
        let at = bytes
            .windows(7)
            .position(|w| w == b"US=1;M=")
            .expect("options in the replay");
        let end = at + bytes[at..].iter().position(|&b| b == 0).expect("end");
        bytes.splice(at..end, options.bytes());
    }
    let mut loader = GameDataLoader::new();
    loader.load_startup(fs);
    let rules = ReplayGameRules::new(&loader);
    let replay = ReplayReader::open(&bytes, &rules).expect("replay");
    let parms = match options {
        Some(options) => options_parms(fs, &loader, options, game_dir, user_dir),
        None => replay_parms(fs, &loader, &path, game_dir, user_dir),
    }?;
    let map = parms.map.clone();
    f(&mut Started {
        session: GameSession::start(loader, parms, Some(replay)).expect("game start"),
        map_path: map.path,
        map: map.bytes,
        user_save: format!("{user_dir}/Save/"),
        user_maps: format!("{user_dir}/Maps"),
    });
    Some(())
}

impl Started<'_> {
    fn save(
        &mut self,
        map_path: &str,
        drawable_id_counter: DrawableId,
        date: SaveDate,
        description: &[u16],
        campaign: &CampaignState,
    ) -> Vec<u8> {
        let drawable_ids = BTreeMap::new();
        let inputs = SaveInputs {
            date,
            description: description.to_vec(),
            campaign: campaign.clone(),
            map_path,
            map: &self.map,
            dirs: MapDirs {
                save: &self.user_save,
                maps: "Maps",
                user_maps: &self.user_maps,
            },
            game_mode: GAME_REPLAY,
            skirmish: None,
            drawable_id_counter,
            drawable_ids: &drawable_ids,
            wide_chars_32: true,
        };
        self.session.save(&inputs).expect("save")
    }
}

fn payload<'a>(blocks: &[(String, &'a [u8])], token: &str) -> &'a [u8] {
    blocks.iter().find(|b| b.0 == token).expect("block").1
}

/// Loading starts a fade in where none runs (`ScriptEngine::xfer`), which rewrites
/// the 32 bytes of the fade's fields. Everything else must be equal.
fn assert_equal_but_for_the_fade(saved: &[u8], again: &[u8], context: &str) {
    assert_eq!(saved.len(), again.len(), "{context}");
    let differing: Vec<usize> = (0..saved.len()).filter(|&i| saved[i] != again[i]).collect();
    if let (Some(first), Some(last)) = (differing.first(), differing.last()) {
        assert!(last - first < 32, "{context}: differs at {first}..={last}");
        // `m_fade` was `FADE_NONE`, the first of the fields.
        let fade = saved[*first..*first + 4]
            .iter()
            .filter(|&&b| b != 0)
            .count();
        assert_eq!(fade, 0, "{context}: not the fade at {first}");
    }
}

#[test]
fn retail_saves_load_and_save_again() {
    if cfg!(feature = "retail-crc") {
        return;
    }
    let reference = std::env::var("LOAD_GAME_REF").ok();
    if reference.is_some() {
        assert!(
            cfg!(feature = "retail-xfer-save"),
            "the reference writes retail versions"
        );
    }
    let Some((game_dir, user_dir)) = retail_dirs() else {
        return;
    };
    let fs = mount_game_archives(&OsDiskFileHost, &game_dir);
    let dirs = (game_dir.as_str(), user_dir.as_str());
    for (name, options) in games() {
        let mut file = None;
        if let Some(dir) = &reference {
            let stem = name.trim_end_matches(".rep");
            file = Some(std::fs::read(format!("{dir}/{stem}/f0300.sav")).expect("reference save"));
        } else {
            let made = with_started(&fs, name, options.as_deref(), dirs, |saving| {
                while saving.session.frame() < FRAME {
                    saving.session.step().expect("step");
                }
                assert_eq!(saving.session.frame(), FRAME, "{name}");
                // None of these games sets an attack priority: give the engine one.
                let engine = &mut saving.session.save_parts().1.scripts.engine;
                // Index 0 is the default set, which no search by name finds.
                let set = usize::try_from(engine.num_attack_info.max(1)).expect("sets");
                engine.attack_priorities[set].name = PRIORITY_SET.to_owned();
                engine.attack_priorities[set].default_priority = 7;
                engine.num_attack_info = engine.num_attack_info.max(1) + 1;
                let path = saving.map_path.clone();
                let date = SaveDate {
                    year: 2000,
                    ..SaveDate::default()
                };
                let description: Vec<u16> = "load test".encode_utf16().collect();
                file = Some(saving.save(
                    &path,
                    DrawableId(4321),
                    date,
                    &description,
                    &CampaignState::default(),
                ));
            });
            if made.is_none() {
                return;
            }
        }
        let file = file.expect("saved file");
        // The players as their block leaves them, with no objects loaded.
        let mut as_loaded = None;
        with_started(&fs, name, options.as_deref(), dirs, |target| {
            let map = target.map.clone();
            let (sim, parts) = target.session.save_parts();
            load_blocks(sim, parts, &without_logic(&file), &map, true).expect("load");
            as_loaded = Some(sim.world.players.clone());
        });
        let Some(as_loaded) = as_loaded else {
            return;
        };
        let checked = with_started(&fs, name, options.as_deref(), dirs, |target| {
            check(name, &file, &as_loaded, target);
            if reference.is_none() {
                // The sets the searches for enemies read are filled again.
                let (sim, _) = target.session.save_parts();
                let sets = &sim.world.attack_priorities;
                let set = sets.iter().find(|s| s.name == PRIORITY_SET);
                assert_eq!(set.map(|s| s.default_priority), Some(7), "{name}");
            }
        });
        if checked.is_none() {
            return;
        }
    }
}

/// The file without its objects: each block is its token with a length byte, the
/// size and the payload.
fn without_logic(file: &[u8]) -> Vec<u8> {
    let blocks = read_blocks(file).expect("framing");
    let (token, payload) = blocks
        .iter()
        .find(|b| b.0 == "CHUNK_GameLogic")
        .expect("logic block");
    let at = payload.as_ptr() as usize - file.as_ptr() as usize;
    let start = at - 4 - token.len() - 1;
    assert_eq!(&file[start + 1..at - 4], token.as_bytes());
    [&file[..start], &file[at + payload.len()..]].concat()
}

/// What making the objects adds to the players as the file has them: in the
/// reference's load, warehouses and centres under the ids from the saved counter on,
/// and upgrades granted to the neutral player. These files carry the port's
/// `CHUNK_ZhExtra`, whose exact load puts the players back as the file had them.
fn check_players_kept(name: &str, saved: &PlayerList, after: &PlayerList, counter: i32) {
    let mut added = 0;
    for i in 0..saved.player_count() {
        let was = saved.player(i).expect("player");
        let is = after.player(i).expect("player");
        for (was, is) in [
            (&was.supply_warehouses, &is.supply_warehouses),
            (&was.supply_centers, &is.supply_centers),
        ] {
            assert_eq!(&is[..was.len()], &was[..], "{name} player {i}");
            let new = &is[was.len()..];
            assert!(new.iter().all(|id| id.0 >= counter), "{name}: {new:?}");
            added += new.len();
        }
        let names = |p: &Player| p.upgrades.iter().map(|u| u.name.clone()).collect::<BTreeSet<_>>();
        assert!(names(is).is_superset(&names(was)), "{name} player {i}");
        if names(is) != names(was) {
            assert_eq!(i, 0, "{name}: upgrades added to player {i}");
        }
    }
    assert_eq!(added, 0, "{name}: warehouses listed again in an exact load");
    for i in 0..saved.player_count() {
        let names = |p: &Player| p.upgrades.iter().map(|u| u.name.clone()).collect::<Vec<_>>();
        let (was, is) = (saved.player(i).expect("player"), after.player(i).expect("player"));
        assert_eq!(names(is), names(was), "{name}: upgrades of player {i}");
    }
}

fn check(name: &str, file: &[u8], as_loaded: &PlayerList, target: &mut Started<'_>) {
    let map = target.map.clone();
    let loaded = {
        let (sim, parts) = target.session.save_parts();
        // The reference's loader has a reset pathfinder: nothing of the started
        // game's may be left.
        let pathfinder = sim.world.pathfinder.as_mut().expect("pathfinder");
        pathfinder.cumulative_cells_allocated = 1234;
        load_blocks(sim, parts, file, &map, true).expect("load")
    };
    if loaded.logic.is_some() {
        let (sim, _) = target.session.save_parts();
        let pathfinder = sim.world.pathfinder.as_ref().expect("pathfinder");
        assert_eq!(pathfinder.cumulative_cells_allocated, 0, "{name}");
    }
    // The objects load in either build (versions 10 and 11); the port's own last
    // block follows the partition.
    let mut expected = LOADED.to_vec();
    expected.insert(6, "CHUNK_GameLogic");
    let mut got: Vec<&str> = loaded.loaded.iter().map(String::as_str).collect();
    if std::env::var("LOAD_GAME_REF").is_err() {
        assert_eq!(got.pop(), Some("CHUNK_ZhExtra"), "{name}");
    }
    assert_eq!(got, expected, "{name}");
    // Only the client's blocks of the reference's own files are left.
    assert!(
        loaded.not_loaded.iter().all(|n| n.reason == CLIENT_STATE),
        "{name}: {:?}",
        loaded.not_loaded
    );
    assert!(!loaded.team_members.is_empty(), "{name}");
    assert!(loaded.logic.is_some(), "{name}");
    if let Some(logic) = &loaded.logic {
        eprintln!(
            "{name}: {} objects, {} module blocks",
            logic.objects, logic.modules
        );
        for (class, failure) in &logic.failed {
            eprintln!("  {class}: {} ({})", failure.count, failure.first);
        }
        // Every class saves again with the bytes it loaded, but for the weapons the
        // reference's loader leaves on a new dozer (`LoadedLogic::kept_weapons`).
        assert!(logic.failed.is_empty(), "{name}: {:?}", logic.failed);
        eprintln!("{name}: {} weapons kept", logic.kept_weapons);
        assert!(logic.objects > 100 && logic.modules > 1000, "{name}");
    }
    // The objects join their teams in the order they load, which the reference
    // leaves as it is: put the saved order back to compare.
    for (team, members) in &loaded.team_members {
        let (sim, parts) = target.session.save_parts();
        let id = *team;
        let team = parts.teams.team_mut(id).expect("loaded team");
        if loaded.logic.is_some() {
            let sorted = |ids: &[ObjectId]| ids.iter().copied().collect::<BTreeSet<_>>();
            assert_eq!(sorted(&team.members), sorted(members), "{name}");
            // A save takes the member list from the world.
            let slots = members
                .iter()
                .map(|&m| sim.world.objects.slot_by_id(m).expect("member"))
                .collect();
            sim.world.team_members.insert(id, slots);
        }
        team.members = members.clone();
    }
    // The players load before the objects, and keep what making the objects adds.
    if loaded.logic.is_some() {
        let (sim, _) = target.session.save_parts();
        let counter = loaded.map.object_id_counter.0;
        check_players_kept(name, as_loaded, &sim.world.players, counter);
        // Saved again below as the players block left them, but for the power the
        // objects bring, which no block holds.
        let mut players = as_loaded.clone();
        for i in 0..players.player_count() {
            let from = sim.world.players.player(i).expect("player").energy.clone();
            players.player_mut(i).expect("player").energy = from;
        }
        sim.world.players = players;
    }
    // `save_game` first brings the radar up to date with the objects, which here are
    // those of the game just started: the radar is written before that.
    let radar = {
        let mut xfer = XferSave::new();
        let (sim, _) = target.session.save_parts();
        sim.world.radar.xfer(&mut xfer).expect("radar");
        xfer.into_bytes()
    };
    let again = target.save(
        &loaded.map.pristine_map_path,
        loaded.map.drawable_id_counter,
        loaded.info.date,
        &loaded.info.description,
        &loaded.campaign,
    );
    let saved_blocks = read_blocks(file).expect("framing");
    let again_blocks = read_blocks(&again).expect("framing");
    let mut report = Vec::new();
    for token in expected {
        // The objects have their own check: `LoadedLogic::failed`.
        if token == "CHUNK_GameLogic" {
            continue;
        }
        let saved = payload(&saved_blocks, token);
        let mut again = payload(&again_blocks, token).to_vec();
        let context = format!("{name} {token}");
        if token == "CHUNK_Radar" && loaded.logic.is_none() {
            again = radar.clone();
        }
        if token == "CHUNK_GameStateMap" && loaded.logic.is_some() && saved.len() == again.len() {
            // `GameLogic::loadPostProcess` puts the object id counter after the
            // highest id in use, so only that may differ, and only downwards.
            let differing: Vec<usize> =
                (0..saved.len()).filter(|&i| saved[i] != again[i]).collect();
            if let (Some(&first), Some(&last)) = (differing.first(), differing.last()) {
                assert!(last - first < 4, "{context}: {first}..={last}");
                again.copy_from_slice(saved);
            }
        }
        if token == "CHUNK_TeamFactory" {
            // `m_uniqueTeamID` follows the version. `TeamFactory::loadPostProcess`
            // moves it past the highest id in use, so it need not be the saved one.
            let word = |b: &[u8]| u32::from_le_bytes(b[1..5].try_into().expect("word"));
            assert!(word(&again) >= word(saved), "{context}");
            again[1..5].copy_from_slice(&saved[1..5]);
        }
        let again = &again[..];
        if token == "CHUNK_ScriptEngine" && saved.len() == again.len() {
            assert_equal_but_for_the_fade(saved, again, &context);
        } else if saved != again {
            let at = saved.iter().zip(again).position(|(a, b)| a != b);
            report.push(format!(
                "{context}: {} bytes, {} again, first difference {at:?}",
                saved.len(),
                again.len()
            ));
        }
    }
    assert!(report.is_empty(), "{}", report.join("\n"));

    // The whole file loads, as far as its modules do.
    let (sim, parts) = target.session.save_parts();
    let whole = load_game(sim, parts, file, &map, true);
    assert!(whole.is_ok(), "{name}: {whole:?}");
    let (sim, parts) = target.session.save_parts();
    let other = load_blocks(sim, parts, file, &map[1..], true);
    assert!(matches!(other, Err(LoadError::OtherMap)), "{name}");
}

/// The sections of `GameLogic::getCRC`, in the order it takes them.
const SECTIONS: [&str; 5] = ["objects", "seed", "partition", "players", "ai"];

/// How many frames past the load are played.
const PLAYED: u32 = 600;

/// The bytes one `getCRC` takes of each section, by object id or player index.
type Hashed = BTreeMap<&'static str, Vec<(u32, Vec<u8>)>>;

fn hashed(session: &mut GameSession<'_>) -> Hashed {
    let mut trace = Vec::new();
    let (sim, _) = session.save_parts();
    game_crc(sim, CrcStrings::LengthPrefixed, Some(&mut trace)).expect("crc");
    let mut out = Hashed::new();
    for (section, key, bytes) in trace {
        out.entry(section).or_default().push((key, bytes));
    }
    // The pathfinder's ring positions, after its marker (two transfers), extent,
    // two flags, an unused int, the ignored object and the queue:
    // `Pathfinder::xfer` writes only a version (`AIPathfind.cpp` 7513 to 7521), so
    // a loaded game starts at zero. The queued ids are compared.
    if let Some(ai) = out.get_mut("ai") {
        ai.drain(8..10);
    }
    out
}

/// The first transfer that differs: its key, or the count of transfers.
fn first_difference(a: &[(u32, Vec<u8>)], b: &[(u32, Vec<u8>)]) -> String {
    match a.iter().zip(b).position(|(a, b)| a != b) {
        Some(at) => format!(
            "transfer {at}: key {} {:02x?}, loaded key {} {:02x?}",
            a[at].0, a[at].1, b[at].0, b[at].1
        ),
        None => format!("{} transfers, {} loaded", a.len(), b.len()),
    }
}

/// A game saved at frame 300 and loaded into a new one is played beside the one
/// that was saved, on the same replay commands. The reference loses state in a
/// save too, so a difference is not by itself an error; the frames each section
/// matches must not become fewer.
#[test]
fn retail_loaded_games_play_on() {
    // Only a retail transfer build loads the objects.
    if !cfg!(feature = "retail-xfer-save") || cfg!(feature = "retail-crc") {
        return;
    }
    let Some((game_dir, user_dir)) = retail_dirs() else {
        return;
    };
    let fs = mount_game_archives(&OsDiskFileHost, &game_dir);
    let dirs = (game_dir.as_str(), user_dir.as_str());
    for (name, options) in games() {
        let ran = with_started(&fs, name, options.as_deref(), dirs, |original| {
            while original.session.frame() < FRAME {
                original.session.step().expect("step");
            }
            let path = original.map_path.clone();
            let file = original.save(
                &path,
                DrawableId(4321),
                SaveDate::default(),
                &[],
                &CampaignState::default(),
            );
            with_started(&fs, name, options.as_deref(), dirs, |loaded| {
                let map = loaded.map.clone();
                {
                    let (sim, parts) = loaded.session.save_parts();
                    // `load_game` refuses the file; this is the part that loads.
                    load_blocks(sim, parts, &file, &map, true).expect("load");
                }
                loaded.session.skip_replay_to(FRAME);
                assert_eq!(loaded.session.frame(), FRAME, "{name}");
                set_what_the_file_does_not_hold(
                    &mut original.session,
                    &mut loaded.session,
                    false,
                );
                play_beside(name, &mut original.session, &mut loaded.session);
            })
            .expect("the same game again");
        });
        if ran.is_none() {
            return;
        }
    }
}

/// The later saves of [`LATER`]: loaded, and saved again by the loader's own check.
#[test]
fn retail_loaded_later_games_have_their_units() {
    if !cfg!(feature = "retail-xfer-save") || cfg!(feature = "retail-crc") {
        return;
    }
    let Some((game_dir, user_dir)) = retail_dirs() else {
        return;
    };
    let fs = mount_game_archives(&OsDiskFileHost, &game_dir);
    let dirs = (game_dir.as_str(), user_dir.as_str());
    for (name, frame, not_loading) in LATER {
        let options = variant_options(name);
        let ran = with_started(&fs, name, Some(&options), dirs, |original| {
            while original.session.frame() < frame {
                original.session.step().expect("step");
            }
            let path = original.map_path.clone();
            let file = original.save(
                &path,
                DrawableId(4321),
                SaveDate::default(),
                &[],
                &CampaignState::default(),
            );
            let guards = guards_attacking(&mut original.session);
            assert!(name != LATER[0].0 || !guards.is_empty(), "no guard attacks");
            with_started(&fs, name, Some(&options), dirs, |loaded| {
                let map = loaded.map.clone();
                let (sim, parts) = loaded.session.save_parts();
                let read = load_blocks(sim, parts, &file, &map, true).expect("load");
                let logic = read.logic.expect("objects");
                let failed: Vec<&str> = logic.failed.keys().map(String::as_str).collect();
                assert_eq!(failed, not_loading, "{name}: {:?}", logic.failed);
                // The guard states' `loadPostProcess` makes the attack states again.
                assert_eq!(guards_attacking(&mut loaded.session), guards, "{name}");
            })
            .expect("the same game again");
        });
        if ran.is_none() {
            return;
        }
    }
}

/// The first of [`LATER`], `defcon6` at 9000, played on beside the game that was
/// saved, as [`retail_loaded_games_play_on`] does for frame 300. The other later
/// saves have not been played on.
#[test]
fn retail_loaded_later_games_play_on() {
    if !cfg!(feature = "retail-xfer-save") || cfg!(feature = "retail-crc") {
        return;
    }
    let Some((game_dir, user_dir)) = retail_dirs() else {
        return;
    };
    let fs = mount_game_archives(&OsDiskFileHost, &game_dir);
    let dirs = (game_dir.as_str(), user_dir.as_str());
    let (name, frame, _) = LATER[0];
    let options = variant_options(name);
    with_started(&fs, name, Some(&options), dirs, |original| {
        while original.session.frame() < frame {
            original.session.step().expect("step");
        }
        let path = original.map_path.clone();
        let file = original.save(
            &path,
            DrawableId(4321),
            SaveDate::default(),
            &[],
            &CampaignState::default(),
        );
        with_started(&fs, name, Some(&options), dirs, |loaded| {
            let map = loaded.map.clone();
            {
                let (sim, parts) = loaded.session.save_parts();
                load_blocks(sim, parts, &file, &map, true).expect("load");
            }
            loaded.session.skip_replay_to(frame);
            set_what_the_file_does_not_hold(&mut original.session, &mut loaded.session, true);
            let context = format!("{name} {frame}");
            play_beside(&context, &mut original.session, &mut loaded.session);
        })
        .expect("the same game again");
    });
}

/// The units whose guard, in an attacking state, has its attack state.
fn guards_attacking(session: &mut GameSession<'_>) -> Vec<i32> {
    let (sim, _) = session.save_parts();
    let slots: Vec<_> = sim.world.objects.world_iter().collect();
    let mut out = Vec::new();
    for slot in slots {
        let id = sim.world.objects.id_of(slot).expect("id");
        let modules = sim.world.objects.get(slot).expect("object").behaviors.clone();
        for (ms, _) in modules {
            let attacking = sim.dispatch_module(ms, |module, _, _| {
                let ai = module.as_any_mut()?.downcast_mut::<AiUpdate>()?;
                Some(ai.machine.guard.is_attack())
            });
            if attacking.ok().flatten() == Some(true) {
                out.push(id.0);
            }
        }
    }
    out.sort_unstable();
    out
}

/// `AIAttackState::loadPostProcess`: the victim's team and the locked weapon of
/// every entered attack state come back. Only the attack states of the machines
/// named in [`attack_unsaved`] are compared, not a jet's own.
#[test]
fn retail_loaded_attack_states_have_their_victims() {
    if !cfg!(feature = "retail-xfer-save") || cfg!(feature = "retail-crc") {
        return;
    }
    let Some((game_dir, user_dir)) = retail_dirs() else {
        return;
    };
    let fs = mount_game_archives(&OsDiskFileHost, &game_dir);
    let dirs = (game_dir.as_str(), user_dir.as_str());
    let (name, frame) = ATTACKING;
    with_started(&fs, name, None, dirs, |original| {
        while original.session.frame() < frame {
            original.session.step().expect("step");
        }
        let path = original.map_path.clone();
        let file = original.save(
            &path,
            DrawableId(4321),
            SaveDate::default(),
            &[],
            &CampaignState::default(),
        );
        let attacks = attack_unsaved(&mut original.session);
        with_started(&fs, name, None, dirs, |loaded| {
            let map = loaded.map.clone();
            let (sim, parts) = loaded.session.save_parts();
            load_blocks(sim, parts, &file, &map, true).expect("load");
            let again = attack_unsaved(&mut loaded.session);
            assert!(again.len() >= 10, "{} of {}", again.len(), attacks.len());
            for state in &again {
                assert!(attacks.contains(state), "{state:?}");
            }
        })
        .expect("the same game again");
    });
}

/// What the entered attack state objects of every unit hold that no block does.
fn attack_unsaved(session: &mut GameSession<'_>) -> Vec<(i32, usize, String)> {
    let (sim, _) = session.save_parts();
    let slots: Vec<_> = sim.world.objects.world_iter().collect();
    let mut out = Vec::new();
    for slot in slots {
        let id = sim.world.objects.id_of(slot).expect("id");
        let object = sim.world.objects.get(slot).expect("object");
        let modules = object.behaviors.clone();
        for (ms, _) in modules {
            let states = sim.dispatch_module(ms, |module, _, _| {
                let ai = module.as_any_mut()?.downcast_mut::<AiUpdate>()?;
                let attacks = &ai.machine.attacks;
                let states = [
                    &attacks.main,
                    &attacks.attack_move,
                    &attacks.then_idle,
                    &attacks.guard,
                ];
                Some(
                    states
                        .iter()
                        .enumerate()
                        .filter(|(_, s)| s.machine.is_some())
                        .map(|(i, s)| (id.0, i, format!("{:?}", s.unsaved())))
                        .collect::<Vec<_>>(),
                )
            });
            out.extend(states.ok().flatten().unwrap_or_default());
        }
    }
    out.sort();
    out
}

fn play_beside(name: &str, original: &mut GameSession<'_>, loaded: &mut GameSession<'_>) {
    // Frames past the load at which each section first differs.
    let mut first: BTreeMap<&str, u32> = BTreeMap::new();
    for played in 0..=PLAYED {
        if played > 0 {
            original.step().expect("step");
            loaded.step().expect("step the loaded game");
        }
        let (a, b) = (hashed(original), hashed(loaded));
        for section in SECTIONS {
            if !first.contains_key(section) && a.get(section) != b.get(section) {
                first.insert(section, played);
                let empty = Vec::new();
                eprintln!(
                    "{name}: {section} differs {played} frames after loading: {}",
                    first_difference(
                        a.get(section).unwrap_or(&empty),
                        b.get(section).unwrap_or(&empty)
                    )
                );
            }
        }
        if first.len() == SECTIONS.len() {
            break;
        }
    }
    eprintln!("{name}: first differences {first:?}");
    for section in SECTIONS {
        let matched = first.get(section).copied().unwrap_or(PLAYED + 1);
        let floor = MATCHED
            .iter()
            .find(|m| m.0 == name && m.1 == section)
            .map_or(PLAYED + 1, |m| m.2);
        assert!(matched >= floor, "{name} {section}: {matched} < {floor}");
    }
}

/// The ratchet: frames past the load that a section matches, for those that do not
/// match all of them. The `defcon6` AI difference is the history of the pathfind
/// map: which of two overlapping obstacles holds a cell, and the pinched and
/// impassable cells depend on the order footprints came and went. The loader
/// resets the pathfinder and `Pathfinder::newMap` (`AIPathfind.cpp` 847 to 897)
/// classifies the objects in list order, so from reading the reference loses it
/// too (not run). The object difference stays when the saved game's pathfinder is
/// copied into the loaded one.
///
/// `defcon6` loaded at 9000 matches only at frame 0. At frame 1 a dead piece of
/// debris (object 519) dies a second time in the loaded game, which draws random
/// numbers: `InactiveBody::xfer` leaves out `m_dieCalled` (packet `PKT-175`), so
/// from reading the reference does the same. Not yet confirmed by a run in which
/// the saved game loses the flag too.
const MATCHED: [(&str, &str, u32); 7] = [
    ("defcon6.rep 9000", "objects", 1),
    ("defcon6.rep 9000", "seed", 1),
    // The port's own block now puts back the AI groups the reference loses, which this
    // comparison (made as the reference loads) counts as a difference at once.
    ("defcon6.rep 9000", "ai", 0),
    ("defcon6.rep 9000", "partition", 6),
    ("defcon6.rep 9000", "players", 33),
    ("defcon6.rep", "objects", 445),
    ("defcon6.rep", "ai", 124),
];
