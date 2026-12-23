//! `zh-app`: the game loop, over the installed game, offscreen or in a window.
//!
//!   zh-app --replay R [--frames A:B] [--every N] [--out DIR] [--offscreen] [--size WxH]
//!   zh-app --skirmish MAP [--human T] [--ai T] [--seed S] [--frames A:B] [--every N] [--out DIR] [--offscreen]
//!   zh-app --replay R --window            (opens a window: the owner runs this)
//!   zh-app --replay R --audio-report [--frames A:B]   (no window: mixes the sound to nothing and counts it)
//!
//!   zh-app --window --script smoke|skirmish|FILE [--out DIR]   (or --offscreen: plays a script)
//!
//! A window plays sound unless `--mute`; `--volume F` (0 to 1) is the master volume.
//!
//! `--offscreen` writes every Nth logic frame of `A:B` as `frame_<n>.png` in `DIR` and never opens
//! a window. The pictures show retail content: write them outside the repository.

use std::path::PathBuf;
use std::process::ExitCode;

use zh_app::app::{App, Logic, SessionLogic};
use zh_app::retail::Retail;
use zh_app::skirmish::{AiLevel, SkirmishSetup, SlotSetup};
use zh_app::program::Program;
use zh_app::{render, script, window};

const USAGE: &str = "usage: zh-app [--replay NAME | --skirmish MAP] [--frames A:B] [--every N] \
[--out DIR] [--size WxH] [--player N] [--human T] [--ai T] [--seed S] \
[--lan-name NAME] [--lan-loopback N] [--lan-same-host N] [--mute] [--volume F] [--intro] [--no-intro] [--no-shell-map] [--movie NAME] [--script smoke|skirmish|FILE] \
(--offscreen | --window | --audio-report)";

#[derive(Default)]
struct Args {
    replay: Option<String>,
    skirmish: Option<String>,
    frames: Option<(u32, u32)>,
    every: u32,
    out: Option<PathBuf>,
    size: (u32, u32),
    /// `--human T`: the human's faction; unset is the first playable faction (the lobby's
    /// resolved random), and the observer's template is still allowed.
    human: Option<i32>,
    ai: i32,
    /// `--opponents N`: how many AI opponents (the map must have the start positions).
    opponents: i32,
    /// `--ai-level easy|medium|hard`.
    ai_level: Option<String>,
    seed: i32,
    offscreen: bool,
    window: bool,
    /// `--player N`: show what player N sees (the shroud and fog of war).
    player: Option<i32>,
    /// `--lan-name NAME`: the name in the LAN lobby.
    lan_name: Option<String>,
    /// `--lan-loopback N`: play LAN games as instance N on 127.0.0.1 only (for two copies on one
    /// machine); without it the LAN lobby uses the real network.
    lan_loopback: Option<u8>,
    /// `--lan-same-host N`: play LAN games as instance N of several on this machine, over its
    /// real network interface (the real broadcasts and addresses; only the ports differ).
    lan_same_host: Option<u8>,
    /// `--mute`: no sound.
    mute: bool,
    /// `--profile`: time the phases of a frame and print the means every 100 frames.
    profile: bool,
    /// `--volume F`: the master volume.
    volume: f32,
    /// `--audio-report`: run without a window, mix the sound to a null output and count it.
    audio_report: bool,
    /// `--intro`: play the start-up movies first (Escape or a click skips each). The main menu
    /// in a window plays them without it.
    intro: bool,
    /// `--no-intro`: the main menu starts at once (`-noshellmap`'s sibling, `PlayIntro = No`).
    no_intro: bool,
    /// `--no-shell-map` (`-noshellmap`): no map behind the main menu.
    no_shell_map: bool,
    /// `--movie NAME`: play a `Video.ini` movie full screen first.
    movie: Option<String>,
    /// `--script FILE`: a script plays the program from the main menu ([`zh_app::script`]).
    script: Option<String>,
}

