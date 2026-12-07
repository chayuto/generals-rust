//! `ActionManager::canGarrison` and `canPlayerGarrison` against the reference
//! (`tests/cpp_harness/gen_garrison_relations.cpp`): the player is asked about the
//! target's own team, which need not be its player's default team.

use zh_common::golden_json::get_str;
use zh_common::ini::IniLoadType;
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::{Relationship, TeamId, TRUE};
use zh_logic::arena::ObjectSlot;
use zh_logic::gamelogic::game_engine::GameDataLoader;
use zh_logic::player::action_manager as am;
use zh_logic::sim::{prelude::*, SimContext, SimWorld};

const GOLDEN: &str = include_str!("../../../../docs/golden_vectors/GARRISON_RELATIONS.json");
/// Three default teams, then a second team for each of the three players.
const TEAMS: [TeamId; 6] = [
    TeamId(1),
    TeamId(2),
    TeamId(3),
    TeamId(4),
    TeamId(5),
    TeamId(6),
];

fn relation(r: i32) -> Relationship {
    match r {
        0 => Relationship::Enemies,
        2 => Relationship::Allies,
        _ => Relationship::Neutral,
    }
}

#[test]
fn golden_garrison_relations() {
    let head = GOLDEN.lines().next().expect("head");
    let ini = get_str(head, "ini").expect("ini").replace("\\n", "\n");
    let mut loader = GameDataLoader::new();
    loader.load_bytes("gr.ini", ini.as_bytes(), IniLoadType::Overwrite);
    assert!(
        loader.report.failures.is_empty(),
        "{:?}",
        loader.report.failures
    );
    loader.rules.thing_factory.post_process_load();
    let mut sim = SimContext {
        rules: loader.rules,
        ..SimContext::new()
    };

    let lines = GOLDEN
        .lines()
        .filter_map(|l| l.strip_prefix('"')?.strip_suffix("\",")); // the end marker has no comma
    let mut ran = 0;
    for (index, line) in lines.enumerate() {
        sim.world = SimWorld::new();
        sim.init_partition(
            20.0,
            Region3D {
                lo: Coord3D::new(0.0, 0.0, 0.0),
                hi: Coord3D::new(1000.0, 1000.0, 100.0),
            },
        );
        for (t, team) in TEAMS.into_iter().enumerate() {
            sim.world.team_players.insert(team, (t % 3) as i32);
        }
        for (player, team) in TEAMS.into_iter().take(3).enumerate() {
            sim.world.player_default_teams.insert(player as i32, team);
        }
        sim.world.team_is_neutral.insert(TEAMS[0], TRUE);
        sim.world.neutral_team_id = TEAMS[0];

        let (script, answer) = line.split_once(" = ").expect("answer");
        let mut words = script.split(' ');
        let mut objects: Vec<ObjectSlot> = Vec::new();
        while let Some(op) = words.next() {
            let mut next = || words.next().expect("operand");
            let mut int = || next().parse::<i32>().expect("number"); // determinism-ok: reads the test vectors
            match op {
                "pr" => {
                    let (a, b, r) = (int(), int(), int());
                    sim.world.set_player_relation(a, b, relation(r));
                }
                "pt" => {
                    let (a, b, r) = (int(), int() as usize, int());
                    sim.world
                        .players
                        .player_mut(a)
                        .expect("player")
                        .set_team_relationship(TEAMS[b], relation(r));
                }
                "tp" => {
                    let (a, b, r) = (int() as usize, int(), int());
                    sim.world
                        .team_overrides
                        .entry(TEAMS[a])
                        .or_default()
                        .players
                        .set(b as u32, relation(r));
                }
                "tt" => {
                    let (a, b, r) = (int() as usize, int() as usize, int());
                    sim.world
                        .team_overrides
                        .entry(TEAMS[a])
                        .or_default()
                        .teams
                        .set(TEAMS[b].0 as u32, relation(r));
                }
                "o" => {
                    let name = next().to_owned();
                    let team: usize = next().parse().expect("team");
                    let x = if name == "GrUnit" && objects.is_empty() {
                        100.0
                    } else {
                        400.0
                    };
                    let template = sim
                        .rules
                        .thing_factory
                        .find_template_id(&name)
                        .expect("template");
                    objects.push(sim.spawn_object(
                        template,
                        TEAMS[team],
                        Coord3D::new(x, 500.0, 0.0),
                        0.0,
                    ));
                }
                "in" => {
                    let (container, rider) = (int() as usize, int() as usize);
                    sim.contain_add(objects[container], objects[rider]);
                }
                other => panic!("unknown op {other}"),
            }
        }
        sim.update_partition();

        let team = sim.world.objects.get(objects[0]).expect("asker").team_id;
        let got = format!(
            "{} {}",
            u8::from(am::can_garrison(&sim, objects[0], objects[1])),
            u8::from(am::can_player_garrison(&sim, team, objects[1])),
        );
        assert_eq!(got, answer, "case {index}: {line}");
        ran += 1;
    }
    assert_eq!(ran, 1200);
}
