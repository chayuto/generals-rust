//! A skirmish decided by the real victory conditions, with no script action forced: the logic's
//! `VictoryConditions` (`VICTORY_NOBUILDINGS`: a player with no structure that counts for victory
//! is defeated) decide, the multiplayer scripts of `MultiplayerScripts.scb` raise the `VICTORY` or
//! `DEFEAT`, the end window comes up, the end game timer exits the game and the score screen
//! follows. Skips without the retail files or a GPU. `ZH_END_OUT=DIR` keeps a PNG of each window.
//!
//! The game itself is the real one (a hard computer player, 2 players on the map of the corpus
//! replay `macos_2p_vanilla_map.rep`), but a natural game takes far longer than a test should, so
//! the losing side's structures are taken down through the logic's damage path
//! (`SimContext::attempt_damage_on`, unresistable damage, as a superweapon would) after the
//! start-up: the conditions, the scripts, the windows and the score screen are the game's.

use zh_app::app::Logic;
use zh_app::end_window_ui::EndWindow;
use zh_app::program::Program;
use zh_app::retail::Retail;
use zh_app::shell_menus::Kind;
use zh_app::skirmish::{AiLevel, SkirmishSetup, SlotSetup};
use zh_common::io::recorder::ReplayReader;
use zh_common::types::ObjectId;
use zh_logic::combat::damage::DamageInfo;
use zh_logic::gamelogic::game_logic::ReplayGameRules;
use zh_logic::gamelogic::global_data::PlayerType;
use zh_logic::rules::combat_types::DamageType;
use zh_logic::rules::kind_of::KindOfType;
use zh_logic::sim::SimContext;
use zh_render::Renderer;

const DT: f32 = 1.0 / 30.0;
const SIZE: (u32, u32) = (800, 600);
const REPLAY: &str = "macos_2p_vanilla_map.rep";

fn setup(retail: &Retail) -> Option<SkirmishSetup> {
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
        seed: 4242,
        starting_cash: 10_000,
        human: pick(0)?,
        ais: vec![(pick(1)?, AiLevel::Hard)],
    })
}

/// The live structures of `player` (every object with `everything`), by slot.
fn structures(sim: &SimContext, player: i32, everything: bool) -> Vec<zh_logic::arena::ObjectSlot> {
    let w = &sim.world;
    let mut out = Vec::new();
    for raw in 1..w.next_object_id {
        let Some(slot) = w.objects.slot_by_id(ObjectId(raw)) else {
            continue;
        };
        let Some(rec) = w.objects.get(slot) else {
            continue;
        };
        let Some(owner) = sim.player_of_team(rec.team_id) else {
            continue;
        };
        let template = rec.thing.get_template(&sim.rules.thing_factory);
        if owner.index == player
            && rec.is_effectively_dead() == 0
            && (everything || template.is_kind_of(KindOfType::Structure) != 0)
        {
            out.push(slot);
        }
    }
    out
}

/// Takes every structure of `player` down with unresistable damage; the count it hit.
fn raze(sim: &mut SimContext, player: i32, everything: bool) -> usize {
    let targets = structures(sim, player, everything);
    let n = targets.len();
    for slot in targets {
        let mut d = DamageInfo::default();
        d.input.damage_type = DamageType::Unresistable;
        d.input.amount = 1.0e6;
        sim.attempt_damage_on(slot, &mut d);
    }
    n
}

fn picture(p: &mut Program, renderer: &Renderer) -> Vec<u8> {
    p.frame(SIZE.0, SIZE.1, |scene, extras| {
        renderer.render_with(scene, extras)
    })
    .unwrap()
}

