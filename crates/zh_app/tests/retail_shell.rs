//! The shell over the installed game, driven by scripted clicks, offscreen: the main menu, its
//! single player panel, the skirmish game options (the slot list, the map list, the AI level),
//! Start, a game with the chosen players, the quit menu, the score screen and back. Skips without
//! the retail files.
//!
//! Set `ZH_SHELL_FRAME_DIR` to a directory outside the repository to also write a picture of the
//! menu and of the skirmish options (they show retail art: never commit them).

use zh_app::input_chain::InputEvent;
use zh_app::options::Options;
use zh_app::program::Program;
use zh_app::retail::Retail;
use zh_app::shell_menus::{Kind, Overlay, ShellEvent};
use zh_app::skirmish::AiLevel;
use zh_client_core::input::KEY_ESC;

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
    let (x, y) = p.shell.centre_of(w);
    p.input(InputEvent::MouseMove { x, y });
    p.input(InputEvent::LeftDown { x, y });
    p.input(InputEvent::LeftUp { x, y });
    frames(p, 40);
}

fn picture(p: &mut Program, what: &str) {
    let Ok(dir) = std::env::var("ZH_SHELL_FRAME_DIR") else {
        return;
    };
    let Some(renderer) = zh_render::Renderer::new() else {
        return;
    };
    let (w, h) = (800u32, 600u32);
    let pixels = p
        .frame(w, h, |scene, extras| renderer.render_with(scene, extras))
        .unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    let file = zh_render::png::encode_rgba(w, h, &pixels);
    std::fs::write(std::path::Path::new(&dir).join(format!("{what}.png")), file).unwrap();
}

