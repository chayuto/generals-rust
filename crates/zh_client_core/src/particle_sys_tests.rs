//! Unit tests of `particle_sys` that need no retail data; the reference comparison is
//! `tests/golden_particle_sim.rs`.

use crate::particle_sys::*;
use zh_assets::client_ini::particle::ParticleSystemTemplate;
use zh_common::ini::GameClientRandomVariable;
use zh_common::math::RGBColor;
use zh_common::random_value::DistributionType;
use zh_common::types::{Int, Real, UnsignedInt};

fn constant(v: Real) -> GameClientRandomVariable {
    let mut r = GameClientRandomVariable::default();
    r.set_range(v, v, DistributionType::Uniform);
    r
}

/// A point emitter: `count` particles per burst, each alive for `life` frames.
fn simple(count: Real, life: Real, system_lifetime: UnsignedInt) -> ParticleSystemTemplate {
    let mut t = ParticleSystemTemplate::new();
    t.shader_type = SHADER_ADDITIVE;
    t.burst_count = constant(count);
    t.burst_delay = constant(0.0);
    t.lifetime = constant(life);
    t.vel_damping = constant(1.0);
    t.size_rate_damping = constant(1.0);
    t.start_size = constant(2.0);
    t.system_lifetime = system_lifetime;
    t.emission_velocity_type = VEL_ORTHO;
    t.emission_velocity[2] = constant(1.0);
    t.emission_volume_type = VOL_POINT;
    t.color_key[0].color = RGBColor {
        red: 1.0,
        green: 1.0,
        blue: 1.0,
    };
    t
}

fn manager(max: Int) -> ParticleSystemManager {
    let mut m = ParticleSystemManager::new();
    m.settings.max_particle_count = max;
    m.rng.init_random_with_seed(7);
    m
}

fn step(m: &mut ParticleSystemManager, frame: UnsignedInt) {
    m.frame = frame;
    m.update(&NoHost);
}

#[test]
fn a_particle_moves_by_its_velocity_one_render_step_behind() {
    let mut m = manager(100);
    m.add_template("A", simple(1.0, 40.0, 0));
    let id = m.create_particle_system("A", true).unwrap();
    step(&mut m, 1);
    assert_eq!(m.system_particle_count(id), 1);
    assert_eq!(m.particles_of(id).next().unwrap().pos.z, 0.0);
    // The next update first integrates the previous frame: one unit of z.
    step(&mut m, 2);
    assert_eq!(m.particles_of(id).next().unwrap().pos.z, 1.0);
}

#[test]
fn system_lifetime_ends_the_system_after_its_particles() {
    let mut m = manager(100);
    m.add_template("A", simple(1.0, 3.0, 2));
    let id = m.create_particle_system("A", true).unwrap();
    for f in 1..=20 {
        step(&mut m, f);
    }
    assert!(m.system(id).is_none());
    assert_eq!(m.particle_count(), 0);
}

#[test]
fn the_particle_limit_admits_one_over_and_never_evicts_its_own_priority() {
    // A new particle is made when the count equals the limit (the excess is 0), and
    // `removeOldestParticles` only takes particles of a lower priority than the new one.
    let mut m = manager(3);
    m.add_template("A", simple(5.0, 50.0, 0));
    m.create_particle_system("A", true).unwrap();
    step(&mut m, 1);
    assert_eq!(m.particle_count(), 4);
    step(&mut m, 2);
    assert_eq!(m.particle_count(), 4);
}

#[test]
fn a_lower_priority_particle_is_evicted_but_the_new_one_is_still_refused() {
    // `removeOldestParticles` returns one too many once its count is used up.
    let mut m = manager(3);
    let mut low = simple(4.0, 50.0, 0);
    low.priority = 2;
    let mut high = simple(1.0, 50.0, 0);
    high.priority = 9;
    m.add_template("Low", low);
    m.add_template("High", high);
    m.create_particle_system("Low", true).unwrap();
    m.create_particle_system("High", true).unwrap();
    step(&mut m, 1);
    // Low makes 4 (3, then 4 at excess 0). High finds excess 1, evicts one and is refused.
    assert_eq!(m.particle_count(), 3);
}

#[test]
fn a_zero_limit_creates_nothing_except_always_render() {
    let mut m = manager(0);
    let mut t = simple(2.0, 5.0, 0);
    m.add_template("A", t.clone());
    t.priority = ALWAYS_RENDER;
    m.add_template("B", t);
    let a = m.create_particle_system("A", true).unwrap();
    let b = m.create_particle_system("B", true).unwrap();
    step(&mut m, 1);
    assert_eq!(m.system_particle_count(a), 0);
    assert_eq!(m.system_particle_count(b), 2);
}

#[test]
fn a_slave_has_the_next_id_and_is_listed_before_its_master() {
    let mut m = manager(100);
    let mut master = simple(1.0, 5.0, 0);
    master.slave_system_name = "S".into();
    m.add_template("M", master);
    m.add_template("S", simple(1.0, 5.0, 0));
    let id = m.create_particle_system("M", true).unwrap();
    assert_eq!(id, 1);
    assert_eq!(m.system_ids(), &[2, 1]);
    assert_eq!(m.system(1).unwrap().slave, Some(2));
    assert_eq!(m.system(2).unwrap().master, Some(1));
    step(&mut m, 1);
    // The master emits; a slave never emits by itself but gets one particle per master particle.
    assert_eq!(m.system_particle_count(1), 1);
    assert_eq!(m.system_particle_count(2), 1);
}

#[test]
fn a_hollow_box_puts_the_far_x_faces_at_half_size_y() {
    let mut m = manager(1000);
    let mut t = simple(60.0, 5.0, 0);
    t.emission_volume_type = VOL_BOX;
    t.emission_volume = [10.0, 3.0, 7.0, 0.0, 0.0, 0.0];
    t.is_emission_volume_hollow = 1;
    m.add_template("A", t);
    let id = m.create_particle_system("A", true).unwrap();
    step(&mut m, 1);
    let xs: Vec<Real> = m.particles_of(id).map(|p| p.pos.x).collect();
    assert!(xs.contains(&3.0), "side 4 emits at x = halfSize.y");
    assert!(xs.contains(&-10.0));
}

#[test]
fn an_alpha_key_ramps_from_the_creation_frame() {
    let mut m = manager(100);
    let mut t = simple(1.0, 50.0, 0);
    t.shader_type = SHADER_ALPHA;
    t.alpha_key[0]
        .var
        .set_range(0.0, 0.0, DistributionType::Uniform);
    t.alpha_key[1]
        .var
        .set_range(1.0, 1.0, DistributionType::Uniform);
    t.alpha_key[1].frame = 10;
    m.add_template("A", t);
    let id = m.create_particle_system("A", true).unwrap();
    for f in 1..=7 {
        step(&mut m, f);
    }
    // Rate 1/10 from creation; frames 2 to 7 each integrate the previous one: 6 steps.
    let a = m.particles_of(id).next().unwrap().alpha;
    assert!((a - 0.6).abs() < 1e-5, "alpha {a}");
}

#[test]
fn a_template_without_wind_motion_is_not_wind_driven() {
    assert_eq!(
        ParticleSystemTemplate::new().wind_motion,
        WIND_MOTION_NOT_USED
    );
}
