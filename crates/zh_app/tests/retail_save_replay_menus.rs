//! The load and save screens and the replay screen over the installed game, driven by scripted
//! clicks, offscreen. Skips without the retail files. Every file goes to a folder of the system's
//! temporary directory (the user data folder of the program is pointed there), never to the
//! player's `Save` or `Replays`.

use zh_app::input_chain::InputEvent;
use zh_app::program::Program;
use zh_app::retail::Retail;
use zh_app::shell_menus::{Kind, Overlay};
use zh_app::skirmish::{AiLevel, SkirmishSetup, SlotSetup};
use zh_common::io::recorder::ReplayReader;
use zh_logic::gamelogic::game_crc::CrcStrings;
use zh_logic::gamelogic::game_logic::ReplayGameRules;

const DT: f32 = 1.0 / 30.0;
const REPLAY: &str = "macos_2p_vanilla_map.rep";

fn frames(p: &mut Program, n: usize) {
    for _ in 0..n {
        p.tick(DT).unwrap();
    }
}

/// A click on a window, with no frames after it.
fn click_now(p: &mut Program, name: &str) {
    let w = p
        .shell
        .find_window(name)
        .unwrap_or_else(|| panic!("no window {name}"));
    let (x, y) = p.shell.centre_of(w);
    p.input(InputEvent::MouseMove { x, y });
    p.input(InputEvent::LeftDown { x, y });
    p.input(InputEvent::LeftUp { x, y });
}

fn click(p: &mut Program, name: &str) {
    click_now(p, name);
    frames(p, 40);
}

fn setup_from_replay(retail: &Retail, bytes: &[u8]) -> SkirmishSetup {
    let loader = retail.loader();
    let rules = ReplayGameRules::new(&loader);
    let reader = ReplayReader::open(bytes, &rules).unwrap();
    let o = &reader.options;
    let portable = String::from_utf8_lossy(&o.map).replace('\\', "/");
    let name = portable
        .rsplit('/')
        .next()
        .unwrap()
        .trim_end_matches(".map")
        .to_owned();
    let slots: Vec<_> = o
        .slots
        .iter()
        .filter(|s| s.is_human() || s.is_ai())
        .collect();
    let pick = |i: usize| SlotSetup {
        player_template: slots[i].player_template,
        color: slots[i].color,
        start_pos: slots[i].start_pos,
        team: -1,
    };
    SkirmishSetup {
        map: name,
        seed: 12345,
        starting_cash: 10_000,
        human: pick(0),
        ais: vec![(pick(1), AiLevel::Easy)],
    }
}

