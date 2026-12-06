//! `zh-sim`: plays a replay headless over the ported simulation and prints the game
//! CRC at the frames the reference takes one. It reads the installed game in place.
//! Stage 1 (`docs/ROI_PLAN.md`); the game is
//! `zh_logic::gamelogic::session`.

mod args;
mod trace;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use args::{Args, Command, USAGE};
use zh_common::io::file::OsDiskFileHost;
use zh_common::io::recorder::ReplayReader;
use zh_logic::gamelogic::game_engine::{mount_game_archives, GameDataLoader};
use zh_logic::gamelogic::game_logic::ReplayGameRules;
use zh_logic::gamelogic::session::{Checkpoint, GameSession, UNPORTED_FRAME_STEPS};
use zh_logic::gamelogic::start_files::{load_model_bones, start_parms};

/// The exit status of a game that reached unported code.
const EXIT_UNPORTED: u8 = 2;

/// The exit status of a game that reached a gap, with `--fail-on-gaps`.
const EXIT_GAPS: u8 = 3;

/// How a played game ended.
struct Outcome {
    /// Exit status 2.
    unported: bool,
    /// It reached a hidden gap and `--fail-on-gaps` asked to fail on one.
    gaps: bool,
}

/// Updates without a counted frame after which a frozen game is given up on.
const FROZEN_LIMIT: u32 = 100_000;

fn main() -> ExitCode {
    match args::parse(std::env::args().skip(1)) {
        Ok(Command::Help) => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        Ok(Command::Play(args)) => match play(&args) {
            // A gap is named first: it is what the option asked about, and a replay
            // that stops at a missing port would hide it behind status 2.
            Ok(Outcome { gaps: true, .. }) => ExitCode::from(EXIT_GAPS),
            Ok(Outcome { unported: true, .. }) => ExitCode::from(EXIT_UNPORTED),
            Ok(_) => ExitCode::SUCCESS,
            Err(message) => {
                eprintln!("zh-sim: {message}");
                ExitCode::FAILURE
            }
        },
        Err(message) => {
            eprintln!("zh-sim: {message}\n{USAGE}");
            ExitCode::FAILURE
        }
    }
}

/// `(game directory, user data directory)`.
fn install_dirs() -> Result<(String, String), String> {
    let game = zh_common::install_dirs::game_dir()
        .to_string_lossy()
        .into_owned();
    let user = zh_common::install_dirs::user_dir()
        .to_string_lossy()
        .into_owned();
    if !zh_common::install_dirs::is_game_dir(Path::new(&game)) {
        return Err(format!("the game is not installed at {game} (set ZH_DIR)"));
    }
    if !Path::new(&user).is_dir() {
        return Err(format!(
            "no user data directory at {user} (set ZH_USER_DIR)"
        ));
    }
    Ok((game, user))
}

fn replay_path(named: &str, user_dir: &str) -> PathBuf {
    let path = PathBuf::from(named);
    if path.is_file() {
        path
    } else {
        Path::new(user_dir).join("Replays").join(named)
    }
}

/// Reports each kind of unported code the first time the game reaches it.
#[derive(Default)]
struct Unported {
    seen: BTreeSet<String>,
}

impl Unported {
    /// Whether `found` holds something not yet reported.
    fn report(&mut self, at: &str, found: &BTreeMap<String, u64>) -> bool {
        let mut new = false;
        for what in found.keys() {
            if !self.seen.contains(what) {
                eprintln!("zh-sim: UNPORTED at {at}: {what}");
                self.seen.insert(what.clone());
                new = true;
            }
        }
        new
    }
}

fn print_checkpoint(checkpoint: &Checkpoint, sections: bool) {
    let Checkpoint { frame, deep, plain } = checkpoint;
    println!(
        "crc frame={frame} total={:08X} plain={:08X}",
        deep.total(),
        plain.total()
    );
    if sections {
        println!(
            "sections frame={frame} objects={:08X} seed_value={:08X} seed={:08X} \
             partition={:08X} players={:08X} ai={:08X}",
            deep.after_objects,
            deep.seed_value,
            deep.after_seed,
            deep.after_partition,
            deep.after_players,
            deep.after_ai,
        );
    }
}

/// `GameSession::step`, writing the transfers of this frame's CRC point if the frame is
/// in `window` (or, with none, is a checkpoint). `objects` keeps only those objects'.
fn step_traced(
    session: &mut GameSession<'_>,
    dir: &Path,
    window: Option<(u32, u32)>,
    objects: &[u32],
    rng: bool,
    heap: bool,
) -> Result<Option<Checkpoint>, String> {
    let cadence = session.cadence();
    let mut taken = None;
    let mut drawn: Result<(), String> = Ok(());
    session.step_observed(|sim| {
        let frame = sim.world.frame;
        let wanted = match window {
            Some((first, last)) => (first..=last).contains(&frame),
            None => cadence.is_due(frame),
        };
        #[cfg(feature = "call-sites")]
        if rng {
            drawn = trace::write_draws(sim, frame, dir, wanted);
        }
        #[cfg(not(feature = "call-sites"))]
        let _ = (rng, &mut drawn);
        if wanted && heap {
            if drawn.is_ok() {
                drawn = trace::write_heap(sim, frame, dir);
            }
        }
        if wanted {
            taken = Some(trace::capture(sim, frame, dir, objects));
        }
    });
    drawn?;
    taken.transpose()
}

