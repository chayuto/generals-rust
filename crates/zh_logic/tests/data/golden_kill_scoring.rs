//! `Object::scoreTheKill` and what it gives the killer: skill points, rank levels,
//! cash bounty and experience.
//!
//! The expected numbers are worked by hand from `Object.cpp` and `Player.cpp`; there
//! is no C++ oracle here. `golden_game_crc_long` compares the same code with the
//! running engine over whole replays.

use zh_common::ini::{IniLoadType, IniReader};
use zh_common::types::{Int, Relationship, TeamId};
use zh_logic::arena::ObjectSlot;
use zh_logic::combat::damage::DamageInfo;
use zh_logic::rules::object_status_types::ObjectStatusType;
use zh_logic::rules::science::ScienceTextLookup;
use zh_logic::sim::{prelude::*, SimContext, SimWorld};

struct NoText;

impl ScienceTextLookup for NoText {
    fn fetch_label(&mut self, _label: &str) -> String {
        String::new()
    }
}

const RANKS: &str = "\
Rank 1
  SkillPointsNeeded = 0
  SciencePurchasePointsGranted = 1
End
Rank 2
  SkillPointsNeeded = 50
  SciencePurchasePointsGranted = 1
End
Rank 3
  SkillPointsNeeded = 100
  SciencePurchasePointsGranted = 3
End
";

const OBJECTS: &str = "\
Object K_Tank
  IsTrainable = Yes
  ExperienceRequired = 0 1000 2000 3000
  ExperienceValue = 60 70 80 90
  BuildCost = 1001
End
Object K_Crate
  ExperienceValue = 60 70 80 90
  SkillPointValue = 7 8 9 10
  BuildCost = 1001
End
";

fn reader(text: &str) -> IniReader<'_> {
    IniReader::new("kill.ini", text.as_bytes(), IniLoadType::Overwrite)
}

/// Players 1 and 2 are playable enemies, each with the team of its own number.
fn new_sim() -> SimContext {
    let mut sim = SimContext::new();
    sim.rules
        .load_thing_templates_from_ini(&mut reader(OBJECTS))
        .expect("objects");
    sim.rules.thing_factory.post_process_load();
    sim.rules
        .ranks
        .load_from_ini(
            &mut reader(RANKS),
            &sim.rules.science_store,
            &mut sim.rules.name_keys,
            &mut NoText,
        )
        .expect("ranks");
    sim.world = SimWorld::new();
    sim.world.frame = 1;
    for player in [1 as Int, 2] {
        sim.add_player_team(TeamId(player), player);
        sim.world
            .set_player_relation(player, 3 - player, Relationship::Enemies);
        let p = sim.world.players.player_mut(player).expect("player");
        p.playable_side = true;
        p.rank_level = 1;
        p.skill_points = 0;
        p.level_up = 50;
        p.science_purchase_points = 0;
        p.skill_points_modifier = 1.0;
    }
    sim
}

fn object(sim: &mut SimContext, name: &str, team: Int) -> ObjectSlot {
    let template = sim.rules.thing_factory.find_template_id(name).expect(name);
    sim.factory_new_object(template, TeamId(team))
}

fn kill(sim: &mut SimContext, killer: ObjectSlot, victim: ObjectSlot) {
    let id = sim.world.objects.id_of(killer).expect("killer");
    sim.notify_object_killed(victim, id, &DamageInfo::default());
}

/// Skill points, rank level, points to buy sciences, next level, cash, experience.
fn state(sim: &SimContext, killer: ObjectSlot) -> (Int, Int, Int, Int, u32, Int) {
    let p = sim.world.players.player(1).expect("player");
    let tracker = &sim
        .world
        .objects
        .get(killer)
        .expect("killer")
        .experience_tracker;
    (
        p.skill_points,
        p.rank_level,
        p.science_purchase_points,
        p.level_up,
        p.money.count_money(),
        tracker.get_current_experience(),
    )
}

#[test]
fn a_kill_pays_skill_points_bounty_and_experience() {
    let mut sim = new_sim();
    let killer = object(&mut sim, "K_Tank", 1);
    sim.world
        .players
        .player_mut(1)
        .expect("player")
        .cash_bounty_percent = 0.5;

    // Without a `SkillPointValue` the experience value counts.
    let victim = object(&mut sim, "K_Tank", 2);
    kill(&mut sim, killer, victim);
    // The bounty of 500.5 rounds up.
    assert_eq!(state(&sim, killer), (60, 2, 1, 100, 501, 60));

    // The points stop at those of the last level, which has no next one.
    let victim = object(&mut sim, "K_Tank", 2);
    kill(&mut sim, killer, victim);
    assert_eq!(state(&sim, killer), (100, 3, 4, Int::MAX, 1002, 120));
}

#[test]
fn skill_values_and_the_modifier() {
    let mut sim = new_sim();
    let killer = object(&mut sim, "K_Tank", 1);
    sim.world
        .players
        .player_mut(1)
        .expect("player")
        .skill_points_modifier = 1.5;
    let victim = object(&mut sim, "K_Crate", 2);
    kill(&mut sim, killer, victim);
    // ceil(1.5 * 7) points, but the experience value of 60.
    assert_eq!(state(&sim, killer), (11, 1, 0, 50, 0, 60));
}

#[test]
fn some_kills_pay_nothing() {
    let nothing = (0, 1, 0, 50, 0, 0);
    let mut sim = new_sim();
    let killer = object(&mut sim, "K_Tank", 1);
    sim.world
        .players
        .player_mut(1)
        .expect("player")
        .cash_bounty_percent = 0.5;

    // One's own object.
    let own = object(&mut sim, "K_Tank", 1);
    kill(&mut sim, killer, own);
    assert_eq!(state(&sim, killer), nothing);

    // One under construction.
    let unfinished = object(&mut sim, "K_Tank", 2);
    sim.world
        .objects
        .get_mut(unfinished)
        .expect("object")
        .status
        .set(ObjectStatusType::UnderConstruction.as_i32(), 1);
    kill(&mut sim, killer, unfinished);
    assert_eq!(state(&sim, killer), nothing);

    // A side nobody plays.
    sim.world
        .players
        .player_mut(2)
        .expect("player")
        .playable_side = false;
    let civilian = object(&mut sim, "K_Tank", 2);
    kill(&mut sim, killer, civilian);
    assert_eq!(state(&sim, killer), nothing);
}
