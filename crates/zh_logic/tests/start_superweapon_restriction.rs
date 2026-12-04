//! A new game copies the superweapon restriction of its options into the world
//! (`GameLogic::startNewGame`), where the build limit and the save read it.
//! Needs the installed game; skipped without it.

use std::path::PathBuf;

use zh_common::io::file::OsDiskFileHost;
use zh_logic::gamelogic::game_engine::{mount_game_archives, GameDataLoader};
use zh_logic::gamelogic::game_logic::start_new_game;

#[allow(dead_code)]
#[path = "game_start_support/mod.rs"]
mod support;

use support::{replay_parms, retail_dirs};

#[test]
fn a_new_game_takes_the_superweapon_restriction_of_its_options() {
    let Some((game_dir, user_dir)) = retail_dirs() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let fs = mount_game_archives(&OsDiskFileHost, &game_dir);
    let mut loader = GameDataLoader::new();
    loader.load_startup(&fs);
    let replay = PathBuf::from(&user_dir).join("Replays/macos_2p_vanilla_map.rep");
    let Some(mut parms) = replay_parms(&fs, &loader, &replay, &game_dir, &user_dir) else {
        zh_common::retail_skip!("the replay is not there");
        return;
    };
    let options = parms.game.as_mut().expect("game options");
    options.superweapon_restriction = 1;
    let start = start_new_game(loader, parms).expect("start");
    assert_eq!(start.sim.world.superweapon_restriction, 1);
}
