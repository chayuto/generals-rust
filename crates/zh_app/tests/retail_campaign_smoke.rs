//! Every campaign and Generals Challenge mission started through the app's campaign path
//! (`Program::start_campaign_mission`, the code the main menu's difficulty buttons reach), played
//! offscreen at a small size with the whole client running: interface, renderer drawing, the
//! briefing and the mission end. One `SMOKE` line per mission says what happened; a panic is
//! caught and its message and place are recorded. Skips without the retail files or a GPU.
//!
//! By default the first mission of each campaign runs 600 frames. `ZH_SMOKE=all` runs every
//! mission of every campaign, `ZH_SMOKE_FRAMES=N` sets the frames (default 3000 with `all`),
//! `ZH_SMOKE_ONLY=usa,gla` limits the campaigns, `ZH_SMOKE_MISSION=name` one mission, and
//! `ZH_SMOKE_OUT=DIR` keeps a PNG of the first and last drawn frame of each mission.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use zh_app::app::Logic;
use zh_app::campaign::{CampaignManager, Difficulty};
use zh_app::input_chain::InputEvent;
use zh_app::program::Program;
use zh_app::retail::Retail;
use zh_app::shell_menus::Kind;
use zh_render::Renderer;

const DT: f32 = 1.0 / 30.0;
const SIZE: (u32, u32) = (400, 300);

static LAST_PANIC: Mutex<String> = Mutex::new(String::new()); // determinism-ok: test harness, no simulation state

#[derive(Default, Debug)]
struct Report {
    campaign: String,
    mission: String,
    map: String,
    frames: u32,
    fps: f64,
    briefing: Option<bool>,
    ui: bool,
    drawn: u32,
    black_percent: f64,
    colours: usize,
    ended_early: Option<u32>,
    end: String,
    panic: Option<String>,
    faults: Vec<String>,
}

impl Report {
    fn ok(&self) -> bool {
        self.panic.is_none() && self.faults.is_empty()
    }
    fn line(&self) -> String {
        format!(
            "SMOKE {}/{} map={} frames={} fps={:.0} briefing={} ui={} drawn={} black={:.0}% colours={} early={:?} end=[{}] {}",
            self.campaign,
            self.mission,
            self.map,
            self.frames,
            self.fps,
            self.briefing.map_or("-".into(), |b| b.to_string()),
            self.ui,
            self.drawn,
            self.black_percent,
            self.colours,
            self.ended_early,
            self.end,
            match (&self.panic, self.faults.is_empty()) {
                (Some(p), _) => format!("PANIC {p}"),
                (None, false) => format!("FAULT {}", self.faults.join("; ")),
                _ => "OK".to_string(),
            }
        )
    }
}

fn ticks(p: &mut Program, n: usize) {
    for _ in 0..n {
        p.tick(DT).unwrap();
    }
}

fn click(p: &mut Program, name: &str) -> bool {
    let Some(w) = p.shell.find_window(name) else {
        return false;
    };
    if !p.shell.is_shown(w) {
        return false;
    }
    let (x, y) = p.shell.centre_of(w);
    p.input(InputEvent::MouseMove { x, y });
    p.input(InputEvent::LeftDown { x, y });
    p.input(InputEvent::LeftUp { x, y });
    ticks(p, 40);
    true
}

fn picture(p: &mut Program, renderer: &Renderer) -> Result<Vec<u8>, String> {
    p.frame(SIZE.0, SIZE.1, |scene, extras| {
        renderer.render_with(scene, extras)
    })
}

/// The share of near-black pixels and the number of distinct colours (top five bits of each
/// channel) of a picture: a black or flat frame stands out.
fn measure(rgba: &[u8]) -> (f64, usize) {
    let mut seen = std::collections::HashSet::new(); // determinism-ok: counts colours in a test
    let mut black = 0usize;
    for px in rgba.chunks_exact(4) {
        if px[0] < 8 && px[1] < 8 && px[2] < 8 {
            black += 1;
        }
        seen.insert(((px[0] >> 3) as u32) << 10 | ((px[1] >> 3) as u32) << 5 | (px[2] >> 3) as u32);
    }
    (
        100.0 * black as f64 / (rgba.len() / 4).max(1) as f64,
        seen.len(),
    )
}

