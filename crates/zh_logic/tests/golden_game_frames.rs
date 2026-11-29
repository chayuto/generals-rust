//! The first logic frames after game start compared with the running reference
//! engine, for the games of `golden_game_start.rs`, playing the same recorded player
//! commands. `tests/cpp_harness/gen_game_frames.py` recorded
//! `docs/golden_vectors/GameFrames.json`: for each game and field, the frames at
//! which the field's digest changes (counts and digests only). That holds for the
//! first `FRAMES` frames. `GameFramesLong.json` holds the frames after them, up to
//! `LAST`, as one digest per block of `BLOCK` frames over the field's value at each
//! of them: a difference at any frame shows, and is reported as its block's first.
//!
//! The port does not agree yet, so the test is a ratchet.
//! `game_frames_agreement.txt` holds, per game and field, the first frame at which
//! the port differs. The test fails when a field differs earlier than that; when a
//! field agrees longer it says so, and `GAME_FRAMES_RATCHET=write` rewrites the
//! file from a run, which is how a gain is held.
//!
//! Frame N is the world after N logic frames. The retail test needs what
//! `golden_game_start.rs` needs and passes without comparing when it is missing.
//! `GAME_FRAMES_ONLY=<game.rep>` runs one game; `GAME_FRAMES_DUMP=<dir>` writes the
//! port's rows of every frame, laid out as the harness lays out the reference's.
//! The games run on `GAME_FRAMES_JOBS` threads (default: four, or fewer cores).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use zh_common::io::file::OsDiskFileHost;
use zh_common::io::recorder::{ReplayArg, ReplayCommand, ReplayReader};
use zh_common::math::Coord3D;
use zh_common::runtime::game_logic_dispatch::MSG_SET_RALLY_POINT;
use zh_common::types::{Bool, ObjectId, TeamId};
use zh_logic::ai::{ai_group, ai_player};
use zh_logic::arena::{FacetMask, ObjectSlot};
use zh_logic::modules::CommandSourceType;
use zh_logic::rules::kind_of::KindOfType;
use zh_logic::sim::SimView;
use zh_logic::gamelogic::command_target::{dispatch_game_command, CommandGame, CommandState};
use zh_logic::gamelogic::frame::{run_frame, FrameSeams};
use zh_logic::gamelogic::game_engine::{mount_game_archives, GameDataLoader, StartupStores};
use zh_logic::gamelogic::game_logic::{start_new_game_observed, GameStart, ReplayGameRules};
use zh_logic::modules::update::ai_update::AiUpdate;
use zh_logic::player::build_assistant::BuildContext;
use zh_logic::player::team::TeamFactory;
use zh_logic::scripts::{GameScripts, ScriptGame};
use zh_logic::sim::SimContext;

// The start comparison uses all of it; this one only part.
#[allow(dead_code)]
#[path = "game_start_support/mod.rs"]
mod support;

// `getCRC` at its checkpoints, compared over the same games.
#[path = "game_crc_support/mod.rs"]
mod crc_support;

use support::{dump, options_parms, percent_decode, replay_parms, retail_dirs};

const GOLDEN: &str = include_str!("../../../docs/golden_vectors/GameFrames.json");
const LONG: &str = include_str!("../../../docs/golden_vectors/GameFramesLong.json");
/// The games and their options strings.
const STARTS: &str = include_str!("../../../docs/golden_vectors/GameStart.json");
const AGREEMENT: &str = include_str!("game_frames_agreement.txt");

/// Frames recorded one by one.
const FRAMES: u32 = 300;
/// Frames recorded in all: those after `FRAMES` in blocks of `BLOCK`.
const LAST: u32 = 3000;
const BLOCK: u32 = 10;
/// Games: the baseline replays and the option variants.
const GAMES: usize = 24;
/// Variants play the commands of this replay.
const VARIANT_COMMANDS: &str = "macos_2p_vanilla_map.rep";