fn parse(args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut a = Args {
        every: 30,
        size: (1280, 720),
        human: None,
        ai: 2,
        opponents: 1,
        seed: 1,
        volume: 0.8,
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
                a.human = Some(
                    value("--human")?
                        .parse()
                        .map_err(|_| "--human T is a number")?,
                )
            }
            "--ai" => a.ai = value("--ai")?.parse().map_err(|_| "--ai T is a number")?,
            "--opponents" => {
                a.opponents = value("--opponents")?
                    .parse()
                    .map_err(|_| "--opponents N is a number")?
            }
            "--ai-level" => a.ai_level = Some(value("--ai-level")?),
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
            "--lan-name" => a.lan_name = Some(value("--lan-name")?),
            "--lan-loopback" => {
                a.lan_loopback = Some(
                    value("--lan-loopback")?
                        .parse()
                        .map_err(|_| "--lan-loopback N is a number")?,
                )
            }
            "--lan-same-host" => {
                a.lan_same_host = Some(
                    value("--lan-same-host")?
                        .parse()
                        .map_err(|_| "--lan-same-host N is a number")?,
                )
            }
            "--mute" => a.mute = true,
            "--volume" => {
                a.volume = value("--volume")?
                    .parse::<f32>()
                    .map_err(|_| "--volume F is a number")?
                    .clamp(0.0, 1.0)
            }
            "--audio-report" => a.audio_report = true,
            "--intro" => a.intro = true,
            "--no-intro" => a.no_intro = true,
            "--no-shell-map" => a.no_shell_map = true,
            "--movie" => a.movie = Some(value("--movie")?),
            "--script" => a.script = Some(value("--script")?),
            "--profile" => a.profile = true,
            "--offscreen" => a.offscreen = true,
            "--window" => a.window = true,
            "--help" | "-h" => return Err(String::new()),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    if a.replay.is_some() && a.skirmish.is_some() {
        return Err("name one of --replay and --skirmish, or neither for the main menu".into());
    }
    if a.audio_report {
        if a.offscreen || a.window || a.mute {
            return Err("--audio-report goes without --offscreen, --window and --mute".into());
        }
        return Ok(a);
    }
    if a.offscreen == a.window {
        return Err("name one of --offscreen and --window".into());
    }
    if a.script.is_some() && (a.replay.is_some() || a.skirmish.is_some()) {
        return Err("--script starts from the main menu, without --replay or --skirmish".into());
    }
    if a.script.is_some() && a.out.is_none() {
        a.out = Some(PathBuf::from("target").join("script"));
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
    let started = std::time::Instant::now();
    let mut drawing = std::time::Duration::ZERO;
    while app.logic.frame() <= last {
        let ran = app.tick(1.0 / 30.0)?.logic_stepped;
        let frame = app.logic.frame();
        if ran && frame >= first && (frame - first) % every == 0 {
            let t = std::time::Instant::now();
            let pixels = {
                let _t = zh_client_core::prof::scope("DRAW total");
                render::draw(app, &renderer, w, h)?
            };
            drawing += t.elapsed();
            if args.profile && (written + 1) % 20 == 0 {
                eprintln!("profile @{frame}: {}", zh_client_core::prof::take_report());
            }
            let file = zh_render::png::encode_rgba(w, h, &pixels);
            let path = out.join(format!("frame_{frame:08}.png"));
            std::fs::write(&path, file).map_err(|e| e.to_string())?;
            written += 1;
        }
    }
    let total = started.elapsed().as_secs_f64();
    let logic_time = (total - drawing.as_secs_f64()).max(1e-9);
    eprintln!(
        "zh-app: {written} frames written to {}; {} logic frames in {:.1}s of logic ({:.1} fps), {:.1}s of drawing{}",
        out.display(),
        app.logic.frame(),
        logic_time,
        app.logic.frame() as f64 / logic_time,
        drawing.as_secs_f64(),
        if written > 0 { format!(" ({:.1} fps drawn)", written as f64 / drawing.as_secs_f64().max(1e-9)) } else { String::new() }
    );
    Ok(())
}

/// Plays a script (one that comes with the program, by name, or a file) over the program.
fn run_script(program: &mut Program<'_>, name: &str, args: &Args) -> Result<(), String> {
    let text = match name {
        "smoke" => script::SMOKE.to_owned(),
        "skirmish" => script::SKIRMISH.to_owned(),
        file => std::fs::read_to_string(file).map_err(|e| format!("cannot read {file}: {e}"))?,
    };
    let out = args.out.clone().unwrap_or_else(|| PathBuf::from("script"));
    let mut pilot = script::Pilot::new(program, &text, out)?;
    if args.window {
        window::run(&mut pilot, None)?;
    } else {
        pilot.run_offscreen(args.size)?;
    }
    pilot.failure.map_or(Ok(()), |why| Err(format!("the script failed: {why}")))
}

/// The main menu: in a window, the game as the player starts it; offscreen, one picture of the
/// menu in `--out DIR` as `menu.png`.
fn run_menu(retail: &Retail, args: &Args, (w, h): (i32, i32)) -> Result<(), String> {
    let mut program = zh_app::program::Program::new(retail, w, h)?;
    if let Some(name) = &args.lan_name {
        program.shell.data.lan_name = name.clone();
    }
    if let Some(index) = args.lan_same_host {
        program.shell.data.lan_net =
            Some(zh_app::lan_net::LanNet::SameHost { index, base: 40_000 });
    }
    if let Some(index) = args.lan_loopback {
        // 40000 and up: eight instances of sixteen ports each.
        program.shell.data.lan_net = Some(zh_app::lan_net::LanNet::Loopback { index, base: 40_000 });
    }
    // `Shell::showShellMap`: the shell map runs behind the menu.
    if !args.no_shell_map {
        if let Err(m) = program.start_shell_map() {
            eprintln!("zh-app: no shell map: {m}");
        }
    }
    // The game's start: the logo and the sizzle reel before the main menu, as `Intro` does.
    if (args.window && !args.no_intro) || args.intro {
        program.start_intro();
    }
    if let Some(name) = &args.movie {
        if let Some(movies) = program.movies.as_mut() {
            movies.play_fullscreen(name);
        }
    }
    if let Some(name) = &args.script {
        return run_script(&mut program, name, args);
    }
    if args.window {
        return window::run(&mut program, None);
    }
    let renderer = zh_render::Renderer::new().ok_or("no GPU adapter")?;
    let out = args.out.clone().ok_or("--offscreen needs --out DIR")?;
    std::fs::create_dir_all(&out).map_err(|e| format!("cannot make {}: {e}", out.display()))?;
    for _ in 0..30 {
        program.tick(1.0 / 30.0)?;
    }
    let pixels = program.frame(w as u32, h as u32, |scene, extras| {
        renderer.render_with(scene, extras)
    })?;
    let file = zh_render::png::encode_rgba(w as u32, h as u32, &pixels);
    std::fs::write(out.join("menu.png"), file).map_err(|e| e.to_string())?;
    eprintln!("zh-app: the main menu is in {}", out.join("menu.png").display());
    Ok(())
}

fn run() -> Result<(), String> {
    let args = match parse(std::env::args().skip(1)) {
        Ok(a) => a,
        Err(m) if m.is_empty() => return Err(USAGE.into()),
        Err(m) => return Err(format!("{m}\n{USAGE}")),
    };
    zh_client_core::prof::set_enabled(args.profile);
    zh_common::install_dirs::ensure_user_dir();
    let mut retail = Retail::open()?;
    if args.script.is_some() {
        // A script's options and saves stay out of the player's own.
        let user = args.out.clone().unwrap_or_default().join("user");
        std::fs::create_dir_all(&user).map_err(|e| format!("{}: {e}", user.display()))?;
        retail.user_dir = user.to_string_lossy().into_owned();
    }
    retail.audio = zh_app::sound::AudioConfig {
        enabled: !args.mute && (args.window || args.audio_report),
        null_output: args.audio_report,
        master: args.volume,
    };
    let (w, h) = (args.size.0 as i32, args.size.1 as i32);
    if args.replay.is_none() && args.skirmish.is_none() {
        return run_menu(&retail, &args, (w, h));
    }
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
        human: slot(
            args.human.unwrap_or_else(|| retail.default_human_template()),
            0,
        ),
        ais: (0..args.opponents.max(1))
            .map(|i| {
                // The opponents take the factions in turn from `--ai`.
                let level = match args.ai_level.as_deref() {
                    Some("easy") => AiLevel::Easy,
                    Some("hard") => AiLevel::Hard,
                    _ => AiLevel::Medium,
                };
                (slot(args.ai + i, 1 + i), level)
            })
            .collect(),
    };
    let mut app = retail.start_skirmish(&setup, w, h, true)?;
    drive(&mut app, &args, None)
}

