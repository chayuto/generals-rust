//! `PKT-401`: `ActionManager` asked about the scenes of
//! `tests/cpp_harness/gen_s19_action_manager.cpp` on the unmodified reference.
//! Every row is one pair of objects; per command source there is one character
//! per question, in the order of [`NAMES`].

use zh_common::golden_json::{get_str, get_u32};
use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::{Coord3D, Matrix3D, Region3D};
use zh_common::types::{Bool, Int, ObjectId, Real, Relationship, TeamId, FALSE, TRUE};
use zh_logic::arena::ObjectSlot;
use zh_logic::combat::locomotor::LocomotorTemplate;
use zh_logic::modules::update::dozer_ai_update;
use zh_logic::modules::CommandSourceType;
use zh_logic::object::thing::ThingTerrainAccess;
use zh_logic::object::weapon::WeaponTemplate;
use zh_logic::object::weapon_set::{CanAttackResult, ATTACK_FORCED_BIT, ATTACK_NEW_TARGET};
use zh_logic::pathfinder::pathfind_constants::PathfindLayerEnum;
use zh_logic::player::action_manager::{self as am, CanEnterType};
use zh_logic::rules::disabled_types::DisabledType;
use zh_logic::rules::object_status_types::ObjectStatusType;
use zh_logic::sim::{SimApi, SimContext, SimView, SimWorld};
use zh_logic::terrain::TerrainLogic;

const VECTORS: &str = include_str!("../../../docs/golden_vectors/S19_ActionManager.json");
const TEAMS: [TeamId; 3] = [TeamId(1), TeamId(2), TeamId(3)];
const CELLS: Int = 32;

/// The powers `canDoSpecialPowerAtObject` is asked about, with the source's own
/// requirements checked and then without.
const AIMED: [&str; 12] = [
    "AM_CapInf",
    "AM_CapLotus",
    "AM_VHack",
    "AM_Cash",
    "AM_BHack",
    "AM_Tnt",
    "AM_Booby",
    "AM_Laser",
    "AM_Bombard",
    "AM_CashHack",
    "AM_Disguise",
    "AM_Defect",
];
const QUESTIONS: usize = 23 + 2 * AIMED.len();

const NAMES: [&str; 23] = [
    "canGetRepairedAt",
    "canTransferSuppliesAt",
    "canDockAt",
    "canGetHealedAt",
    "canRepairObject",
    "canResumeConstructionOf",
    "canEnterObject(CHECK_CAPACITY)",
    "canEnterObject(DONT_CHECK_CAPACITY)",
    "canEnterObject(COMBATDROP_INTO)",
    "getCanAttackObject(NEW_TARGET)",
    "getCanAttackObject(NEW_TARGET_FORCED)",
    "canConvertObjectToCarBomb",
    "canHijackVehicle",
    "canSabotageBuilding",
    "canMakeObjectDefector",
    "canCaptureBuilding",
    "canDisableVehicleViaHacking",
    "canDisableVehicleViaHacking(no source check)",
    "canStealCashViaHacking",
    "canDisableBuildingViaHacking",
    "canSnipeVehicle",
    "canGarrison",
    "canPlayerGarrison",
];

struct Terrain {
    map: TerrainLogic,
}

impl ThingTerrainAccess for Terrain {
    fn terrain_logic(&self) -> Option<&TerrainLogic> {
        Some(&self.map)
    }
    fn get_ground_height(&self, _x: Real, _y: Real, normal: Option<&mut Coord3D>) -> Real {
        if let Some(normal) = normal {
            *normal = Coord3D::new(0.0, 0.0, 1.0);
        }
        0.0
    }
    fn align_on_terrain(
        &self,
        angle: Real,
        pos: &Coord3D,
        stick_to_ground: Bool,
        mtx: &mut Matrix3D,
    ) -> PathfindLayerEnum {
        zh_logic::sim::FlatTerrain.align_on_terrain(angle, pos, stick_to_ground, mtx)
    }
    fn is_cliff_cell(&self, _x: Real, _y: Real) -> Bool {
        FALSE
    }
    fn is_underwater(
        &self,
        _x: Real,
        _y: Real,
        water_z: Option<&mut Real>,
        terrain_z: Option<&mut Real>,
    ) -> Bool {
        if let Some(z) = water_z {
            *z = 0.0;
        }
        if let Some(z) = terrain_z {
            *z = 0.0;
        }
        FALSE
    }
    fn playable_extent(&self) -> Option<Region3D> {
        Some(extent())
    }
}

