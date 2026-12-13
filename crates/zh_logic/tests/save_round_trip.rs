//! Saving and loading a game must not change how it plays: a game saved at frame N and
//! loaded into a fresh session gives the logic CRC of the game that was never saved, at
//! every later checkpoint. Replays and a skirmish with computer players, saved early,
//! mid and late. Self consistency only; the reference engine is not consulted.
//!
//! Needs the game and the user data directory (`ZH_DIR`, `ZH_USER_DIR`); without them it
//! does nothing. `ROUND_TRIP_ONLY=<case>[,<case>]` picks cases and `ROUND_TRIP_FRAMES=a,b`
//! the save frames (default `FRAMES`).

#[path = "game_start_support/mod.rs"]
#[allow(dead_code)]
mod support;

use std::collections::BTreeMap;

use support::{options_parms, percent_decode, replay_parms, retail_dirs};
use zh_common::io::big_file_system::BigFileSystem;
use zh_common::io::file::OsDiskFileHost;
use zh_common::io::recorder::ReplayReader;
use zh_common::types::{DrawableId, ObjectId};
use zh_common::xfer::game_state::{CampaignState, SaveDate};
use zh_common::xfer::game_state_map::MapDirs;
use zh_logic::gamelogic::game_crc::{game_crc_sites, CrcStrings};
use zh_logic::gamelogic::game_engine::{mount_game_archives, GameDataLoader};
use zh_logic::gamelogic::game_logic::ReplayGameRules;
use zh_logic::gamelogic::load_game::load_game;
use zh_logic::gamelogic::save_game::SaveInputs;
use zh_logic::gamelogic::save_object::{save_object, ObjectSaveEnv};
use zh_logic::gamelogic::session::GameSession;
use zh_logic::modules::update::ai_update::AiUpdate;
use zh_logic::object::thing::ThingTerrainAccess;

const STARTS: &str = include_str!("../../../docs/golden_vectors/GameStart.json");
const GAME_REPLAY: i32 = 3;
const GAME_SKIRMISH: i32 = zh_common::xfer::game_state_map::GAME_SKIRMISH;
/// Early, mid and late.
const FRAMES: [u32; 3] = [300, 3000, 9000];
/// Frames played past each save.
const PLAYED: u32 = 300;
/// The spacing of the checkpoints (`ROUND_TRIP_EVERY` overrides it).
fn every() -> u32 {
    std::env::var("ROUND_TRIP_EVERY")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(20)
}

struct Case {
    name: &'static str,
    /// The replay file, or none for a game played from its options alone.
    replay: Option<&'static str>,
    /// The `GameStart.json` game whose options the game takes.
    options_of: Option<&'static str>,
}

const CASES: [Case; 3] = [
    Case {
        name: "replay",
        replay: Some("macos_2p_vanilla_map.rep"),
        options_of: None,
    },
    Case {
        name: "replay_defcon6",
        replay: Some("macos_2p_vanilla_map.rep"),
        options_of: Some("defcon6.rep"),
    },
    Case {
        name: "skirmish",
        replay: None,
        options_of: Some("teams_random.rep"),
    },
];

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

struct Started<'a> {
    session: GameSession<'a>,
    map_path: String,
    map: Vec<u8>,
    user_save: String,
    user_maps: String,
    /// `TheSkirmishGameInfo` of a game played from its options.
    skirmish: Option<zh_common::xfer::skirmish_game_info::SkirmishGameInfo>,
}