/// Plays the game, razes the structures of the human (`lose`) or of the computer player, and
/// follows what the conditions, the scripts and the program do. Returns the end window seen.
fn play(retail: &Retail, renderer: &Renderer, lose: bool) -> Option<EndWindow> {
    let setup = setup(retail)?;
    let mut p = Program::new(retail, SIZE.0 as i32, SIZE.1 as i32).unwrap();
    p.draw_game = true;
    let user = std::env::temp_dir().join(format!("zh_end_skirmish_{}", std::process::id()));
    std::fs::create_dir_all(&user).unwrap();
    p.shell.data.user_dir = user.to_string_lossy().into_owned();
    for _ in 0..5 {
        p.tick(DT).unwrap();
    }
    p.start(setup).unwrap();
    // Let the game start up: the starting units and the computer player's first orders.
    for _ in 0..150 {
        p.tick(DT).unwrap();
    }
    let game = p.game.as_mut().expect("the skirmish runs");
    let local = game.local_player;
    // The other player: the one besides the neutral one and the human with a structure.
    let sim = game.logic.sim().unwrap();
    let rival = (1..sim.world.players.player_count())
        .find(|&i| {
            i != local
                && sim.world.players.player(i).is_some_and(|pl| {
                    pl.player_type == PlayerType::Computer
                        && !pl.side.is_empty()
                        && !pl.side.eq_ignore_ascii_case("Civilian")
                })
                && !structures(sim, i, false).is_empty()
        })
        .expect("the computer player has structures");
    {
        let vc = &sim.world.victory_conditions;
        assert!(!vc.is_local_defeat() && !vc.is_local_allied_victory());
    }
    let loser = if lose { local } else { rival };
    // A destroyed GLA command centre leaves a hole, which is a structure that counts too, and a
    // computer player's builders raise new ones: raze until none is left (all of the computer
    // player's objects, so that nothing builds again).
    let mut rounds = 0;
    while raze(
        &mut p
            .game
            .as_mut()
            .expect("the skirmish runs")
            .logic
            .session
            .state
            .sim,
        loser,
        !lose,
    ) > 0
    {
        rounds += 1;
        assert!(rounds < 10, "the structures keep coming back");
        for _ in 0..5 {
            p.tick(DT).unwrap();
        }
    }
    assert!(rounds >= 1, "the loser had structures");

    // The conditions decide on their own; the scripts take it from there.
    let mut decided = false;
    let mut window = None;
    let mut score_at = None;
    for n in 0..900 {
        p.tick(DT).unwrap();
        if let Some(g) = p.game.as_ref() {
            let vc = &g.logic.sim().unwrap().world.victory_conditions;
            decided |= if lose {
                vc.is_local_defeat()
            } else {
                vc.is_local_allied_victory()
            };
            if window.is_none() {
                window = g.control_bar.as_ref().and_then(|b| b.end_window());
                if window.is_some() {
                    let png = picture(&mut p, renderer);
                    if let Ok(dir) = std::env::var("ZH_END_OUT") {
                        std::fs::create_dir_all(&dir).ok();
                        let file = zh_render::png::encode_rgba(SIZE.0, SIZE.1, &png);
                        let name = if lose {
                            "skirmish_defeat"
                        } else {
                            "skirmish_victory"
                        };
                        std::fs::write(format!("{dir}/{name}.png"), file).ok();
                    }
                }
            }
        }
        if p.game.is_none() {
            score_at = Some(n);
            break;
        }
    }
    eprintln!("lose {lose}: decided {decided}, window {window:?}, score screen at {score_at:?}");
    assert!(decided, "the victory conditions decided the game");
    assert!(score_at.is_some(), "the game ended on its own");
    for _ in 0..5 {
        p.tick(DT).unwrap();
    }
    assert!(
        p.shell.top().is_some_and(|s| s.kind == Kind::Score),
        "the score screen follows"
    );
    std::fs::remove_dir_all(&user).ok();
    window
}

#[test]
fn a_skirmish_ends_through_the_victory_conditions_with_its_window_and_the_score_screen() {
    let Ok(retail) = Retail::open() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let Some(renderer) = Renderer::new() else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    if setup(&retail).is_none() {
        zh_common::retail_skip!("no replay {REPLAY}");
        return;
    }
    let defeat = play(&retail, &renderer, true);
    assert_eq!(
        defeat,
        Some(EndWindow::Defeat),
        "the defeat window of the scripts"
    );
    // A new game numbers the renderer's textures anew.
    let renderer = Renderer::new().unwrap();
    let victory = play(&retail, &renderer, false);
    assert_eq!(
        victory,
        Some(EndWindow::Victory),
        "the victory window of the scripts"
    );
}