/// Diagnostics outside the game state: the re-entrant module calls the port refused
/// (the reference runs them) and the AI seam methods answered by a constant.
fn print_hidden_gaps(sim: &zh_logic::sim::SimContext) -> zh_logic::sim::hidden_gaps::HiddenGaps {
    let gaps = zh_logic::sim::hidden_gaps::HiddenGaps::of(sim);
    eprintln!("zh-sim: refused re-entrant dispatches the port may miss: {}", gaps.refused.len());
    for r in &gaps.refused {
        eprintln!("  dispatch {} {} (from {}): {}", r.site, r.module, r.caller, r.count);
    }
    eprintln!("zh-sim: refused re-entrant dispatches that change nothing: {}", gaps.accounted.len());
    for r in &gaps.accounted {
        eprintln!("  accounted {} {} (from {}): {}", r.site, r.module, r.caller, r.count);
    }
    eprintln!("zh-sim: AI seam calls answered by a constant (gaps): {}", gaps.seam_gaps.len());
    for (method, count) in &gaps.seam_gaps {
        eprintln!("  seam {method}: {count}");
    }
    eprintln!("zh-sim: AI seam calls the port answers itself (taps): {}", gaps.seam_taps.len());
    for (method, count) in &gaps.seam_taps {
        eprintln!("  tap {method}: {count}");
    }
    gaps
}

fn play(args: &Args) -> Result<Outcome, String> {
    let (game_dir, user_dir) = install_dirs()?;
    let path = replay_path(&args.replay, &user_dir);
    let bytes = std::fs::read(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;

    let fs = mount_game_archives(&OsDiskFileHost, &game_dir);
    let mut loader = GameDataLoader::new();
    loader.load_startup(&fs);
    let mut load_failures = BTreeMap::new();
    if !loader.report.failures.is_empty() {
        load_failures.insert(
            "INI blocks that failed to load".to_owned(),
            loader.report.failures.len() as u64,
        );
    }

    let rules = ReplayGameRules::new(&loader);
    let replay = ReplayReader::open(&bytes, &rules)
        .map_err(|e| format!("{} is not a usable replay: {e:?}", path.display()))?;
    let frames = args.frames.unwrap_or(replay.header.frame_count);
    if frames == 0 {
        return Err("the replay records no frame count; name one with --frames".to_owned());
    }
    let options = replay.options.clone();
    let mut parms = start_parms(&fs, &loader, options, &game_dir, &user_dir)
        .ok_or("the replay's map is not installed")?;
    parms.model_bones = Some(load_model_bones(&fs, &loader, &game_dir));
    if args.trace_rng {
        #[cfg(feature = "call-sites")]
        zh_common::random_value::draw_log::enable();
        #[cfg(not(feature = "call-sites"))]
        return Err("--trace-rng needs a build with --features call-sites".to_owned());
    }
    let mut session = GameSession::start(loader, parms, Some(replay))
        .map_err(|e| format!("the game did not start: {e:?}"))?;

    eprintln!(
        "zh-sim: frame steps with no port: {}",
        UNPORTED_FRAME_STEPS.join("; ")
    );
    let mut unported = Unported::default();
    let mut reached = unported.report("load", &load_failures);
    reached |= unported.report("game start", &session.unported());

    let mut frozen = 0;
    while session.frame() < frames && (args.keep_going || !reached) {
        let frame = session.frame();
        let checkpoint = match args.trace_crc.as_deref() {
            Some(dir) => step_traced(
                &mut session,
                Path::new(dir),
                args.trace_frame,
                &args.trace_objects,
                args.trace_rng,
                args.trace_heap,
            )?,
            None => session
                .step()
                .map_err(|e| format!("frame {frame}: {e:?}"))?,
        };
        // No client reads the event logs here: empty them each frame, so that they do
        // not grow for the whole game (the 2026-12-06 review, finding 5).
        session.state.sim.world.drain_client_events();
        let new = unported.report(&format!("frame {frame}"), &session.unported());
        reached |= new;
        // A checkpoint of the frame that first reached unported code is already
        // suspect, and without `--keep-going` it is not printed.
        // A frame traced for its objects is not necessarily a checkpoint.
        if let Some(checkpoint) = checkpoint.filter(|c| session.cadence().is_due(c.frame)) {
            if args.keep_going || !reached {
                print_checkpoint(&checkpoint, args.dump_crc_sections);
            }
        }
        frozen = if session.frame() == frame {
            frozen + 1
        } else {
            0
        };
        if frozen == FROZEN_LIMIT {
            return Err(format!("time stayed frozen at frame {frame}"));
        }
    }

    println!("played {} of {frames} frames", session.frame());
    let gaps = print_hidden_gaps(&session.state.sim);
    if args.fail_on_gaps && !gaps.is_clean() {
        eprintln!("zh-sim: --fail-on-gaps: the run reached {} gap(s):", gaps.offender_count());
        for offender in gaps.offenders() {
            eprintln!("  {offender}");
        }
    }
    if reached {
        let mut totals = session.unported();
        totals.extend(load_failures);
        eprintln!("zh-sim: unported code reached (kind: times):");
        for (what, count) in totals {
            eprintln!("  {what}: {count}");
        }
        if !args.keep_going {
            eprintln!("zh-sim: stopped there; --keep-going plays on");
        }
    }
    Ok(Outcome {
        unported: reached,
        gaps: args.fail_on_gaps && !gaps.is_clean(),
    })
}
