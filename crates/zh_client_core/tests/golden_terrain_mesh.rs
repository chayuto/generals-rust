//! The terrain mesh of `zh_client_core::terrain_mesh` against the reference
//! (`tests/cpp_harness/gen_terrain_mesh.cpp`, vector `docs/golden_vectors/TerrainMesh.json`):
//! one count and FNV-1a 64 digest per field over the sorted `field|map=value` lines of every
//! retail map, where a map's value is itself a digest of its vertex floats and colours. A
//! mismatching field names itself in the failure message. The vector holds hashes and counts only.
//!
//! Needs the game (`CNC_GENERALS_ZH_PATH`, default `$HOME/Games/generalszh`); passes without
//! checking anything when it is absent. Set `ZH_TERRAIN_LINES=<file>` to write the per-map lines
//! (hashes only) for comparing with the oracle's `ZH_ORACLE_LINES`.

#[path = "../../zh_assets/tests/support/mod.rs"]
mod support;

use std::collections::BTreeMap;

use support::{each_entry, retail_root};
use zh_assets::map;
use zh_client_core::terrain_mesh::{build_terrain_mesh, tile_indices, MeshOptions};
use zh_common::golden_json::{extract_vector_lines, get_str, get_u32};

const JSON: &str = include_str!("../../../docs/golden_vectors/TerrainMesh.json");

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn floats(v: impl Iterator<Item = f32>) -> String {
    let bytes: Vec<u8> = v.flat_map(|f| f.to_bits().to_le_bytes()).collect();
    format!("{:016x}", fnv(&bytes))
}

fn lines_of(key: &str, m: &map::MapVisual, lines: &mut Vec<String>) {
    let mesh = build_terrain_mesh(m, MeshOptions::default()).unwrap();
    let a = &mesh.atlas;
    let pos = |p: &[(i32, i32)]| {
        p.iter()
            .map(|(x, y)| format!("{x}x{y};"))
            .collect::<String>()
    };
    let mut put = |field: &str, value: String| lines.push(format!("{field}|{key}={value}"));
    put(
        "atlas",
        format!(
            "{}|{}|{},{},{}",
            pos(&a.class_pos),
            pos(&a.edge_class_pos),
            a.used_height,
            a.tex_height,
            a.edge_used_height
        ),
    );
    put(
        "counts",
        format!("{},{},{}", mesh.cells_x, mesh.cells_y, mesh.vertices.len()),
    );
    put(
        "positions",
        floats(mesh.vertices.iter().flat_map(|v| [v.x, v.y, v.z])),
    );
    let d: Vec<u8> = mesh
        .vertices
        .iter()
        .flat_map(|v| v.diffuse.to_le_bytes())
        .collect();
    put("diffuse", format!("{:016x}", fnv(&d)));
    put(
        "uv_base",
        floats(mesh.vertices.iter().flat_map(|v| [v.u1, v.v1])),
    );
    put(
        "uv_blend",
        floats(mesh.vertices.iter().flat_map(|v| [v.u2, v.v2])),
    );
}

/// Writes the retail maps as `0.map`, `1.map`, ... and `index.txt` for the oracle:
/// `ZH_DUMP_MAPS_DIR=<dir> cargo test -p zh_client_core --test golden_terrain_mesh -- --ignored dump_maps`.
#[test]
#[ignore]
fn dump_maps() {
    let (Some(root), Ok(dir)) = (retail_root(), std::env::var("ZH_DUMP_MAPS_DIR")) else {
        return;
    };
    let mut index = String::new();
    let mut n = 0;
    each_entry(&root, &[".map"], |archive, path, data| {
        std::fs::write(format!("{dir}/{n}.map"), data).unwrap();
        index += &format!("{archive}:{path}\n");
        n += 1;
    });
    std::fs::write(format!("{dir}/index.txt"), index).unwrap();
    eprintln!("dumped {n} maps");
}

#[test]
fn terrain_mesh_matches_the_reference_for_every_retail_map() {
    let Some(root) = retail_root() else { return };
    let mut lines: Vec<String> = Vec::new();
    let mut maps = 0;
    each_entry(&root, &[".map"], |archive, path, data| {
        let key = format!("{archive}:{path}");
        let m = map::parse(&map::decompress(data).unwrap()).unwrap();
        lines_of(&key, &m, &mut lines);
        maps += 1;
    });
    let ib = tile_indices();
    let bytes: Vec<u8> = ib.iter().flat_map(|i| i.to_le_bytes()).collect();
    lines.push(format!("indices|tile={},{:016x}", ib.len(), fnv(&bytes)));
    lines.sort();
    if let Ok(path) = std::env::var("ZH_TERRAIN_LINES") {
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
    eprintln!(
        "terrain mesh: {maps} maps, {} fields match the oracle",
        digests.len()
    );
}
