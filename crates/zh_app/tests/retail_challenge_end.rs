//! A Generals Challenge mission ends on the win and loss page of the score screen: the defeated
//! general's portrait, a header and his remarks in place of the statistics after a victory, the
//! victorious general's after a defeat (`ScoreScreen.cpp` `displayChallengeWinLoss`). Skips without
//! the retail files or a GPU. `ZH_END_OUT=DIR` keeps a PNG of each page.

use zh_app::campaign::{CampaignManager, Difficulty};
use zh_app::program::Program;
use zh_app::retail::Retail;
use zh_app::shell_menus::Kind;
use zh_render::Renderer;

const DT: f32 = 1.0 / 30.0;
const SIZE: (u32, u32) = (800, 600);

fn shown(p: &Program, name: &str) -> bool {
    p.shell
        .find_window(name)
        .is_some_and(|w| p.shell.is_shown(w))
}

#[test]
fn a_challenge_mission_ends_on_the_generals_portrait_page() {
    let Ok(mut retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let Some(renderer) = Renderer::new() else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    // Sound on a null output: the menu sound counts what it was asked to play.
    retail.audio.enabled = true;
    retail.audio.null_output = true;
    let loader = retail.loader();
    let manager = CampaignManager::new(&loader.stores.client.campaigns);
    let campaign = manager
        .campaign_names()
        .find(|n| n.to_ascii_uppercase().starts_with("CHALLENGE"))
        .map(str::to_owned);
    let Some(campaign) = campaign else {
        zh_common::retail_skip!("no challenge campaign");
        return;
    };
    let mut m = CampaignManager::new(&loader.stores.client.campaigns);
    m.set_campaign(&campaign);
    let mission = m.mission_order().remove(0);
    drop(loader);
    let user = std::env::temp_dir().join(format!("zh_end_challenge_{}", std::process::id()));
    std::fs::create_dir_all(&user).unwrap();
    let mut played: Vec<String> = Vec::new();
    for victorious in [true, false] {
        let renderer = if victorious {
            &renderer
        } else {
            // A renderer keeps its textures by id, and a new game numbers them anew.
            &Renderer::new().unwrap()
        };
        let mut p = Program::new(&retail, SIZE.0 as i32, SIZE.1 as i32).unwrap();
        p.draw_game = true;
        p.shell.data.user_dir = user.to_string_lossy().into_owned();
        for _ in 0..5 {
            p.tick(DT).unwrap();
        }
        assert!(p.start_campaign_mission(&campaign, &mission, Difficulty::Normal));
        for _ in 0..90 {
            p.tick(DT).unwrap();
        }
        assert!(p.game.is_some(), "a challenge mission starts at once");
        p.force_script_victory(victorious);
        let mut waited = 0;
        while p.game.is_some() && waited < 600 {
            p.tick(DT).unwrap();
            waited += 1;
        }
        for _ in 0..5 {
            p.tick(DT).unwrap();
        }
        assert!(p.shell.top().is_some_and(|s| s.kind == Kind::Score));
        assert!(shown(&p, "BigPortrait"), "the general's portrait is up");
        assert!(shown(&p, "GeneralRemarks"));
        assert!(!shown(&p, "GadgetParent"), "the statistics give way");
        // The chat and the academy's advice are gone (`finishSinglePlayerInit`); OK stays.
        for hidden in [
            "TextEntryChat",
            "ButtonEmote",
            "ChatBoxBorder",
            "ListboxChatWindowScoreScreen",
            "ListboxWarschoolAdvice",
            "StaticTextWarSchool",
        ] {
            assert!(!shown(&p, hidden), "{hidden} is hidden");
        }
        assert!(shown(&p, "ButtonOk"), "OK is shown");
        // The general's win sound after a win, his loss sound after a loss
        // (`general->getWinSound()` / `getLossSound()`).
        let sounds: Vec<&String> = p
            .seen
            .iter()
            .filter_map(|e| match e {
                zh_app::shell_menus::ShellEvent::PlaySound(n) => Some(n),
                _ => None,
            })
            .collect();
        assert_eq!(sounds.len(), 1, "one sound: {sounds:?}");
        played.push(sounds[0].clone());
        let menu = p.menu_sound.as_ref().expect("the menu sound opened");
        assert_eq!(menu.manager.stats.requested, 1, "{:?}", menu.manager.stats);
        if let Ok(dir) = std::env::var("ZH_END_OUT") {
            let page = p
                .frame(SIZE.0, SIZE.1, |scene, extras| {
                    renderer.render_with(scene, extras)
                })
                .unwrap();
            std::fs::create_dir_all(&dir).ok();
            let name = if victorious {
                "challenge_win"
            } else {
                "challenge_loss"
            };
            let file = zh_render::png::encode_rgba(SIZE.0, SIZE.1, &page);
            std::fs::write(format!("{dir}/{name}.png"), file).ok();
        }
    }
    std::fs::remove_dir_all(&user).ok();
    // The win sound and the loss sound are the general's two different ones.
    assert!(
        !played[0].is_empty() && !played[1].is_empty() && played[0] != played[1],
        "{played:?}"
    );
}
