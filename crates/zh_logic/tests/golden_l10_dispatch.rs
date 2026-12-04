//! The L10 player commands against the unmodified `GameLogic::logicMessageDispatcher`
//! and `ActiveBody::attemptDamage` (`tests/cpp_harness/gen_l10_dispatch.cpp`):
//! retaliation mode and the orders it hands out, cancelling a construction, and the
//! messages that change nothing in the simulation. Every row is compared exactly.

use std::sync::{Arc, Mutex};

use zh_common::golden_json::{get_i64, get_str};
use zh_common::ini::{IniLoadType, IniReader};
use zh_common::io::recorder::{ReplayArg, ReplayCommand};
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::{Bool, Int, ObjectId, Relationship, TeamId, TRUE};
use zh_logic::ai::ai_group;
use zh_logic::ai::seams::{shared, AiSeams};
use zh_logic::arena::ObjectSlot;
use zh_logic::combat::damage::DamageInfo;
use zh_logic::gamelogic::command_target::{self, dispatch_command, CommandState};
use zh_logic::gamelogic::global_data::PlayerType;
use zh_logic::modules::update::ai_update::{AiCommandParms, AiCommandType};
use zh_logic::object::weapon::WeaponTemplate;
use zh_logic::rules::combat_types::DamageType;
use zh_logic::rules::object_status_types::ObjectStatusType;
use zh_logic::rules::DeathType;
use zh_logic::sim::{SimApi, SimContext, SimView};

const VECTORS: &str = include_str!("../../../docs/golden_vectors/L10_Dispatch.json");

const TEMPLATES: [&str; 9] = [
    "L_Inf",
    "L_Tank",
    "L_Drone",
    "L_Calm",
    "L_Gunpost",
    "L_House",
    "L_Unarmed",
    "L_Plane",
    "L_Hut",
];
/// The neutral player's team and those of players 1 and 2.
const TEAMS: [TeamId; 3] = [TeamId(10), TeamId(11), TeamId(12)];

type Tape = Arc<Mutex<Vec<(ObjectId, AiCommandParms)>>>; // determinism-ok: the test records orders

/// Takes every order, as the harness's `aiDoCommand` does.
struct Seams(Tape);

impl AiSeams for Seams {
    fn group_order(&mut self, owner: ObjectId, parms: &AiCommandParms) -> Bool {
        self.0.lock().expect("tape").push((owner, parms.clone()));
        TRUE
    }
}

fn text(key: &str) -> String {
    get_str(VECTORS, key).expect("text").replace("\\n", "\n")
}

fn world(tape: &Tape) -> SimContext {
    let mut sim = SimContext::new();
    for block in text("weapons").split_inclusive("End\n") {
        let mut w = WeaponTemplate::new();
        w.parse_ini_block(block).expect("weapon");
        sim.rules.weapon_store.add_template(w);
    }
    let ini = text("objects");
    let mut reader = IniReader::new("object.ini", ini.as_bytes(), IniLoadType::Overwrite);
    sim.rules
        .load_thing_templates_from_ini(&mut reader)
        .expect("templates");
    sim.rules.global_data.partition_cell_size = 20.0;
    sim.rules.ai_data.retaliate_friends_radius = 120.0;
    sim.rules.ai_data.max_retaliate_distance = 210.0;
    sim.rules.ai_data.enable_repulsors = 0;
    sim.ai_seams = shared(Seams(tape.clone()));
    sim.init_partition(
        20.0,
        Region3D {
            lo: Coord3D::new(0.0, 0.0, 0.0),
            hi: Coord3D::new(1000.0, 1000.0, 100.0),
        },
    );
    let w = &mut sim.world;
    for (player, team) in TEAMS.into_iter().enumerate() {
        w.team_players.insert(team, player as i32);
        w.player_default_teams.insert(player as i32, team);
    }
    w.team_is_neutral.insert(TEAMS[0], TRUE);
    w.neutral_team_id = TEAMS[0];
    w.local_player_index = 5;
    for i in 0..3 {
        for j in 0..3 {
            let rel = if i == j {
                Relationship::Allies
            } else if i == 0 || j == 0 {
                Relationship::Neutral
            } else {
                Relationship::Enemies
            };
            w.set_player_relation(i, j, rel);
        }
    }
    sim
}

struct Run {
    sim: SimContext,
    commands: CommandState,
    tape: Tape,
    units: Vec<ObjectId>,
}

impl Run {
    fn who(&self, id: Option<ObjectId>) -> i64 {
        id.map_or(-1, |id| {
            self.units
                .iter()
                .position(|&u| u == id)
                .map_or(-2, |i| i as i64)
        })
    }

    /// `state` of the harness, without the operation's own words.
    fn state(&mut self) -> String {
        let mut s = String::new();
        for player in 1..=2 {
            let mode = self
                .sim
                .world
                .players
                .player(player)
                .is_some_and(|p| p.logical_retaliation_mode == TRUE);
            let money = self.sim.player_money(TEAMS[player as usize]);
            s += &format!(" p={},{money}", u8::from(mode));
        }
        s += " h=";
        for &id in &self.units {
            match self.sim.find_object(id) {
                None => s += "x;",
                Some(slot) => {
                    let health = self.sim.object_health(slot);
                    let dead = self
                        .sim
                        .object(slot)
                        .is_some_and(|o| o.is_effectively_dead() != 0);
                    s += &format!("{}{};", health as Int, if dead { "d" } else { "" });
                }
            }
        }
        s += " o=";
        let orders = std::mem::take(&mut *self.tape.lock().expect("tape"));
        for (owner, parms) in orders {
            s += &format!(
                "{},{},{},{:08x}.{:08x}.{:08x},{},{};",
                self.who(Some(owner)),
                // `AICMD_GUARD_RETALIATE`, the only order these steps may give.
                match parms.cmd {
                    AiCommandType::GuardRetaliate => 54,
                    other => panic!("unexpected order {other:?}"),
                },
                parms.source as i32,
                parms.pos.x.to_bits(),
                parms.pos.y.to_bits(),
                parms.pos.z.to_bits(),
                self.who(parms.obj),
                parms.int_value,
            );
        }
        s
    }