/// `(field, row kind, tab fields)`, as in the harness. No tab fields takes the row.
type Field = (&'static str, &'static str, &'static [usize]);

const WORLD_FIELDS: [Field; 7] = [
    ("seed", "seed", &[]),
    ("game", "game", &[]),
    ("player", "player", &[]),
    ("energy", "energy", &[]),
    ("team", "team", &[]),
    ("bridge", "bridge", &[]),
    ("deck", "deck", &[]),
];

/// Taken apart by who owns the object ([`GROUPS`]).
const OBJECT_FIELDS: [Field; 10] = [
    ("template", "obj", &[1, 2]),
    ("owner", "obj", &[1, 3, 4, 5]),
    ("position", "obj", &[1, 6, 7, 8]),
    ("angle", "obj", &[1, 9]),
    ("layer", "obj", &[1, 10]),
    ("health", "obj", &[1, 11, 12]),
    ("status", "obj", &[1, 13, 14]),
    ("vision", "obj", &[1, 15, 16]),
    ("wake", "wake", &[]),
    ("ai", "ai", &[]),
];

/// `(group, team name prefix)`: the human and the computer players' starting teams,
/// and the map's objects, which are all the others.
const GROUPS: [(&str, &str); 3] = [
    ("map", ""),
    ("computer", "teamSkirmish"),
    ("human", "teamplayer"),
];

/// The low half of FNV-1a over the rows, each ended by a newline.
fn digest32<'a>(rows: impl Iterator<Item = &'a str>) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for row in rows {
        for &byte in row.as_bytes().iter().chain(b"\n") {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{:08x}", hash as u32)
}

fn group_of(team: &str) -> &'static str {
    GROUPS
        .iter()
        .find(|(_, prefix)| !prefix.is_empty() && team.starts_with(prefix))
        .map_or("map", |g| g.0)
}

fn pick_digest<'a, 'b: 'a>(
    rows: impl Iterator<Item = &'a Vec<&'b str>>,
    columns: &[usize],
) -> String {
    let picked: Vec<String> = rows
        .map(|cells| {
            if columns.is_empty() {
                cells.join("\t")
            } else {
                let picked: Vec<&str> = columns.iter().map(|&i| cells[i]).collect();
                picked.join("\t")
            }
        })
        .collect();
    digest32(picked.iter().map(String::as_str))
}

/// A frame's value of every field.
fn frame_fields(rows: &[String]) -> BTreeMap<String, String> {
    let mut kinds: BTreeMap<&str, Vec<Vec<&str>>> = BTreeMap::new();
    for row in rows {
        let cells: Vec<&str> = row.split('\t').collect();
        kinds.entry(cells[0]).or_default().push(cells);
    }
    let of = |kind: &str| kinds.get(kind).map_or(&[][..], Vec::as_slice);
    let owners: BTreeMap<&str, &str> = of("obj").iter().map(|c| (c[1], group_of(c[4]))).collect();
    let mut out = BTreeMap::new();
    for (field, kind, columns) in WORLD_FIELDS {
        out.insert(field.to_owned(), pick_digest(of(kind).iter(), columns));
    }
    for (group, _) in GROUPS {
        let count = owners.values().filter(|&&g| g == group).count();
        out.insert(format!("{group}.count"), count.to_string());
        for (field, kind, columns) in OBJECT_FIELDS {
            let rows = of(kind).iter().filter(|c| owners.get(c[1]) == Some(&group));
            out.insert(format!("{group}.{field}"), pick_digest(rows, columns));
        }
    }
    out
}