fn extent() -> Region3D {
    let side = CELLS as Real * 10.0;
    Region3D {
        lo: Coord3D::new(0.0, 0.0, 0.0),
        hi: Coord3D::new(side, side, 100.0),
    }
}

fn text(key: &str) -> String {
    get_str(VECTORS, key).expect("text").replace("\\n", "\n")
}

fn rules() -> SimContext {
    let mut sim = SimContext::new();
    for block in text("locomotors").split_inclusive("End\n") {
        let mut t = LocomotorTemplate::new();
        t.parse_ini_block(block).expect("locomotor");
        t.name = block.split_whitespace().nth(1).expect("name").to_owned();
        sim.rules.locomotor_store.add_template(t);
    }
    for block in text("weapons").split_inclusive("End\n") {
        let mut weapon = WeaponTemplate::new();
        weapon.parse_ini_block(block).expect("weapon");
        sim.rules.weapon_store.add_template(weapon);
    }
    let powers = text("powers");
    let mut reader = IniReader::new("power.ini", powers.as_bytes(), IniLoadType::Overwrite);
    sim.rules
        .special_power_store
        .load_from_ini(
            &mut reader,
            &sim.rules.science_store,
            &mut sim.rules.name_keys,
        )
        .expect("special powers");
    let ini = text("objects");
    let mut reader = IniReader::new("object.ini", ini.as_bytes(), IniLoadType::Overwrite);
    sim.rules
        .load_thing_templates_from_ini(&mut reader)
        .expect("templates");
    sim.rules.global_data.gravity = -1.0;
    sim.rules.global_data.partition_cell_size = 20.0;
    sim.terrain = Box::new(Terrain {
        map: {
            let mut map = TerrainLogic::new();
            map.set_synthetic_bounds(CELLS, CELLS, 100.0);
            map
        },
    });
    sim
}

/// An empty world with the harness's three players.
fn reset(sim: &mut SimContext) {
    sim.world = SimWorld::new();
    sim.world.frame = 100;
    sim.world.rng.init_random_with_seed(1);
    sim.world.next_object_id = 1000;
    sim.rules.ai_data.enable_repulsors = FALSE;
    sim.init_partition(20.0, extent());
    let w = &mut sim.world;
    for (player, team) in TEAMS.into_iter().enumerate() {
        w.team_players.insert(team, player as Int);
        w.player_default_teams.insert(player as Int, team);
    }
    w.set_team_human(TEAMS[1], TRUE);
    w.set_team_human(TEAMS[2], FALSE);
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
    sim.new_pathfind_map(&extent(), 0.0);
}

