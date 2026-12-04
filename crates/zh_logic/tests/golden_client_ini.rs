//! `ParticleSystem`, `FXList` and `MappedImage` as parsed by `zh_assets::client_ini` against
//! the reference parsers (`tests/cpp_harness/gen_client_ini.cpp`, vector
//! `docs/golden_vectors/ClientIni.json`): one count and FNV-1a 64 digest per
//! (category, field) over the sorted `category|entry|field=value` lines. A mismatching
//! field names itself in the failure message.
//!
//! Needs the game (`ZH_DIR`, default `$HOME/Games/generalszh`); passes without checking
//! anything when it is absent. `CLIENT_INI_DUMP=<file>` writes the lines for a local diff
//! against the oracle's `ORACLE_DUMP`.

use std::collections::BTreeMap;

use zh_assets::client_ini::fx_list::FxNugget;
use zh_assets::client_ini::particle::MAX_KEYFRAMES;
use zh_common::golden_json::{get_str, get_u32};
use zh_common::ini::GameClientRandomVariable;
use zh_common::io::file::OsDiskFileHost;
use zh_common::math::{Coord3D, RGBColor};
use zh_logic::gamelogic::game_engine::{mount_game_archives, GameDataLoader};

const VECTORS: &str = include_str!("../../../docs/golden_vectors/ClientIni.json");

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
fn v3(c: &Coord3D) -> String {
    format!("{},{},{}", r(c.x), r(c.y), r(c.z))
}
fn rgb(c: &RGBColor) -> String {
    format!("{},{},{}", r(c.red), r(c.green), r(c.blue))
}
fn rv(v: &GameClientRandomVariable) -> String {
    format!("{},{},{}", v.dist_type as i32, r(v.low), r(v.high))
}