/// The rows `gen_game_frames.cpp` adds to those of the start comparison.
///
/// `tags` keeps the module tag names: looking a name key up searches every name.
fn frame_rows(game: &GameStart, tags: &mut BTreeMap<i32, String>) -> Vec<String> {
    let sim = &game.sim;
    let mut out = dump(sim, &game.sim.world.players, &game.teams);
    // The frames keep a team's members in the world; the team factory's lists are
    // filled at game start only.
    for row in out.iter_mut().filter(|r| r.starts_with("team\t")) {
        let Some((head, _)) = row.rsplit_once('\t') else {
            continue;
        };
        let id = head.split('\t').nth(1).and_then(|c| c.parse().ok());
        let members = id.map_or(0, |id| {
            sim.world.team_members.get(&TeamId(id)).map_or(0, Vec::len)
        });
        *row = format!("{head}\t{members}");
    }
    for i in 0..game.sim.world.players.player_count() {
        let (production, consumption) = sim.world.players.player(i).map(|p| &p.energy).map_or((0, 0), |energy| {
            (
                energy.get_production(sim.world.frame),
                energy.get_consumption(),
            )
        });
        out.push(format!("energy\t{i}\t{production}\t{consumption}"));
    }
    let mut objects: Vec<_> = sim
        .world
        .objects
        .world_iter()
        .filter_map(|slot| Some((sim.world.objects.id_of(slot)?, slot)))
        .collect();
    objects.sort_by_key(|&(id, _)| id.0);
    for (id, slot) in objects {
        let Some(object) = sim.world.objects.get(slot) else {
            continue;
        };
        let mut wake = String::new();
        for &(module, facets) in &object.behaviors {
            if !facets.contains(FacetMask::UPDATE) {
                continue;
            }
            let meta = sim.world.modules.meta(module);
            let tag = tags
                .entry(meta.tag_key.0)
                .or_insert_with(|| sim.rules.name_keys.key_to_name(meta.tag_key).to_owned());
            wake.push_str(&format!("{tag}:{},", meta.schedule.next_call_frame()));
        }
        out.push(format!("wake\t{}\t{wake}", id.0));
        if let Some(ai) = object.ai_slot {
            // A kind of AI that is not the ported `AiUpdate` shows no state.
            let state = sim
                .world
                .modules
                .payload(ai)
                .and_then(|m| m.as_any())
                .and_then(|a| a.downcast_ref::<AiUpdate>())
                .map_or_else(
                    || "-".to_owned(),
                    |ai| ai.machine.current_state_id().to_string(),
                );
            out.push(format!("ai\t{}\t{state}", id.0));
        }
    }
    out
}

/// A replay's commands, given to the frames they were recorded on.
struct Playback<'a> {
    commands: ReplayReader<'a>,
    state: CommandState,
}

/// The unported parts of a frame this comparison runs: the commands and the scripts.
struct Frame<'p, 'a, 'g> {
    playback: &'p mut Playback<'a>,
    /// What the computer players' updates could not carry out.
    unported: &'p mut BTreeMap<&'static str, u32>,
    scripts: &'g mut GameScripts,
    teams: &'g mut TeamFactory,
    stores: &'g StartupStores,
    waypoints: &'g [(String, Coord3D)],
    named_objects: &'g mut Vec<(String, ObjectId)>,
    crc: &'p mut crc_support::CrcRun,
}

impl FrameSeams for Frame<'_, '_, '_> {
    fn logic_crc(&mut self, sim: &mut SimContext) {
        self.crc.observe(sim);
    }

    fn script_engine(&mut self, sim: &mut SimContext) {
        let game = ScriptGame {
            teams: self.teams,
            stores: self.stores,
            waypoints: self.waypoints,
            named_objects: self.named_objects,
        };
        self.scripts.update(sim, game);
    }

    fn player_ai(&mut self, sim: &mut SimContext, player: i32) {
        let pathfind_extent = sim
            .terrain
            .terrain_logic()
            .map_or_else(Default::default, |t| t.maximum_pathfind_extent());
        let mut cx = BuildContext {
            sim,
            named: self.named_objects,
            unported: self.unported,
            pathfind_extent,
            teams: Some(self.teams),
            scripts: Some(self.scripts),
            stores: Some(self.stores),
            waypoints: self.waypoints,
        };
        ai_player::update(&mut cx, player);
    }

    fn is_time_frozen(&mut self, _sim: &SimContext) -> Bool {
        Bool::from(self.scripts.is_time_frozen())
    }

    fn command_list(&mut self, sim: &mut SimContext) {
        let playback = &mut *self.playback;
        for message in playback.commands.commands_for_frame(sim.world.frame) {
            if message.is_delivered() {
                let game = CommandGame {
                            scripts: &mut self.scripts.engine,
                };
                dispatch_game_command(sim, game, &mut playback.state, &message);
            }
        }
    }
}

