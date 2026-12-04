//! The model bones of every retail template against the reference
//! (`tests/cpp_harness/gen_model_bones_retail.cpp`, vector
//! `docs/golden_vectors/ModelBonesRetail.json`): one count and FNV-1a 64 digest per
//! field over the sorted `field|template=value` lines. Packet: none (device code,
//! slice A3 of `docs/CLIENT_ARCHITECTURE_PLAN.md`); the unit-level cases are in
//! `golden_model_bones.rs`.
//!
//! The templates are asked in their default condition, which is what a drawable has
//! when it is made. A mismatching field names itself in the failure message.
//!
//! Needs the game (`ZH_DIR`, default `$HOME/Games/generalszh`); passes without checking
//! anything when it is absent. `MODEL_BONES_DUMP=<file>` writes the lines for a local
//! diff against the oracle's `ORACLE_DUMP`.

use std::collections::BTreeMap;

use zh_common::golden_json::{extract_vector_lines, get_str, get_u32};
use zh_common::io::file::OsDiskFileHost;
use zh_common::math::Matrix3D;
use zh_logic::combat::turret_ai::WhichTurretType;
use zh_logic::gamelogic::game_engine::{mount_game_archives, GameDataLoader};
use zh_logic::gamelogic::start_files::load_model_bones;
use zh_logic::object::model_bones::{draw_specs, AttachBoneOffsets, DrawableBones};
use zh_logic::rules::model_state::ModelConditionFlags;

const JSON: &str = include_str!("../../../docs/golden_vectors/ModelBonesRetail.json");

fn game_dir() -> Option<String> {
    let dir = std::env::var("ZH_DIR").unwrap_or_else(|_| {
        format!(
            "{}/Games/generalszh",
            std::env::var("HOME").unwrap_or_default()
        )
    });
    std::path::Path::new(&dir)
        .join("INIZH.big")
        .exists()
        .then_some(dir)
}

fn r(v: f32) -> String {
    format!("{:08x}", v.to_bits())
}

fn m(m: &Matrix3D) -> String {
    m.rows
        .iter()
        .flatten()
        .map(|&v| r(v))
        .collect::<Vec<_>>()
        .join(",")
}

