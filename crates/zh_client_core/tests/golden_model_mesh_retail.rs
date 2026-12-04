//! The prepared meshes of every model a retail template's default state uses, against the
//! reference (`tests/cpp_harness/gen_model_mesh_retail.cpp`, vector
//! `docs/golden_vectors/ModelMesh.json`): one count and FNV-1a 64 digest per field over
//! the sorted `field|key=value` lines. Packet: none (device code, `R2` of
//! `docs/CLIENT_ARCHITECTURE_PLAN.md`).
//!
//! Needs the game (`ZH_DIR`, default `$HOME/Games/generalszh`); passes without checking
//! anything when it is absent. `MODEL_MESH_DUMP=<file>` writes the lines for a local
//! diff against the oracle's `ORACLE_DUMP`.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use zh_client_core::mesh_prep::digest_lines;
use zh_client_core::model_assets::{ModelAssets, Plain};
use zh_common::golden_json::{extract_vector_lines, get_str, get_u32};
use zh_common::io::archive_file_system::ArchiveFilter;
use zh_common::io::file::OsDiskFileHost;
use zh_logic::gamelogic::game_engine::{mount_game_archives, GameDataLoader};
use zh_logic::object::model_bones::draw_specs;
use zh_logic::rules::model_state::ModelConditionFlags;

const JSON: &str = include_str!("../../../docs/golden_vectors/ModelMesh.json");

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

#[test]
fn every_retail_default_model_has_the_reference_mesh_data() {
    let Some(dir) = game_dir() else {
        zh_common::retail_skip!("retail data absent");
        return;
    };
    let fs = Rc::new(mount_game_archives(&OsDiskFileHost, &dir));
    let mut loader = GameDataLoader::new();
    loader.load_startup(&fs);
    let rules = &loader.rules;

    // The models: the default state of each model draw module.
    let default = ModelConditionFlags::default();
    let mut models = BTreeSet::new();
    let mut templates = 0;
    for template in rules.thing_factory.templates_in_first_order() {
        let mut any = false;
        for (_, spec) in draw_specs(rules, template) {
            if let Some(n) = spec.find_best_info(&default) {
                let name = &spec.condition_states[n].model_name;
                if !name.is_empty() {
                    models.insert(name.to_ascii_lowercase());
                    any = true;
                }
            }
        }
        templates += usize::from(any);
    }

    let reader = Rc::clone(&fs);
    let mut assets = ModelAssets::new(move |path: &str| {
        reader
            .open_file(path, 0, ArchiveFilter::All)
            .map(|f| f.as_bytes().to_vec())
    });
    let mut lines: Vec<String> = Vec::new();
    let mut meshes: BTreeMap<String, ()> = BTreeMap::new();
    let mut missing = 0;
    let mut push_mesh = |lines: &mut Vec<String>, m: &zh_client_core::mesh_prep::PreparedMesh| {
        let key = m.name.to_ascii_lowercase();
        if meshes.insert(key.clone(), ()).is_none() {
            for (field, value) in digest_lines(m) {
                lines.push(format!("{field}|{key}={value}"));
            }
        }
    };
    for model in &models {
        if let Some(hlod) = assets.hlod(model).cloned() {
            let mut s = String::from("hlod;cur=0;");
            let mut parts = Vec::new();
            for (i, lod) in hlod.lods.iter().enumerate() {
                s += &format!("{i}:{:08x}:", lod.max_screen_size.to_bits());
                for sub in &lod.models {
                    let name = sub.name.to_ascii_lowercase();
                    if let Some(p) = assets.sub_object(&name) {
                        s += &format!("{name}@{}#{},", sub.bone_index, p.class_id());
                        parts.push(p);
                    }
                }
                s += ";";
            }
            s += "add:";
            for sub in hlod.aggregates.iter().flat_map(|a| &a.models) {
                let name = sub.name.to_ascii_lowercase();
                if let Some(p) = assets.sub_object(&name) {
                    s += &format!("{name}@{}#{},", sub.bone_index, p.class_id());
                    parts.push(p);
                }
            }
            lines.push(format!("lods|{model}={s}"));
            for p in parts {
                if let Plain::Mesh(m) = p {
                    push_mesh(&mut lines, &m);
                }
            }
        } else if let Some(p) = assets
            .sub_object(model)
            // The reference makes no render object of a particle emitter by this call.
            .filter(|p| p.class_id() != zh_client_core::model_assets::CLASSID_PARTICLEEMITTER)
        {
            lines.push(format!("lods|{model}=plain:{model}#{}", p.class_id()));
            if let Plain::Mesh(m) = p {
                push_mesh(&mut lines, &m);
            }
        } else {
            missing += 1;
        }
    }
    eprintln!(
        "templates={templates} models={} missing_models={missing} meshes={}",
        models.len(),
        meshes.len()
    );

    lines.sort();
    if let Ok(path) = std::env::var("MODEL_MESH_DUMP") {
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
    assert_eq!(expected.len(), digests.len(), "fields");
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
}
