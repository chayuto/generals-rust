//! Quick save and quick load in the app, over a skirmish game with an AI. Skips without the retail
//! files. The files go to a folder of the system's temporary directory, never to the user's `Save`
//! folder, and are removed afterwards.

use zh_app::app::Logic;
use zh_app::input_chain::InputEvent;
use zh_app::retail::Retail;
use zh_app::saves::{list_saves, KEY_QUICK_LOAD, KEY_QUICK_SAVE};
use zh_app::skirmish::{AiLevel, SkirmishSetup, SlotSetup};
use zh_common::io::recorder::ReplayReader;
use zh_logic::gamelogic::game_crc::CrcStrings;
use zh_logic::gamelogic::game_logic::ReplayGameRules;

const REPLAY: &str = "macos_2p_vanilla_map.rep";

fn setup_from_replay(retail: &Retail) -> Option<SkirmishSetup> {
    let bytes = retail.replay_bytes(REPLAY).ok()?;
    let loader = retail.loader();
    let rules = ReplayGameRules::new(&loader);
    let reader = ReplayReader::open(&bytes, &rules).ok()?;
    let o = &reader.options;
    let portable = String::from_utf8_lossy(&o.map).replace('\\', "/");
    let name = portable
        .rsplit('/')
        .next()?
        .trim_end_matches(".map")
        .to_owned();
    let slots: Vec<_> = o
        .slots
        .iter()
        .filter(|s| s.is_human() || s.is_ai())
        .collect();
    let pick = |i: usize| -> Option<SlotSetup> {
        let s = slots.get(i)?;
        Some(SlotSetup {
            player_template: s.player_template,
            color: s.color,
            start_pos: s.start_pos,
            team: -1,
        })
    };
    Some(SkirmishSetup {
        map: name,
        seed: 12345,
        starting_cash: 10_000,
        human: pick(0)?,
        ais: vec![(pick(1)?, AiLevel::Easy)],
    })
}

fn tick_to(app: &mut zh_app::App<zh_app::SessionLogic<'static>>, frame: u32) {
    while app.logic.session.frame() < frame {
        app.tick(1.0 / 30.0).unwrap();
    }
}

#[test]
fn quick_save_then_quick_load_returns_to_the_saved_moment() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let Some(setup) = setup_from_replay(&retail) else {
        zh_common::retail_skip!("no replay {REPLAY}");
        return;
    };
    let dir = std::env::temp_dir().join(format!("zh_app_save_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut app = retail.start_skirmish(&setup, 1280, 720, false).unwrap();
    app.save_dir = Some(dir.clone());

    tick_to(&mut app, 150);
    let saved_frame = app.logic.session.frame();
    let saved_crc = app
        .logic
        .session
        .game_crc(CrcStrings::LengthPrefixed)
        .unwrap();

    app.input(InputEvent::KeyDown(KEY_QUICK_SAVE));
    let saved = list_saves(&dir);
    assert_eq!(saved.len(), 1, "{:?}", app.save_message);
    assert_eq!(saved[0].name, "QuickSave");
    assert!(dir.join("QuickSave.setup").is_file());

    // Play on, so that the game is somewhere else, then go back.
    tick_to(&mut app, saved_frame + 90);
    assert_ne!(app.logic.session.frame(), saved_frame);
    app.input(InputEvent::KeyDown(KEY_QUICK_LOAD));
    assert_eq!(
        app.logic.session.frame(),
        saved_frame,
        "{:?}",
        app.save_message
    );
    let loaded_crc = app
        .logic
        .session
        .game_crc(CrcStrings::LengthPrefixed)
        .unwrap();
    assert_eq!(loaded_crc.after_ai, saved_crc.after_ai);
    assert_eq!(loaded_crc.after_objects, saved_crc.after_objects);

    // The loaded game plays on.
    tick_to(&mut app, saved_frame + 60);
    assert!(app.logic.session.frame() >= saved_frame + 60);
    let _ = std::fs::remove_dir_all(&dir);
}
