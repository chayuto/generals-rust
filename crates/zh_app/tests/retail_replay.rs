//! A replay run through the app gives the same logic CRCs as the simulation alone: the loop, the
//! client, the effects and the viewer's input do not disturb the logic. Skips without the retail
//! files (`ZH_DIR`, `ZH_USER_DIR`). Never run over the corpus: one replay, a few hundred frames.

use zh_app::input_chain::InputEvent;
use zh_app::retail::Retail;
use zh_client_core::input::KEY_RIGHT;
use zh_common::io::recorder::ReplayReader;
use zh_logic::gamelogic::game_logic::ReplayGameRules;
use zh_logic::gamelogic::session::GameSession;
use zh_logic::gamelogic::start_files::{load_model_bones, start_parms};

const REPLAY: &str = "macos_2p_vanilla_map.rep";
const FRAMES: u32 = 900;

/// `(frame, deep total, plain total)` of every checkpoint of a plain `zh-sim` style run.
fn reference(retail: &Retail, bytes: &[u8]) -> Vec<(u32, u32, u32)> {
    let loader = retail.loader();
    let rules = ReplayGameRules::new(&loader);
    let reader = ReplayReader::open(bytes, &rules).unwrap();
    let mut parms = start_parms(
        &retail.fs,
        &loader,
        reader.options.clone(),
        &retail.game_dir,
        &retail.user_dir,
    )
    .unwrap();
    parms.model_bones = Some(load_model_bones(&retail.fs, &loader, &retail.game_dir));
    let mut session = GameSession::start(loader, parms, Some(reader)).unwrap();
    let mut out = Vec::new();
    while session.frame() < FRAMES {
        if let Some(c) = session.step().unwrap() {
            out.push((c.frame, c.deep.total(), c.plain.total()));
        }
    }
    out
}

#[test]
fn a_replay_through_the_app_has_the_logic_crcs_of_the_simulation_alone() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let Ok(bytes) = retail.replay_bytes(REPLAY) else {
        zh_common::retail_skip!("no replay {REPLAY}");
        return;
    };
    let want = reference(&retail, &bytes);
    assert!(!want.is_empty(), "the run took no checkpoint");

    // The app, bare and then with what drawing needs (models, terrain textures, and the effects
    // that take the logic's weapon fire through its client sink): a render rate of 90 client
    // frames a second, and a viewer who scrolls, zooms and clicks the whole time.
    for draw in [false, true] {
        app_matches(&retail, &bytes, &want, draw);
    }
}

fn app_matches(retail: &Retail, bytes: &[u8], want: &[(u32, u32, u32)], draw: bool) {
    let (mut app, total) = retail.start_replay(bytes, 1280, 720, draw).unwrap();
    assert!(total >= FRAMES, "the replay is {total} frames");
    let script = [
        InputEvent::KeyDown(KEY_RIGHT),
        InputEvent::Wheel { x: 640, y: 360, notches: 3 },
        InputEvent::LeftDown { x: 600, y: 300 },
        InputEvent::LeftUp { x: 600, y: 300 },
        InputEvent::RightDown { x: 640, y: 360 },
        InputEvent::MouseMove { x: 700, y: 380 },
        InputEvent::RightUp { x: 700, y: 380 },
    ];
    let mut ticks = 0;
    while app.logic.session.frame() < FRAMES && ticks < 100_000 {
        if ticks % 45 == 0 {
            for e in script {
                app.input(e);
            }
        }
        app.tick(1.0 / 90.0).unwrap();
        ticks += 1;
    }
    assert_eq!(app.logic.session.frame(), FRAMES);
    // 90 client frames a second against 30 logic frames a second.
    assert!(
        (ticks as i64 - 3 * FRAMES as i64).abs() <= 3,
        "{ticks} client frames for {FRAMES} logic frames"
    );
    let got: Vec<(u32, u32, u32)> = app
        .logic
        .checkpoints
        .iter()
        .map(|c| (c.frame, c.deep.total(), c.plain.total()))
        .collect();
    assert_eq!(got, want, "the app (draw: {draw}) disturbed the simulation");
    eprintln!(
        "draw {draw}: {} CRC checkpoints equal over {FRAMES} frames, {ticks} client frames",
        got.len()
    );
    // The viewer's input reached no command list of a replay game.
    assert!(app.logic.session.pending_commands.is_empty());
}
