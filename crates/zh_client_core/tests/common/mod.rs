//! Shared by the golden suites: the game directory and the digest comparison.
#![allow(dead_code)]

use std::collections::BTreeMap;

use zh_common::golden_json::{extract_vector_lines, get_str, get_u32};

/// The game directory, if the retail data is installed (`ZH_DIR`, default
/// `$HOME/Games/generalszh`).
pub fn game_dir() -> Option<String> {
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

pub fn fnv(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    h
}

pub const FNV_BASIS: u64 = 0xcbf2_9ce4_8422_2325;

/// Sorts `field|key=value` lines and compares the count and FNV-1a 64 digest of each
/// field with the reference's JSON. `DUMP_<tag>` names a file for the lines, to diff
/// against the oracle's `ORACLE_DUMP`.
pub fn check_digests(tag: &str, mut lines: Vec<String>, json: &str) {
    lines.sort();
    if let Ok(path) = std::env::var(format!("DUMP_{tag}")) {
        std::fs::write(path, lines.join("\n") + "\n").unwrap();
    }
    let mut digests: BTreeMap<&str, (u32, u64)> = BTreeMap::new();
    for l in &lines {
        let field = &l[..l.find('|').unwrap()];
        let d = digests.entry(field).or_insert((0, FNV_BASIS));
        d.0 += 1;
        d.1 = fnv(d.1, l.as_bytes());
        d.1 = fnv(d.1, b"\n");
    }
    let expected = extract_vector_lines(json);
    assert_eq!(expected.len(), digests.len(), "fields: {digests:?}");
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