#[test]
fn every_retail_template_has_the_reference_bones() {
    let Some(dir) = game_dir() else {
        zh_common::retail_skip!("retail data absent");
        return;
    };
    let fs = mount_game_archives(&OsDiskFileHost, &dir);
    let mut loader = GameDataLoader::new();
    loader.load_startup(&fs);
    let catalog = load_model_bones(&fs, &loader, &dir);
    loader.rules.model_bones = Some(catalog.clone());
    let rules = &loader.rules;

    let mut lines: Vec<String> = Vec::new();
    let mut put = |field: &str, name: &str, value: String| {
        lines.push(format!("{field}|{name}={value}"));
    };
    let default = ModelConditionFlags::default();
    let (mut templates, mut modules) = (0, 0);
    let mut default_kinds: BTreeMap<String, usize> = BTreeMap::new();
    for template in rules.thing_factory.templates_in_first_order() {
        let specs: Vec<_> = draw_specs(rules, template).collect();
        if specs.is_empty() {
            continue;
        }
        let name = template.get_name();
        templates += 1;
        modules += specs.len();
        put("modules", name, specs.len().to_string());
        let (mut models, mut bones) = (String::new(), String::new());
        let scale = template.get_asset_scale();
        for (i, (_, spec)) in specs.iter().enumerate() {
            let Some(state) = spec
                .find_best_info(&default)
                .map(|n| &spec.condition_states[n])
            else {
                models += &format!("{i}=<none>;");
                continue;
            };
            models += &format!("{i}={};", state.model_name.to_ascii_lowercase());
            let kind = match catalog.model_kind(&state.model_name) {
                Some(k) => format!("{k:?}"),
                None => "NoModel".to_owned(),
            };
            *default_kinds.entry(kind).or_default() += 1;
            let mut rows: Vec<String> = catalog
                .state_bones(spec, state, scale)
                .into_iter()
                .flat_map(|b| b.iter())
                .map(|(n, b)| {
                    format!(
                        "{i}:{n}:{}:{};",
                        b.bone_index,
                        b.transform
                            .0
                            .iter()
                            .flatten()
                            .map(|&v| r(v))
                            .collect::<Vec<_>>()
                            .join(",")
                    )
                })
                .collect();
            rows.sort();
            bones += &rows.concat();
        }
        put("models", name, models);
        put("bones", name, bones);

        let drawable = DrawableBones::new(rules, template, default.clone()).unwrap();
        let barrels: String = (0..3)
            .map(|slot| format!("{},", drawable.barrel_count(slot)))
            .collect();
        put("barrels", name, barrels);
        // The catalogue's own view of the same slots agrees with the queries.
        for slot in 0..3 {
            let bones = drawable.barrel_bones(slot);
            assert_eq!(bones.len() as i32, drawable.barrel_count(slot), "{name}");
            if let Some(first) = bones.first() {
                let mut attach = AttachBoneOffsets::new();
                let l = drawable.projectile_launch_offset(
                    slot,
                    0,
                    WhichTurretType::Invalid,
                    &mut attach,
                );
                assert_eq!(l.launch, Some(first.launch), "{name}");
            }
        }
        let mut launch = String::new();
        let mut attach = AttachBoneOffsets::new();
        for slot in 0..3 {
            for barrel in 0..3 {
                let out = drawable.projectile_launch_offset(
                    slot,
                    barrel,
                    WhichTurretType::Invalid,
                    &mut attach,
                );
                match out.launch {
                    Some(l) => launch += &format!("1:{};", m(&l)),
                    None => launch += "0:;",
                }
            }
        }
        put("launch", name, launch);
        for (field, prefix) in [("fire_points", "FIREPOINT"), ("stations", "STATION")] {
            let found = drawable.pristine_bone_transforms(prefix, 1, 64);
            let body: String = found.iter().map(|t| format!("{};", m(t))).collect();
            put(field, name, format!("{}:{body}", found.len()));
        }
    }

    let cov = catalog.coverage();
    eprintln!("model bones: {templates} templates, {modules} draw modules; {cov:?}");
    assert_eq!(cov.templates, templates);
    assert_eq!(cov.draw_modules, modules);
    eprintln!(
        "{} models of other states have no file, {} animations did not load",
        cov.missing_models, cov.missing_animations
    );
    lines.sort();
    if let Ok(path) = std::env::var("MODEL_BONES_DUMP") {
        std::fs::write(path, lines.join("\n") + "\n").unwrap();
    }
    let mut digests: BTreeMap<&str, (u32, u64)> = BTreeMap::new();
    for l in &lines {
        let field = &l[..l.find('|').unwrap()];
        let d = digests.entry(field).or_insert((0, 0xcbf2_9ce4_8422_2325));
        d.0 += 1;
        for &b in l.as_bytes().iter().chain(b"\n") {
            d.1 = (d.1 ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    let expected = extract_vector_lines(JSON);
    assert_eq!(expected.len(), digests.len());
    for e in expected {
        let field = get_str(e, "field").unwrap();
        let (count, digest) = digests[field];
        assert_eq!(get_u32(e, "count"), Some(count), "{field}: count");
        assert_eq!(
            get_str(e, "digest"),
            Some(format!("{digest:016x}").as_str()),
            "{field}: digest"
        );
    }
    // The corpus: the default states of the model draw modules. 16 name a model with no
    // file: two `null` projectiles, the seven AI debug tiles, and seven art files
    // the game does not ship. The reference finds no bones for them either (the
    // digests above), as it does not for the 580 modules with no model at all. The
    // other 1989 load, and none lacks its skeleton. States other than the default
    // may name more missing files; the reference does not read them without the
    // condition and neither does a drawable here.
    eprintln!("default states by kind: {default_kinds:?}");
    let count = |k: &str| default_kinds.get(k).copied().unwrap_or(0);
    assert_eq!(count("Missing"), 16, "default models without a file");
    assert_eq!(count("Skeletal"), 1657);
    assert_eq!(count("Plain"), 332);
    assert_eq!(count("NoModel"), 580);
    assert_eq!(cov.no_skeleton, 0, "skeletal models without a hierarchy");
}
