//! The announcer's lines of the superweapons and of a rank gained, as the client reads them
//! from `SimWorld::radar_feedback` (`TheEva->setShouldPlay`, vendor/GeneralsX
//! `SpecialPowerModule.cpp:575-660`, `Player.cpp:1669-1714` and `:2778`). Each is said for the
//! local player's own power, an ally's (neutral counts as one) and an enemy's.

use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::{Int, Relationship, TeamId, FALSE};
use zh_logic::arena::{FacetMask, ModuleSlot, ObjectSlot};
use zh_logic::rules::science::ScienceTextLookup;
use zh_logic::sim::{RadarFeedback, SimApi, SimContext, SimView};

const MINE: TeamId = TeamId(2);
const ALLY: TeamId = TeamId(3);
const ENEMY: TeamId = TeamId(4);

struct NoText;

impl ScienceTextLookup for NoText {
    fn fetch_label(&mut self, _label: &str) -> String {
        String::new()
    }
}

/// Template name, power enum, and the three lines of a launch and of a detection.
const POWERS: [(&str, &str, &str); 7] = [
    ("Cannon", "SPECIAL_PARTICLE_UPLINK_CANNON", "PARTICLECANNON"),
    (
        "CannonSupw",
        "SUPW_SPECIAL_PARTICLE_UPLINK_CANNON",
        "PARTICLECANNON",
    ),
    ("Nuke", "SPECIAL_NEUTRON_MISSILE", "NUKE"),
    ("NukeNuke", "NUKE_SPECIAL_NEUTRON_MISSILE", "NUKE"),
    ("Scud", "SPECIAL_SCUD_STORM", "SCUDSTORM"),
    ("Gps", "SPECIAL_GPS_SCRAMBLER", "GPS_SCRAMBLER"),
    ("Sneak", "SPECIAL_SNEAK_ATTACK", "SNEAK_ATTACK"),
];

const RANKS: &str = "\
Rank 1
  SkillPointsNeeded = 0
  SciencePurchasePointsGranted = 1
End
Rank 2
  SkillPointsNeeded = 100
  SciencePurchasePointsGranted = 1
End
Rank 3
  SkillPointsNeeded = 300
  SciencePurchasePointsGranted = 1
End
";

fn world() -> SimContext {
    let mut ini = String::new();
    for (name, enum_name, _) in POWERS {
        ini += &format!("SpecialPower P_{name}\n  Enum = {enum_name}\nEnd\n");
    }
    let mut objects = String::from("Object Plain\n  KindOf = STRUCTURE\nEnd\n");
    for (name, _, _) in POWERS {
        objects += &format!(
            "Object B_{name}\n  KindOf = STRUCTURE\n  Behavior = CashBountyPower Tag_{name}\n    \
             SpecialPowerTemplate = P_{name}\n  End\nEnd\n"
        );
    }
    let mut sim = SimContext::new();
    sim.rules
        .special_power_store
        .load_from_ini(
            &mut IniReader::new("sp.ini", ini.as_bytes(), IniLoadType::Overwrite),
            &sim.rules.science_store,
            &mut sim.rules.name_keys,
        )
        .expect("special powers");
    sim.rules
        .load_thing_templates_from_ini(&mut IniReader::new(
            "obj.ini",
            objects.as_bytes(),
            IniLoadType::Overwrite,
        ))
        .expect("templates");
    sim.rules.thing_factory.post_process_load();
    sim.rules
        .ranks
        .load_from_ini(
            &mut IniReader::new("rank.ini", RANKS.as_bytes(), IniLoadType::Overwrite),
            &sim.rules.science_store,
            &mut sim.rules.name_keys,
            &mut NoText,
        )
        .expect("ranks");
    sim.rules.global_data.partition_cell_size = 20.0;
    let extent = Region3D {
        lo: Coord3D::new(0.0, 0.0, 0.0),
        hi: Coord3D::new(400.0, 400.0, 100.0),
    };
    sim.init_partition(20.0, extent);
    for (team, player) in [(MINE, 1 as Int), (ALLY, 2), (ENEMY, 3)] {
        sim.add_player_team(team, player);
        sim.world.player_default_teams.insert(player, team);
    }
    sim.world.local_player_index = 1;
    for (a, b, r) in [
        (1, 2, Relationship::Allies),
        (2, 1, Relationship::Allies),
        (1, 3, Relationship::Enemies),
        (3, 1, Relationship::Enemies),
    ] {
        sim.world.set_player_relation(a, b, r);
    }
    sim
}