/// `(game, options string)` of every game, in the order of the start comparison.
fn games() -> Vec<(String, Option<String>)> {
    STARTS
        .lines()
        .filter_map(|line| {
            let line = line.trim().strip_prefix('"')?;
            let mut words = line.split(' ');
            let name = words.next()?.to_owned();
            if words.next()? != "stage=end" {
                return None;
            }
            let options = words
                .find_map(|w| w.strip_prefix("options="))
                .map(percent_decode);
            Some((name, options))
        })
        .collect()
}

/// The reference: each field's value at every frame up to `FRAMES`, and its digest
/// over every block after that.
struct Reference {
    frames: BTreeMap<(String, String), Vec<String>>,
    blocks: BTreeMap<(String, String), Vec<String>>,
}

fn reference() -> Reference {
    let header = format!("\"frames\": {LAST},\n  \"block\": {BLOCK},");
    assert!(LONG.contains(&header), "GameFramesLong.json is another length");
    let frames: Vec<u32> = (1..=FRAMES).collect();
    let blocks: Vec<u32> = (FRAMES + 1..=LAST).step_by(BLOCK as usize).collect();
    Reference {
        frames: recording(GOLDEN, &frames),
        blocks: recording(LONG, &blocks),
    }
}

/// The value of each `(game, field)` of a recording at every one of `at`, which
/// the recording names the changes by.
fn recording(text: &str, at: &[u32]) -> BTreeMap<(String, String), Vec<String>> {
    let mut out = BTreeMap::new();
    for line in text.lines() {
        let Some(line) = line.trim().trim_end_matches(',').strip_prefix('"') else {
            continue;
        };
        let Some(line) = line.strip_suffix('"') else {
            continue;
        };
        let mut words = line.split(' ');
        let (Some(game), Some(field)) = (words.next(), words.next()) else {
            continue;
        };
        let changes: Vec<(u32, &str)> = words
            .map(|w| {
                let (frame, value) = w.split_once(':').expect("frame:value");
                (frame.parse().expect("frame"), value)
            })
            .collect();
        assert_eq!(changes.first().map(|c| c.0), Some(at[0]), "{game} {field}");
        let mut values = Vec::new();
        let mut next = 0;
        let mut value = "";
        for &frame in at {
            if changes.get(next).is_some_and(|c| c.0 == frame) {
                value = changes[next].1;
                next += 1;
            }
            values.push(value.to_owned());
        }
        assert_eq!(next, changes.len(), "{game} {field}: frames out of order");
        out.insert((game.to_owned(), field.to_owned()), values);
    }
    out
}

/// Every field's name: the world's, then each group's.
fn field_names() -> Vec<String> {
    let mut names: Vec<String> = WORLD_FIELDS.iter().map(|f| f.0.to_owned()).collect();
    for (group, _) in GROUPS {
        names.push(format!("{group}.count"));
        names.extend(OBJECT_FIELDS.iter().map(|f| format!("{group}.{}", f.0)));
    }
    names
}

/// `game field=frame ...`, with `-` for a field that agrees at every frame. Frames
/// past the recording count as `LAST + 1`.
fn agreement() -> BTreeMap<(String, String), u32> {
    let mut out = BTreeMap::new();
    for line in AGREEMENT.lines().filter(|l| !l.starts_with('#')) {
        let mut words = line.split_whitespace();
        let Some(game) = words.next() else {
            continue;
        };
        for word in words {
            let (field, frame) = word.split_once('=').expect("field=frame");
            let frame = if frame == "-" {
                LAST + 1
            } else {
                frame.parse().expect("frame")
            };
            out.insert((game.to_owned(), field.to_owned()), frame);
        }
    }
    out
}