fn temp_user_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("zh_app_menus_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_game_is_saved_from_the_quit_menu_and_loaded_from_the_main_menu() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let Ok(replay) = retail.replay_bytes(REPLAY) else {
        zh_common::retail_skip!("no replay {REPLAY}");
        return;
    };
    let setup = setup_from_replay(&retail, &replay);
    let map = setup.map.clone();
    let dir = temp_user_dir("save");

    // A game, saved from the quit menu's save and load screen.
    let mut p = Program::new(&retail, 800, 600).unwrap();
    p.shell.data.user_dir = dir.to_string_lossy().into_owned();
    p.start(setup).unwrap();
    frames(&mut p, 120);
    let saved_frame = p.game.as_ref().unwrap().logic.session.frame();
    let saved_crc = p
        .game
        .as_ref()
        .unwrap()
        .logic
        .session
        .game_crc(CrcStrings::LengthPrefixed)
        .unwrap();
    p.open_quit_menu();
    frames(&mut p, 40);
    assert!(p.shell.overlay_open(Overlay::Quit));
    let button = p.shell.find_window("ButtonSaveLoad").unwrap();
    assert!(p.shell.mgr.is_enabled(button));
    click_now(&mut p, "ButtonSaveLoad");
    assert!(p.shell.overlay_open(Overlay::SaveLoad));
    // Only the new save row, which is selected; load and delete wait for a saved game.
    assert_eq!(p.shell.list_rows("ListboxGames"), Some(1));
    let load = p.shell.find_window("ButtonLoad").unwrap();
    assert!(!p.shell.mgr.is_enabled(load));
    click_now(&mut p, "ButtonSave");
    let entry_parent = p.shell.find_window("SaveDescParent").unwrap();
    assert!(p.shell.is_shown(entry_parent), "the name is asked for");
    assert!(p.shell.set_text("EntryDesc", "My Test Save"));
    click_now(&mut p, "ButtonSaveDescConfirm");
    assert!(!p.shell.overlay_open(Overlay::SaveLoad));
    assert!(dir.join("Save").join("My Test Save.sav").is_file());
    assert!(dir.join("Save").join("My Test Save.setup").is_file());

    // The popup lists it now, after the new save row, and offers to save over it.
    click_now(&mut p, "ButtonSaveLoad");
    assert_eq!(p.shell.list_rows("ListboxGames"), Some(2));
    assert!(p
        .shell
        .list_text("ListboxGames", 1)
        .unwrap()
        .starts_with("My Test Save"));
    p.shell.select_list_row("ListboxGames", 1);
    click_now(&mut p, "ButtonSave");
    let overwrite = p.shell.find_window("OverwriteConfirmParent").unwrap();
    assert!(p.shell.is_shown(overwrite));
    click_now(&mut p, "ButtonOverwriteCancel");
    assert!(!p.shell.is_shown(overwrite));
    // Escape leaves the popup, and the quit menu is still there.
    p.input(InputEvent::KeyDown(zh_client_core::input::KEY_ESC));
    assert!(!p.shell.overlay_open(Overlay::SaveLoad));
    assert!(p.shell.overlay_open(Overlay::Quit));
    drop(p);

    // The main menu's load button lists the save, and loading it resumes the game.
    let mut p = Program::new(&retail, 800, 600).unwrap();
    p.shell.data.user_dir = dir.to_string_lossy().into_owned();
    frames(&mut p, 10);
    click(&mut p, "ButtonLoadReplay");
    click(&mut p, "ButtonLoadGame");
    assert_eq!(p.shell.top().unwrap().kind, Kind::SaveLoad);
    assert_eq!(p.shell.list_rows("ListboxGames"), Some(1));
    let label = p.shell.list_text("ListboxGames", 0).unwrap();
    assert!(label.starts_with("My Test Save"), "{label}");
    assert!(label.contains(&map), "{label}");
    // The save button is not for this screen.
    let save = p.shell.find_window("ButtonSave").unwrap();
    assert!(!p.shell.mgr.is_enabled(save));
    assert!(p.game.is_none());
    click_now(&mut p, "ButtonLoad");
    let game = p.game.as_ref().expect("the game resumed");
    assert_eq!(game.logic.session.frame(), saved_frame);
    let loaded_crc = game
        .logic
        .session
        .game_crc(CrcStrings::LengthPrefixed)
        .unwrap();
    assert_eq!(loaded_crc.after_ai, saved_crc.after_ai);
    assert_eq!(loaded_crc.after_objects, saved_crc.after_objects);
    frames(&mut p, 60);
    assert!(p.game.as_ref().unwrap().logic.session.frame() >= saved_frame + 60);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_load_screen_deletes_a_save_after_asking() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let dir = temp_user_dir("delete");
    let saves = dir.join("Save");
    std::fs::create_dir_all(&saves).unwrap();
    std::fs::write(saves.join("Old One.sav"), b"x").unwrap();
    std::fs::write(saves.join("Old One.setup"), b"x").unwrap();
    std::fs::write(saves.join("Other.sav"), b"x").unwrap();

    let mut p = Program::new(&retail, 800, 600).unwrap();
    p.shell.data.user_dir = dir.to_string_lossy().into_owned();
    frames(&mut p, 10);
    click(&mut p, "ButtonLoadReplay");
    click(&mut p, "ButtonLoadGame");
    assert_eq!(p.shell.list_rows("ListboxGames"), Some(2));
    let first = p.shell.list_text("ListboxGames", 0).unwrap();
    let name = first.trim().to_owned();
    click_now(&mut p, "ButtonDelete");
    let ask = p.shell.find_window("DeleteConfirmParent").unwrap();
    assert!(p.shell.is_shown(ask));
    click_now(&mut p, "ButtonDeleteCancel");
    assert!(!p.shell.is_shown(ask));
    assert_eq!(p.shell.list_rows("ListboxGames"), Some(2));
    click_now(&mut p, "ButtonDelete");
    click_now(&mut p, "ButtonDeleteConfirm");
    assert_eq!(p.shell.list_rows("ListboxGames"), Some(1));
    assert_eq!(list_saves_count(&saves), 1, "{name} went");
    // Back returns to the main menu.
    click_now(&mut p, "ButtonBack");
    frames(&mut p, 10);
    assert_eq!(p.shell.top().unwrap().kind, Kind::MainMenu);
    let _ = std::fs::remove_dir_all(&dir);
}