fn apply(sim: &mut SimContext, ids: &mut Vec<ObjectId>, op: &str) {
    let f: Vec<&str> = op.split(' ').collect();
    let n = |i: usize| f[i].parse::<Int>().expect("number");
    let slot = |sim: &SimContext, ids: &[ObjectId], i: usize| -> ObjectSlot {
        sim.find_object(ids[n(i) as usize]).expect("object")
    };
    match f[0] {
        "new" => {
            let template = sim
                .rules
                .thing_factory
                .find_template_id(f[1])
                .expect("template");
            let made = sim.spawn_object(template, TEAMS[n(2) as usize], Coord3D::default(), 0.0);
            let id = sim.object(made).expect("spawned").id;
            let pos = Coord3D::new(n(3) as Real, n(4) as Real, n(5) as Real);
            sim.set_object_position(made, &pos);
            ids.push(id);
        }
        "rel" => {
            let rel = match n(3) {
                0 => Relationship::Enemies,
                1 => Relationship::Neutral,
                _ => Relationship::Allies,
            };
            sim.world.set_player_relation(n(1), n(2), rel);
            sim.world.set_player_relation(n(2), n(1), rel);
        }
        "contain" => {
            let (holder, rider) = (slot(sim, ids, 1), slot(sim, ids, 2));
            sim.contain_add(holder, rider);
        }
        "dead" => {
            let s = slot(sim, ids, 1);
            let record = sim.world.objects.get_mut(s).expect("object");
            record.set_effectively_dead(TRUE);
        }
        "status" => {
            let s = slot(sim, ids, 1);
            sim.set_status(s, ObjectStatusType::from_i32(n(2)).expect("status"));
        }
        "disable" => {
            let s = slot(sim, ids, 1);
            sim.set_disabled(s, DisabledType::from_i32(n(2)).expect("disabled"));
        }
        "hurt" => {
            let s = slot(sim, ids, 1);
            sim.set_initial_health(s, 50);
        }
        "box" => {
            let s = slot(sim, ids, 1);
            sim.with_supply_truck(s, &mut |truck, sim, ctx| {
                truck.gain_one_box(sim, ctx, 5);
            });
        }
        "build" => {
            let (builder, target) = (slot(sim, ids, 1), slot(sim, ids, 2));
            let builder_id = ids[n(1) as usize];
            sim.world
                .objects
                .get_mut(target)
                .expect("target")
                .builder_id = builder_id;
            let module = sim.object(builder).expect("builder").ai_slot.expect("ai");
            let ctx = sim.world.modules.meta(module).context(module);
            dozer_ai_update::new_task(sim, ctx, dozer_ai_update::DOZER_TASK_BUILD, target);
        }
        "reserve" => {
            let field = slot(sim, ids, 1);
            let id = ids[n(2) as usize];
            sim.with_parking_place(field, &mut |place, sim, ctx| {
                place.reserve_space(sim, ctx, id, 0.0, None);
            });
        }
        "upd" => sim.update_partition(),
        "remove" => {
            let s = slot(sim, ids, 1);
            sim.destroy_object(s);
            sim.process_destroy_list();
        }
        other => panic!("unknown operation {other}"),
    }
}

fn answers(sim: &mut SimContext, a: ObjectSlot, b: ObjectSlot, c: CommandSourceType) -> String {
    let attack = |v: CanAttackResult| match v {
        CanAttackResult::NotPossible => 'n',
        CanAttackResult::InvalidShot => 'i',
        CanAttackResult::PossibleAfterMoving => 'm',
        CanAttackResult::Possible => 'p',
    };
    let bit = |v: bool| if v { '1' } else { '0' };
    let mut r = String::new();
    r.push(bit(am::can_get_repaired_at(sim, a, b, c)));
    r.push(bit(am::can_transfer_supplies(sim, a, b)));
    r.push(bit(am::can_dock_at(sim, a, b)));
    r.push(bit(am::can_get_healed_at(sim, a, b, c)));
    r.push(bit(am::can_repair_object(sim, a, Some(b), c) != FALSE));
    r.push(bit(
        am::can_resume_construction_of(sim, a, Some(b), c) != FALSE
    ));
    for mode in [
        CanEnterType::CheckCapacity,
        CanEnterType::DontCheckCapacity,
        CanEnterType::CombatDropInto,
    ] {
        r.push(bit(am::can_enter_object(sim, a, b, c, mode)));
    }
    for kind in [ATTACK_NEW_TARGET, ATTACK_FORCED_BIT] {
        r.push(attack(am::get_can_attack_object(sim, a, b, c, kind)));
    }
    r.push(bit(am::can_convert_object_to_car_bomb(sim, a, b, c)));
    r.push(bit(am::can_hijack_vehicle(sim, a, b, c)));
    r.push(bit(am::can_sabotage_building(sim, a, b, c)));
    r.push(bit(am::can_make_object_defector(sim, a, b, c)));
    r.push(bit(am::can_capture_building(sim, a, b, c)));
    r.push(bit(am::can_disable_vehicle_via_hacking(sim, a, b, c, true)));
    r.push(bit(am::can_disable_vehicle_via_hacking(
        sim, a, b, c, false,
    )));
    r.push(bit(am::can_steal_cash_via_hacking(sim, a, b, c)));
    r.push(bit(am::can_disable_building_via_hacking(sim, a, b, c)));
    r.push(bit(am::can_snipe_vehicle(sim, a, b, c)));
    r.push(bit(am::can_garrison(sim, a, b)));
    let team = sim.object(a).expect("source").team_id;
    r.push(bit(am::can_player_garrison(sim, team, b)));
    for requirements in [true, false] {
        for name in AIMED {
            let (id, power) = sim
                .rules
                .special_power_store
                .find_special_power_template(name)
                .map(|t| (t.id(), t.special_power_type()))
                .expect("special power");
            r.push(bit(am::can_do_special_power_at_object(
                sim,
                a,
                b,
                c,
                id,
                power,
                requirements,
            )));
        }
    }
    r
}