fn with_started(
    fs: &BigFileSystem,
    case: &Case,
    (game_dir, user_dir): (&str, &str),
    f: impl FnOnce(&mut Started<'_>),
) -> Option<()> {
    let options = case.options_of.map(variant_options);
    let mut bytes = None;
    let mut path = std::path::PathBuf::new();
    if let Some(file) = case.replay {
        path = std::path::Path::new(user_dir).join("Replays").join(file);
        let mut read = std::fs::read(&path).ok()?;
        if let Some(options) = &options {
            let at = read
                .windows(7)
                .position(|w| w == b"US=1;M=")
                .expect("options in the replay");
            let end = at + read[at..].iter().position(|&b| b == 0).expect("end");
            read.splice(at..end, options.bytes());
        }
        bytes = Some(read);
    }
    let mut loader = GameDataLoader::new();
    loader.load_startup(fs);
    let rules = ReplayGameRules::new(&loader);
    let replay = match &bytes {
        Some(bytes) => Some(ReplayReader::open(bytes, &rules).expect("replay")),
        None => None,
    };
    let parms = match &options {
        Some(options) => options_parms(fs, &loader, options, game_dir, user_dir),
        None => replay_parms(fs, &loader, &path, game_dir, user_dir),
    }?;
    let map = parms.map.clone();
    let skirmish = parms
        .game
        .as_ref()
        .map(zh_common::xfer::skirmish_game_info::SkirmishGameInfo::from_options);
    f(&mut Started {
        session: GameSession::start(loader, parms, replay).expect("game start"),
        map_path: map.path,
        map: map.bytes,
        user_save: format!("{user_dir}/Save/"),
        user_maps: format!("{user_dir}/Maps"),
        skirmish,
    });
    Some(())
}

impl Started<'_> {
    fn save(&mut self, mode: i32) -> Vec<u8> {
        let drawable_ids = BTreeMap::new();
        let inputs = SaveInputs {
            date: SaveDate::default(),
            description: Vec::new(),
            campaign: CampaignState::default(),
            map_path: &self.map_path,
            map: &self.map,
            dirs: MapDirs {
                save: &self.user_save,
                maps: "Maps",
                user_maps: &self.user_maps,
            },
            game_mode: mode,
            skirmish: self.skirmish.as_ref().filter(|_| mode == GAME_SKIRMISH),
            drawable_id_counter: DrawableId(4321),
            drawable_ids: &drawable_ids,
            wide_chars_32: true,
        };
        self.session.save(&inputs).expect("save")
    }
}

/// What each transfer of `getCRC` held: section, key, bytes and the line that made it
/// (meaningful with `--features call-sites`).
type Transfer = (&'static str, u32, Vec<u8>, String);
type Digest = Vec<Transfer>;

fn digest(session: &mut GameSession<'_>) -> Digest {
    let mut trace = Vec::new();
    let mut sites = Vec::new();
    let (sim, _) = session.save_parts();
    game_crc_sites(
        sim,
        CrcStrings::LengthPrefixed,
        Some(&mut trace),
        Some(&mut sites),
    )
    .expect("crc");
    trace
        .into_iter()
        .zip(sites)
        .map(|((section, key, bytes), site)| {
            (
                section,
                key,
                bytes,
                format!("{}:{}", site.file(), site.line()),
            )
        })
        .collect()
}

fn same(a: &Digest, b: &Digest) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(a, b)| a.0 == b.0 && a.1 == b.1 && a.2 == b.2)
}