fn agreement_line(game: &str, first: &BTreeMap<String, u32>) -> String {
    let mut line = game.to_owned();
    for field in field_names() {
        match first[&field] {
            frame if frame > LAST => line.push_str(&format!(" {field}=-")),
            frame => line.push_str(&format!(" {field}={frame}")),
        }
    }
    line
}

#[test]
fn golden_and_ratchet_list_every_game_and_field() {
    let games = games();
    assert_eq!(games.len(), GAMES);
    let reference = reference();
    let agreement = agreement();
    let fields = field_names().len();
    assert_eq!(reference.frames.len(), GAMES * fields);
    assert_eq!(reference.blocks.len(), GAMES * fields);
    assert_eq!(agreement.len(), GAMES * fields);
    for (game, _) in &games {
        for field in field_names() {
            let key = (game.clone(), field.clone());
            assert!(reference.frames.contains_key(&key), "{game} {field}");
            assert!(reference.blocks.contains_key(&key), "{game} {field}");
            assert!(agreement.contains_key(&key), "{game} {field}");
        }
    }
    // The recording is of games that run: every seed moves on.
    for (game, _) in &games {
        let seeds = &reference.frames[&(game.clone(), "seed".to_owned())];
        assert!(seeds.iter().any(|s| s != &seeds[0]), "{game}: seed stands");
    }
}

/// The first frame at which each field of one game differs.
fn compare(
    game: &str,
    options: Option<&str>,
    (game_dir, user_dir): (&str, &str),
    reference: &Reference,
    crc: &mut crc_support::CrcRun,
) -> Option<BTreeMap<String, u32>> {
    let fs = mount_game_archives(&OsDiskFileHost, game_dir);
    let mut loader = GameDataLoader::new();
    loader.load_startup(&fs);
    let replays = PathBuf::from(user_dir).join("Replays");
    let parms = match options {
        Some(options) => options_parms(&fs, &loader, options, game_dir, user_dir),
        None => replay_parms(&fs, &loader, &replays.join(game), game_dir, user_dir),
    }?;
    let commands = options.map_or(game, |_| VARIANT_COMMANDS);
    let bytes = std::fs::read(replays.join(commands)).ok()?;
    let rules = ReplayGameRules::new(&loader);
    let mut playback = Playback {
        commands: ReplayReader::open(&bytes, &rules).expect("replay"),
        state: CommandState::default(),
    };
    let mut started = start_new_game_observed(loader, parms, |_, _, _, _| {}).expect("start");
    playback.state.select_at_start(&started.selections);

    let dumps = std::env::var("GAME_FRAMES_DUMP")
        .ok()
        .map(|dir| PathBuf::from(dir).join(game.trim_end_matches(".rep")));
    if let Some(dir) = &dumps {
        std::fs::create_dir_all(dir).expect("dump directory");
    }
    let mut first: BTreeMap<String, u32> =
        field_names().into_iter().map(|f| (f, LAST + 1)).collect();
    let mut tags = BTreeMap::new();
    let mut unported = BTreeMap::new();
    // The values of the block under way, by field.
    let mut block: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for frame in 1..=LAST {
        let mut seams = Frame {
            playback: &mut playback,
            unported: &mut unported,
            scripts: &mut started.scripts,
            teams: &mut started.teams,
            stores: &started.stores,
            waypoints: &started.waypoints,
            named_objects: &mut started.named_objects,
            crc: &mut *crc,
        };
        run_frame(&mut started.sim, &mut seams);
        assert_eq!(started.sim.world.frame, frame, "{game}");
        let rows = frame_rows(&started, &mut tags);
        if let Some(dir) = &dumps {
            std::fs::write(dir.join(format!("f{frame:04}.txt")), rows.join("\n") + "\n")
                .expect("write dump");
        }
        let mut differs = |field: &str, at: u32| {
            let first = first.get_mut(field).expect("field");
            *first = (*first).min(at);
        };
        for (field, value) in frame_fields(&rows) {
            if frame <= FRAMES {
                let key = (game.to_owned(), field.clone());
                if value != reference.frames[&key][frame as usize - 1] {
                    differs(&field, frame);
                }
            } else {
                block.entry(field).or_default().push(value);
            }
        }
        if frame > FRAMES && (frame - FRAMES) % BLOCK == 0 {
            let index = ((frame - FRAMES) / BLOCK - 1) as usize;
            for (field, values) in std::mem::take(&mut block) {
                assert_eq!(values.len(), BLOCK as usize);
                let found = digest32(values.iter().map(String::as_str));
                if found != reference.blocks[&(game.to_owned(), field.clone())][index] {
                    differs(&field, frame + 1 - BLOCK);
                }
            }
        }
    }
    // No order of these frames changes a compared field yet, so say directly that
    // the frames took their commands.
    assert!(
        playback
            .commands
            .next_frame()
            .is_none_or(|next| next >= LAST),
        "{game}: commands left untaken"
    );
    // An order naming a key or template id the rules lack would be dropped.
    assert_eq!(
        playback.state.unknown_names,
        [],
        "{game}: orders naming unknown keys or templates"
    );
    if std::env::var("GAME_FRAMES_DUMP").is_ok() {
        eprintln!(
            "{game}: commands not carried out {:?}",
            playback.state.not_carried_out
        );
        eprintln!("{game}: unported computer player calls {unported:?}");
        eprintln!(
            "{game}: unported conditions {:?} actions {:?} calls {:?}",
            started.scripts.engine.unported_conditions,
            started.scripts.engine.unported_actions,
            started.scripts.unported
        );
    }
    // The last checkpoint is taken inside the frame after the last one compared.
    let mut seams = Frame {
        playback: &mut playback,
        unported: &mut unported,
        scripts: &mut started.scripts,
        teams: &mut started.teams,
        stores: &started.stores,
        waypoints: &started.waypoints,
        named_objects: &mut started.named_objects,
        crc,
    };
    assert_eq!(LAST, crc_support::LAST_CHECKPOINT);
    run_frame(&mut started.sim, &mut seams);
    Some(first)
}