    fn setup(setup: &str) -> Self {
        let tape = Tape::default();
        let mut sim = world(&tape);
        let mut units = Vec::new();
        let mut players = 0;
        for item in setup.split_terminator(';') {
            let words: Vec<&str> = item.split(' ').collect();
            let n = |i: usize| words[i].parse::<i64>().expect("number");
            if words[0] == "player" {
                players += 1;
                let player = sim.world.players.player_mut(players).expect("player");
                player.player_type = if n(1) != 0 {
                    PlayerType::Human
                } else {
                    PlayerType::Computer
                };
                player.logical_retaliation_mode = u8::from(n(2) != 0);
                continue;
            }
            let template = sim
                .rules
                .thing_factory
                .find_template_id(TEMPLATES[n(1) as usize])
                .expect("template");
            let slot: ObjectSlot =
                sim.spawn_object(template, TEAMS[1 + n(2) as usize], Coord3D::default(), 0.0);
            sim.set_object_position(slot, &Coord3D::new(n(3) as f32, n(4) as f32, 0.0));
            for (bit, status) in [
                ObjectStatusType::AirborneTarget,
                ObjectStatusType::Stealthed,
                ObjectStatusType::Detected,
                ObjectStatusType::IsUsingAbility,
                ObjectStatusType::UnderConstruction,
                ObjectStatusType::Reconstructing,
            ]
            .into_iter()
            .enumerate()
            {
                if n(5) & (1 << bit) != 0 {
                    sim.set_status(slot, status);
                }
            }
            units.push(sim.object(slot).expect("object").id);
        }
        sim.update_partition();
        tape.lock().expect("tape").clear();
        Self {
            sim,
            commands: CommandState::default(),
            tape,
            units,
        }
    }

    fn probe_group(&mut self) -> i64 {
        let probe = ai_group::create_group(&mut self.sim);
        ai_group::destroy_group(&mut self.sim, probe);
        i64::from(probe)
    }

    fn send(&mut self, msg: ReplayCommand) {
        dispatch_command(&mut self.sim, &mut self.commands, &msg);
    }

    fn apply(&mut self, words: &[&str]) {
        let n = |i: usize| words[i].parse::<i64>().expect("number");
        let player = n(1) as Int;
        match words[0] {
            "retaliate" => self.send(
                ReplayCommand::new(command_target::MSG_ENABLE_RETALIATION_MODE, player)
                    .with(ReplayArg::boolean(n(2) != 0)),
            ),
            "cancel" => {
                let id = self.units[n(2) as usize].0 as u32;
                self.send(
                    ReplayCommand::new(1001, player)
                        .with(ReplayArg::boolean(true))
                        .with(ReplayArg::object_id(id)),
                );
                self.send(ReplayCommand::new(
                    command_target::MSG_DOZER_CANCEL_CONSTRUCT,
                    player,
                ));
            }
            "quiet" => self.send(ReplayCommand::new(n(2) as Int, player)),
            "damage" => {
                // Here the first number is the victim, the second the source.
                let victim = self.units[n(1) as usize];
                let Some(slot) = self.sim.find_object(victim) else {
                    return;
                };
                let mut dmg = DamageInfo::default();
                dmg.input.source_id =
                    usize::try_from(n(2)).map_or(ObjectId::INVALID, |i| self.units[i]);
                dmg.input.damage_type = DamageType::Explosion;
                dmg.input.death_type = DeathType::Normal;
                dmg.input.amount = 1.0;
                self.sim.attempt_damage_on(slot, &mut dmg);
            }
            other => panic!("unknown operation {other}"),
        }
    }
}

// The retail argument layouts differ and the vectors are of the default build.
#[cfg(not(feature = "retail-crc"))]
#[test]
fn golden_l10_dispatch() {
    let mut orders = 0;
    let mut rows = 0;
    // One scenario per line.
    for (scenario, vector) in VECTORS
        .lines()
        .filter(|l| l.starts_with("{\"setup\""))
        .enumerate()
    {
        let mut run = Run::setup(get_str(vector, "setup").expect("setup"));
        // Group ids are compared as the number each step used up; asking for a
        // probe group tells where the port's counter stands.
        let mut made = (
            get_i64(vector, "next_group").expect("next_group"),
            run.probe_group(),
        );
        let (_, steps) = vector.split_once("\"steps\":[\"").expect("steps");
        let (steps, _) = steps.rsplit_once("\"]}").expect("end");
        for (step, row) in steps.split("\",\"").enumerate() {
            let (op, rest) = row.split_once(" g=").expect("row");
            let (group, expected) = rest.split_once(' ').expect("row");
            let words: Vec<&str> = op.split(' ').collect();
            run.apply(&words);
            assert_eq!(
                run.state(),
                format!(" {expected}"),
                "scenario {scenario} step {step}: {op}"
            );
            let now = (group.parse().expect("group"), run.probe_group());
            assert_eq!(
                now.1 - made.1 - 1,
                now.0 - made.0,
                "scenario {scenario} step {step}: {op}: groups made"
            );
            made = now;
            rows += 1;
            orders += usize::from(!expected.ends_with("o="));
        }
    }
    assert_eq!(rows, 90 * 40);
    assert!(orders > 100, "only {orders} rows with orders");
}
