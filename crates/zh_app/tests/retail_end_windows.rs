//! The victory, defeat, local defeat and game over windows of the scripts' `VICTORY`, `DEFEAT` and
//! `LOCALDEFEAT` actions, in the first mission of the USA campaign: the real script action is run
//! through the script engine, the client puts the window up over the frame, the end game timer
//! (`FRAMES_TO_SHOW_WIN_LOSE_MESSAGE`) is what ends the mission, and the next mission's score
//! screen follows. Skips without the retail files or a GPU. `ZH_END_OUT=DIR` keeps a PNG of each
//! window.

use zh_app::campaign::{CampaignManager, Difficulty};
use zh_app::end_window_ui::EndWindow;
use zh_app::program::Program;
use zh_app::retail::Retail;
use zh_app::shell_menus::Kind;
use zh_logic::scripts::script_types::action_type as at;
use zh_logic::scripts::ScriptAction;
use zh_render::Renderer;

const DT: f32 = 1.0 / 30.0;
const SIZE: (u32, u32) = (800, 600);

fn picture(p: &mut Program, renderer: &Renderer) -> Vec<u8> {
    p.frame(SIZE.0, SIZE.1, |scene, extras| {
        renderer.render_with(scene, extras)
    })
    .unwrap()
}

fn keep(name: &str, rgba: &[u8]) {
    if let Ok(dir) = std::env::var("ZH_END_OUT") {
        std::fs::create_dir_all(&dir).ok();
        let file = zh_render::png::encode_rgba(SIZE.0, SIZE.1, rgba);
        std::fs::write(format!("{dir}/{name}.png"), file).ok();
    }
}

fn run(p: &mut Program, action_type: i32) {
    let game = p.game.as_mut().expect("the mission is running");
    let mut action = ScriptAction {
        action_type,
        parms: Vec::new(),
        has_warnings: 0,
    };
    game.logic.session.state.execute_script_action(&mut action);
    // The client reads the commands on its next frames.
    for _ in 0..3 {
        p.tick(DT).unwrap();
    }
}

fn window(p: &Program) -> Option<EndWindow> {
    p.game.as_ref()?.control_bar.as_ref()?.end_window()
}

fn differing(a: &[u8], b: &[u8]) -> usize {
    a.iter().zip(b).filter(|(x, y)| x != y).count()
}

#[test]
fn the_scripts_victory_and_defeat_put_their_windows_up_and_end_the_mission() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let Some(renderer) = Renderer::new() else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    let loader = retail.loader();
    let manager = CampaignManager::new(&loader.stores.client.campaigns);
    let campaign = manager
        .campaign_names()
        .find(|n| n.eq_ignore_ascii_case("USA"))
        .map(str::to_owned);
    let Some(campaign) = campaign else {
        zh_common::retail_skip!("no USA campaign");
        return;
    };
    let mut m = CampaignManager::new(&loader.stores.client.campaigns);
    m.set_campaign(&campaign);
    let mission = m.mission_order().remove(0);
    drop(loader);

    let user = std::env::temp_dir().join(format!("zh_end_windows_{}", std::process::id()));
    std::fs::create_dir_all(&user).unwrap();
    let start = || {
        let mut p = Program::new(&retail, SIZE.0 as i32, SIZE.1 as i32).unwrap();
        p.draw_game = true;
        p.shell.data.user_dir = user.to_string_lossy().into_owned();
        for _ in 0..5 {
            p.tick(DT).unwrap();
        }
        assert!(p.start_campaign_mission(&campaign, &mission, Difficulty::Normal));
        for _ in 0..60 {
            p.tick(DT).unwrap();
        }
        p.skip_briefing();
        for _ in 0..30 {
            p.tick(DT).unwrap();
        }
        assert!(p.game.is_some(), "the mission started");
        p
    };

    // Victory: the window comes up over the frame, the input locks and the timer ends the mission.
    let mut p = start();
    let plain = picture(&mut p, &renderer);
    assert_eq!(window(&p), None);
    run(&mut p, at::VICTORY);
    assert_eq!(window(&p), Some(EndWindow::Victory));
    let victory = picture(&mut p, &renderer);
    keep("victory", &victory);
    assert!(
        differing(&plain, &victory) > 20_000,
        "the Victorious banner is drawn over the frame"
    );
    assert!(p.game.as_ref().unwrap().script_client.input_locked);
    let mut waited = 0;
    while p.game.is_some() && waited < 600 {
        p.tick(DT).unwrap();
        waited += 1;
    }
    assert!(p.game.is_none(), "the end game timer ended the mission");
    assert!(
        waited > 60,
        "the message is shown for a while first: {waited} frames"
    );
    for _ in 0..5 {
        p.tick(DT).unwrap();
    }
    assert!(p.shell.top().is_some_and(|s| s.kind == Kind::Score));
    eprintln!("victory: the mission ended {waited} frames after the action");

    // Defeat: its own banner. (A renderer keeps its textures by id, and a new game numbers them
    // anew: each game gets a renderer of its own.)
    let renderer = Renderer::new().unwrap();
    let mut p = start();
    run(&mut p, at::DEFEAT);
    assert_eq!(window(&p), Some(EndWindow::Defeat));
    let defeat = picture(&mut p, &renderer);
    keep("defeat", &defeat);
    assert!(differing(&plain, &defeat) > 20_000);
    assert!(
        differing(&victory, &defeat) > 5_000,
        "the Defeated banner is not the Victorious one"
    );
    // The window goes with `closeWindows`.
    p.game
        .as_mut()
        .unwrap()
        .control_bar
        .as_mut()
        .unwrap()
        .close_end_window();
    assert_eq!(window(&p), None);

    // A local defeat shows its window and `closeWindows` takes it away after a while; the defeat
    // that follows shows the game over window of an observer.
    let renderer = Renderer::new().unwrap();
    let mut p = start();
    run(&mut p, at::LOCALDEFEAT);
    assert_eq!(window(&p), Some(EndWindow::LocalDefeat));
    keep("local_defeat", &picture(&mut p, &renderer));
    let mut gone = 0;
    while window(&p).is_some() && gone < 600 {
        p.tick(DT).unwrap();
        gone += 1;
    }
    assert_eq!(window(&p), None, "the close window timer took it away");
    run(&mut p, at::DEFEAT);
    assert_eq!(window(&p), Some(EndWindow::Observer));
    keep("game_over", &picture(&mut p, &renderer));
    std::fs::remove_dir_all(&user).ok();
}
