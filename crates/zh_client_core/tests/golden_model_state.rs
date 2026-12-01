//! The condition states of every retail model draw module against the reference
//! (`tests/cpp_harness/gen_model_draw_retail.cpp`, vector
//! `docs/golden_vectors/ModelState.json`): what `W3DModelDrawModuleData` parsed
//! (states, transition keys, animations, ignored flags), the state `findBestInfo`
//! chooses for twenty flag sets per module, and the transition states
//! `findTransitionForSig` finds between states. One count and FNV-1a 64 digest per
//! field over the sorted `field|template=value` lines. Packet: none (device code,
//! slice R1 of `docs/CLIENT_ARCHITECTURE_PLAN.md`).
//!
//! The flag sets are made the way the oracle makes them: from a xorshift64* stream
//! seeded with the FNV-1a 64 of `<template>#<module>`. Needs the game (`ZH_DIR`,
//! default `$HOME/Games/generalszh`); passes without checking anything when it is
//! absent. `DUMP_STATE=<file>` writes the lines for a diff with `ORACLE_DUMP`.

mod common;

use zh_common::io::file::OsDiskFileHost;
use zh_logic::gamelogic::game_engine::{mount_game_archives, GameDataLoader};
use zh_logic::object::model_bones::draw_specs;
use zh_logic::object::model_draw::{ModelConditionBoneSpec, ModelDrawSpec};
use zh_logic::rules::model_state::{ModelConditionFlags, MODELCONDITION_COUNT};

const JSON: &str = include_str!("../../../docs/golden_vectors/ModelState.json");

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(2685821657736338717)
    }
}

fn bits_text(f: &ModelConditionFlags) -> String {
    (0..MODELCONDITION_COUNT)
        .filter(|&i| f.test(i as i32) != 0)
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join(".")
}

/// The flag sets the oracle asks of one module.
fn flag_sets(spec: &ModelDrawSpec, seed: &str) -> Vec<ModelConditionFlags> {
    let mut sets = vec![ModelConditionFlags::default()];
    for st in spec.condition_states.iter().take(8) {
        sets.push(st.conditions_yes[0].clone());
    }
    let universe: Vec<i32> = (0..MODELCONDITION_COUNT as i32)
        .filter(|&b| {
            spec.ignore_condition_states.test(b) != 0
                || spec
                    .condition_states
                    .iter()
                    .any(|st| st.conditions_yes.iter().any(|y| y.test(b) != 0))
        })
        .collect();
    let mut rng = Rng(common::fnv(common::FNV_BASIS, seed.as_bytes()));
    while sets.len() < 20 {
        let mut f = ModelConditionFlags::default();
        for &b in &universe {
            if rng.next() % 3 == 0 {
                f.set(b, 1);
            }
        }
        if rng.next() % 4 == 0 {
            f.set((rng.next() % MODELCONDITION_COUNT as u64) as i32, 1);
        }
        sets.push(f);
    }
    sets
}

fn anims(st: &ModelConditionBoneSpec) -> String {
    st.animations.join("+")
}

#[test]
fn every_retail_module_picks_the_reference_states() {
    let Some(dir) = common::game_dir() else {
        eprintln!("retail data absent: skipped");
        return;
    };
    let fs = mount_game_archives(&OsDiskFileHost, &dir);
    let mut loader = GameDataLoader::new();
    loader.load_startup(&fs);
    let rules = &loader.rules;

    let mut lines = Vec::new();
    let (mut templates, mut modules) = (0, 0);
    for template in rules.thing_factory.templates_in_first_order() {
        let specs: Vec<_> = draw_specs(rules, template).collect();
        if specs.is_empty() {
            continue;
        }
        let name = template.get_name();
        templates += 1;
        let (mut states, mut picks, mut trans) = (String::new(), String::new(), String::new());
        for (i, (_, spec)) in specs.iter().enumerate() {
            modules += 1;
            states += &format!("{i}{{");
            for (j, st) in spec.condition_states.iter().enumerate() {
                states += &format!("{j},{},[", st.model_name);
                for y in &st.conditions_yes {
                    states += &format!("{}/", bits_text(y));
                }
                states += &format!(
                    "],{},{},{};",
                    st.transition_key,
                    st.allow_to_finish_key,
                    anims(st)
                );
            }
            let default = spec.default_state.map_or(-1, |d| d as i64);
            states += &format!(
                "default={default};ignore={};",
                bits_text(&spec.ignore_condition_states)
            );
            let mut tr: Vec<String> = spec
                .transitions
                .iter()
                .map(|t| {
                    format!(
                        "{}>{}:{}:{};",
                        t.from,
                        t.to,
                        t.info.model_name,
                        anims(&t.info)
                    )
                })
                .collect();
            tr.sort();
            states += &tr.concat();
            states += "}";

            picks += &format!("{i}:");
            for f in flag_sets(spec, &format!("{name}#{i}")) {
                match spec.find_best_info(&f) {
                    Some(n) => picks += &n.to_string(),
                    None => picks += "-1",
                }
                picks += ",";
            }
            picks += ";";

            trans += &format!("{i}:");
            let cs = &spec.condition_states;
            for a in 0..cs.len().min(40) {
                for b in 0..cs.len().min(40) {
                    let (ka, kb) = (&cs[a].transition_key, &cs[b].transition_key);
                    if a == b || ka.is_empty() || kb.is_empty() {
                        continue;
                    }
                    if let Some(t) = spec.find_transition(ka, kb) {
                        trans += &format!("{a}>{b}={};", spec.transitions[t].info.model_name);
                    }
                }
            }
            trans += ";";
        }
        lines.push(format!("states|{name}={states}"));
        lines.push(format!("pick|{name}={picks}"));
        lines.push(format!("trans|{name}={trans}"));
    }
    assert_eq!((templates, modules), (1772, 2585));
    common::check_digests("STATE", lines, JSON);
}
