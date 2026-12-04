//! Reading every retail file of a kind in place, for the corpus tests.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use zh_common::io::{BigFileSystem, FileInfo};

/// The installed game, or `None` (the tests then skip).
pub fn retail_root() -> Option<PathBuf> {
    let root = std::env::var_os("CNC_GENERALS_ZH_PATH")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join("Games/generalszh")))?;
    if root.join("W3DZH.big").is_file() {
        Some(root)
    } else {
        zh_common::retail_skip!("retail data absent");
        None
    }
}

/// Calls `f(archive, lower-case path, bytes)` for every entry of every archive
/// whose path ends in one of `extensions`, archive by archive in name order.
pub fn each_entry(root: &Path, extensions: &[&str], mut f: impl FnMut(&str, &str, &[u8])) {
    let mut archives = Vec::new();
    for sub in ["", "ZH_Generals"] {
        let Ok(dir) = std::fs::read_dir(root.join(sub)) else {
            continue;
        };
        for e in dir.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.to_ascii_lowercase().ends_with(".big") {
                archives.push(if sub.is_empty() {
                    name
                } else {
                    format!("{sub}/{name}")
                });
            }
        }
    }
    archives.sort();
    for a in archives {
        let bytes = std::fs::read(root.join(&a)).unwrap();
        let archive = BigFileSystem::open_archive_bytes(&a, bytes, FileInfo::default()).unwrap();
        let mut set = BTreeSet::new();
        archive.get_file_list_in_directory("", "*", &mut set);
        let mut names: Vec<(String, String)> = set
            .iter()
            .map(|k| (k.0.to_ascii_lowercase(), k.0.clone()))
            .collect();
        names.sort();
        for (lower, name) in names {
            if extensions.iter().any(|e| lower.ends_with(e)) {
                let file = archive.open_file(&name).expect("listed file opens");
                f(&a, &lower, file.as_bytes());
            }
        }
    }
}

/// Loose files under `root/dir` ending in `extension`, in name order.
pub fn loose_files(root: &Path, dir: &str, extension: &str) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(root.join(dir)) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.to_ascii_lowercase().ends_with(extension) {
                out.push((name, std::fs::read(e.path()).unwrap()));
            }
        }
    }
    out.sort();
    out
}