/// The transfers of each object or section, in order.
fn grouped(d: &Digest) -> Vec<((&'static str, u32), Vec<&Transfer>)> {
    let mut out: Vec<((&'static str, u32), Vec<&Transfer>)> = Vec::new();
    for t in d {
        match out.last_mut() {
            Some((key, list)) if *key == (t.0, t.1) => list.push(t),
            _ => out.push(((t.0, t.1), vec![t])),
        }
    }
    out
}

/// The first object or section whose transfers differ, and where.
fn describe(a: &Digest, b: &Digest) -> String {
    let (ga, gb) = (grouped(a), grouped(b));
    for (key, list) in &ga {
        let Some(other) = gb.iter().find(|g| g.0 == *key) else {
            return format!("{key:?} is not in the loaded game");
        };
        let at = list
            .iter()
            .zip(&other.1)
            .position(|(x, y)| x.2 != y.2)
            .unwrap_or_else(|| list.len().min(other.1.len()));
        if at < list.len() || at < other.1.len() {
            let show = |l: &[&Transfer], at: usize| {
                l.get(at).map_or_else(
                    || "none".to_owned(),
                    |t| format!("{:02x?} from {}", t.2, t.3),
                )
            };
            let before = at
                .checked_sub(1)
                .map_or("start".to_owned(), |i| list[i].3.clone());
            return format!(
                "{key:?} transfer {at} of {} ({} loaded): {} against {}; the one before from {before}",
                list.len(),
                other.1.len(),
                show(list, at),
                show(&other.1, at)
            );
        }
    }
    let only: Vec<_> = gb
        .iter()
        .filter(|g| !ga.iter().any(|a| a.0 == g.0))
        .take(5)
        .map(|g| g.0)
        .collect();
    format!(
        "{} groups, {} loaded; only loaded: {only:?}",
        ga.len(),
        gb.len()
    )
}

fn wanted(frames: &[u32], at: u32) -> bool {
    frames
        .iter()
        .any(|&n| at >= n && at <= n + PLAYED && (at - n) % every() == 0)
}

/// The mode of the game for the file's `GameStateMap` block.
fn mode_of(case: &Case) -> i32 {
    if case.replay.is_some() {
        GAME_REPLAY
    } else {
        GAME_SKIRMISH
    }
}

fn round_trip(fs: &BigFileSystem, case: &Case, frames: &[u32], dirs: (&str, &str)) -> Vec<String> {
    let mut failures = Vec::new();
    let last = frames.iter().max().copied().unwrap_or(0) + PLAYED;
    // The game that is never saved.
    let mut straight: BTreeMap<u32, Digest> = BTreeMap::new();
    let ran = with_started(fs, case, dirs, |game| loop {
        let at = game.session.frame();
        if wanted(frames, at) {
            straight.insert(at, digest(&mut game.session));
        }
        if at >= last {
            break;
        }
        game.session.step().expect("step");
    });
    if ran.is_none() {
        zh_common::retail_skip!("{}: no replay", case.name);
        return failures;
    }
    // The game that is saved on the way: saving must not change it.
    let mut files = BTreeMap::new();
    with_started(fs, case, dirs, |game| {
        let mut next = frames.iter().copied();
        let mut due = next.next();
        loop {
            let at = game.session.frame();
            if Some(at) == due {
                files.insert(at, game.save(mode_of(case)));
                let kept = digest(&mut game.session);
                if !same(&kept, &straight[&at]) {
                    failures.push(format!(
                        "{} @{at}: saving changed the game: {}",
                        case.name,
                        describe(&straight[&at], &kept)
                    ));
                }
                due = next.next();
            }
            if due.is_none() {
                break;
            }
            game.session.step().expect("step");
        }
    });
    for (&n, file) in &files {
        let mut seen = 0;
        with_started(fs, case, dirs, |game| {
            let map = game.map.clone();
            {
                let (sim, parts) = game.session.save_parts();
                if let Err(error) = load_game(sim, parts, file, &map, true) {
                    failures.push(format!("{} @{n}: load refused: {error:?}", case.name));
                    return;
                }
            }
            game.session.skip_replay_to(n);
            assert_eq!(game.session.frame(), n, "{} frame after load", case.name);
            loop {
                let at = game.session.frame();
                if (at - n) % every() == 0 {
                    let loaded = digest(&mut game.session);
                    seen += 1;
                    if !same(&loaded, &straight[&at]) {
                        failures.push(format!(
                            "{} @{n}: differs {} frames after loading: {}",
                            case.name,
                            at - n,
                            describe(&straight[&at], &loaded)
                        ));
                        return;
                    }
                }
                if at >= n + PLAYED {
                    break;
                }
                game.session.step().expect("step");
            }
        });
        eprintln!("{} @{n}: {seen} checkpoints checked", case.name);
    }
    failures
}

#[test]
fn saved_and_loaded_games_play_as_unsaved_ones() {
    if cfg!(feature = "retail-crc") {
        return;
    }
    let Some((game_dir, user_dir)) = retail_dirs() else {
        return;
    };
    let fs = mount_game_archives(&OsDiskFileHost, &game_dir);
    let dirs = (game_dir.as_str(), user_dir.as_str());
    let only = std::env::var("ROUND_TRIP_ONLY").ok();
    let frames: Vec<u32> = std::env::var("ROUND_TRIP_FRAMES").ok().map_or_else(
        || FRAMES.to_vec(),
        |list| list.split(',').map(|f| f.parse().expect("frame")).collect(),
    );
    let mut failures = Vec::new();
    for case in &CASES {
        if only
            .as_ref()
            .is_some_and(|o| !o.split(',').any(|o| o == case.name))
        {
            continue;
        }
        failures.extend(round_trip(&fs, case, &frames, dirs));
    }
    // Saves made later in a game do not yet continue exactly here: the pathfinder's cell
    // state is rebuilt on load. These are tolerated until
    // fixed; any other failure, a frame-300 save included, fails the test.
    let gap = |f: &String| {
        KNOWN_GAPS
            .iter()
            .any(|g| f.starts_with(&format!("{g}: differs ")))
    };
    for g in KNOWN_GAPS {
        if !failures.iter().any(|f| f.starts_with(&format!("{g}: differs "))) {
            eprintln!("known gap now passes, remove it from KNOWN_GAPS: {g}");
        }
    }
    let unexpected: Vec<&String> = failures.iter().filter(|f| !gap(f)).collect();
    assert!(
        unexpected.is_empty(),
        "{}",
        unexpected.iter().map(|f| f.as_str()).collect::<Vec<_>>().join("\n")
    );
}

/// `TeamFactory::loadPostProcess` sets the next team and team prototype ids one past the
/// highest in use, so a loaded game would give the next team a lower id than the game that
/// was never saved once its newest teams were gone. `CHUNK_ZhExtra` keeps the counters.
#[test]
fn team_id_counters_survive_a_load() {
    if cfg!(feature = "retail-crc") {
        return;
    }
    let Some((game_dir, user_dir)) = retail_dirs() else {
        return;
    };
    let fs = mount_game_archives(&OsDiskFileHost, &game_dir);
    let dirs = (game_dir.as_str(), user_dir.as_str());
    let case = &CASES[2];
    let mut saved = None;
    with_started(&fs, case, dirs, |game| {
        while game.session.frame() < 3000 {
            game.session.step().expect("step");
        }
        let file = game.save(mode_of(case));
        let (_, parts) = game.session.save_parts();
        saved = Some((file, parts.teams.unique_team_id, parts.teams.unique_prototype_id));
    });
    let Some((file, team, prototype)) = saved else {
        return;
    };
    with_started(&fs, case, dirs, |game| {
        let map = game.map.clone();
        let (sim, parts) = game.session.save_parts();
        load_game(sim, parts, &file, &map, true).expect("load");
        let (_, parts) = game.session.save_parts();
        assert_eq!(
            (parts.teams.unique_team_id, parts.teams.unique_prototype_id),
            (team, prototype)
        );
    });
}

/// Round trips known not to be exact yet, as "<case> @<frame>".
const KNOWN_GAPS: [&str; 0] = [];

/// Every object as the file would hold it, by id: head, then each module by class, tail.
fn snapshots(session: &mut GameSession<'_>) -> BTreeMap<u32, Vec<(String, Vec<u8>)>> {
    let drawable_ids = BTreeMap::new();
    let (sim, parts) = session.save_parts();
    let env = ObjectSaveEnv {
        teams: &*parts.teams,
        named_objects: &parts.named_objects[..],
        drawable_ids: &drawable_ids,
        difficulty_bonus: parts.scripts.engine.objects_receive_difficulty_bonus.into(),
    };
    let slots: Vec<_> = sim.world.objects.world_iter().collect();
    let mut out = BTreeMap::new();
    for slot in slots {
        let id = sim.world.objects.id_of(slot).expect("id");
        let Ok(saved) = save_object(sim, &env, slot) else {
            continue;
        };
        let mut parts = vec![("head".to_owned(), saved.head)];
        for module in saved.modules {
            parts.push((module.class, module.data.unwrap_or_default()));
        }
        parts.push(("tail".to_owned(), saved.tail));
        out.insert(id.0 as u32, parts);
    }
    out
}

/// What differs between two snapshot sets, briefly.
fn snapshot_diff(
    a: &BTreeMap<u32, Vec<(String, Vec<u8>)>>,
    b: &BTreeMap<u32, Vec<(String, Vec<u8>)>>,
) -> Vec<String> {
    let mut out = Vec::new();
    for (id, parts) in a {
        let Some(other) = b.get(id) else {
            out.push(format!("object {id} is missing"));
            continue;
        };
        for (x, y) in parts.iter().zip(other) {
            if x.1 != y.1 {
                let at = x.1.iter().zip(&y.1).position(|(p, q)| p != q);
                let around = |v: &[u8]| {
                    let from = at.unwrap_or(0).saturating_sub(4);
                    v[from..(from + 40).min(v.len())].to_vec()
                };
                let text: String = parts[0]
                    .1
                    .iter()
                    .take(120)
                    .map(|&b| if b.is_ascii_alphanumeric() || b == b'_' { b as char } else { '.' })
                    .collect();
                let classes: Vec<&str> = parts.iter().map(|p| p.0.as_str()).collect();
                out.push(format!(
                    "object {id} [{text}] {classes:?} {}: {} bytes against {}, first difference at {at:?}: {:02x?} against {:02x?}",
                    x.0,
                    x.1.len(),
                    y.1.len(),
                    around(&x.1),
                    around(&y.1)
                ));
            }
        }
    }
    out.truncate(14);
    out
}

/// `ROUND_TRIP_DETAIL=<case>:<frame>`: plays the saved game and the loaded one side by
/// side, and where the logic CRC first differs says which saved module state of which
/// object differed one frame earlier.
#[test]
fn detail_of_a_difference() {
    let Ok(want) = std::env::var("ROUND_TRIP_DETAIL") else {
        return;
    };
    let Some((game_dir, user_dir)) = retail_dirs() else {
        return;
    };
    let (name, frame) = want.split_once(':').expect("case:frame");
    let n: u32 = frame.parse().expect("frame");
    let case = CASES.iter().find(|c| c.name == name).expect("case");
    let fs = mount_game_archives(&OsDiskFileHost, &game_dir);
    let dirs = (game_dir.as_str(), user_dir.as_str());
    if let (true, Some(file)) = (std::env::var("ROUND_TRIP_MSGS").is_ok(), case.replay) {
        let mut loader = GameDataLoader::new();
        loader.load_startup(&fs);
        let rules = ReplayGameRules::new(&loader);
        let bytes = std::fs::read(std::path::Path::new(&user_dir).join("Replays").join(file)).expect("replay");
        let mut reader = ReplayReader::open(&bytes, &rules).expect("replay");
        for (frame, cmd) in reader.read_all() {
            if frame + 3 >= n && frame <= n + 3 {
                eprintln!("command at {frame}: type {} player {} args {}", cmd.msg_type, cmd.player_index, cmd.args.len());
            }
        }
    }
    with_started(&fs, case, dirs, |saved| {
        while saved.session.frame() < n {
            saved.session.step().expect("step");
        }
        let file = saved.save(mode_of(case));
        with_started(&fs, case, dirs, |loaded| {
            let map = loaded.map.clone();
            {
                let (sim, parts) = loaded.session.save_parts();
                load_game(sim, parts, &file, &map, true).expect("load");
            }
            loaded.session.skip_replay_to(n);
            let (pa, pb) = (
                pathfinder_lines(&mut saved.session),
                pathfinder_lines(&mut loaded.session),
            );
            for line in pathfinder_diff(&pa, &pb) {
                eprintln!("pathfinder: {line}");
            }
            let flags = |g: &mut GameSession<'_>| {
                let e = &g.save_parts().1.scripts.engine;
                format!("{} {:?}", e.num_flags, e.flags.iter().take(e.num_flags as usize).collect::<Vec<_>>())
            };
            let (fa, fb) = (flags(&mut saved.session), flags(&mut loaded.session));
            eprintln!("flags equal {}: saved {}", fa == fb, &fa[..fa.len().min(700)]);
            if fa != fb {
                eprintln!("flags loaded {}", &fb[..fb.len().min(700)]);
            }
            let teams = |g: &mut GameSession<'_>| {
                let (_, parts) = g.save_parts();
                let team = parts.teams.team(zh_common::types::TeamId(6));
                format!("{:?}", team.map(|t| (t.should_attempt_generic_script, t.prototype, t.members.len())))
            };
            eprintln!("team6 saved: {}", teams(&mut saved.session));
            eprintln!("team6 loaded: {}", teams(&mut loaded.session));
            let gen = |g: &mut GameSession<'_>| format!("{:?}", g.save_parts().1.scripts.generic_state().into_iter().filter(|(_, c)| c.iter().any(Option::is_some)).collect::<Vec<_>>());
            eprintln!("generic saved: {}", gen(&mut saved.session));
            eprintln!("generic loaded: {}", gen(&mut loaded.session));
            let squads = |g: &mut GameSession<'_>| format!("{:?}", g.save_parts().0.world.player_squads);
            let (sa, sb) = (squads(&mut saved.session), squads(&mut loaded.session));
            if sa != sb {
                eprintln!("squads: saved {}", &sa[..sa.len().min(900)]);
                eprintln!("squads: loaded {}", &sb[..sb.len().min(900)]);
            }
            let part = |g: &mut GameSession<'_>| g.save_parts().0.world.partition.state_lines();
            let (qa, qb) = (part(&mut saved.session), part(&mut loaded.session));
            for line in pathfinder_diff(&qa, &qb) {
                eprintln!("partition: {line}");
            }
            eprintln!("saved 178: {}", schedules(&mut saved.session, 178));
            eprintln!("loaded 178: {}", schedules(&mut loaded.session, 178));
            eprintln!("saved: {}", ring_info(&mut saved.session));
            eprintln!("loaded: {}", ring_info(&mut loaded.session));
            let mut before = (
                snapshots(&mut saved.session),
                snapshots(&mut loaded.session),
            );
            let watch: Option<i32> = std::env::var("ROUND_TRIP_OBJECT")
                .ok()
                .and_then(|v| v.parse().ok());
            for played in 0..PLAYED {
                if let Some(id) = watch {
                    let at = |game: &mut GameSession<'_>| {
                        let (sim, _) = game.save_parts();
                        sim.world
                            .objects
                            .slot_by_id(ObjectId(id))
                            .and_then(|s| sim.world.objects.get(s))
                            .map(|o| {
                                let p = *o.thing.get_position();
                                let g = sim.terrain.as_ref().get_ground_height(p.x, p.y, None);
                                (p, o.layer, g)
                            })
                    };
                    let loco = |game: &mut GameSession<'_>| {
                        let (sim, _) = game.save_parts();
                        let slot = sim.world.objects.slot_by_id(ObjectId(id))?;
                        let ms = sim.world.objects.get(slot)?.ai_slot?;
                        sim.dispatch_module(ms, |module, _sim, _| {
                            let ai = module.as_any_mut()?.downcast_mut::<AiUpdate>()?;
                            Some(format!(
                                "victim {:?} guard {:?} state {:?} sleep {} goal {:?} {:?} {:?} nextmood {} set {:?} cur {:?} goal {:?} {:?} loco {:?}",
                                ai.current_victim_id,
                                ai.machine.guard.machine.as_ref().map(|m| (m.current, m.nemesis, m.target_to_guard)),
                                ai.machine.current,
                                ai.machine.sleep_till,
                                ai.machine.goal_object_id,
                                ai.machine.goal_position,
                                ai.machine.temporary,
                                ai.next_mood_check_time,
                                ai.cur_locomotor_set,
                                ai.cur_locomotor,
                                ai.locomotor_goal_type,
                                ai.locomotor_goal_data,
                                ai.cur_locomotor().map(|l| (
                                    l.template.name.clone(),
                                    l.preferred_height,
                                    l.preferred_height_damping,
                                    l.flags,
                                    l.max_lift,
                                    l.maintain_pos
                                ))
                            ))
                        })
                        .ok()
                        .flatten()
                    };
                    if played < 3 {
                        let live = |all: String| -> String {
                            all.split('[').filter(|p| !p.contains("1073741823")).collect::<Vec<_>>().join(" [")
                        };
                        eprintln!("+{played} saved schedules: {}", live(schedules(&mut saved.session, id)));
                        eprintln!("+{played} loaded schedules: {}", live(schedules(&mut loaded.session, id)));
                        eprintln!("saved ai: {:?}", loco(&mut saved.session));
                        eprintln!("loaded ai: {:?}", loco(&mut loaded.session));
                    }
                    eprintln!("frame +{played} object {id} saved: {:?}", at(&mut saved.session));
                    eprintln!("frame +{played} object {id} loaded: {:?}", at(&mut loaded.session));
                }
                let ours = digest(&mut saved.session);
                let theirs = digest(&mut loaded.session);
                if !same(&ours, &theirs) {
                    eprintln!("differs at {played}: {}", describe(&ours, &theirs));
                    for line in snapshot_diff(&before.0, &before.1) {
                        eprintln!("one frame before: {line}");
                    }
                    let now = (
                        snapshots(&mut saved.session),
                        snapshots(&mut loaded.session),
                    );
                    for line in snapshot_diff(&now.0, &now.1).iter().take(3) {
                        eprintln!("at that frame: {}", line.find("\"tail\"]").map_or("", |i| &line[i + 7..]));
                    }
                }
                let now = (
                    snapshots(&mut saved.session),
                    snapshots(&mut loaded.session),
                );
                let diff = snapshot_diff(&now.0, &now.1);
                if !diff.is_empty() && std::env::var("ROUND_TRIP_NOSTATE").is_err() {
                    eprintln!("saved state differs at {played}: {diff:?}");
                    // The line that wrote the bytes where the first object's first
                    // differing module differs.
                    let words: Vec<&str> = diff[0].split(' ').collect();
                    let id: u32 = words[1].parse().unwrap_or(0);
                    let at: usize = diff[0]
                        .split("first difference at Some(")
                        .nth(1)
                        .and_then(|t| t.split(')').next())
                        .and_then(|t| t.parse().ok())
                        .unwrap_or(0);
                    let site = |game: &mut GameSession<'_>| {
                        let (sim, _) = game.save_parts();
                        let slot = sim.world.objects.slot_by_id(ObjectId(id as i32))?;
                        let modules = sim.world.objects.get(slot)?.behaviors.clone();
                        modules.iter().find_map(|&(ms, _)| {
                            sim.dispatch_module(ms, |module, sim, _| {
                                let mut sites = SiteXfer::default();
                                module.xfer(&mut sites, &*sim).ok()?;
                                if !module.as_any_mut().is_some_and(|a| a.is::<AiUpdate>()) {
                                    return None;
                                }
                                sites.at(at)
                            })
                            .ok()
                            .flatten()
                        })
                    };
                    eprintln!(
                        "object {id} byte {at} written by: saved {:?}, loaded {:?}",
                        site(&mut saved.session),
                        site(&mut loaded.session)
                    );
                    return;
                }
                before = now;
                if std::env::var("ZH_GEN_TRACE").is_ok() {
                    eprintln!("STEP saved");
                }
                saved.session.step().expect("step");
                if std::env::var("ZH_GEN_TRACE").is_ok() {
                    eprintln!("STEP loaded");
                }
                loaded.session.step().expect("step");
            }
            eprintln!("no difference in {PLAYED} frames");
        });
    });
}


