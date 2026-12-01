//! The animation pose and clock against the reference
//! (`tests/cpp_harness/gen_model_draw_retail.cpp`, vector
//! `docs/golden_vectors/ModelPose.json`): for every animation any retail model draw
//! state names, the bone matrices and visibility of `HTreeClass::Anim_Update` at
//! eight frames, with an identity root at scale 1 and a rotated root at scale 1.25,
//! as a digest of their bit patterns; and `Compute_Current_Frame` of three skeletal
//! models in every animation mode, from three start frames, at three frame rate
//! multipliers and eight elapsed times. One count and FNV-1a 64 digest per field
//! over the sorted `field|key=value` lines. Packet: none (device code, slice R1 of
//! `docs/CLIENT_ARCHITECTURE_PLAN.md`).
//!
//! Needs the game (`ZH_DIR`, default `$HOME/Games/generalszh`); passes without
//! checking anything when it is absent. `DUMP_POSE=<file>` writes the lines for a
//! diff with the oracle's `ORACLE_DUMP`.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use zh_assets::w3d::{self, Object};
use zh_client_core::pose::{
    AnimClock, AnimMode, AnimatedSkeleton, Animation, Hierarchy, Matrix3D, Pose, Skeleton,
};
use zh_common::io::archive_file_system::ArchiveFilter;
use zh_common::io::big_file_system::BigFileSystem;
use zh_common::io::file::OsDiskFileHost;
use zh_logic::gamelogic::game_engine::{mount_game_archives, GameDataLoader};
use zh_logic::object::model_bones::draw_specs;

const JSON: &str = include_str!("../../../docs/golden_vectors/ModelPose.json");

/// The `W3DAssetManager`'s on-demand loading of `<stem>.w3d`, the parts this reads.
struct Assets<'a> {
    fs: &'a BigFileSystem,
    dir: &'a str,
    files: BTreeSet<String>,
    hlods: BTreeSet<String>,
    hierarchies: BTreeMap<String, Hierarchy>,
    animations: BTreeMap<String, Animation>,
}

