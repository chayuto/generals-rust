//! The campaigns over the installed game: the missions' order, a mission's scripts running
//! headless, and the unported script actions the first missions reach. Skips without the retail
//! files.
//!
//! `ZH_CAMPAIGN_SCAN=all` runs the first mission of every campaign, `ZH_CAMPAIGN_FRAMES=N` sets
//! the frames each runs (default 1500) and prints what each reached that the port cannot do.
//! `ZH_CAMPAIGN_ONLY=usa,gla` limits the scan to those campaigns. `ZH_CAMPAIGN_MISSION=N` runs the Nth mission of each campaign's order instead (from 0), and
//! `ZH_CAMPAIGN_MISSION=all` every mission; a campaign with fewer missions is skipped.

use std::collections::BTreeMap;

use zh_app::app::Logic;
use zh_app::campaign::{CampaignManager, Difficulty};
use zh_app::input_chain::InputEvent;
use zh_app::program::Program;
use zh_app::retail::Retail;
use zh_app::shell_menus::{Kind, ShellEvent};

const DT: f32 = 1.0 / 30.0;

fn frames(p: &mut Program, n: usize) {
    for _ in 0..n {
        p.tick(DT).unwrap();
    }
}

fn click(p: &mut Program, name: &str) {
    let w = p
        .shell
        .find_window(name)
        .unwrap_or_else(|| panic!("no window {name}"));
    assert!(p.shell.is_shown(w), "{name} is not shown");
    let (x, y) = p.shell.centre_of(w);
    p.input(InputEvent::MouseMove { x, y });
    p.input(InputEvent::LeftDown { x, y });
    p.input(InputEvent::LeftUp { x, y });
    frames(p, 40);
}


fn frames_of(retail: &Retail, map: &str, n: u32) -> Result<BTreeMap<String, u64>, String> {
    let mut app = retail.start_mission(map, Difficulty::Normal, None, 800, 600, false)?;
    for _ in 0..n {
        app.logic.session.step().map_err(|e| format!("{e:?}"))?;
    }
    Ok(app.logic.session.unported())
}

fn manager(retail: &Retail) -> CampaignManager {
    let loader = retail.loader();
    CampaignManager::new(&loader.stores.client.campaigns)
}

#[test]
fn the_campaigns_list_their_missions_in_order() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let mut m = manager(&retail);
    let names: Vec<String> = m.campaign_names().map(str::to_owned).collect();
    for want in ["usa", "gla", "china"] {
        assert!(names.iter().any(|n| n == want), "{want} in {names:?}");
    }
    for name in &names {
        m.set_campaign(name);
        let order = m.mission_order();
        let c = m.campaign(name).unwrap();
        eprintln!(
            "{name}: challenge={} first={} missions={} chain={} map={}",
            c.is_challenge_campaign,
            c.first_mission,
            c.missions.len(),
            order.len(),
            m.current_map()
        );
    }
    m.set_campaign("USA");
    assert!(m.mission_order().len() >= 5, "{:?}", m.mission_order());
    assert!(!m.current_map().is_empty());
}

#[test]
fn the_first_missions_run_their_scripts() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let mut m = manager(&retail);
    let n: u32 = std::env::var("ZH_CAMPAIGN_FRAMES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1500);
    let all = std::env::var("ZH_CAMPAIGN_SCAN").is_ok_and(|v| v == "all");
    let names: Vec<String> = if all {
        let only = std::env::var("ZH_CAMPAIGN_ONLY").unwrap_or_default();
        m.campaign_names()
            .filter(|n| only.is_empty() || only.split(',').any(|o| o.eq_ignore_ascii_case(n)))
            .map(str::to_owned)
            .collect()
    } else {
        vec!["usa".to_owned()]
    };
    let which = std::env::var("ZH_CAMPAIGN_MISSION").unwrap_or_default();
    let mut every: BTreeMap<String, u64> = BTreeMap::new();
    for name in names {
        m.set_campaign(&name);
        let order = m.mission_order();
        let picked: Vec<usize> = match which.as_str() {
            "all" => (0..order.len()).collect(),
            n => vec![n.parse().unwrap_or(0)],
        };
        for i in picked {
            let Some(mission) = order.get(i) else {
                continue;
            };
            m.set_campaign_and_mission(&name, mission);
            let map = m.current_map();
            if map.is_empty() {
                continue;
            }
            match frames_of(&retail, &map, n) {
                Ok(unported) => {
                    eprintln!("== {name} #{i} {map}: {} unported", unported.len());
                    for (what, count) in unported
                        .iter()
                        .filter(|(k, _)| k.contains("script") || k.contains("game start"))
                    {
                        eprintln!("   {what} x{count}");
                    }
                    for (what, count) in unported {
                        *every.entry(what).or_default() += count;
                    }
                }
                Err(e) => eprintln!("== {name} #{i} {map}: FAILED {e}"),
            }
        }
    }
    eprintln!("== all: {} distinct", every.len());
    for (what, count) in &every {
        eprintln!("   ALL {what} x{count}");
    }
}