fn spawn(sim: &mut SimContext, name: &str, team: TeamId) -> ObjectSlot {
    let id = sim.rules.thing_factory.find_template_id(name).expect(name);
    sim.spawn_object(id, team, Coord3D::new(100.0, 100.0, 0.0), 0.0)
}

fn power_module(sim: &SimContext, slot: ObjectSlot) -> ModuleSlot {
    sim.object(slot)
        .expect("object")
        .behaviors
        .iter()
        .find(|(_, m)| m.contains(FacetMask::SPECIAL_POWER))
        .map(|&(s, _)| s)
        .expect("special power module")
}

/// The announcer's lines asked for since the last call.
fn lines(sim: &mut SimContext) -> Vec<&'static str> {
    let out = sim
        .world
        .radar_feedback
        .iter()
        .filter_map(|f| match f {
            RadarFeedback::Eva { message } => Some(*message),
            _ => None,
        })
        .collect();
    sim.world.radar_feedback.clear();
    out
}

/// Which of the three lines a power says for each owner: own, ally, enemy.
fn expected(kind: &str, line: &str) -> [String; 3] {
    ["OWN", "ALLY", "ENEMY"].map(|who| format!("SUPERWEAPON{kind}_{who}_{line}"))
}

#[test]
fn a_launched_superweapon_is_announced_as_own_ally_or_enemy() {
    // `SpecialPowerModule::aboutToDoSpecialPower`: every player hears it, by whose it is.
    let mut sim = world();
    for (name, _, line) in POWERS {
        let want = expected("LAUNCHED", line);
        for (team, want) in [MINE, ALLY, ENEMY].into_iter().zip(&want) {
            let slot = spawn(&mut sim, &format!("B_{name}"), team);
            let ms = power_module(&sim, slot);
            sim.dispatch_module(ms, |m, sim, ctx| {
                m.as_special_power_mut()
                    .expect("special power")
                    .mark_special_power_triggered(sim, ctx, None);
            })
            .expect("dispatch");
            assert_eq!(lines(&mut sim), [want.as_str()], "{name} of team {team:?}");
        }
    }
}

#[test]
fn a_neutral_launcher_counts_as_an_ally() {
    // "Note: counting relationship NEUTRAL as ally."
    let mut sim = world();
    sim.world.set_player_relation(1, 3, Relationship::Neutral);
    let slot = spawn(&mut sim, "B_Nuke", ENEMY);
    let ms = power_module(&sim, slot);
    sim.dispatch_module(ms, |m, sim, ctx| {
        m.as_special_power_mut()
            .expect("special power")
            .mark_special_power_triggered(sim, ctx, None);
    })
    .expect("dispatch");
    assert_eq!(lines(&mut sim), ["SUPERWEAPONLAUNCHED_ALLY_NUKE"]);
}

#[test]
fn a_finished_superweapon_structure_is_announced_as_detected() {
    // `Player::onStructureConstructionComplete`: the lines of the three superweapons only, and
    // for a structure that has none (or a power that is no superweapon) nothing.
    let mut sim = world();
    for (name, _, line) in POWERS {
        let want = expected("DETECTED", line);
        for (team, want) in [MINE, ALLY, ENEMY].into_iter().zip(&want) {
            let slot = spawn(&mut sim, &format!("B_{name}"), team);
            sim.player_on_structure_construction_complete(slot, FALSE);
            let got = lines(&mut sim);
            if matches!(name, "Gps" | "Sneak") {
                assert!(got.is_empty(), "{name} has no detected line: {got:?}");
            } else {
                assert_eq!(got, [want.as_str()], "{name} of team {team:?}");
            }
        }
    }
    let plain = spawn(&mut sim, "Plain", MINE);
    sim.player_on_structure_construction_complete(plain, FALSE);
    assert!(lines(&mut sim).is_empty());
}

#[test]
fn a_rank_gained_by_the_local_player_is_announced() {
    // `Player::setRankLevel` (`Player.cpp:2778`): the local player's own rank only.
    let mut sim = world();
    for player in [1 as Int, 2] {
        let p = sim.world.players.player_mut(player).expect("player");
        p.rank_level = 1;
        p.skill_points = 0;
        p.level_up = 100;
        p.skill_points_modifier = 1.0;
    }
    assert!(sim.add_player_skill_points(2, 150));
    assert!(
        lines(&mut sim).is_empty(),
        "an ally's rank is not announced"
    );
    assert!(!sim.add_player_skill_points(1, 50));
    assert!(lines(&mut sim).is_empty(), "no rank gained, no line");
    assert!(sim.add_player_skill_points(1, 60));
    assert_eq!(lines(&mut sim), ["GENERALLEVELUP"]);
}