// ---- probe orders -----------------------------------------------------------

/// Rows and block digests of `gen_game_orders.py`, which probes the running
/// reference after `ORDER_FRAMES` frames of `ORDER_GAME`.
const ORDERS: &str = include_str!("../../../docs/golden_vectors/GameOrders.json");
const ORDER_GAME: &str = "macos_2p_vanilla_map.rep";
const ORDER_FRAMES: u32 = 5;
const PROBES: i32 = 64;
const ORDER_BLOCK: usize = 8;

/// The probe points of `gen_game_orders.cpp`.
struct Offsets(u32);

impl Offsets {
    fn next(&mut self, span: u32) -> f32 {
        self.0 = self.0.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        ((self.0 >> 16) % (2 * span + 1)) as f32 - span as f32
    }

    fn probe(&mut self, anchor: Coord3D, span: u32) -> Coord3D {
        let dx = self.next(span);
        let dy = self.next(span);
        Coord3D::new(anchor.x + dx, anchor.y + dy, 0.0)
    }
}

fn point_cells(p: Option<Coord3D>) -> String {
    p.map_or_else(
        || "-\t-\t-".to_owned(),
        |p| {
            format!(
                "{:08x}\t{:08x}\t{:08x}",
                p.x.to_bits(),
                p.y.to_bits(),
                p.z.to_bits()
            )
        },
    )
}

/// The object of the lowest id with `kind`, of `player` when one is named.
fn first_of(sim: &SimContext, kind: KindOfType, player: Option<i32>) -> Option<ObjectSlot> {
    sim.world
        .objects
        .world_iter()
        .filter(|&slot| sim.object_is_kind_of(slot, kind) != 0)
        .filter(|&slot| {
            player.is_none_or(|p| {
                sim.object(slot)
                    .is_some_and(|o| sim.world.team_players.get(&o.team_id) == Some(&p))
            })
        })
        .min_by_key(|&slot| sim.world.objects.id_of(slot).map(|id| id.0))
}

