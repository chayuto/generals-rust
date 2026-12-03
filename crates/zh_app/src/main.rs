//! `zh-app`: the game loop, over the installed game, offscreen or in a window.
//!
//!   zh-app --replay R [--frames A:B] [--every N] [--out DIR] [--offscreen] [--size WxH]
//!   zh-app --skirmish MAP [--human T] [--ai T] [--seed S] [--frames A:B] [--every N] [--out DIR] [--offscreen]
//!   zh-app --replay R --window            (opens a window: the owner runs this)
//!
//! `--offscreen` writes every Nth logic frame of `A:B` as `frame_<n>.png` in `DIR` and never opens
//! a window. The pictures show retail content: write them outside the repository.

use std::path::PathBuf;
use std::process::ExitCode;

use zh_app::app::{App, Logic, SessionLogic};
use zh_app::retail::Retail;
use zh_app::skirmish::{AiLevel, SkirmishSetup, SlotSetup};
use zh_app::{render, window};

const USAGE: &str = "usage: zh-app (--replay NAME | --skirmish MAP) [--frames A:B] [--every N] \
[--out DIR] [--size WxH] [--player N] [--human T] [--ai T] [--seed S] [--intro] [--movie NAME] \
(--offscreen | --window)";

#[derive(Default)]
struct Args {
    replay: Option<String>,
    skirmish: Option<String>,
    frames: Option<(u32, u32)>,
    every: u32,
    out: Option<PathBuf>,
    size: (u32, u32),
    human: i32,
    ai: i32,
    seed: i32,
    offscreen: bool,
    window: bool,
    /// `--player N`: show what player N sees (the shroud and fog of war).
    player: Option<i32>,
    /// `--intro`: play the start-up movies first (Escape or a click skips each).
    intro: bool,
    /// `--movie NAME`: play a `Video.ini` movie full screen first.
    movie: Option<String>,
}

fn parse(args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut a = Args {
        every: 30,
        size: (1280, 720),
        human: 1,
        ai: 2,
        seed: 1,
        ..Args::default()
    };
    let mut args = args.peekable();
    while let Some(flag) = args.next() {
        let mut value = |name: &str| args.next().ok_or(format!("{name} needs a value"));
        match flag.as_str() {
            "--replay" => a.replay = Some(value("--replay")?),
            "--skirmish" => a.skirmish = Some(value("--skirmish")?),
            "--frames" => {
                let v = value("--frames")?;
                let (lo, hi) = v.split_once(':').ok_or("--frames is A:B")?;
                a.frames = Some((
                    lo.parse().map_err(|_| "--frames A is a number")?,
                    hi.parse().map_err(|_| "--frames B is a number")?,
                ));
            }
            "--every" => {
                a.every = value("--every")?
                    .parse()
                    .map_err(|_| "--every N is a number")?
            }
            "--out" => a.out = Some(PathBuf::from(value("--out")?)),
            "--size" => {
                let v = value("--size")?;
                let (w, h) = v.split_once('x').ok_or("--size is WxH")?;
                a.size = (
                    w.parse().map_err(|_| "--size W is a number")?,
                    h.parse().map_err(|_| "--size H is a number")?,
                );
            }
            "--human" => {
                a.human = value("--human")?
                    .parse()
                    .map_err(|_| "--human T is a number")?
            }
            "--ai" => a.ai = value("--ai")?.parse().map_err(|_| "--ai T is a number")?,
            "--seed" => {
                a.seed = value("--seed")?
                    .parse()
                    .map_err(|_| "--seed S is a number")?
            }
            "--player" => {
                a.player = Some(
                    value("--player")?
                        .parse()
                        .map_err(|_| "--player N is a number")?,
                )
            }
            "--intro" => a.intro = true,
            "--movie" => a.movie = Some(value("--movie")?),
            "--offscreen" => a.offscreen = true,
            "--window" => a.window = true,
            "--help" | "-h" => return Err(String::new()),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    if a.replay.is_some() == a.skirmish.is_some() {
        return Err("name one of --replay and --skirmish".into());
    }
    if a.offscreen == a.window {
        return Err("name one of --offscreen and --window".into());
    }
    if a.offscreen && a.out.is_none() {
        return Err("--offscreen needs --out DIR".into());
    }
    Ok(a)
}

/// Plays `app` from its start to the frames asked for, writing the offscreen frames.
fn run_offscreen<L: Logic>(
    app: &mut App<L>,
    args: &Args,
    limit: Option<u32>,
) -> Result<(), String> {
    let renderer = zh_render::Renderer::new().ok_or("no GPU adapter")?;
    let out = args.out.clone().ok_or("--offscreen needs --out DIR")?;
    std::fs::create_dir_all(&out).map_err(|e| format!("cannot make {}: {e}", out.display()))?;
    let (first, last) = args.frames.unwrap_or((0, limit.unwrap_or(0)));
    let every = args.every.max(1);
    let (w, h) = args.size;
    let mut written = 0;
    while app.logic.frame() <= last {
        let ran = app.tick(1.0 / 30.0)?.logic_stepped;
        let frame = app.logic.frame();
        if ran && frame >= first && (frame - first) % every == 0 {
            let pixels = render::draw(app, &renderer, w, h)?;
            let file = zh_render::png::encode_rgba(w, h, &pixels);
            let path = out.join(format!("frame_{frame:08}.png"));
            std::fs::write(&path, file).map_err(|e| e.to_string())?;
            written += 1;
        }
    }
    eprintln!("zh-app: {written} frames written to {}", out.display());
    Ok(())
}

fn run() -> Result<(), String> {
    let args = match parse(std::env::args().skip(1)) {
        Ok(a) => a,
        Err(m) if m.is_empty() => return Err(USAGE.into()),
        Err(m) => return Err(format!("{m}\n{USAGE}")),
    };
    let retail = Retail::open()?;
    let (w, h) = (args.size.0 as i32, args.size.1 as i32);
    if let Some(name) = &args.replay {
        let bytes = retail.replay_bytes(name)?;
        let (mut app, frames) = retail.start_replay(&bytes, w, h, true)?;
        app.set_viewer(args.player);
        return drive(&mut app, &args, Some(frames));
    }
    let map = args.skirmish.clone().unwrap_or_default();
    let slot = |template: i32, n: i32| SlotSetup {
        player_template: template,
        color: n,
        start_pos: n,
        team: -1,
    };
    let setup = SkirmishSetup {
        map,
        seed: args.seed,
        starting_cash: 10_000,
        human: slot(args.human, 0),
        ais: vec![(slot(args.ai, 1), AiLevel::Medium)],
    };
    let mut app = retail.start_skirmish(&setup, w, h, true)?;
    drive(&mut app, &args, None)
}

fn drive(app: &mut App<SessionLogic<'_>>, args: &Args, limit: Option<u32>) -> Result<(), String> {
    if let Some(movies) = app.movies.as_mut() {
        if args.intro {
            movies.play_intro();
        }
        if let Some(name) = &args.movie {
            movies.play_fullscreen(name);
        }
    }
    if args.window {
        return window::run(app, limit);
    }
    run_offscreen(app, args, limit)
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(m) => {
            eprintln!("zh-app: {m}");
            ExitCode::FAILURE
        }
    }
}
