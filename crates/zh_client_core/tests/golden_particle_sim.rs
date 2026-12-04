//! The particle simulation against the reference `ParticleSystemManager`
//! (`tests/cpp_harness/gen_particle_sim.cpp`, vector `docs/golden_vectors/ParticleSim.json`):
//! every retail `ParticleSystem` template alone for 120 frames, then all of them together
//! under particle limits and LOD rules. One FNV-1a 64 digest per run over the particle and
//! system counts and each particle's position, velocity, size, angle, alpha and colour after
//! every frame.
//!
//! Needs the game (`ZH_DIR`, default `$HOME/Games/generalszh`); passes without checking
//! anything when it is absent. `PARTICLE_SIM_DUMP=<file>` writes one line per template and
//! frame for a local diff against the oracle's `ORACLE_DUMP`.

use std::io::Write;

use zh_client_core::particle_sys::{NoHost, ParticleSystemManager};
use zh_common::golden_json::{extract_vector_lines, get_str, get_u32, get_u64};
use zh_common::io::file::OsDiskFileHost;
use zh_common::math::Coord3D;
use zh_common::types::{Int, Real};
use zh_logic::gamelogic::game_engine::{mount_game_archives, GameDataLoader};

const VECTORS: &str = include_str!("../../../docs/golden_vectors/ParticleSim.json");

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

struct Fnv(u64);
impl Fnv {
    fn new() -> Self {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
    fn u32(&mut self, v: u32) {
        for i in 0..4 {
            self.0 = (self.0 ^ u64::from((v >> (8 * i)) & 0xff)).wrapping_mul(0x100_0000_01b3);
        }
    }
    fn r(&mut self, v: Real) {
        self.u32(v.to_bits());
    }
}

#[derive(Default, Debug, PartialEq)]
struct RunResult {
    peak: u32,
    total: u64,
    last: u32,
    fnv: u64,
}

struct Lod {
    max_count: Int,
    min_priority: Int,
    skip_priority: Int,
    skip_mask: Int,
}

fn run(
    mgr: &mut ParticleSystemManager,
    names: &[&str],
    seed: u32,
    frames: u32,
    lod: &Lod,
    mut dump: Option<(&mut std::fs::File, &str)>,
) -> RunResult {
    mgr.reset();
    mgr.rng.init_random_with_seed(seed);
    mgr.settings.max_particle_count = lod.max_count;
    mgr.settings.min_dynamic_particle_priority = lod.min_priority;
    mgr.settings.min_dynamic_particle_skip_priority = lod.skip_priority;
    mgr.settings.dynamic_particle_skip_mask = lod.skip_mask;
    mgr.settings.num_particle_generations = 0;
    let frame0 = 1000;
    mgr.frame = frame0;
    for (i, name) in names.iter().enumerate() {
        let id = mgr
            .create_particle_system(name, true)
            .expect("template exists");
        let pos = Coord3D::new(
            1000.0 + 37.0 * (i as Real),
            2000.0 + 11.0 * (i as Real),
            50.0,
        );
        mgr.system_mut(id).unwrap().set_position(&pos);
    }
    let mut f = Fnv::new();
    let mut r = RunResult::default();
    for fr in 0..frames {
        mgr.frame = frame0 + 1 + fr;
        mgr.update(&NoHost);
        f.u32(mgr.particle_count());
        f.u32(mgr.particle_system_count() as u32);
        let ids: Vec<u32> = mgr.system_ids().to_vec();
        for id in ids {
            f.u32(id);
            f.u32(mgr.system_particle_count(id) as u32);
            for p in mgr.particles_of(id) {
                for v in [
                    p.pos.x,
                    p.pos.y,
                    p.pos.z,
                    p.vel.x,
                    p.vel.y,
                    p.vel.z,
                    p.size,
                    p.angle_z,
                    p.alpha,
                    p.color.red,
                    p.color.green,
                    p.color.blue,
                ] {
                    f.r(v);
                }
            }
        }
        let n = mgr.particle_count();
        r.peak = r.peak.max(n);
        r.total += u64::from(n);
        r.last = n;
        if let Some((file, label)) = dump.as_mut() {
            writeln!(file, "{label} {fr} {n} {:016x}", f.0).unwrap();
        }
    }
    r.fnv = f.0;
    r
}

fn want(l: &str) -> RunResult {
    RunResult {
        peak: get_u32(l, "peak").unwrap(),
        total: get_u64(l, "total").unwrap(),
        last: get_u32(l, "final").unwrap(),
        fnv: u64::from_str_radix(get_str(l, "fnv").unwrap(), 16).unwrap(),
    }
}

#[test]
fn particle_simulation_matches_the_reference_manager() {
    let Some(dir) = game_dir() else {
        zh_common::retail_skip!("retail data absent");
        return;
    };
    let fs = mount_game_archives(&OsDiskFileHost, &dir);
    let mut loader = GameDataLoader::new();
    loader.load_startup(&fs);
    let templates = &loader.stores.client.particle_systems;

    let mut mgr = ParticleSystemManager::new();
    for (n, t) in templates {
        mgr.add_template(n, t.clone());
    }
    // `std::sort` over the names, as the oracle orders them.
    let names: Vec<&str> = templates.keys().map(String::as_str).collect();

    let lines = extract_vector_lines(VECTORS);
    let alone: Vec<&&str> = lines.iter().filter(|l| l.contains("\"i\":")).collect();
    let all: Vec<&&str> = lines.iter().filter(|l| l.contains("\"max\":")).collect();
    assert_eq!(names.len(), alone.len(), "template count");

    let mut dump = std::env::var("PARTICLE_SIM_DUMP")
        .ok()
        .map(|p| std::fs::File::create(p).unwrap());
    let mut bad: Vec<String> = Vec::new();
    let mut total = 0u64;
    for (i, name) in names.iter().enumerate() {
        let lod = Lod {
            max_count: 2500,
            min_priority: 1,
            skip_priority: 1,
            skip_mask: 0,
        };
        let d = dump.as_mut().map(|f| (f, *name));
        let r = run(&mut mgr, &[name], 5000 + i as u32, 120, &lod, d);
        total += r.total;
        let w = want(alone[i]);
        if r != w {
            bad.push(format!("{i} {name}: got {r:?}, want {w:?}"));
        }
    }
    let shown: Vec<&String> = bad.iter().take(8).collect();
    assert!(
        bad.is_empty(),
        "{} of {} templates differ; first: {shown:#?}",
        bad.len(),
        names.len()
    );
    assert_eq!(
        total,
        get_u64(VECTORS, "alone_total").unwrap(),
        "particle-frames over all templates"
    );

    for (k, l) in all.iter().enumerate() {
        let lod = Lod {
            max_count: get_u32(l, "max").unwrap() as Int,
            min_priority: get_u32(l, "min_priority").unwrap() as Int,
            skip_priority: get_u32(l, "skip_priority").unwrap() as Int,
            skip_mask: get_u32(l, "skip_mask").unwrap() as Int,
        };
        let label = format!("ALL{k}");
        let d = dump.as_mut().map(|f| (f, label.as_str()));
        let r = run(&mut mgr, &names, get_u32(l, "seed").unwrap(), 60, &lod, d);
        assert_eq!(r, want(l), "all templates together, scenario {k}");
    }
}