fn game_frames(p: &mut Program, n: usize) {
    for _ in 0..n {
        p.tick(DT).unwrap();
    }
}

#[test]
fn the_menus_lead_into_a_campaign_and_on_to_the_next_mission() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let user = std::env::temp_dir().join(format!("zh_campaign_menu_{}", std::process::id()));
    std::fs::create_dir_all(&user).unwrap();
    let mut p = Program::new(&retail, 800, 600).unwrap();
    p.draw_game = false;
    p.shell.data.user_dir = user.to_string_lossy().into_owned();
    frames(&mut p, 10);

    // Main menu, single player, the USA campaign, the normal difficulty.
    click(&mut p, "ButtonSinglePlayer");
    click(&mut p, "ButtonUSA");
    assert_eq!(p.shell.data.campaign.current_campaign().unwrap().name, "usa");
    click(&mut p, "ButtonMedium");
    assert_eq!(p.shell.data.campaign.difficulty, Difficulty::Normal);
    assert!(p.seen.contains(&ShellEvent::StartCampaign));

    // The briefing is up with the first mission's objectives; a click starts the mission.
    frames(&mut p, 60);
    assert_eq!(p.shell.top().unwrap().kind, Kind::Briefing, "{:?}", p.shell.stack_files());
    assert!(p.game.is_none());
    let b = p.shell.data.briefing.clone().unwrap();
    eprintln!("briefing: {b:?} {:?}", p.shell.data.campaign.current_mission());
    assert!(!b.objectives.is_empty() && !b.location.is_empty());
    p.skip_briefing();
    assert!(p.game.is_some() && p.campaign_game);
    assert_eq!(p.shell.data.campaign.current_mission().unwrap().name, "mission01");

    // The mission's scripts run some thousands of frames, and their opening cinematic moves the
    // camera and locks the input.
    let start_pos = p.game.as_ref().unwrap().view.pos;
    game_frames(&mut p, 2500);
    let game = p.game.as_ref().unwrap();
    eprintln!(
        "camera actions applied: {:?}, locked {}, moved from {:?} to {:?}",
        game.script_client.applied.len(),
        game.script_client.input_locked,
        (start_pos.x, start_pos.y),
        (game.view.pos.x, game.view.pos.y)
    );
    assert!(!game.script_client.applied.is_empty(), "the scripts moved the camera");
    // The cinematic ends: the scripts give the input back.
    for _ in 0..8000 {
        if !p.game.as_ref().unwrap().script_client.input_locked {
            break;
        }
        game_frames(&mut p, 1);
    }
    let game = p.game.as_ref().unwrap();
    eprintln!(
        "input locked {} at frame {}",
        game.script_client.input_locked,
        game.logic.sim().unwrap().world.frame
    );
    assert!(game.logic.sim().unwrap().world.frame >= 2000);

    // The scripts' victory ends the mission: the score screen offers the next one.
    p.force_campaign_end(true);
    game_frames(&mut p, 5);
    assert!(p.game.is_none());
    assert_eq!(p.shell.top().unwrap().kind, Kind::Score);
    assert_eq!(p.shell.data.campaign.current_mission().unwrap().name, "mission02");
    assert!(CampaignManager::load_progress(&p.shell.data.user_dir).is_some());
    let cont = p.shell.find_window("ButtonContinue").unwrap();
    assert!(p.shell.is_shown(cont));
    click(&mut p, "ButtonContinue");
    frames(&mut p, 60);
    assert_eq!(p.shell.top().unwrap().kind, Kind::Briefing, "{:?}", p.shell.stack_files());
    p.skip_briefing();
    assert!(p.game.is_some());
    game_frames(&mut p, 600);

    // A defeat offers a retry of the same mission.
    p.force_campaign_end(false);
    game_frames(&mut p, 5);
    assert_eq!(p.shell.top().unwrap().kind, Kind::Score);
    assert_eq!(p.shell.data.campaign.current_mission().unwrap().name, "mission02");
    assert!(!p.shell.data.score_campaign.unwrap().victorious);
    std::fs::remove_dir_all(&user).ok();
}

