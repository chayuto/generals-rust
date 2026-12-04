//! No object of a skirmish or of a mission's opening is left without the model its template
//! names: a model that is named and does not load is an asset the port fails to read (the
//! reference draws nothing then). Objects with no model to draw at all (`W3DDefaultDraw`, the
//! map's ambient sound markers) are not drawn, and are not placeholders either. Skips without the
//! retail files. `ZH_UNMODELLED_FRAMES=N` sets the frames each game runs.

use std::collections::BTreeMap;

use zh_app::app::Logic;
use zh_app::campaign::{CampaignManager, Difficulty};
use zh_app::program::Program;
use zh_app::render::unmodelled_objects;
use zh_app::retail::Retail;
use zh_app::skirmish::{AiLevel, SkirmishSetup, SlotSetup};
use zh_app::App;

fn frames(default: u32) -> u32 {
    std::env::var("ZH_UNMODELLED_FRAMES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn four_player(retail: &Retail, map: &str) -> SkirmishSetup {
    let slot = |template: i32, n: i32| SlotSetup {
        player_template: template,
        color: n,
        start_pos: n,
        team: -1,
    };
    SkirmishSetup {
        map: map.into(),
        seed: 7,
        starting_cash: 10_000,
        human: slot(retail.default_human_template(), 0),
        ais: (0..3)
            .map(|i| (slot(2 + i, 1 + i), AiLevel::Hard))
            .collect(),
    }
}

fn tally<L: Logic>(app: &mut App<L>, into: &mut BTreeMap<String, u32>) {
    for (_, name) in unmodelled_objects(app) {
        *into.entry(name).or_insert(0) += 1;
    }
}

#[test]
fn every_object_of_a_four_player_skirmish_has_the_model_it_names() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let mut missing = BTreeMap::new();
    for map in ["tournament desert", "tournament island"] {
        let mut app = retail
            .start_skirmish(&four_player(&retail, map), 640, 360, true)
            .unwrap();
        for _ in 0..3 {
            app.run_logic_frames(frames(1500) / 3, 1.0 / 30.0, 1_000_000)
                .unwrap();
            tally(&mut app, &mut missing);
        }
    }
    assert!(missing.is_empty(), "models that did not load: {missing:?}");
}

#[test]
fn every_object_of_a_missions_opening_has_the_model_it_names() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let loader = retail.loader();
    let manager = CampaignManager::new(&loader.stores.client.campaigns);
    let names: Vec<String> = manager.campaign_names().map(str::to_owned).collect();
    let firsts: Vec<(String, String)> = names
        .into_iter()
        .filter_map(|name| {
            let mut m = CampaignManager::new(&loader.stores.client.campaigns);
            m.set_campaign(&name);
            m.mission_order().into_iter().next().map(|x| (name, x))
        })
        .collect();
    drop(loader);
    let mut missing = BTreeMap::new();
    for (campaign, mission) in &firsts {
        let mut p = Program::new(&retail, 640, 360).unwrap();
        let user =
            std::env::temp_dir().join(format!("zh_unmodelled_{}_{campaign}", std::process::id()));
        std::fs::create_dir_all(&user).unwrap();
        p.shell.data.user_dir = user.to_string_lossy().into_owned();
        for _ in 0..5 {
            p.tick(1.0 / 30.0).unwrap();
        }
        assert!(p.start_campaign_mission(campaign, mission, Difficulty::Normal));
        for _ in 0..60 {
            p.tick(1.0 / 30.0).unwrap();
        }
        p.skip_briefing();
        for i in 0..frames(600) {
            if p.game.is_none() {
                break;
            }
            p.tick(1.0 / 30.0).unwrap();
            if i % 100 == 99 {
                if let Some(g) = p.game.as_mut() {
                    let mut here = BTreeMap::new();
                    tally(g, &mut here);
                    for (k, n) in here {
                        missing.insert(format!("{campaign}/{mission}: {k}"), n);
                    }
                }
            }
        }
        std::fs::remove_dir_all(&user).ok();
    }
    assert!(missing.is_empty(), "models that did not load: {missing:?}");
}
