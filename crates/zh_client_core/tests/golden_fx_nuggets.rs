//! The particle and scorch nuggets of every retail `FXList` against the reference
//! (`tests/cpp_harness/gen_fx_nuggets.cpp`, vector `docs/golden_vectors/FxNuggets.json`): each
//! list's `ParticleSystem` and `TerrainScorch` nuggets run with `doFXPos` at a rotated,
//! translated transform with a caller's radius, then 30 logic frames; one FNV-1a 64 digest per
//! list over the systems made (position, delay, transform, volume) and the particles.
//!
//! Needs the game (`ZH_DIR`, default `$HOME/Games/generalszh`); passes without checking
//! anything when it is absent. `FX_NUGGETS_DUMP=<file>` writes one line per list and frame.

use std::io::Write;

use zh_assets::client_ini::fx_list::FxNugget;
use zh_client_core::fx_nuggets::{do_fx_pos, FxContext, FxHost, TracerRequest};
use zh_client_core::particle_sys::{NoHost, ParticleSystemManager};
use zh_common::golden_json::{extract_vector_lines, get_str, get_u32, get_u64};
use zh_common::io::file::OsDiskFileHost;
use zh_common::math::{Coord3D, Matrix3D, RGBColor};
use zh_common::types::{Int, Real, UnsignedInt};
use zh_logic::gamelogic::game_engine::{mount_game_archives, GameDataLoader};

const VECTORS: &str = include_str!("../../../docs/golden_vectors/FxNuggets.json");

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
    fn u32(&mut self, v: u32) {
        for i in 0..4 {
            self.0 = (self.0 ^ u64::from((v >> (8 * i)) & 0xff)).wrapping_mul(0x100_0000_01b3);
        }
    }
    fn r(&mut self, v: Real) {
        self.u32(v.to_bits());
    }
}

/// A host that does nothing: the oracle's scorch is a no-op and ground is at height 0.
struct Quiet;
impl FxHost for Quiet {
    fn play_sound(&mut self, _: &str, _: Option<&Coord3D>, _: Option<Int>) {}
    fn create_tracer(&mut self, _: &TracerRequest) {}
    fn create_light_pulse(
        &mut self,
        _: &Coord3D,
        _: &RGBColor,
        _: Real,
        _: Real,
        _: UnsignedInt,
        _: UnsignedInt,
    ) {
    }
    fn shake_view(&mut self, _: &Coord3D, _: Int) {}
    fn add_scorch(&mut self, _: &Coord3D, _: Real, _: Int) {}
    fn layer_height(&self, _: &Coord3D) -> Real {
        0.0
    }
}

fn digest_frame(f: &mut Fnv, mgr: &ParticleSystemManager, system_state: bool) -> u32 {
    f.u32(mgr.particle_count());
    f.u32(mgr.particle_system_count() as u32);
    for &id in mgr.system_ids() {
        f.u32(id);
        f.u32(mgr.system_particle_count(id) as u32);
        let s = mgr.system(id).unwrap();
        if system_state {
            let p = s.position();
            f.r(p.x);
            f.r(p.y);
            f.r(p.z);
            f.u32(s.delay_left);
            f.u32(u32::from(s.is_local_identity));
            f.u32(s.attached_to_object);
            for r in 0..3 {
                for c in 0..4 {
                    f.r(s.local_transform.rows[r][c]);
                }
            }
            f.r(s.t.emission_volume[0]);
        }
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
    mgr.particle_count()
}

#[test]
fn fx_list_particle_and_scorch_nuggets_match_the_reference() {
    let Some(dir) = game_dir() else {
        zh_common::retail_skip!("retail data absent");
        return;
    };
    let fs = mount_game_archives(&OsDiskFileHost, &dir);
    let mut loader = GameDataLoader::new();
    loader.load_startup(&fs);
    let client = &loader.stores.client;

    let mut mgr = ParticleSystemManager::new();
    for (n, t) in &client.particle_systems {
        mgr.add_template(n, t.clone());
    }
    mgr.settings.max_particle_count = 2500;

    let lines = extract_vector_lines(VECTORS);
    let mut dump = std::env::var("FX_NUGGETS_DUMP")
        .ok()
        .map(|p| std::fs::File::create(p).unwrap());
    let mut bad: Vec<String> = Vec::new();
    let mut seen = 0usize;
    let mut total = 0u64;
    for (i, (name, list)) in client.fx_lists.iter().enumerate() {
        let used: Vec<&FxNugget> = list
            .nuggets
            .iter()
            .filter(|n| matches!(n, FxNugget::ParticleSystem(_) | FxNugget::TerrainScorch(_)))
            .collect();
        if used.is_empty() {
            continue;
        }
        let want = lines[seen];
        seen += 1;
        assert_eq!(get_u32(want, "i"), Some(i as u32), "list order");
        mgr.reset();
        mgr.rng.init_random_with_seed(9000 + i as u32);
        let frame0 = 2000;
        mgr.frame = frame0;
        let mut mtx = Matrix3D::identity();
        mtx.rotate_z(0.6);
        mtx.rotate_x(0.2);
        mtx.set_x_translation(300.0 + i as Real);
        mtx.set_y_translation(400.0);
        mtx.set_z_translation(20.0);
        let pos = Coord3D::new(300.0 + i as Real, 400.0, 20.0);
        let ctx = FxContext { logic_frame: 0 };
        for n in &used {
            do_fx_pos(
                n,
                &mut mgr,
                &mut Quiet,
                &ctx,
                Some(&pos),
                Some(&mtx),
                0.0,
                None,
                25.0,
            );
        }
        let mut f = Fnv(0xcbf2_9ce4_8422_2325);
        digest_frame(&mut f, &mgr, true);
        let (mut peak, mut t, mut last) = (0u32, 0u64, 0u32);
        for fr in 0..30 {
            mgr.frame = frame0 + 1 + fr;
            mgr.update(&NoHost);
            let n = digest_frame(&mut f, &mgr, false);
            peak = peak.max(n);
            t += u64::from(n);
            last = n;
            if let Some(file) = dump.as_mut() {
                writeln!(file, "{name} {fr} {n} {:016x}", f.0).unwrap();
            }
        }
        total += t;
        let got = (peak, t, last, f.0);
        let wanted = (
            get_u32(want, "peak").unwrap(),
            get_u64(want, "total").unwrap(),
            get_u32(want, "final").unwrap(),
            u64::from_str_radix(get_str(want, "fnv").unwrap(), 16).unwrap(),
        );
        if got != wanted {
            bad.push(format!("{i} {name}: got {got:?}, want {wanted:?}"));
        }
    }
    let shown: Vec<&String> = bad.iter().take(8).collect();
    assert!(
        bad.is_empty(),
        "{} of {seen} lists differ; first: {shown:#?}",
        bad.len()
    );
    assert_eq!(seen, get_u32(VECTORS, "ran").unwrap() as usize, "lists run");
    assert_eq!(
        total,
        get_u64(VECTORS, "grand_total").unwrap(),
        "particle-frames"
    );
}