fn save_png(dir: &str, name: &str, rgba: &[u8]) {
    let file = zh_render::png::encode_rgba(SIZE.0, SIZE.1, rgba);
    std::fs::create_dir_all(dir).ok();
    std::fs::write(format!("{dir}/{name}.png"), file).ok();
}

fn interface_up(p: &mut Program) -> bool {
    p.game
        .as_mut()
        .and_then(|g| g.control_bar.as_mut())
        .is_some_and(|b| b.window_count() > 0 && !b.quads(SIZE.0 as i32, SIZE.1 as i32).is_empty())
}

fn play(
    retail: &Retail,
    renderer: &Renderer,
    campaign: &str,
    mission: &str,
    frames: u32,
    out: Option<&str>,
    r: &mut Report,
) -> Result<(), String> {
    let user = std::env::temp_dir().join(format!(
        "zh_smoke_{}_{campaign}_{mission}",
        std::process::id()
    ));
    std::fs::create_dir_all(&user).map_err(|e| e.to_string())?;
    let mut p = Program::new(retail, SIZE.0 as i32, SIZE.1 as i32)?;
    p.draw_game = true;
    p.shell.data.user_dir = user.to_string_lossy().into_owned();
    ticks(&mut p, 5);
    if !p.start_campaign_mission(campaign, mission, Difficulty::Normal) {
        return Err("the campaign or mission is not in the INI files".into());
    }
    r.map = p.shell.data.campaign.current_map();
    let challenge = p.shell.data.campaign.is_challenge();
    if !challenge {
        ticks(&mut p, 60);
        let up = p.shell.top().is_some_and(|s| s.kind == Kind::Briefing);
        r.briefing = Some(up);
        if up {
            let pix = picture(&mut p, renderer)?;
            let (black, colours) = measure(&pix);
            if colours < 20 {
                r.faults.push(format!(
                    "briefing frame is flat ({colours} colours, {black:.0}% black)"
                ));
            }
            if let Some(dir) = out {
                save_png(dir, &format!("{campaign}_{mission}_briefing"), &pix);
            }
        } else {
            r.faults.push("the briefing did not come up".into());
        }
        p.skip_briefing();
    }
    if p.game.is_none() {
        return Err("the mission did not start".into());
    }

    let started = Instant::now();
    let mut drawing = Duration::ZERO;
    let mut ui = false;
    let mut last = vec![];
    for i in 0..frames {
        if p.game.is_none() {
            r.ended_early = Some(i);
            break;
        }
        p.tick(DT)?;
        let draw = i == 20 || (i + 1) % 500 == 0 || i + 1 == frames;
        if draw && p.game.is_some() {
            let t = Instant::now();
            let pix = picture(&mut p, renderer)?;
            drawing += t.elapsed();
            ui |= interface_up(&mut p);
            if r.drawn == 0 {
                if let Some(dir) = out {
                    save_png(dir, &format!("{campaign}_{mission}_first"), &pix);
                }
            }
            r.drawn += 1;
            last = pix;
        }
    }
    let total = started.elapsed();
    r.ui = ui;
    r.frames = p.game.as_ref().map_or(frames, |g| g.logic.frame());
    r.fps = r.frames as f64 / (total - drawing).as_secs_f64().max(1e-9);
    if !last.is_empty() {
        let (black, colours) = measure(&last);
        r.black_percent = black;
        r.colours = colours;
        if colours < 30 || black > 90.0 {
            r.faults.push(format!(
                "last frame looks empty ({colours} colours, {black:.0}% black)"
            ));
        }
        if let Some(dir) = out {
            save_png(dir, &format!("{campaign}_{mission}_last"), &last);
        }
    }
    if p.game.is_some() && !ui {
        r.faults.push("the in-game interface never came up".into());
    }

    // The mission end: a win through the scripts' victory path gives the score screen, saves the
    // position at the next mission, and Continue brings up the next briefing (or match).
    if p.game.is_some() {
        let order = p.shell.data.campaign.mission_order();
        let next = order
            .iter()
            .position(|m| m == mission)
            .and_then(|i| order.get(i + 1))
            .cloned();
        p.force_script_victory(true);
        let mut waited = 0;
        while p.game.is_some() && waited < 600 {
            p.tick(DT)?;
            waited += 1;
        }
        r.end = format!("timer={waited} ");
        ticks(&mut p, 5);
        let score = p.shell.top().is_some_and(|s| s.kind == Kind::Score);
        let saved = CampaignManager::load_progress(&p.shell.data.user_dir);
        let current = p
            .shell
            .data
            .campaign
            .current_mission()
            .map(|m| m.name.clone());
        r.end += &format!(
            "score={score} saved={} next={:?} current={:?}",
            saved.is_some(),
            next,
            current
        );
        if !score {
            r.faults
                .push("the score screen did not come up after a win".into());
        } else if saved.is_none() {
            r.faults.push("the campaign position was not saved".into());
        } else if current != next {
            r.faults.push(format!(
                "after the win the current mission is {current:?}, not {next:?}"
            ));
        } else if next.is_some() {
            if !click(&mut p, "ButtonContinue") {
                r.faults
                    .push("no Continue button on the score screen".into());
            } else {
                ticks(&mut p, 30);
                let up =
                    p.game.is_some() || p.shell.top().is_some_and(|s| s.kind == Kind::Briefing);
                if !up {
                    r.faults
                        .push("Continue did not bring up the next mission".into());
                }
            }
        }
    }
    std::fs::remove_dir_all(&user).ok();
    Ok(())
}

