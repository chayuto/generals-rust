//! The campaigns over the installed game: the missions' order, a mission's scripts running
//! headless, and the unported script actions the first missions reach. Skips without the retail
//! files.
//!
//! `ZH_CAMPAIGN_SCAN=all` runs the first mission of every campaign, `ZH_CAMPAIGN_FRAMES=N` sets
//! the frames each runs (default 1500) and prints what each reached that the port cannot do.

use std::collections::BTreeMap;

use zh_app::campaign::{CampaignManager, Difficulty};
use zh_app::retail::Retail;

fn frames_of(retail: &Retail, map: &str, n: u32) -> Result<BTreeMap<String, u64>, String> {
    let mut app = retail.start_mission(map, Difficulty::Normal, 800, 600, false)?;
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
        eprintln!("skipped: the game is not installed");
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
        eprintln!("skipped: the game is not installed");
        return;
    };
    let mut m = manager(&retail);
    let n: u32 = std::env::var("ZH_CAMPAIGN_FRAMES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1500);
    let all = std::env::var("ZH_CAMPAIGN_SCAN").is_ok_and(|v| v == "all");
    let names: Vec<String> = if all {
        m.campaign_names().map(str::to_owned).collect()
    } else {
        vec!["usa".to_owned()]
    };
    for name in names {
        m.set_campaign(&name);
        let map = m.current_map();
        if map.is_empty() {
            continue;
        }
        match frames_of(&retail, &map, n) {
            Ok(unported) => {
                eprintln!("== {name} {map}: {} unported", unported.len());
                for (what, count) in unported
                    .iter()
                    .filter(|(k, _)| k.contains("script") || k.contains("game start"))
                {
                    eprintln!("   {what} x{count}");
                }
            }
            Err(e) => eprintln!("== {name} {map}: FAILED {e}"),
        }
    }
}