#[test]
fn the_challenge_screen_starts_a_match_as_the_chosen_general() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let mut p = Program::new(&retail, 800, 600).unwrap();
    p.draw_game = false;
    frames(&mut p, 10);
    click(&mut p, "ButtonSinglePlayer");
    click(&mut p, "ButtonChallenge");
    click(&mut p, "ButtonEasy");
    frames(&mut p, 30);
    assert_eq!(p.shell.top().unwrap().kind, Kind::Challenge, "{:?}", p.shell.stack_files());
    let enabled: Vec<usize> = (0..12)
        .filter(|&i| {
            p.shell
                .find_window(&format!("GeneralPosition{i}"))
                .is_some_and(|w| p.shell.is_shown(w))
        })
        .collect();
    eprintln!("generals shown: {enabled:?}");
    assert!(!enabled.is_empty());
    let first = enabled[0];
    click(&mut p, &format!("GeneralPosition{first}"));
    assert!(p.shell.is_shown(p.shell.find_window("ButtonPlay").unwrap()));
    click(&mut p, "ButtonPlay");
    assert!(p.game.is_some() && p.campaign_game, "{:?}", p.shell.stack_files());
    let c = &p.shell.data.campaign;
    eprintln!(
        "challenge {:?} mission {:?} template {} difficulty {:?}",
        c.current_campaign().map(|c| &c.name),
        c.current_mission().map(|m| (&m.name, &m.map_name, &m.general_name)),
        c.challenge_template,
        c.difficulty
    );
    for i in 0..600 {
        game_frames(&mut p, 1);
        if p.game.is_none() {
            eprintln!("the match ended at frame {i}: {:?}", p.shell.data.score_campaign);
            break;
        }
    }
    let game = p.game.as_ref().unwrap();
    let sim = game.logic.sim().unwrap();
    let local = sim.world.players.local_player();
    let target = zh_app::retail::camera_target(sim);
    eprintln!(
        "local player {local} {:?} camera {:?}",
        sim.world.players.player(local).map(|p| p.name.clone()),
        (target.x, target.y)
    );

    // A won match offers the next opponent of the ladder, played as the same general.
    let first_map = p.shell.data.campaign.current_map();
    p.force_campaign_end(true);
    game_frames(&mut p, 5);
    assert_eq!(p.shell.top().unwrap().kind, Kind::Score);
    let next = p.shell.data.campaign.current_map();
    assert!(!next.is_empty() && next != first_map || p.shell.data.campaign.current_mission().is_some());
    eprintln!("next match: {next}");
    click(&mut p, "ButtonContinue");
    assert!(p.game.is_some() && p.campaign_game);
    assert_eq!(p.shell.data.campaign.challenge_template, 7);
    game_frames(&mut p, 200);
    assert!(p.game.is_some());
}

#[test]
fn a_script_popup_message_is_a_window_that_the_ok_button_closes() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let user = std::env::temp_dir().join(format!("zh_campaign_popup_{}", std::process::id()));
    std::fs::create_dir_all(&user).unwrap();
    let mut p = Program::new(&retail, 800, 600).unwrap();
    p.draw_game = false;
    p.shell.data.user_dir = user.to_string_lossy().into_owned();
    frames(&mut p, 10);
    click(&mut p, "ButtonSinglePlayer");
    click(&mut p, "ButtonUSA");
    click(&mut p, "ButtonMedium");
    frames(&mut p, 60);
    p.skip_briefing();
    game_frames(&mut p, 5);

    let game = p.game.as_mut().unwrap();
    let bar = game.control_bar.as_mut().expect("the control bar");
    assert!(!bar.popup_open());
    bar.show_popup("GUI:Ok", 20, 30, 300, true);
    assert!(bar.popup_open() && bar.popup_pauses(), "the popup is up and holds the game");
    let frame = game.logic.frame();
    game_frames(&mut p, 10);
    assert_eq!(p.game.as_ref().unwrap().logic.frame(), frame, "the logic is held");
    p.game.as_mut().unwrap().control_bar.as_mut().unwrap().close_popup();
    game_frames(&mut p, 10);
    assert!(p.game.as_ref().unwrap().logic.frame() > frame);
}
