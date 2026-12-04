//! The enemies a rappeller kills inside a building it reaches (`killEnemiesInContainer`,
//! `AIStates.cpp`) count as its kills: the reference calls `scoreTheKill` on each before
//! it kills it, so its player gets the skill points and bounty and the rappeller the
//! experience. The golden scenes of `golden_s11_container_states.rs` have sides that are
//! not playable, which score nothing, so no vector holds this; the world is written below.

use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::{Int, Relationship, TeamId, TRUE};
use zh_logic::ai::ai_states::rappel::kill_enemies_in_container;
use zh_logic::arena::ObjectSlot;
use zh_logic::rules::science::ScienceTextLookup;
use zh_logic::sim::{SimApi, SimContext, SimView};

const RAPPELLERS: TeamId = TeamId(1);
const DEFENDERS: TeamId = TeamId(2);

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
  SkillPointsNeeded = 500
  SciencePurchasePointsGranted = 1
End
";

fn world() -> SimContext {
    let extent = Region3D {
        lo: Coord3D::new(0.0, 0.0, 0.0),
        hi: Coord3D::new(400.0, 400.0, 100.0),
    };
    let mut sim = SimContext::new();
    let body =
        "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 100\n    InitialHealth = 100\n  End\n";
    let ini = format!(
        "Object Ranger\n  KindOf = SELECTABLE INFANTRY CAN_RAPPEL\n  IsTrainable = Yes\n  \
         ExperienceRequired = 0 1000 2000 3000\n  ExperienceValue = 5 5 5 5\n  \
         TransportSlotCount = 1\n  Geometry = CYLINDER\n  GeometryMajorRadius = 4\n  \
         GeometryHeight = 10\n{body}End\n\
         Object Rebel\n  KindOf = SELECTABLE INFANTRY\n  ExperienceValue = 5 5 5 5\n  \
         SkillPointValue = 7 7 7 7\n  TransportSlotCount = 1\n  Geometry = CYLINDER\n  \
         GeometryMajorRadius = 4\n  GeometryHeight = 10\n{body}End\n\
         Object House\n  KindOf = STRUCTURE IMMOBILE\n  Geometry = CYLINDER\n  \
         GeometryMajorRadius = 15\n  GeometryHeight = 10\n{body}  \
         Behavior = GarrisonContain ModuleTag_Contain\n    ContainMax = 5\n    \
         AllowInsideKindOf = INFANTRY\n  End\nEnd\n"
    );
    let mut reader = IniReader::new("object.ini", ini.as_bytes(), IniLoadType::Overwrite);
    sim.rules
        .load_thing_templates_from_ini(&mut reader)
        .expect("templates");
    sim.rules.thing_factory.post_process_load();
    let mut ranks = IniReader::new("rank.ini", RANKS.as_bytes(), IniLoadType::Overwrite);
    sim.rules
        .ranks
        .load_from_ini(
            &mut ranks,
            &sim.rules.science_store,
            &mut sim.rules.name_keys,
            &mut NoText,
        )
        .expect("ranks");
    sim.rules.global_data.partition_cell_size = 20.0;
    for (player, team) in [(1 as Int, RAPPELLERS), (2, DEFENDERS)] {
        sim.add_player_team(team, player);
        sim.world.set_team_human(team, TRUE);
        let p = sim.world.players.player_mut(player).expect("player");
        p.playable_side = true;
        p.rank_level = 1;
        p.skill_points = 0;
        p.level_up = 500;
        p.skill_points_modifier = 1.0;
    }
    for pair in [(1, 2), (2, 1)] {
        sim.world
            .set_player_relation(pair.0, pair.1, Relationship::Enemies);
    }
    sim.init_partition(20.0, extent);
    sim.new_pathfind_map(&extent, 12.0);
    sim
}

fn spawn(sim: &mut SimContext, name: &str, team: TeamId, x: f32) -> ObjectSlot {
    let template = sim
        .rules
        .thing_factory
        .find_template_id(name)
        .expect("template");
    let slot = sim.spawn_object(template, team, Coord3D::default(), 0.0);
    sim.set_object_position(slot, &Coord3D::new(x, 200.0, 0.0));
    slot
}

fn skill_points(sim: &SimContext, player: Int) -> Int {
    sim.world
        .players
        .player(player)
        .expect("player")
        .skill_points
}

fn experience(sim: &SimContext, slot: ObjectSlot) -> Int {
    sim.world
        .objects
        .get(slot)
        .expect("object")
        .experience_tracker
        .get_current_experience()
}

#[test]
fn a_rappeller_is_credited_with_the_enemies_it_kills_inside() {
    let mut sim = world();
    let house = spawn(&mut sim, "House", DEFENDERS, 200.0);
    let inside: Vec<ObjectSlot> = (0..3)
        .map(|i| {
            let rebel = spawn(&mut sim, "Rebel", DEFENDERS, 180.0 + 5.0 * i as f32);
            sim.contain_add(house, rebel);
            rebel
        })
        .collect();
    let ranger = spawn(&mut sim, "Ranger", RAPPELLERS, 100.0);

    let killed = kill_enemies_in_container(&mut sim, ranger, house);

    // Two at most are killed; each pays the skill points of the victim's value and
    // the experience of its own.
    assert_eq!(killed, 2);
    assert_eq!(skill_points(&sim, 1), 14);
    assert_eq!(experience(&sim, ranger), 10);
    let dead = inside
        .iter()
        .filter(|&&r| sim.object(r).is_none_or(|o| o.is_effectively_dead() != 0))
        .count();
    assert_eq!(dead, 2);
    assert_eq!(skill_points(&sim, 2), 0, "the victims' side scores nothing");
}

#[test]
fn friends_inside_are_not_killed_or_scored() {
    let mut sim = world();
    let house = spawn(&mut sim, "House", RAPPELLERS, 200.0);
    let friend = spawn(&mut sim, "Rebel", RAPPELLERS, 190.0);
    sim.contain_add(house, friend);
    let ranger = spawn(&mut sim, "Ranger", RAPPELLERS, 100.0);

    assert_eq!(kill_enemies_in_container(&mut sim, ranger, house), 0);
    assert_eq!(skill_points(&sim, 1), 0);
    assert_eq!(experience(&sim, ranger), 0);
}
