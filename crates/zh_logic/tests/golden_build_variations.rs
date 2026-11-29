//! Build variations against the reference `ThingFactory::newObject`
//! (`tests/cpp_harness/gen_build_variations.cpp`): which template each creation
//! makes and the logic random seed afterwards, whichever way the sim is asked.

use zh_common::golden_json::get_str;
use zh_common::ini::IniLoadType;
use zh_common::math::Coord3D;
use zh_common::types::TeamId;
use zh_logic::gamelogic::game_engine::GameDataLoader;
use zh_logic::sim::{SimApi, SimContext, SimView};

const GOLDEN: &str = include_str!("../../../docs/golden_vectors/BUILD_VARIATIONS.json");

#[test]
fn golden_build_variations() {
    let head = GOLDEN.lines().next().expect("head");
    let ini = get_str(head, "ini").expect("ini").replace("\\n", "\n");
    let mut loader = GameDataLoader::new();
    loader.load_bytes("bv.ini", ini.as_bytes(), IniLoadType::Overwrite);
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
    for (number, line) in lines.enumerate() {
        let mut words = line.split(' ');
        let seed: u32 = words.next().expect("seed").parse().expect("number");
        sim.world.rng.init_random_with_seed(seed);
        for (n, word) in words.enumerate() {
            let mut parts = word.split(':');
            let mut part = || parts.next().expect("part");
            let (asked, made, crc) = (part(), part(), part());
            let template = sim
                .rules
                .thing_factory
                .find_template_id(asked)
                .expect("template");
            // Both ways in make the draw, and only once.
            let slot = if (number + n) % 2 == 0 {
                sim.spawn_object(template, TeamId(1), Coord3D::default(), 0.0)
            } else {
                sim.factory_new_object(template, TeamId(1))
            };
            let name = sim
                .object(slot)
                .and_then(|o| {
                    o.thing
                        .template_override()
                        .get_final(&sim.rules.thing_factory)
                        .map(|t| t.get_name().to_owned())
                })
                .expect("object");
            assert_eq!(name, made, "case {number}.{n}: {asked}");
            assert_eq!(
                sim.world.rng.get_game_logic_random_seed_crc().to_string(),
                crc,
                "case {number}.{n}: {asked}"
            );
            sim.destroy_object(slot);
            ran += 1;
        }
    }
    assert_eq!(ran, 2400);
}
