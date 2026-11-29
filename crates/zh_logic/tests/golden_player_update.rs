//! `Player::update` against the reference (`tests/cpp_harness/gen_player_update.cpp`):
//! the end of a power sabotage and the brown-out it applies, the academy statistics
//! poll, the local player's retaliation mode message and the income bucket. Every
//! row after every operation is compared exactly.

use std::fmt::Write as _;

use zh_common::golden_json::{get_str, get_u32};
use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::{TeamId, FALSE, TRUE};
use zh_common::xfer::{Snapshot, XferSave};
use zh_logic::arena::ObjectSlot;
use zh_logic::economy::academy_stats::AcademyPlayerContext;
use zh_logic::gamelogic::command_target::MSG_ENABLE_RETALIATION_MODE;
use zh_logic::gamelogic::frame::{run_frame, update_players, NoFrameSeams};
use zh_logic::rules::disabled_types::DisabledType;
use zh_logic::sim::{SimApi, SimContext, SimWorld};

const GOLDEN: &str = include_str!("../../../docs/golden_vectors/PlayerUpdate.json");

struct Vector {
    base: u32,
    setup: usize,
    ops: Vec<[u32; 5]>,
    rows: Vec<String>,
}

fn vectors() -> Vec<Vector> {
    GOLDEN
        .lines()
        .filter(|line| line.starts_with("{\"base\""))
        .map(|line| Vector {
            base: get_u32(line, "base").expect("base"),
            setup: get_u32(line, "setup").expect("setup") as usize,
            ops: get_str(line, "ops")
                .expect("ops")
                .split(';')
                .map(|op| {
                    let mut n = op
                        .split(',')
                        .map(|x| x.parse::<i64>().expect("number") as u32);
                    std::array::from_fn(|_| n.next().expect("field"))
                })
                .collect(),
            rows: get_str(line, "rows")
                .expect("rows")
                .split("\\n")
                .map(str::to_owned)
                .collect(),
        })
        .collect()
}

fn objects_ini() -> String {
    let line = GOLDEN
        .lines()
        .find(|l| l.starts_with("\"objects\":"))
        .expect("objects");
    get_str(line, "objects")
        .expect("objects")
        .replace("\\n", "\n")
}

fn kind_names(ini: &str) -> Vec<String> {
    ini.lines()
        .filter_map(|l| l.strip_prefix("Object "))
        .map(str::to_owned)
        .collect()
}

struct Trial {
    sim: SimContext,
    objects: Vec<Option<ObjectSlot>>,
    academy: [String; 3],
    /// The last message posted that has not taken effect.
    message: Option<(i32, bool)>,
}

impl Trial {
    fn new(ini: &str, base: u32) -> Self {
        let mut sim = SimContext::new();
        sim.rules
            .load_thing_templates_from_ini(&mut IniReader::new(
                "update.ini",
                ini.as_bytes(),
                IniLoadType::Overwrite,
            ))
            .expect("objects");
        sim.rules.thing_factory.post_process_load();
        sim.world = SimWorld::new();
        sim.world.frame = base;
        sim.init_partition(
            20.0,
            Region3D {
                lo: Coord3D::new(0.0, 0.0, 0.0),
                hi: Coord3D::new(1000.0, 1000.0, 100.0),
            },
        );
        for player in [1, 2] {
            sim.world
                .player_default_teams
                .insert(player, TeamId(player));
            sim.add_player_team(TeamId(player), player);
            // As `Player::init` leaves them: the money knows its player, and
            // `AcademyStats::init` has run with no objects.
            let side = if player == 1 { "USA" } else { "Civilian" };
            let held = sim.world.players.player_mut(player).expect("player");
            held.money.set_player_index(player);
            held.academy.init(&AcademyPlayerContext {
                    base_side: Some(side),
                    current_frame: base,
                    current_money: 0,
                    has_sufficient_power: TRUE,
                    objects: &[],
                    dozer_supply_center_cost: None,
                    use_alternate_mouse: FALSE,
                    local_player_mines: 0,
                    neutral_player_vehicles_sniped: 0,
                });
        }
        Self {
            sim,
            objects: Vec::new(),
            academy: Default::default(),
            message: None,
        }
    }