impl<'a> Assets<'a> {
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
        for object in w3d::parse(&bytes).objects {
            match object {
                Object::HLod(h) => {
                    self.hlods.insert(h.name.to_ascii_lowercase());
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
    fn animation(&mut self, name: &str) -> Option<(Animation, Skeleton)> {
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

    fn is_hlod(&mut self, model: &str) -> bool {
        if !self.hlods.contains(model) {
            self.load_file(model.split('.').next().unwrap_or(model));
        }
        self.hlods.contains(model)
    }
}

const ROOT: [[f32; 4]; 3] = [
    [0.8, -0.6, 0.0, 10.0],
    [0.6, 0.8, 0.0, -5.0],
    [0.0, 0.0, 1.0, 3.0],
];

/// FNV-1a 64 over every bone's twelve matrix words (little endian) and visibility.
fn pose_digest(poses: &[Pose]) -> u64 {
    let mut h = common::FNV_BASIS;
    for p in poses {
        for &v in p.transform.0.iter().flatten() {
            h = common::fnv(h, &v.to_bits().to_le_bytes());
        }
        h = common::fnv(h, &[u8::from(p.visible)]);
    }
    h
}

#[test]
fn every_retail_animation_poses_as_the_reference() {
    let Some(dir) = common::game_dir() else {
        eprintln!("retail data absent: skipped");
        return;
    };
    let fs = mount_game_archives(&OsDiskFileHost, &dir);
    let mut loader = GameDataLoader::new();
    loader.load_startup(&fs);
    let rules = &loader.rules;

    // The animations the states name, and the model of the first condition state
    // that names each.
    let mut names: BTreeSet<String> = BTreeSet::new();
    let mut model_of: BTreeMap<String, String> = BTreeMap::new();
    for template in rules.thing_factory.templates_in_first_order() {
        for (_, spec) in draw_specs(rules, template) {
            for st in &spec.condition_states {
                for a in &st.animations {
                    names.insert(a.clone());
                    if !st.model_name.is_empty() {
                        model_of
                            .entry(a.clone())
                            .or_insert_with(|| st.model_name.clone());
                    }
                }
            }
            for t in &spec.transitions {
                names.extend(t.info.animations.iter().cloned());
            }
        }
    }

    let mut assets = Assets {
        fs: &fs,
        dir: &dir,
        files: BTreeSet::new(),
        hlods: BTreeSet::new(),
        hierarchies: BTreeMap::new(),
        animations: BTreeMap::new(),
    };
    let mut lines = Vec::new();
    let (mut posed, mut missing, mut time_coded) = (0, 0, 0);
    let mut clock_candidates: Vec<(String, String, Animation)> = Vec::new();
    let mut root = Matrix3D::IDENTITY;
    root.0 = ROOT;
    for name in &names {
        let Some((animation, skeleton)) = assets.animation(name) else {
            lines.push(format!("pose|{name}=noanim"));
            missing += 1;
            continue;
        };
        let n = animation.num_frames as i32;
        let mut v = format!(
            "frames={n},rate={:08x},pivots={},bones={};",
            (animation.frame_rate as f32).to_bits(),
            skeleton.num_bones(),
            skeleton.num_bones()
        );
        let nf = n as f32;
        let frames = [
            0.0f32,
            0.25,
            1.0,
            2.5,
            nf / 2.0,
            nf - 1.5,
            (n - 1) as f32,
            nf - 0.25,
        ];
        for cfg in 0..2 {
            let mut skeleton = skeleton.clone();
            if cfg == 1 {
                skeleton.scale(1.25);
            }
            let posed_skeleton = AnimatedSkeleton::new(&skeleton, Some(&animation));
            for f in frames {
                if f < 0.0 || f > (n - 1) as f32 {
                    continue;
                }
                let at = if cfg == 1 { &root } else { &Matrix3D::IDENTITY };
                let poses = posed_skeleton.evaluate(at, f);
                v += &format!("{cfg}@{:08x}:{:016x};", f.to_bits(), pose_digest(&poses));
            }
        }
        lines.push(format!("pose|{name}={v}"));
        posed += 1;
        time_coded += usize::from(matches!(
            animation.channels,
            zh_assets::w3d::anim::Channels::TimeCoded { .. }
        ));
        if clock_candidates.len() < 3 && n > 1 {
            if let Some(model) = model_of.get(name) {
                clock_candidates.push((name.clone(), model.clone(), animation));
            }
        }
    }
    assert_eq!((names.len(), posed, missing), (3146, 3093, 53));
    eprintln!("{time_coded} of {posed} animations are time coded");

    // The clock of the first three animations that have a model; a model that is not
    // an HLOD is skipped, as the reference does, without making up for it.
    let mut clocked = 0;
    for (_, model, animation) in &clock_candidates {
        if !assets.is_hlod(model) {
            continue;
        }
        let n = animation.num_frames;
        let rate = animation.frame_rate as f32;
        let mut v = format!("frames={n};");
        for mode in [
            AnimMode::Manual,
            AnimMode::Loop,
            AnimMode::Once,
            AnimMode::LoopPingPong,
            AnimMode::LoopBackwards,
            AnimMode::OnceBackwards,
        ] {
            for start in [0, n as i32 - 1, n as i32 / 2] {
                for mult in [1.0f32, 0.5, 1.7] {
                    let mut clock = AnimClock::new(start as f32, mode, 0);
                    clock.frame_rate_multiplier = mult;
                    v += &format!(
                        "{}/{start}/{:08x}{}",
                        mode as i32,
                        mult.to_bits(),
                        if clock.is_complete(n) { "!" } else { ":" }
                    );
                    for ms in [0u32, 1, 16, 33, 100, 1000, 5000, 123457] {
                        let (frame, dir) = clock.current_frame(n, rate, ms);
                        v += &format!("{:08x},{:08x};", frame.to_bits(), dir.to_bits());
                    }
                }
            }
        }
        lines.push(format!(
            "clock|{model}|{}.{}={v}",
            animation.hierarchy_name, animation.name
        ));
        clocked += 1;
    }
    assert_eq!(clocked, 3);
    common::check_digests("POSE", lines, JSON);
}