#[test]
fn action_manager_matches_the_reference() {
    let mut sim = rules();
    let rows: Vec<&str> = VECTORS
        .lines()
        .filter(|l| l.starts_with("{\"v\":"))
        .collect();
    assert_eq!(
        rows.len(),
        get_u32(VECTORS, "vector_count").expect("count") as usize
    );
    // Per question: how many rows differ, and the first of them.
    let mut wrong: [(usize, String); QUESTIONS] = std::array::from_fn(|_| (0, String::new()));
    for row in rows {
        let v = get_u32(row, "v").expect("v");
        let ops = get_str(row, "ops").expect("ops");
        reset(&mut sim);
        let mut ids = Vec::new();
        for op in ops.split(';') {
            apply(&mut sim, &mut ids, op);
        }
        let mut pair = get_str(row, "q")
            .expect("q")
            .split(' ')
            .map(|i| i.parse::<usize>().expect("index"));
        let (a, b) = (pair.next().expect("a"), pair.next().expect("b"));
        let a = sim.find_object(ids[a]).expect("source");
        let b = sim.find_object(ids[b]).expect("target");
        let want = get_str(row, "a").expect("a");
        let sources = [
            CommandSourceType::FromPlayer,
            CommandSourceType::FromScript,
            CommandSourceType::FromAi,
        ];
        for (command, want) in sources.into_iter().zip(want.split(',')) {
            let got = answers(&mut sim, a, b, command);
            assert_eq!(got.len(), want.len(), "scene {v}");
            for (i, (g, w)) in got.chars().zip(want.chars()).enumerate() {
                if g != w {
                    if wrong[i].0 == 0 {
                        wrong[i].1 = format!("scene {v} {command:?}: want {w} got {g} [{ops}]");
                    }
                    wrong[i].0 += 1;
                }
            }
        }
    }
    let aimed = AIMED
        .iter()
        .map(|n| format!("canDoSpecialPowerAtObject({n})"))
        .chain(
            AIMED
                .iter()
                .map(|n| format!("canDoSpecialPowerAtObject({n}, no source check)")),
        );
    let report: Vec<String> = NAMES
        .iter()
        .map(|n| (*n).to_owned())
        .chain(aimed)
        .zip(&wrong)
        .filter(|(_, w)| w.0 != 0)
        .map(|(name, w)| format!("{name}: {} differ, first {}", w.0, w.1))
        .collect();
    assert!(report.is_empty(), "\n{}", report.join("\n"));
}