#[test]
fn the_menus_lead_to_a_skirmish_with_the_chosen_slots_and_back() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let mut p = Program::new(&retail, 800, 600).unwrap();
    frames(&mut p, 10);

    // The main menu is the one screen, with the single player button shown.
    assert_eq!(p.shell.stack_files(), [zh_app::shell::MAIN_MENU]);
    assert_eq!(p.shell.top().unwrap().kind, Kind::MainMenu);
    let single = p.shell.find_window("ButtonSinglePlayer").unwrap();
    assert!(p.shell.is_shown(single));
    assert!(!p.menu_quads().is_empty(), "the main menu draws something");
    picture(&mut p, "main_menu");

    // Single player opens its panel (the main panel goes away), and skirmish is in it.
    click(&mut p, "ButtonSinglePlayer");
    let skirmish = p.shell.find_window("ButtonSkirmish").unwrap();
    assert!(p.shell.is_shown(skirmish));
    assert!(!p.shell.is_shown(p.shell.find_window("ButtonExit").unwrap()));
    // Back returns to the main panel.
    click(&mut p, "ButtonSingleBack");
    assert!(p.shell.is_shown(p.shell.find_window("ButtonExit").unwrap()));
    click(&mut p, "ButtonSinglePlayer");

    // Skirmish pushes the options screen.
    click(&mut p, "ButtonSkirmish");
    frames(&mut p, 10);
    assert_eq!(p.shell.top().unwrap().kind, Kind::Skirmish);
    assert_eq!(p.shell.screen_count(), 2);
    let maps = p.shell.menus.skirmish.map.clone();
    assert!(!maps.is_empty(), "a map is chosen");
    assert!(p.shell.data.maps.iter().any(|m| m.is_multiplayer));
    picture(&mut p, "skirmish_options");

    // The map list: pick another map with at least 4 start spots.
    click(&mut p, "ButtonSelectMap");
    assert!(p.shell.overlay_open(Overlay::MapSelect));
    let listed = p.shell.menus.map_select.listed.clone();
    assert!(listed.len() >= 3, "the map list has the retail maps");
    let rows = p.shell.list_rows("ListboxMap").unwrap();
    assert_eq!(rows as usize, listed.len());
    let want = p
        .shell
        .data
        .maps
        .iter()
        .find(|m| m.is_multiplayer && m.num_players >= 4 && m.name != maps)
        .expect("a four player map")
        .clone();
    let at = listed.iter().position(|n| *n == want.name).unwrap();
    p.shell.select_list_row("ListboxMap", at as i32);
    click(&mut p, "ButtonOK");
    assert!(!p.shell.overlay_open(Overlay::MapSelect));
    assert_eq!(p.shell.menus.skirmish.map, want.name);
    assert_eq!(p.shell.menus.skirmish.map_players, Some(want.num_players));

    // The slot list: slot 1 a hard AI, slot 2 a medium AI; a colour clash is refused.
    p.shell.select_combo("ComboBoxPlayer1", 4);
    p.shell.select_combo("ComboBoxPlayer2", 3);
    let rows = p.shell.menus.skirmish.slots.rows;
    assert_eq!(rows[1].kind, zh_app::slots::SlotKind::Ai(AiLevel::Hard));
    assert_eq!(rows[2].kind, zh_app::slots::SlotKind::Ai(AiLevel::Medium));
    let human_color = rows[0].color;
    // Row 0 of the colour combo is random, so colour c is row c + 1.
    p.shell.select_combo("ComboBoxColor1", human_color + 1);
    assert_ne!(
        p.shell.menus.skirmish.slots.rows[1].color, human_color,
        "a colour another slot has is refused"
    );
    // Start spot 0 for the human, then the same for slot 1 is refused.
    assert!(p.shell.menus.skirmish.slots.set_start_pos(0, 0));
    assert!(!p.shell.menus.skirmish.slots.set_start_pos(1, 0));
    // Starting money: the second choice.
    let cash = p.shell.data.money[1.min(p.shell.data.money.len() - 1)];
    p.shell.select_combo(
        "ComboBoxStartingCash",
        1.min(p.shell.data.money.len() as i32 - 1),
    );
    assert_eq!(p.shell.menus.skirmish.starting_cash, cash);

    // Start: the game begins with the chosen slots.
    click(&mut p, "ButtonStart");
    assert!(
        matches!(p.seen.last(), Some(ShellEvent::StartSkirmish(_))),
        "events: {:?}, error {:?}",
        p.seen,
        p.shell.menus.skirmish.error
    );
    let game = p.game.as_ref().expect("the game started");
    use zh_app::app::Logic;
    let sim = game.logic.sim().unwrap();
    assert_eq!(sim.world.players.player_count() >= 4, true);
    let setup = p.setup.clone().unwrap();
    assert_eq!(setup.map, want.name);
    assert_eq!(setup.ais.len(), 2);
    assert_eq!(setup.ais[0].1, AiLevel::Hard);
    assert_eq!(setup.ais[1].1, AiLevel::Medium);
    assert_eq!(setup.starting_cash, cash);
    assert!(!p.shell.is_active, "the shell is hidden in a game");
    assert_eq!(p.shell.screen_count(), 2, "and keeps its stack");
    frames(&mut p, 40);
    assert!(p.game.as_ref().unwrap().logic.frame() > 0, "the game runs");

    // Escape opens the quit menu and the game waits; Return resumes it.
    p.input(InputEvent::KeyDown(KEY_ESC));
    assert!(p.shell.overlay_open(Overlay::Quit));
    assert!(p.paused);
    let held = p.game.as_ref().unwrap().logic.frame();
    frames(&mut p, 10);
    assert_eq!(p.game.as_ref().unwrap().logic.frame(), held);
    picture(&mut p, "quit_menu");
    click(&mut p, "ButtonReturn");
    assert!(!p.shell.overlay_open(Overlay::Quit));
    assert!(!p.paused);
    frames(&mut p, 10);
    assert!(p.game.as_ref().unwrap().logic.frame() > held);

    // Exit from the quit menu ends the game and shows the score screen.
    p.input(InputEvent::KeyDown(KEY_ESC));
    frames(&mut p, 40);
    click(&mut p, "ButtonExit");
    // The quit menu asks first; No keeps the game, Yes ends it.
    assert!(p.shell.message_box_open());
    assert!(p.game.is_some());
    click(&mut p, "ButtonNo");
    assert!(!p.shell.message_box_open());
    assert!(p.game.is_some());
    click(&mut p, "ButtonExit");
    click(&mut p, "ButtonYes");
    assert!(p.game.is_none());
    frames(&mut p, 10);
    assert_eq!(p.shell.top().unwrap().kind, Kind::Score);
    assert!(p.shell.data.score.len() >= 3, "a row a player");
    picture(&mut p, "score_screen");
    click(&mut p, "ButtonOk");
    frames(&mut p, 10);
    assert_eq!(p.shell.top().unwrap().kind, Kind::Skirmish);

    // Back out to the main menu, and exit quits the application.
    click(&mut p, "ButtonBack");
    frames(&mut p, 10);
    assert_eq!(p.shell.top().unwrap().kind, Kind::MainMenu);
    click(&mut p, "ButtonExit");
    assert!(p.quit);
}