/// The pathfinder's cells, zones and layers, one line each (test only).
fn pathfinder_lines(session: &mut GameSession<'_>) -> Vec<String> {
    use zh_logic::pathfinder::pathfind_cell_info::CellIdx;
    let (sim, _) = session.save_parts();
    let Some(p) = sim.world.pathfinder.as_ref() else {
        return vec!["no pathfinder".into()];
    };
    let grid = p.map().grid();
    let mut out = Vec::new();
    for i in 0..grid.len() {
        let c = grid.cell(CellIdx(i));
        let info = c.info_idx.and_then(|ii| grid.pool().get(ii));
        let info = info.map(|f| {
            format!(
                "goal {:?} pos {:?} air {:?} obs {:?} blk {} fence {} tr {} open {} closed {}",
                f.goal_unit_id, f.pos_unit_id, f.goal_aircraft_id, f.obstacle_id, f.blocked_by_ally,
                f.obstacle_is_fence, f.obstacle_is_transparent, f.open, f.closed
            )
        });
        out.push(format!(
            "cell {i} {:?}: {:?} z{} {:?} obs {:?} fence {} tr {} blk {} air {} pinch {} cl {:?} layer {:?} info {:?}",
            grid.coord(CellIdx(i)),
            c.cell_type,
            c.zone,
            c.flags,
            c.obstacle_id,
            c.obstacle_is_fence,
            c.obstacle_is_transparent,
            c.blocked_by_ally,
            c.aircraft_goal,
            c.pinched,
            c.connects_to_layer,
            c.layer,
            info
        ));
    }
    let z = p.zones();
    out.push(format!(
        "zones max {} next {} alloc {} extent {:?}",
        z.max_zone, z.next_frame_to_calculate_zones, z.zones_allocated, z.zone_block_extent
    ));
    for (name, t) in [
        ("cliff", &z.ground_cliff_zones),
        ("water", &z.ground_water_zones),
        ("rubble", &z.ground_rubble_zones),
        ("terrain", &z.terrain_zones),
        ("crusher", &z.crusher_zones),
        ("hier", &z.hierarchical_zones),
    ] {
        out.push(format!("table {name} {t:?}"));
    }
    for (i, b) in z.zone_blocks.iter().enumerate() {
        out.push(format!("block {i} {b:?}"));
    }
    out.push(format!("queue {:?}", p.queue_state()));
    out
}