#[test]
fn client_blocks_match_the_reference_parsers() {
    let Some(dir) = game_dir() else {
        zh_common::retail_skip!("retail data absent");
        return;
    };
    let fs = mount_game_archives(&OsDiskFileHost, &dir);
    let mut loader = GameDataLoader::new();
    loader.load_startup(&fs);
    let client = &loader.stores.client;

    let mut lines: Vec<String> = Vec::new();
    let mut put = |cat: &str, name: &str, field: &str, value: String| {
        lines.push(format!("{cat}|{name}|{field}={value}"));
    };

    for (n, t) in &client.particle_systems {
        let mut p = |f: &str, v: String| put("ParticleSystem", n, f, v);
        p("Priority", t.priority.to_string());
        p("IsOneShot", t.is_one_shot.to_string());
        p("Shader", t.shader_type.to_string());
        p("Type", t.particle_type.to_string());
        p("ParticleName", t.particle_type_name.clone());
        p("AngleZ", rv(&t.angle_z));
        p("AngularRateZ", rv(&t.angular_rate_z));
        p("AngularDamping", rv(&t.angular_damping));
        p("VelocityDamping", rv(&t.vel_damping));
        p("Gravity", r(t.gravity));
        p("SlaveSystem", t.slave_system_name.clone());
        p("SlavePosOffset", v3(&t.slave_pos_offset));
        p("PerParticleAttachedSystem", t.attached_system_name.clone());
        p("Lifetime", rv(&t.lifetime));
        p("SystemLifetime", t.system_lifetime.to_string());
        p("Size", rv(&t.start_size));
        p("StartSizeRate", rv(&t.start_size_rate));
        p("SizeRate", rv(&t.size_rate));
        p("SizeRateDamping", rv(&t.size_rate_damping));
        p("VolParticleDepth", t.volume_particle_depth.to_string());
        p("ColorScale", rv(&t.color_scale));
        p("BurstDelay", rv(&t.burst_delay));
        p("BurstCount", rv(&t.burst_count));
        p("InitialDelay", rv(&t.initial_delay));
        p("DriftVelocity", v3(&t.drift_velocity));
        p("VelocityType", t.emission_velocity_type.to_string());
        p("VolumeType", t.emission_volume_type.to_string());
        p("IsHollow", t.is_emission_volume_hollow.to_string());
        p("IsGroundAligned", t.particle_alignment.to_string());
        p(
            "IsEmitAboveGroundOnly",
            t.is_emit_above_ground_only.to_string(),
        );
        p(
            "IsParticleUpTowardsEmitter",
            t.is_particle_up_towards_emitter.to_string(),
        );
        p("WindMotion", t.wind_motion.to_string());
        p(
            "WindAngleChange",
            format!(
                "{},{}",
                r(t.wind_angle_change_min),
                r(t.wind_angle_change_max)
            ),
        );
        p(
            "WindPingPongStart",
            format!(
                "{},{}",
                r(t.wind_motion_start_angle_min),
                r(t.wind_motion_start_angle_max)
            ),
        );
        p(
            "WindPingPongEnd",
            format!(
                "{},{}",
                r(t.wind_motion_end_angle_min),
                r(t.wind_motion_end_angle_max)
            ),
        );
        let (mut alpha, mut color) = (String::new(), String::new());
        for i in 0..MAX_KEYFRAMES {
            alpha += &format!("{}@{};", rv(&t.alpha_key[i].var), t.alpha_key[i].frame);
            color += &format!("{}@{};", rgb(&t.color_key[i].color), t.color_key[i].frame);
        }
        p("AlphaKeys", alpha);
        p("ColorKeys", color);
        let vel = &t.emission_velocity;
        p(
            "EmissionVelocity",
            format!("{};{};{}", rv(&vel[0]), rv(&vel[1]), rv(&vel[2])),
        );
        p(
            "EmissionVolume",
            t.emission_volume.iter().map(|v| r(*v) + ",").collect(),
        );
    }

    // `parseFXList`: a name resolves when a list of that exact name exists.
    let fx_name = |name: &str| -> String {
        if name.eq_ignore_ascii_case("None") || !client.fx_lists.contains_key(name) {
            String::new()
        } else {
            name.to_owned()
        }
    };
    for (n, list) in &client.fx_lists {
        let mut all = String::new();
        for nug in &list.nuggets {
            all += &match nug {
                FxNugget::Sound(s) => format!("Sound:{}", s.sound_name),
                FxNugget::Tracer(t) => format!(
                    "Tracer:{},{},{},{},{},{},{},{}",
                    t.tracer_name,
                    t.bone_name,
                    r(t.speed),
                    r(t.decay_at),
                    r(t.length),
                    r(t.width),
                    rgb(&t.color),
                    r(t.probability)
                ),
                FxNugget::RayEffect(x) => format!(
                    "RayEffect:{},{},{}",
                    x.template_name,
                    v3(&x.primary_offset),
                    v3(&x.secondary_offset)
                ),
                FxNugget::LightPulse(l) => format!(
                    "LightPulse:{},{},{},{},{}",
                    rgb(&l.color),
                    r(l.radius),
                    r(l.bounding_circle_pct),
                    l.increase_frames,
                    l.decrease_frames
                ),
                FxNugget::ViewShake(v) => format!("ViewShake:{}", v.shake),
                FxNugget::TerrainScorch(t) => format!("TerrainScorch:{},{}", t.scorch, r(t.radius)),
                FxNugget::ParticleSystem(p) => format!(
                    "ParticleSystem:{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
                    p.name,
                    p.count,
                    v3(&p.offset),
                    rv(&p.radius),
                    rv(&p.height),
                    rv(&p.delay),
                    r(p.rotate_x),
                    r(p.rotate_y),
                    r(p.rotate_z),
                    p.orient_to_object,
                    p.ricochet,
                    p.attach_to_object,
                    p.create_at_ground_height,
                    p.use_callers_radius
                ),
                FxNugget::FxListAtBonePos(b) => format!(
                    "FXListAtBonePos:{},{},{}",
                    fx_name(&b.fx),
                    b.bone_name,
                    b.orient_to_bone
                ),
            };
            all.push(';');
        }
        put("FXList", n, "Nuggets", all);
    }

    for image in client.images.images.values() {
        let n = &image.name;
        put("MappedImage", n, "Texture", image.filename.clone());
        put(
            "MappedImage",
            n,
            "TextureSize",
            format!("{},{}", image.texture_size.x, image.texture_size.y),
        );
        let uv = &image.uv_coords;
        put(
            "MappedImage",
            n,
            "UV",
            format!(
                "{},{},{},{}",
                r(uv.lo.x),
                r(uv.lo.y),
                r(uv.hi.x),
                r(uv.hi.y)
            ),
        );
        put(
            "MappedImage",
            n,
            "ImageSize",
            format!("{},{}", image.image_size.x, image.image_size.y),
        );
        put("MappedImage", n, "Status", image.status.to_string());
    }

    lines.sort();
    if let Ok(path) = std::env::var("CLIENT_INI_DUMP") {
        std::fs::write(path, lines.join("\n") + "\n").unwrap();
    }
    // FNV-1a 64 over the sorted lines of each (category, field).
    let mut sums: BTreeMap<(String, String), (u32, u64)> = BTreeMap::new();
    for l in &lines {
        let a = l.find('|').unwrap();
        let b = l[a + 1..].find('|').unwrap() + a + 1;
        let c = l[b + 1..].find('=').unwrap() + b + 1;
        let e = sums
            .entry((l[..a].to_owned(), l[b + 1..c].to_owned()))
            .or_insert((0, 0xcbf29ce484222325));
        e.0 += 1;
        for byte in format!("{l}\n").bytes() {
            e.1 = (e.1 ^ byte as u64).wrapping_mul(0x100000001b3);
        }
    }

    let mut bad = Vec::new();
    let mut rows = 0;
    for line in VECTORS.lines().filter(|l| l.starts_with("{\"cat\"")) {
        let key = (
            get_str(line, "cat").unwrap().to_owned(),
            get_str(line, "field").unwrap().to_owned(),
        );
        let count = get_u32(line, "count").unwrap();
        let fnv = u64::from_str_radix(get_str(line, "fnv").unwrap(), 16).unwrap();
        rows += 1;
        match sums.get(&key) {
            Some(&(n, sum)) if n == count && sum == fnv => {}
            Some(&(n, _)) if n == count => bad.push(format!("{}.{}: values differ", key.0, key.1)),
            other => bad.push(format!("{}.{}: count {other:?} != {count}", key.0, key.1)),
        }
    }
    assert_eq!(rows, sums.len(), "category and field set");
    assert!(
        bad.is_empty(),
        "fields differing from the reference: {bad:#?}"
    );
}