#[test]
fn the_options_menu_edits_and_saves_the_options_file() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    // The options go to a scratch user directory, not the player's.
    let dir = std::env::temp_dir().join(format!("zh_shell_options_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut p = Program::new(&retail, 800, 600).unwrap();
    p.shell.data.user_dir = dir.to_str().unwrap().to_owned();
    p.shell.data.options = Options::default();
    frames(&mut p, 10);
    click(&mut p, "ButtonOptions");
    assert!(p.shell.overlay_open(Overlay::Options));
    // Two sliders and the alternate mouse check.
    let slider = p.shell.find_window("SliderScrollSpeed").unwrap();
    assert_eq!(p.shell.mgr.slider_position(slider), 50);
    p.shell.select_combo("ComboBoxResolution", 1);
    click(&mut p, "CheckAlternateMouse");
    click(&mut p, "ButtonAccept");
    assert!(!p.shell.overlay_open(Overlay::Options));
    let saved = Options::load(dir.to_str().unwrap());
    assert!(saved.alternate_mouse, "the check box was clicked");
    assert_eq!(saved.resolution, zh_app::options::RESOLUTIONS[1]);
    assert_eq!(p.requested_size, Some(zh_app::options::RESOLUTIONS[1]));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_shell_window_shows_its_tooltip_after_the_mouse_rests_on_it() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let mut p = Program::new(&retail, 800, 600).unwrap();
    frames(&mut p, 10);
    click(&mut p, "ButtonSinglePlayer");
    click(&mut p, "ButtonSkirmish");
    frames(&mut p, 60);
    // The windows with a tooltip the string table knows: rest the mouse on each in turn, and one
    // that is not covered shows it.
    let candidates: Vec<_> = {
        let mgr = &p.shell.mgr;
        let mut stack: Vec<_> = mgr.top_level().to_vec();
        let mut found = Vec::new();
        while let Some(id) = stack.pop() {
            let w = mgr.window(id);
            stack.extend(w.children.iter().copied());
            if !w.has_status(zh_client_core::window::WIN_STATUS_HIDDEN)
                && !w.tooltip_label.is_empty()
                && w.size.0 > 4
                && p.shell
                    .text
                    .as_ref()
                    .is_some_and(|t| t.text.get(&w.tooltip_label).is_some())
            {
                found.push(id);
            }
        }
        found
    };
    if candidates.is_empty() {
        eprintln!("skipped: no shown window has a known tooltip");
        return;
    }
    let mut shown = None;
    for id in candidates {
        let (x, y) = p.shell.centre_of(id);
        p.input(InputEvent::MouseMove { x, y });
        frames(&mut p, 90);
        shown = p.shell.tooltip_shown();
        if shown.is_some() {
            break;
        }
    }
    assert!(
        shown.is_some_and(|t| !t.is_empty()),
        "a tooltip shows after the delay"
    );
}
