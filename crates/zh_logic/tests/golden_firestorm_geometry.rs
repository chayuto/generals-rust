//! `PKT-328`: `FirestormDynamicGeometryInfoUpdate` against vectors from the unmodified
//! reference (`docs/golden_vectors/FirestormDynamicGeometryInfoUpdate.json`, generated
//! by `tests/cpp_harness/gen_firestorm_geometry.cpp`).

use zh_common::golden_json::{get_str, get_u32};
use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::{Int, Relationship, TeamId, UpdateSleepTime};
use zh_common::xfer::{XferCrc, XferLoad, XferSave};
use zh_logic::arena::{ModuleSlot, ObjectSlot};

use zh_logic::sim::{RulesRegistry, SimApi, SimContext, SimView, SimWorld};

fn golden() -> &'static str {
    include_str!("../../../docs/golden_vectors/FirestormDynamicGeometryInfoUpdate.json")
}

fn rules() -> RulesRegistry {
    let line = golden()
        .lines()
        .find(|l| l.starts_with("\"ini\":"))
        .expect("ini line");
    let ini = line["\"ini\":\"".len()..line.rfind('"').expect("quote")].replace("\\n", "\n");
    let mut rules = RulesRegistry::new();
    rules.fx_list_names.insert("FS_FX".to_owned());
    let mut reader = IniReader::new("fs.ini", ini.as_bytes(), IniLoadType::Overwrite);
    rules
        .load_thing_templates_from_ini(&mut reader)
        .expect("objects");
    rules.thing_factory.post_process_load();
    rules
}

fn setup(sim: &mut SimContext) {
    sim.init_partition(
        20.0,
        Region3D {
            lo: Coord3D::new(0.0, 0.0, 0.0),
            hi: Coord3D::new(1000.0, 1000.0, 100.0),
        },
    );
    for (player, team) in [(0, TeamId(3)), (1, TeamId(1)), (2, TeamId(2))] {
        sim.world.player_default_teams.insert(player as Int, team);
        sim.add_player_team(team, player);
    }
    sim.world.set_player_relation(1, 2, Relationship::Enemies);
    sim.world.set_player_relation(2, 1, Relationship::Enemies);
}

fn spawn(sim: &mut SimContext, name: &str, team: TeamId, pos: Coord3D) -> ObjectSlot {
    let tid = sim
        .rules
        .thing_factory
        .find_template_id(name)
        .unwrap_or_else(|| panic!("missing template {name}"));
    sim.spawn_object(tid, team, pos, 0.0)
}

fn find_module(sim: &mut SimContext, owner: ObjectSlot) -> ModuleSlot {
    let key = sim
        .rules
        .name_keys
        .name_to_key("FirestormDynamicGeometryInfoUpdate");
    let obj = sim.world.objects.get(owner).expect("object");
    obj.behaviors
        .iter()
        .map(|&(ms, _)| ms)
        .find(|&ms| {
            sim.world
                .modules
                .payload(ms)
                .is_some_and(|p| p.module_name_key() == key)
        })
        .expect("module")
}

fn dead(sim: &SimContext, o: ObjectSlot) -> u32 {
    u32::from(sim.object(o).expect("object").is_effectively_dead() != 0)
}

fn health(sim: &SimContext, o: ObjectSlot) -> String {
    match sim.object(o).and_then(|r| r.body_slot) {
        Some(ms) => {
            let health = sim
                .world
                .modules
                .payload(ms)
                .and_then(|m| m.as_body())
                .expect("body")
                .get_health();
            format!("{}/{}", health.to_bits(), dead(sim, o))
        }
        None => "-".to_owned(),
    }
}

