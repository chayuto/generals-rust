//! The visual map chunks read by `zh_assets::map` against the reference `WorldHeightMap`
//! (`tests/cpp_harness/gen_map_blend.cpp`, vector `docs/golden_vectors/MapBlend.json`):
//! one count and FNV-1a 64 digest per field over the sorted `field|map=value` lines of
//! every retail map. A mismatching field names itself in the failure message.
//!
//! Needs the game (`CNC_GENERALS_ZH_PATH`, default `$HOME/Games/generalszh`); passes
//! without checking anything when it is absent.

mod support;

use std::collections::BTreeMap;

use support::{each_entry, retail_root};
use zh_assets::map;
use zh_common::golden_json::{extract_vector_lines, get_str, get_u32};

const JSON: &str = include_str!("../../../docs/golden_vectors/MapBlend.json");

fn r(v: f32) -> String {
    format!("{:08x}", v.to_bits())
}

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn shorts(v: &[i16]) -> String {
    let bytes: Vec<u8> = v.iter().flat_map(|s| s.to_le_bytes()).collect();
    format!("{:016x}", fnv(&bytes))
}

#[test]
fn visual_map_chunks_match_the_reference_loader() {
    let Some(root) = retail_root() else { return };
    let mut lines: Vec<String> = Vec::new();
    let mut maps = 0;
    each_entry(&root, &[".map"], |archive, path, data| {
        let key = format!("{archive}:{path}");
        let m = map::parse(&map::decompress(data).unwrap()).unwrap();
        let (hm, b) = (m.height_map.unwrap(), m.blend_tile_data.unwrap());
        let mut put = |field: &str, value: String| lines.push(format!("{field}|{key}={value}"));
        put(
            "size",
            format!(
                "{},{},{},{}",
                b.width, b.height, hm.border_size, b.data_size
            ),
        );
        put(
            "boundaries",
            hm.boundaries
                .iter()
                .map(|(x, y)| format!("{x}x{y};"))
                .collect(),
        );
        put("heights", format!("{:016x}", fnv(&hm.data)));
        put("tile_ndxes", shorts(&b.tile_ndxes));
        put("blend_tile_ndxes", shorts(&b.blend_tile_ndxes));
        put("extra_blend_tile_ndxes", shorts(&b.extra_blend_tile_ndxes));
        put("cliff_info_ndxes", shorts(&b.cliff_info_ndxes));
        put(
            "cell_cliff_state",
            format!("{:016x}", fnv(&b.cell_cliff_state)),
        );
        put(
            "counts",
            format!(
                "{},{},{},{},{},{}",
                b.num_bitmap_tiles,
                b.num_blended_tiles,
                b.num_cliff_info,
                b.texture_classes.len(),
                b.num_edge_tiles,
                b.edge_texture_classes.len()
            ),
        );
        let classes = |v: &[map::TextureClass]| -> String {
            v.iter()
                .map(|t| format!("{},{},{},{};", t.first_tile, t.num_tiles, t.width, t.name))
                .collect()
        };
        put("texture_classes", classes(&b.texture_classes));
        put("edge_texture_classes", classes(&b.edge_texture_classes));
        put(
            "blended_tiles",
            b.blended_tiles[1..]
                .iter()
                .map(|t| {
                    format!(
                        "{},{},{},{},{},{},{},{};",
                        t.blend_ndx,
                        t.horiz,
                        t.vert,
                        t.right_diagonal,
                        t.left_diagonal,
                        t.inverted,
                        t.long_diagonal,
                        t.custom_blend_edge_class
                    )
                })
                .collect(),
        );
        put(
            "cliff_info",
            b.cliff_info[1..]
                .iter()
                .map(|c| {
                    let uv = [c.u0, c.v0, c.u1, c.v1, c.u2, c.v2, c.u3, c.v3]
                        .map(r)
                        .join(",");
                    format!(
                        "{},{uv},{},{};",
                        c.tile_index,
                        u8::from(c.flip),
                        u8::from(c.mutant)
                    )
                })
                .collect(),
        );
        let l = m.lighting.unwrap();
        let mut s = format!("{};", l.time_of_day);
        for i in 0..4 {
            for j in 0..3 {
                for v in [&l.terrain_lighting[i][j], &l.terrain_objects_lighting[i][j]] {
                    let all = [v.ambient, v.diffuse, v.light_pos].concat();
                    let f = all.iter().map(|&x| r(x)).collect::<Vec<_>>().join(",");
                    s += &format!("{f};");
                }
            }
        }
        put("lighting", s);
        maps += 1;
    });

    lines.sort();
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
        "map blend: {maps} maps, {} fields match the oracle",
        digests.len()
    );
}