/// Plays the game to the frames asked for with the sound going to a null output, and prints what
/// the sound did. A skirmish has no one to click: once an object with a select voice is there it
/// is selected, and 30 frames later a move order is noted, standing in for the clicks.
fn run_audio_report(app: &mut App<SessionLogic<'_>>, args: &Args, limit: Option<u32>) -> Result<(), String> {
    let (_, last) = args.frames.unwrap_or((0, limit.unwrap_or(900)));
    let scripted = app.logic.session.replay().is_none();
    let mut selected_at: Option<u32> = None;
    let mut moved = false;
    while app.logic.frame() <= last {
        let frame = app.logic.frame();
        if scripted && selected_at.is_none() && frame >= 90 {
            if let Some((id, owner)) = zh_app::sound::first_voiced_object(&app.logic.session.state.sim) {
                app.local_player = owner;
                app.set_viewer(Some(owner));
                app.ui.selected = vec![id];
                selected_at = Some(frame);
            }
        }
        if scripted && !moved && selected_at.is_some_and(|f| frame >= f + 30) {
            let cmd = zh_common::io::recorder::ReplayCommand::new(
                zh_logic::gamelogic::message_stream::GameMessageType::MsgDoMoveto as i32,
                app.local_player,
            );
            app.sent.push((frame, cmd));
            moved = true;
        }
        app.tick(1.0 / 30.0)?;
    }
    let sound = app.sound.as_ref().ok_or("no sound was made")?;
    println!("{}", sound.summary());
    if let Some(e) = &app.effects {
        println!(
            "  effects: weapon fire {} detonation {} triggered {} damage {}; frame {}",
            e.stats.weapon_fire,
            e.stats.detonation,
            e.stats.triggered,
            e.stats.damage,
            app.logic.frame()
        );
    }
    let mut top: Vec<_> = sound.manager.stats.played_by_event.iter().collect();
    top.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    for (name, n) in top.into_iter().take(12) {
        println!("  {n:5} {name}");
    }
    println!("  eva: {:?}", sound.eva.played);
    if let Some(m) = app.movies.as_ref().filter(|m| m.stats.started > 0) {
        let s = m.stats;
        println!(
            "  movies: {} started, {} pictures, {} sample frames of sound in {} chunks",
            s.started, s.pictures, s.audio_frames, s.audio_chunks
        );
    }
    for f in sound.manager.library.failures.iter().take(5) {
        println!("  failed: {f}");
    }
    Ok(())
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
    if args.audio_report {
        return run_audio_report(app, args, limit);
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