#[test]
fn every_campaign_mission_starts_and_plays_in_the_app() {
    let Ok(mut retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    // The sound runs as in a window but mixes to a null output: no sound is made.
    retail.audio = zh_app::sound::AudioConfig {
        enabled: true,
        null_output: true,
        master: 1.0,
    };
    let Some(renderer) = Renderer::new() else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    let all = std::env::var("ZH_SMOKE").is_ok_and(|v| v == "all");
    let frames: u32 = std::env::var("ZH_SMOKE_FRAMES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(if all { 3000 } else { 600 });
    let only = std::env::var("ZH_SMOKE_ONLY").unwrap_or_default();
    let one = std::env::var("ZH_SMOKE_MISSION").unwrap_or_default();
    let out = std::env::var("ZH_SMOKE_OUT").ok();

    std::panic::set_hook(Box::new(|info| {
        let place = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_default();
        let msg = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_default();
        let msg: String = msg.chars().take(200).collect();
        *LAST_PANIC.lock().unwrap() = format!("{msg} at {place}");
    }));

    let loader = retail.loader();
    let manager = CampaignManager::new(&loader.stores.client.campaigns);
    let mut work: Vec<(String, String)> = Vec::new();
    let names: Vec<String> = manager.campaign_names().map(str::to_owned).collect();
    for name in names {
        if !only.is_empty() && !only.split(',').any(|o| o.eq_ignore_ascii_case(&name)) {
            continue;
        }
        let mut m = CampaignManager::new(&loader.stores.client.campaigns);
        m.set_campaign(&name);
        let order = m.mission_order();
        let picked: Vec<String> = if !one.is_empty() {
            order.into_iter().filter(|x| *x == one).collect()
        } else if all {
            order
        } else {
            order.into_iter().take(1).collect()
        };
        work.extend(picked.into_iter().map(|x| (name.clone(), x)));
    }
    drop(loader);

    let mut bad = Vec::new();
    for (campaign, mission) in &work {
        let mut r = Report {
            campaign: campaign.clone(),
            mission: mission.clone(),
            ..Report::default()
        };
        let res = catch_unwind(AssertUnwindSafe(|| {
            play(
                &retail,
                &renderer,
                campaign,
                mission,
                frames,
                out.as_deref(),
                &mut r,
            )
        }));
        match res {
            Ok(Ok(())) => {}
            // A mission whose map the install lacks (the demo campaign's) is no fault of the app.
            Ok(Err(e)) if e == "the mission did not start" && !retail.has_map(&r.map) => {
                r.end = "map not in the install".into();
            }
            Ok(Err(e)) => r.faults.push(format!("error: {e}")),
            Err(_) => r.panic = Some(LAST_PANIC.lock().unwrap().clone()),
        }
        eprintln!("{}", r.line());
        if !r.ok() {
            bad.push(r.line());
        }
    }
    let _ = std::panic::take_hook();
    assert!(!work.is_empty(), "the campaigns list their missions");
    assert!(
        bad.is_empty(),
        "{} of {} missions failed:\n{}",
        bad.len(),
        work.len(),
        bad.join("\n")
    );
}