fn pathfinder_diff(a: &[String], b: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    if a.len() != b.len() {
        out.push(format!("{} lines against {}", a.len(), b.len()));
    }
    let mut n = 0;
    let bare = |l: &str| -> String {
        if !l.starts_with("cell ") {
            return l.to_owned();
        }
        l.split(' ')
            .filter(|t| !(t.starts_with('z') && t[1..].chars().all(|c| c.is_ascii_digit())))
            .collect::<Vec<_>>()
            .join(" ")
    };
    for (x, y) in a.iter().zip(b) {
        if x == y {
            continue;
        }
        if x.starts_with("cell ") && std::env::var("ROUND_TRIP_ZONES").is_err() && bare(x) == bare(y) {
            continue;
        }
        {
            n += 1;
            if out.len() < 12 {
                out.push(format!("saved:  {}", &x[..x.len().min(500)]));
                out.push(format!("loaded: {}", &y[..y.len().min(500)]));
            }
        }
    }
    out.push(format!("{n} lines differ"));
    out
}

/// A saving `Xfer` that remembers the line of each transfer.
#[derive(Default)]
struct SiteXfer {
    sites: Vec<(usize, usize, String)>,
    size: usize,
}

impl SiteXfer {
    fn at(&self, byte: usize) -> Option<String> {
        self.sites
            .iter()
            .find(|(from, len, _)| (*from..from + len).contains(&byte))
            .map(|s| s.2.clone())
    }
}