    /// One operation of the harness; the codes are listed there.
    fn run(&mut self, kinds: &[String], [code, a, b, c, frame]: [u32; 5]) {
        self.sim.world.frame = frame;
        let team = TeamId(a as i32 + 1);
        let player = a as i32 + 1;
        match code {
            0 => {
                let template = self
                    .sim
                    .rules
                    .thing_factory
                    .find_template_id(&kinds[b as usize])
                    .expect("template");
                let slot = self.sim.factory_new_object(template, team);
                self.objects.push(Some(slot));
            }
            1 => {
                let slot = self.objects[a as usize].take().expect("object");
                self.sim.destroy_object(slot);
                self.sim.process_destroy_list();
            }
            2 => self
                .sim
                .adjust_player_power(team, b as i32, u8::from(c != 0)),
            3 => self.sim.sabotage_power(team, b),
            4 => self.sim.deposit_to_player(player, b, u8::from(c != 0)),
            5 => {
                self.sim.withdraw_from_player(player, b);
            }
            6 => self.sim.world.local_player_index = a as i32,
            7 => self.sim.rules.global_data.client_retaliation_mode_enabled = u8::from(a != 0),
            8 => self.sim.set_retaliation_mode(player, b != 0),
            9 => {
                self.sim.world.pending_retaliation_mode = self.message.take();
                self.sim.deliver_local_messages();
            }
            10 => {}
            other => panic!("unknown op {other}"),
        }
    }

    fn row(&mut self, messages: &str) -> String {
        let mut out = String::new();
        let frame = self.sim.world.frame;
        for index in 1..3 {
            let player = self.sim.world.players.player(index).expect("player");
            let mut xfer = XferSave::new();
            player
                .academy
                .clone()
                .xfer(&mut xfer)
                .expect("academy xfer");
            let academy: String = xfer.as_bytes().iter().map(|x| format!("{x:02x}")).collect();
            let kept = &mut self.academy[index as usize];
            let _ = write!(
                out,
                "{},{} {},{},{} {},{} {} {}|",
                player.radar_count,
                u8::from(player.radar_disabled),
                player.energy.get_production(frame),
                player.energy.get_consumption(),
                player.energy.get_power_sabotaged_till_frame(),
                player.money.count_money(),
                player.money.get_cash_per_minute(),
                u8::from(player.logical_retaliation_mode),
                if academy == *kept { "=" } else { &academy },
            );
            *kept = academy;
        }
        for (i, slot) in self.objects.iter().enumerate() {
            let Some(slot) = slot else { continue };
            let record = self.sim.world.objects.get(*slot).expect("object");
            let off = record.disabled_mask.test(DisabledType::Underpowered as i32) != FALSE;
            let _ = write!(out, "{i} {};", u8::from(off));
        }
        out.push('|');
        out.push_str(messages);
        out
    }
}

#[test]
fn player_update_matches_the_reference() {
    let ini = objects_ini();
    let kinds = kind_names(&ini);
    let all = vectors();
    let header = GOLDEN.lines().next().expect("header");
    assert_eq!(
        all.len(),
        get_u32(header, "vector_count").expect("count") as usize
    );
    for (v, vector) in all.iter().enumerate() {
        assert_eq!(vector.ops.len(), vector.rows.len());
        let mut trial = Trial::new(&ini, vector.base);
        for (step, (&op, expected)) in vector.ops.iter().zip(&vector.rows).enumerate() {
            trial.run(&kinds, op);
            let mut messages = String::new();
            if step >= vector.setup {
                update_players(&mut trial.sim, &mut NoFrameSeams);
                if let Some((player, on)) = trial.sim.world.pending_retaliation_mode.take() {
                    let _ = write!(
                        messages,
                        "{MSG_ENABLE_RETALIATION_MODE}:{player}:{};",
                        u8::from(on)
                    );
                    trial.message = Some((player, on));
                }
            }
            assert_eq!(
                &trial.row(&messages),
                expected,
                "vector {v} step {step} op {op:?}"
            );
        }
    }
}

/// The frame posts the message in `Player::update` and the next frame's commands
/// carry it out.
#[test]
fn the_message_takes_effect_in_the_next_frame() {
    let mut trial = Trial::new(&objects_ini(), 0);
    trial.sim.world.local_player_index = 1;
    let mode = |sim: &SimContext| {
        sim.world
            .players
            .player(1)
            .expect("player")
            .logical_retaliation_mode
    };
    run_frame(&mut trial.sim, &mut NoFrameSeams);
    assert!(!mode(&trial.sim));
    assert_eq!(trial.sim.world.pending_retaliation_mode, Some((1, true)));
    run_frame(&mut trial.sim, &mut NoFrameSeams);
    assert!(mode(&trial.sim));
    assert_eq!(trial.sim.world.pending_retaliation_mode, None);
}
