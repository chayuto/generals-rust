//! Shared by the golden suites: the game directory and the digest comparison.
#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use zh_assets::w3d::{self, Object};
use zh_client_core::pose::{Animation, Hierarchy, Skeleton};
use zh_common::golden_json::{extract_vector_lines, get_str, get_u32};
use zh_common::io::archive_file_system::ArchiveFilter;
use zh_common::io::big_file_system::BigFileSystem;
use zh_logic::object::model_draw::ModelDrawSpec;
use zh_logic::rules::model_state::{ModelConditionFlags, MODELCONDITION_COUNT};

/// The game directory, if the retail data is installed (`ZH_DIR`, default
/// `$HOME/Games/generalszh`).
pub fn game_dir() -> Option<String> {
    let dir = std::env::var("ZH_DIR").unwrap_or_else(|_| {
        format!(
            "{}/Games/generalszh",
            std::env::var("HOME").unwrap_or_default()
        )
    });
    let found = std::path::Path::new(&dir)
        .join("INIZH.big")
        .exists()
        .then_some(dir);
    if found.is_none() {
        // Fails instead of skipping when ZH_REQUIRE_RETAIL=1.
        zh_common::retail_skip!("the game is not installed");
    }
    found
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

/// The `W3DAssetManager`'s on-demand loading of `<stem>.w3d`, the parts this reads.
pub struct Assets<'a> {
    fs: &'a BigFileSystem,
    dir: &'a str,
    files: BTreeSet<String>,
    hlods: BTreeSet<String>,
    meshes: BTreeSet<String>,
    hierarchies: BTreeMap<String, Hierarchy>,
    animations: BTreeMap<String, Animation>,
}

impl<'a> Assets<'a> {
    pub fn new(fs: &'a BigFileSystem, dir: &'a str) -> Self {
        Self {
            fs,
            dir,
            files: BTreeSet::new(),
            hlods: BTreeSet::new(),
            meshes: BTreeSet::new(),
            hierarchies: BTreeMap::new(),
            animations: BTreeMap::new(),
        }
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        std::fs::read(Path::new(self.dir).join(path.replace('\\', "/")))
            .ok()
            .or_else(|| {
                self.fs
                    .open_file(path, 0, ArchiveFilter::All)
                    .map(|f| f.as_bytes().to_vec())
            })
    }

    fn load_file(&mut self, stem: &str) {
        if !self.files.insert(stem.to_owned()) {
            return;
        }
        let Some(bytes) = self
            .read(&format!("Data\\English\\Art\\W3D\\{stem}.w3d"))
            .or_else(|| self.read(&format!("Art\\W3D\\{stem}.w3d")))
        else {
            return;
        };
        let file = w3d::parse(&bytes);
        for object in file.objects {
            match object {
                Object::HLod(h) => {
                    self.hlods.insert(h.name.to_ascii_lowercase());
                }
                Object::Mesh(m) => {
                    let h = &m.header;
                    let name = if h.container_name.is_empty() {
                        h.mesh_name.clone()
                    } else {
                        format!("{}.{}", h.container_name, h.mesh_name)
                    };
                    self.meshes.insert(name.to_ascii_lowercase());
                }
                Object::Box(b) => {
                    self.meshes.insert(b.name.to_ascii_lowercase());
                }
                Object::Hierarchy(t) => {
                    self.hierarchies
                        .entry(t.name.to_ascii_lowercase())
                        .or_insert(t);
                }
                Object::Animation(a) => {
                    let key = format!("{}.{}", a.hierarchy_name, a.name).to_ascii_lowercase();
                    self.animations.entry(key).or_insert(a);
                }
                _ => {}
            }
        }
    }

    /// `Get_HAnim`, which also needs the animation's hierarchy.
    pub fn animation(&mut self, name: &str) -> Option<(Animation, Skeleton)> {
        if !self.animations.contains_key(name) {
            self.load_file(name.split_once('.')?.1);
        }
        let animation = self.animations.get(name)?.clone();
        let tree = animation.hierarchy_name.to_ascii_lowercase();
        if !self.hierarchies.contains_key(&tree) {
            self.load_file(&tree);
        }
        let skeleton = Skeleton::new(self.hierarchies.get(&tree)?);
        Some((animation, skeleton))
    }

    pub fn is_hlod(&mut self, model: &str) -> bool {
        if !self.hlods.contains(model) {
            self.load_file(model.split('.').next().unwrap_or(model));
        }
        self.hlods.contains(model)
    }

    /// Whether `Create_Render_Obj(model)` finds a mesh or collision box of that name in
    /// the model's file (a render object that is not an `HLodClass`).
    pub fn is_mesh(&mut self, model: &str) -> bool {
        // `NULL` is the asset manager's own empty render object.
        if model == "null" {
            return true;
        }
        if !self.meshes.contains(model) {
            self.load_file(model.split('.').next().unwrap_or(model));
        }
        self.meshes.contains(model)
    }
}

pub struct Rng(u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(2685821657736338717)
    }
}

/// The flag sets the oracle asks of one module.
pub fn flag_sets(spec: &ModelDrawSpec, seed: &str) -> Vec<ModelConditionFlags> {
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
    let mut rng = Rng(fnv(FNV_BASIS, seed.as_bytes()));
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