fn list_saves_count(dir: &std::path::Path) -> usize {
    zh_app::saves::list_saves(dir).len()
}

#[test]
fn the_replay_screen_lists_the_replays_and_plays_the_chosen_one() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let Ok(replay) = retail.replay_bytes(REPLAY) else {
        zh_common::retail_skip!("no replay {REPLAY}");
        return;
    };
    let dir = temp_user_dir("replay");
    std::fs::create_dir_all(dir.join("Replays")).unwrap();
    std::fs::write(dir.join("Replays").join("Test Replay.rep"), &replay).unwrap();
    std::fs::write(dir.join("Replays").join("Broken.rep"), b"not a replay").unwrap();

    let mut p = Program::new(&retail, 800, 600).unwrap();
    p.shell.data.user_dir = dir.to_string_lossy().into_owned();
    frames(&mut p, 10);
    click(&mut p, "ButtonLoadReplay");
    click(&mut p, "ButtonReplay");
    assert_eq!(p.shell.top().unwrap().kind, Kind::Replay);
    // The broken file is not listed.
    assert_eq!(p.shell.list_rows("ListboxReplayFiles"), Some(1));
    assert_eq!(
        p.shell.list_text("ListboxReplayFiles", 0).as_deref(),
        Some("Test Replay")
    );
    let entry = &p.shell.menus.replay.files[0];
    assert!(entry.map_installed, "{entry:?}");
    assert!(!entry.version.is_empty(), "{entry:?}");
    assert!(p.game.is_none());
    click_now(&mut p, "ButtonLoadReplay");
    let game = p.game.as_ref().expect("the replay plays");
    assert!(game.logic.session.replay().is_some());
    frames(&mut p, 90);
    assert!(p.game.as_ref().unwrap().logic.session.frame() >= 60);
    // The quit menu of a replay has no save and load.
    p.open_quit_menu();
    let save_load = p.shell.find_window("ButtonSaveLoad");
    assert!(save_load.map_or(true, |w| !p.shell.mgr.is_enabled(w)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_replay_screen_deletes_and_copies_through_the_message_box() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let Ok(replay) = retail.replay_bytes(REPLAY) else {
        zh_common::retail_skip!("no replay {REPLAY}");
        return;
    };
    let dir = temp_user_dir("replay_box");
    let copies = dir.join("Desktop");
    std::fs::create_dir_all(dir.join("Replays")).unwrap();
    std::fs::write(dir.join("Replays").join("Alpha.rep"), &replay).unwrap();
    std::fs::write(dir.join("Replays").join("Beta.rep"), &replay).unwrap();

    let mut p = Program::new(&retail, 800, 600).unwrap();
    p.shell.data.user_dir = dir.to_string_lossy().into_owned();
    p.shell.data.boxes.copy_dir = Some(copies.clone());
    frames(&mut p, 10);
    click(&mut p, "ButtonLoadReplay");
    click(&mut p, "ButtonReplay");
    assert_eq!(p.shell.list_rows("ListboxReplayFiles"), Some(2));
    // The buttons are enabled now.
    let del = p.shell.find_window("ButtonDeleteReplay").unwrap();
    assert!(p.shell.mgr.is_enabled(del));

    // Copy asks; No does nothing.
    click(&mut p, "ButtonCopyReplay");
    assert!(p.shell.message_box_open());
    assert!(p.shell.is_shown(p.shell.find_window("ButtonYes").unwrap()));
    assert!(p.shell.is_shown(p.shell.find_window("ButtonNo").unwrap()));
    assert!(!p.shell.is_shown(p.shell.find_window("ButtonOk").unwrap()));
    click(&mut p, "ButtonNo");
    assert!(!p.shell.message_box_open());
    assert!(!copies.join("Alpha.rep").exists());
    // Yes copies the chosen file, and the list is as it was.
    click(&mut p, "ButtonCopyReplay");
    click(&mut p, "ButtonYes");
    assert!(!p.shell.message_box_open());
    assert_eq!(std::fs::read(copies.join("Alpha.rep")).unwrap(), replay);
    assert_eq!(p.shell.list_rows("ListboxReplayFiles"), Some(2));

    // Delete asks, and Yes removes the file and the row.
    click(&mut p, "ButtonDeleteReplay");
    assert!(p.shell.message_box_open());
    click(&mut p, "ButtonNo");
    assert!(dir.join("Replays").join("Alpha.rep").exists());
    click(&mut p, "ButtonDeleteReplay");
    click(&mut p, "ButtonYes");
    assert!(!dir.join("Replays").join("Alpha.rep").exists());
    assert_eq!(p.shell.list_rows("ListboxReplayFiles"), Some(1));
    assert_eq!(
        p.shell.list_text("ListboxReplayFiles", 0).as_deref(),
        Some("Beta")
    );
    // A file deleted behind the list's back is refused with a box that says so.
    std::fs::remove_file(dir.join("Replays").join("Beta.rep")).unwrap();
    click(&mut p, "ButtonLoadReplay");
    assert!(p.shell.message_box_open());
    assert!(p.game.is_none());
    click(&mut p, "ButtonOk");
    assert!(!p.shell.message_box_open());
    assert_eq!(p.shell.list_rows("ListboxReplayFiles"), Some(0));
    let _ = std::fs::remove_dir_all(&dir);
}

fn menu_pixels(p: &mut Program, renderer: &zh_render::Renderer) -> Vec<u8> {
    p.frame(800, 600, |scene, extras| {
        renderer.render_with(scene, extras)
    })
    .unwrap()
}

#[test]
fn the_shell_map_runs_and_draws_behind_the_main_menu() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let mut p = Program::new(&retail, 800, 600).unwrap();
    p.shell.data.user_dir = temp_user_dir("shell_map").to_string_lossy().into_owned();
    frames(&mut p, 30);
    assert!(p.shell_game.is_none());
    let renderer = zh_render::Renderer::new();
    let empty = renderer.as_ref().map(|r| menu_pixels(&mut p, r));

    // The shell map starts, with no control bar, and its logic runs along with the menu.
    p.start_shell_map().expect("the shell map starts");
    let shell = p.shell_game.as_ref().expect("a shell game");
    assert!(shell.control_bar.is_none());
    let first = shell.logic.session.frame();
    frames(&mut p, 90);
    let later = p.shell_game.as_ref().unwrap().logic.session.frame();
    assert!(
        later >= first + 60,
        "the shell map's frames went {first} to {later}"
    );
    // The menus still take the input and still show.
    assert!(!p.menu_quads().is_empty());
    assert!(p.game.is_none());

    // What is drawn changes: the map shows where the background was black.
    let (Some(renderer), Some(empty)) = (renderer, empty) else {
        eprintln!("no GPU adapter: the picture is not compared");
        return;
    };
    let with_map = menu_pixels(&mut p, &renderer);
    assert_eq!(with_map.len(), empty.len());
    let changed = with_map
        .chunks(4)
        .zip(empty.chunks(4))
        .filter(|(a, b)| a != b)
        .count();
    let total = empty.len() / 4;
    assert!(
        changed * 5 > total,
        "only {changed} of {total} pixels differ from the empty background"
    );
    if let Ok(dir) = std::env::var("ZH_SHELL_FRAME_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        let file = zh_render::png::encode_rgba(800, 600, &with_map);
        std::fs::write(std::path::Path::new(&dir).join("menu_shell_map.png"), file).unwrap();
    }
}