/// Rally point orders and group moves answer as the reference does on a real map:
/// which points a man on foot reaches, the draws of the locomotor made to ask, and
/// the destination the map gives a moving group's member.
#[test]
fn retail_probe_orders_match_the_reference() {
    let Some((game_dir, user_dir)) = retail_dirs() else {
        eprintln!("skipped: the game is not installed");
        return;
    };
    let fs = mount_game_archives(&OsDiskFileHost, &game_dir);
    let mut loader = GameDataLoader::new();
    loader.load_startup(&fs);
    let replay = PathBuf::from(&user_dir).join("Replays").join(ORDER_GAME);
    let Some(parms) = replay_parms(&fs, &loader, &replay, &game_dir, &user_dir) else {
        eprintln!("skipped: {ORDER_GAME} is not installed");
        return;
    };
    let bytes = std::fs::read(&replay).expect("replay");
    let rules = ReplayGameRules::new(&loader);
    let mut playback = Playback {
        commands: ReplayReader::open(&bytes, &rules).expect("replay"),
        state: CommandState::default(),
    };
    let mut started = start_new_game_observed(loader, parms, |_, _, _, _| {}).expect("start");
    playback.state.select_at_start(&started.selections);
    let mut unported = BTreeMap::new();
    // The frame hookup records the game CRC; nothing is compared with it here.
    let mut crc = crc_support::CrcRun::new(ORDER_GAME);
    for _ in 0..ORDER_FRAMES {
        let mut seams = Frame {
            crc: &mut crc,
            playback: &mut playback,
            unported: &mut unported,
            scripts: &mut started.scripts,
            teams: &mut started.teams,
            stores: &started.stores,
            waypoints: &started.waypoints,
            named_objects: &mut started.named_objects,
        };
        run_frame(&mut started.sim, &mut seams);
    }

    let sim = &mut started.sim;
    let center = first_of(sim, KindOfType::CommandCenter, None).expect("command center");
    let (center_id, team, anchor) = sim
        .object(center)
        .map(|o| (o.id, o.team_id, *o.thing.get_position()))
        .expect("object");
    let player = sim.world.team_players[&team];
    let dozer = first_of(sim, KindOfType::Dozer, Some(player)).expect("dozer");
    let dozer_id = sim.object(dozer).expect("object").id;
    let probed = vec![format!("probed\t{}\t{}", center_id.0, dozer_id.0)];

    let mut offsets = Offsets(1);
    let mut rally = Vec::new();
    for i in 0..PROBES {
        let to = offsets.probe(anchor, 600);
        let message = ReplayCommand::new(MSG_SET_RALLY_POINT, player)
            .with(ReplayArg::object_id(center_id.0 as u32))
            .with(ReplayArg::location(to.x, to.y, to.z));
        let game = CommandGame {
            scripts: &mut started.scripts.engine,
        };
        dispatch_game_command(sim, game, &mut playback.state, &message);
        rally.push(format!(
            "rally\t{i}\t{}\t{:08x}",
            point_cells(sim.exit_rally_point(center)),
            sim.world.rng.get_game_logic_random_seed_crc()
        ));
    }

    let mut offsets = Offsets(2);
    let mut moves = Vec::new();
    for i in 0..PROBES {
        let to = offsets.probe(anchor, 150);
        let group = ai_group::create_group(sim);
        ai_group::add(sim, group, dozer_id);
        ai_group::group_move_to_position(sim, group, &to, false, CommandSourceType::FromPlayer);
        ai_group::destroy_group(sim, group);
        let module = sim.object(dozer).and_then(|o| o.ai_slot).expect("ai");
        let ai = sim
            .world
            .modules
            .payload(module)
            .and_then(|m| m.as_any())
            .and_then(|a| a.downcast_ref::<AiUpdate>())
            .expect("AiUpdate");
        let cell = ai.pathfind_goal_cell;
        moves.push(format!(
            "move\t{i}\t{}\t{}\t{}",
            point_cells(Some(ai.machine.goal_position)),
            cell.x,
            cell.y
        ));
    }

    for (kind, rows) in [("probed", probed), ("rally", rally), ("move", moves)] {
        let blocks: Vec<String> = rows
            .chunks(ORDER_BLOCK)
            .map(|block| digest32(block.iter().map(String::as_str)))
            .collect();
        let found = format!("\"{kind} {} {}\"", rows.len(), blocks.join(" "));
        assert!(ORDERS.contains(&found), "{found} is not the reference's");
    }
}