fn row(sim: &mut SimContext, owner: ObjectSlot, victims: &[ObjectSlot], ret: u32) -> String {
    let fx: String = sim
        .world
        .triggered_fx_lists
        .drain(..)
        .map(|(_, p)| format!("{},{},{};", p.x.to_bits(), p.y.to_bits(), p.z.to_bits()))
        .collect();
    let geometry = sim.object(owner).expect("owner").geometry.clone();
    let created = sim
        .world
        .players
        .player(1)
        .expect("player")
        .academy
        .firestorms_created;
    let mut out = format!(
        "{ret}:{}:{}:{}:{fx}:{created}:{},",
        sim.world.rng.get_game_logic_random_seed_crc(),
        geometry.get_major_radius().to_bits(),
        geometry.get_max_height_above_position().to_bits(),
        health(sim, owner),
    );
    for &v in victims {
        out.push_str(&health(sim, v));
        out.push(',');
    }
    out
}

fn check_save(sim: &mut SimContext, slot: ModuleSlot, line: &str, label: &str) {
    let (mut payload, _ctx, generation) = sim.world.modules.take_payload(slot).expect("payload");
    let mut save = XferSave::new();
    payload.xfer(&mut save, sim).expect("save");
    let hex: String = save.as_bytes().iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(hex, get_str(line, "save").expect("save"), "{label} save");
    let mut crc = XferCrc::new();
    payload.crc(&mut crc);
    assert_eq!(
        crc.get_crc(),
        get_u32(line, "crc").expect("crc"),
        "{label} crc"
    );
    let bytes = save.as_bytes().to_vec();
    payload.xfer(&mut XferLoad::new(&bytes), sim).expect("load");
    let mut again = XferSave::new();
    payload.xfer(&mut again, sim).expect("resave");
    assert_eq!(again.as_bytes(), bytes, "{label} reload");
    sim.world.modules.restore_payload(slot, generation, payload);
}

#[test]
fn firestorm_matches_reference() {
    let mut sim = SimContext::new();
    sim.rules = rules();
    let mut count = 0;
    for line in golden().lines().filter(|l| l.starts_with("{\"variant\"")) {
        let num = |key: &str| get_u32(line, key).unwrap_or_else(|| panic!("{key}"));
        let real = |key: &str| f32::from_bits(num(key));
        let mut world = SimWorld::new();
        world.frame = num("start");
        world.next_object_id = 1;
        world.rng.init_random_with_seed(num("seed"));
        sim.world = world;
        setup(&mut sim);

        let mut victims = Vec::new();
        for item in get_str(line, "victims")
            .expect("victims")
            .split_terminator(';')
        {
            let f: Vec<u32> = item
                .split(',')
                .map(|v| v.parse().expect("number"))
                .collect();
            let pos = Coord3D::new(
                f32::from_bits(f[1]),
                f32::from_bits(f[2]),
                f32::from_bits(f[3]),
            );
            let name = if f[0] == 1 { "FSV_BOX" } else { "FSV_CYL" };
            victims.push(spawn(&mut sim, name, TeamId(2), pos));
        }
        let name = format!("FS_{}", num("variant"));
        let pos = Coord3D::new(real("x"), real("y"), real("z"));
        let owner = spawn(&mut sim, &name, TeamId(1), pos);
        sim.update_partition();
        let module = find_module(&mut sim, owner);
        sim.world.triggered_fx_lists.clear();

        let expected = get_str(line, "rows").expect("rows");
        for (step, expected) in expected.split_terminator('|').enumerate() {
            sim.world.frame = num("start") + 1 + step as u32;
            let mut ret = 0;
            if dead(&sim, owner) == 0 {
                let sleep: UpdateSleepTime = sim
                    .dispatch_module(module, |m, s, c| {
                        m.as_update_mut().expect("update").update(s, c)
                    })
                    .expect("dispatch");
                ret = sleep.0;
            }
            let got = row(&mut sim, owner, &victims, ret);
            assert_eq!(got, expected, "vector {count} ({name}) step {step}");
        }
        check_save(&mut sim, module, line, &format!("vector {count} ({name})"));
        count += 1;
    }
    assert_eq!(count, get_u32(golden(), "vector_count").expect("count"));
}