#[test]
fn the_selected_row_of_the_load_list_is_highlighted() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let Some(renderer) = zh_render::Renderer::new() else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    let dir = temp_user_dir("highlight");
    let saves = dir.join("Save");
    std::fs::create_dir_all(&saves).unwrap();
    std::fs::write(saves.join("First.sav"), b"x").unwrap();
    std::fs::write(saves.join("Second.sav"), b"x").unwrap();
    let mut p = Program::new(&retail, 800, 600).unwrap();
    p.shell.data.user_dir = dir.to_string_lossy().into_owned();
    frames(&mut p, 10);
    click(&mut p, "ButtonLoadReplay");
    click(&mut p, "ButtonLoadGame");
    assert_eq!(p.shell.list_rows("ListboxGames"), Some(2));
    p.shell.select_list_row("ListboxGames", 0);
    frames(&mut p, 2);
    let first = menu_pixels(&mut p, &renderer);
    p.shell.select_list_row("ListboxGames", 1);
    frames(&mut p, 2);
    let second = menu_pixels(&mut p, &renderer);
    let changed = first
        .chunks(4)
        .zip(second.chunks(4))
        .filter(|(a, b)| a != b)
        .count();
    // Two bars moved by a row: at least a few hundred pixels differ.
    assert!(
        changed > 300,
        "only {changed} pixels moved with the selection"
    );
    if let Ok(out) = std::env::var("ZH_SHELL_FRAME_DIR") {
        std::fs::create_dir_all(&out).unwrap();
        let file = zh_render::png::encode_rgba(800, 600, &second);
        std::fs::write(std::path::Path::new(&out).join("load_screen.png"), file).unwrap();
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_replay_of_another_version_asks_before_it_plays() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let Ok(mut replay) = retail.replay_bytes(REPLAY) else {
        zh_common::retail_skip!("no replay {REPLAY}");
        return;
    };
    // The header's version number (1.0) followed by this recording's executable and INI CRCs.
    let needle = [0u8, 0, 1, 0, 0x22, 0x5f, 0x28, 0x24, 0xf3, 0xe3, 0xaa, 0xfe];
    let at = replay
        .windows(needle.len())
        .position(|w| w == needle)
        .expect("the header holds its version number");
    replay[at + 2] = 2;
    let dir = temp_user_dir("replay_version");
    std::fs::create_dir_all(dir.join("Replays")).unwrap();
    std::fs::write(dir.join("Replays").join("Old.rep"), &replay).unwrap();

    let mut p = Program::new(&retail, 800, 600).unwrap();
    p.shell.data.user_dir = dir.to_string_lossy().into_owned();
    frames(&mut p, 10);
    click(&mut p, "ButtonLoadReplay");
    click(&mut p, "ButtonReplay");
    assert_eq!(p.shell.list_rows("ListboxReplayFiles"), Some(1));
    assert!(!zh_app::replay_menu::replay_matches_game_version(
        p.shell.menus.replay.files[0].version_number
    ));
    // Load asks (`OlderReplayVersion`); Cancel leaves it.
    click_now(&mut p, "ButtonLoadReplay");
    frames(&mut p, 5);
    assert!(p.shell.message_box_open());
    assert!(p.game.is_none());
    assert!(p.shell.is_shown(p.shell.find_window("ButtonOk").unwrap()));
    click(&mut p, "ButtonCancel");
    assert!(!p.shell.message_box_open());
    assert!(p.game.is_none());
    // OK plays it anyway (`reallyLoadReplay`).
    click_now(&mut p, "ButtonLoadReplay");
    frames(&mut p, 5);
    click_now(&mut p, "ButtonOk");
    frames(&mut p, 5);
    assert!(p
        .game
        .as_ref()
        .is_some_and(|g| g.logic.session.replay().is_some()));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_restart_button_of_a_network_game_surrenders_after_asking() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let Ok(replay) = retail.replay_bytes(REPLAY) else {
        zh_common::retail_skip!("no replay {REPLAY}");
        return;
    };
    let setup = setup_from_replay(&retail, &replay);
    let mut p = Program::new(&retail, 800, 600).unwrap();
    p.start(setup).unwrap();
    frames(&mut p, 30);
    p.open_quit_menu();
    frames(&mut p, 10);
    // Reopened as the menu of a network game.
    click_now(&mut p, "ButtonReturn");
    frames(&mut p, 10);
    p.shell.data.quit_is_network = true;
    p.shell.data.quit_player_active = true;
    p.shell.open_overlay(Overlay::Quit);
    frames(&mut p, 40);
    let restart = p.shell.find_window("ButtonRestart").unwrap();
    assert!(p.shell.mgr.is_enabled(restart));
    // The answer No keeps the game.
    click(&mut p, "ButtonRestart");
    assert!(p.shell.message_box_open());
    click(&mut p, "ButtonNo");
    assert!(!p.shell.message_box_open() && p.shell.overlay_open(Overlay::Quit));
    // Yes closes the menu and sends the self-destruct.
    click(&mut p, "ButtonRestart");
    click_now(&mut p, "ButtonYes");
    frames(&mut p, 10);
    assert!(!p.shell.overlay_open(Overlay::Quit));
    let sent = &p.game.as_ref().unwrap().sent;
    assert!(
        sent.iter().any(|(_, c)| c.msg_type
            == zh_logic::gamelogic::message_stream::GameMessageType::MsgSelfDestruct as i32),
        "the surrender went out"
    );
}