/// `run` of every item, on a few threads, in the items' order. Each game owns its
/// whole world, so the games do not meet.
fn in_parallel<T: Sync, R: Send>(items: &[T], run: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
    let jobs = std::env::var("GAME_FRAMES_JOBS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| cores.min(4))
        .max(1);
    let next = AtomicUsize::new(0);
    let mut done: Vec<(usize, R)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..jobs)
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        let at = next.fetch_add(1, Ordering::Relaxed);
                        let Some(item) = items.get(at) else {
                            return done;
                        };
                        done.push((at, run(item)));
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
            .collect()
    });
    done.sort_by_key(|&(at, _)| at);
    done.into_iter().map(|(_, r)| r).collect()
}

/// One whole comparison needs about 5 GB. Worktrees share a machine, and overlapping runs
/// were killed for low memory, so the runs take turns on a lock file.
fn machine_lock() -> std::fs::File {
    let path = std::env::temp_dir().join("zh_game_frames.lock");
    let file = std::fs::File::create(&path).expect("lock file");
    if file.try_lock().is_err() {
        eprintln!("waiting for another frame comparison ({})", path.display());
        file.lock().expect("lock");
    }
    file
}

#[test]
fn retail_game_frames_match_the_ratchet() {
    let Some((game_dir, user_dir)) = retail_dirs() else {
        eprintln!("skipped: the game is not installed");
        return;
    };
    let _turn = machine_lock();
    let reference = reference();
    let agreement = agreement();
    let only = std::env::var("GAME_FRAMES_ONLY").ok();
    let mut worse = Vec::new();
    let mut better = Vec::new();
    let mut lines = Vec::new();
    let mut crcs = Vec::new();
    let chosen: Vec<(String, Option<String>)> = games()
        .into_iter()
        .filter(|(game, _)| only.as_ref().is_none_or(|o| o == game))
        .collect();
    let dirs = (game_dir.as_str(), user_dir.as_str());
    let results = in_parallel(&chosen, |(game, options)| {
        let mut crc = crc_support::CrcRun::new(game);
        let first = compare(game, options.as_deref(), dirs, &reference, &mut crc);
        (first, crc)
    });
    for ((game, _), (first, crc)) in chosen.into_iter().zip(results) {
        let Some(first) = first else {
            eprintln!("skipped: {game} is not installed");
            continue;
        };
        for field in field_names() {
            let Some(&expected) = agreement.get(&(game.clone(), field.clone())) else {
                worse.push(format!("{game} {field}: not in the ratchet"));
                continue;
            };
            let found = first[&field];
            let report = format!("{game} {field}: first differs at {found}, ratchet {expected}");
            if found < expected {
                worse.push(report);
            } else if found > expected {
                better.push(report);
            }
        }
        lines.push(agreement_line(&game, &first));
        crcs.push(crc);
    }
    eprintln!("compared {} games", lines.len());
    crc_support::check(&crcs);
    if std::env::var("GAME_FRAMES_RATCHET").is_ok_and(|v| v == "write") {
        assert!(
            lines.len() == GAMES,
            "a partial run cannot rewrite the file"
        );
        let head = "# Per game and field, the first frame at which the port differs from\n\
                    # GameFrames.json (`-`: none). See golden_game_frames.rs.\n";
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/game_frames_agreement.txt"
        );
        std::fs::write(path, format!("{head}{}\n", lines.join("\n"))).expect("write ratchet");
        return;
    }
    if !better.is_empty() {
        eprintln!(
            "agreement improved; record it with GAME_FRAMES_RATCHET=write:\n{}",
            better.join("\n")
        );
    }
    assert!(
        worse.is_empty(),
        "agreement got worse:\n{}",
        worse.join("\n")
    );
}
