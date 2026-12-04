//! The `zh-sim` binary as it is run. The game test needs the installed game and the
//! replay (`$ZH_DIR`, `$ZH_USER_DIR`) and skips without them.

use std::path::Path;
use std::process::{Command, Output};

const REPLAY: &str = "macos_2p_vanilla_map.rep";

fn zh_sim() -> Command {
    Command::new(env!("CARGO_BIN_EXE_zh-sim"))
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn run(command: &mut Command) -> (Option<i32>, String, String) {
    let Output {
        status,
        stdout,
        stderr,
    } = command.output().expect("run zh-sim");
    (status.code(), text(&stdout), text(&stderr))
}

#[test]
fn bad_arguments_fail_with_the_usage() {
    let (code, stdout, stderr) = run(&mut zh_sim());
    assert_eq!(code, Some(1), "{stderr}");
    assert!(stderr.contains("no replay named") && stderr.contains("usage:"));
    assert_eq!(stdout, "");
    let (code, _, stderr) = run(zh_sim().args(["a.rep", "--nope"]));
    assert_eq!(code, Some(1));
    assert!(stderr.contains("unknown option --nope"), "{stderr}");
    let (code, stdout, _) = run(zh_sim().arg("--help"));
    assert_eq!(code, Some(0));
    assert!(stdout.contains("--dump-crc-sections"));
}

#[test]
fn an_absent_game_is_a_failure_to_run() {
    let (code, stdout, stderr) = run(zh_sim()
        .arg(REPLAY)
        .env("ZH_DIR", "/nonexistent/zh")
        .env("ZH_USER_DIR", "/nonexistent/user"));
    assert_eq!(code, Some(1), "{stderr}");
    assert!(stderr.contains("not installed"), "{stderr}");
    assert_eq!(stdout, "");
}

fn installed() -> bool {
    zh_common::install_dirs::is_game_dir(&zh_common::install_dirs::game_dir())
        && zh_common::install_dirs::user_dir()
            .join("Replays")
            .join(REPLAY)
            .is_file()
}

/// The `crc` line the reference's totals at `frame` give (`GameCrc.json`: game,
/// frame, five running `deep` values, five `plain`).
fn reference_line(frame: u32) -> String {
    let golden = include_str!("../../../docs/golden_vectors/GameCrc.json");
    let start = format!("\"{REPLAY} {frame} ");
    let words: Vec<&str> = golden
        .lines()
        .find(|l| l.trim().starts_with(&start))
        .expect("a reference line")
        .trim()
        .split(' ')
        .collect();
    format!(
        "crc frame={frame} total={} plain={}\n",
        words[6].to_uppercase(),
        words[11].to_uppercase()
    )
}

#[test]
fn a_replay_prints_checkpoints_and_never_passes_off_unported_code() {
    if !installed() {
        zh_common::retail_skip!("the game or {REPLAY} is not installed");
        return;
    }
    let words = [
        REPLAY,
        "--frames",
        "101",
        "--dump-crc-sections",
        "--keep-going",
    ];
    let (code, stdout, stderr) = run(zh_sim().args(words));
    for line in ["crc frame=0 ", "crc frame=100 ", "sections frame=100 "] {
        assert!(stdout.contains(line), "{line}: {stdout}{stderr}");
    }
    assert!(stdout.contains("played 101 of 101 frames"), "{stdout}");
    // The reference engine's totals, recorded with the default features.
    if cfg!(not(feature = "retail-crc")) {
        for frame in [0, 100] {
            let line = reference_line(frame);
            assert!(stdout.contains(&line), "{line}: {stdout}");
        }
    }
    // Exit 0 only when nothing unported was reached, and 2 only when named.
    let reached = stderr.contains("UNPORTED at ");
    assert_eq!(code, Some(if reached { 2 } else { 0 }), "{stderr}");

    // Without `--keep-going` the first unported code ends the game.
    if reached {
        let (code, stdout, stderr) = run(zh_sim().args([REPLAY, "--frames", "101"]));
        assert_eq!(code, Some(2), "{stderr}");
        assert!(!stdout.contains("crc frame=100 "), "{stdout}");
        assert!(stderr.contains("stopped there"), "{stderr}");
    }
}

/// A short run with `--fail-on-gaps` reaches no hidden gap: it exits 0 and prints the
/// counts the option checks.
#[test]
fn fail_on_gaps_passes_a_run_that_reaches_none() {
    if !installed() {
        zh_common::retail_skip!("the game or {REPLAY} is not installed");
        return;
    }
    let (code, _, stderr) = run(zh_sim().args([REPLAY, "--frames", "101", "--fail-on-gaps"]));
    assert_eq!(code, Some(0), "{stderr}");
    assert!(stderr.contains("(gaps): 0"), "{stderr}");
    assert!(!stderr.contains("--fail-on-gaps: the run reached"), "{stderr}");
}