impl zh_common::xfer::Xfer for SiteXfer {
    fn mode(&self) -> zh_common::xfer::XferMode {
        zh_common::xfer::XferMode::Save
    }

    #[track_caller]
    fn xfer_bytes(&mut self, buf: &mut [u8]) -> Result<(), zh_common::xfer::XferError> {
        let site = std::panic::Location::caller();
        self.sites.push((
            self.size,
            buf.len(),
            format!("{}:{}", site.file(), site.line()),
        ));
        self.size += buf.len();
        Ok(())
    }

    fn xfer_snapshot(
        &mut self,
        snapshot: &mut dyn zh_common::xfer::Snapshot,
    ) -> Result<(), zh_common::xfer::XferError> {
        snapshot.xfer(self)
    }
}

fn ring_info(game: &mut GameSession<'_>) -> String {
    let (sim, _) = game.save_parts();
    let p = sim.world.pathfinder.as_ref().expect("pathfinder");
    let (ring, head, tail) = p.queue_state();
    let live: Vec<_> = ring.iter().filter(|i| i.0 > 0).map(|i| i.0).collect();
    format!(
        "ring {live:?} head {head} tail {tail} cells {}",
        p.cumulative_cells_allocated
    )
}

/// The heap's own schedule of every update module of the object: module index, next call.
fn schedules(game: &mut GameSession<'_>, id: i32) -> String {
    let (sim, _) = game.save_parts();
    let Some(slot) = sim.world.objects.slot_by_id(ObjectId(id)) else {
        return "gone".to_owned();
    };
    let list = sim
        .world
        .objects
        .get(slot)
        .map(|o| o.behaviors.clone())
        .unwrap_or_default();
    let heap = sim.world.sleepy_updates.as_slice().to_vec();
    list.iter()
        .enumerate()
        .filter(|(_, (ms, _))| heap.contains(ms))
        .map(|(i, &(ms, _))| {
            let at = heap.iter().position(|h| *h == ms).unwrap_or(0);
            format!(
                "[{i}: next {} heap {at}]",
                sim.world.modules.meta(ms).schedule.next_call_frame()
            )
        })
        .collect()
}
