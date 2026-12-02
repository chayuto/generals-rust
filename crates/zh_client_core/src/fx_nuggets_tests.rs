//! Unit tests of the nuggets that end in a host call (`FxHost`): sound, tracer, light pulse,
//! view shake and scorch. The reference comparison for the particle and scorch nuggets is
//! `tests/golden_fx_nuggets.rs`.

use crate::fx_nuggets::*;
use crate::particle_sys::ParticleSystemManager;
use zh_assets::client_ini::fx_list::{
    FxNugget, LightPulseFxNugget, SoundFxNugget, TerrainScorchFxNugget, TracerFxNugget,
    ViewShakeFxNugget,
};
use zh_common::math::{Coord3D, Matrix3D, RGBColor};
use zh_common::types::{Int, Real, UnsignedInt};

#[derive(Default)]
struct Rec {
    sounds: Vec<(String, Option<Coord3D>, Option<Int>)>,
    tracers: Vec<TracerRequest>,
    pulses: Vec<(Real, Real, UnsignedInt, UnsignedInt)>,
    shakes: Vec<Int>,
    scorches: Vec<(Real, Int)>,
    lights: bool,
}

impl FxHost for Rec {
    fn play_sound(&mut self, name: &str, pos: Option<&Coord3D>, player: Option<Int>) {
        self.sounds.push((name.to_owned(), pos.copied(), player));
    }
    fn create_tracer(&mut self, r: &TracerRequest) {
        self.tracers.push(r.clone());
    }
    fn create_light_pulse(
        &mut self,
        _: &Coord3D,
        _: &RGBColor,
        inner: Real,
        radius: Real,
        inc: UnsignedInt,
        dec: UnsignedInt,
    ) {
        self.pulses.push((inner, radius, inc, dec));
    }
    fn shake_view(&mut self, _: &Coord3D, shake: Int) {
        self.shakes.push(shake);
    }
    fn add_scorch(&mut self, _: &Coord3D, radius: Real, scorch: Int) {
        self.scorches.push((radius, scorch));
    }
    fn layer_height(&self, _: &Coord3D) -> Real {
        0.0
    }
    fn explosion_dynamic_lights(&self) -> bool {
        !self.lights
    }
}

fn setup() -> (ParticleSystemManager, Rec, FxContext) {
    (
        ParticleSystemManager::new(),
        Rec::default(),
        FxContext { logic_frame: 100 },
    )
}

#[test]
fn a_sound_plays_at_the_position_and_for_the_objects_player() {
    let (mut m, mut h, ctx) = setup();
    let n = FxNugget::Sound(SoundFxNugget {
        sound_name: "Boom".into(),
    });
    let at = Coord3D::new(1.0, 2.0, 3.0);
    do_fx_pos(&n, &mut m, &mut h, &ctx, Some(&at), None, 0.0, None, 0.0);
    let obj = FxObject {
        id: 9,
        position: at,
        transform: Matrix3D::identity(),
        bounding_circle_radius: 10.0,
        player_index: 3,
    };
    do_fx_obj(&n, &mut m, &mut h, &ctx, Some(&obj), None);
    assert_eq!(h.sounds[0], ("Boom".to_owned(), Some(at), None));
    assert_eq!(h.sounds[1], ("Boom".to_owned(), Some(at), Some(3)));
}

#[test]
fn a_tracer_needs_both_ends_and_expires_when_it_arrives() {
    let (mut m, mut h, ctx) = setup();
    let mut t = TracerFxNugget::new();
    t.tracer_name = "T".into();
    t.speed = 10.0;
    t.length = 10.0;
    t.decay_at = 1.0;
    let n = FxNugget::Tracer(t);
    let a = Coord3D::new(0.0, 0.0, 0.0);
    let b = Coord3D::new(100.0, 0.0, 0.0);
    do_fx_pos(&n, &mut m, &mut h, &ctx, Some(&a), None, 0.0, None, 0.0);
    assert!(h.tracers.is_empty());
    do_fx_pos(&n, &mut m, &mut h, &ctx, Some(&a), None, 0.0, Some(&b), 0.0);
    let r = &h.tracers[0];
    assert_eq!(r.direction, Coord3D::new(1.0, 0.0, 0.0));
    // (100 - 10) / 10 frames from frame 100.
    assert_eq!(r.expiration_frame, 109);
    assert_eq!(r.speed, 10.0);
}

#[test]
fn a_tracer_with_speed_zero_uses_the_callers_speed() {
    let (mut m, mut h, ctx) = setup();
    let n = FxNugget::Tracer(TracerFxNugget::new());
    let a = Coord3D::new(0.0, 0.0, 0.0);
    let b = Coord3D::new(0.0, 50.0, 0.0);
    do_fx_pos(
        &n,
        &mut m,
        &mut h,
        &ctx,
        Some(&a),
        None,
        20.0,
        Some(&b),
        0.0,
    );
    assert_eq!(h.tracers[0].speed, 20.0);
}

#[test]
fn a_light_pulse_uses_the_bounding_circle_for_objects_and_respects_the_toggle() {
    let (mut m, mut h, ctx) = setup();
    let mut l = LightPulseFxNugget::default();
    l.radius = 5.0;
    l.bounding_circle_pct = 0.5;
    l.increase_frames = 3;
    l.decrease_frames = 4;
    let n = FxNugget::LightPulse(l);
    let at = Coord3D::default();
    let obj = FxObject {
        id: 1,
        position: at,
        transform: Matrix3D::identity(),
        bounding_circle_radius: 20.0,
        player_index: 0,
    };
    do_fx_pos(&n, &mut m, &mut h, &ctx, Some(&at), None, 0.0, None, 0.0);
    do_fx_obj(&n, &mut m, &mut h, &ctx, Some(&obj), None);
    assert_eq!(h.pulses, vec![(1.0, 5.0, 3, 4), (1.0, 10.0, 3, 4)]);
    h.lights = true;
    do_fx_pos(&n, &mut m, &mut h, &ctx, Some(&at), None, 0.0, None, 0.0);
    assert_eq!(h.pulses.len(), 2);
}

#[test]
fn a_view_shake_and_a_fixed_scorch_call_the_host() {
    let (mut m, mut h, ctx) = setup();
    let mut s = ViewShakeFxNugget::new();
    s.shake = 2;
    let at = Coord3D::default();
    do_fx_pos(
        &FxNugget::ViewShake(s),
        &mut m,
        &mut h,
        &ctx,
        Some(&at),
        None,
        0.0,
        None,
        0.0,
    );
    let mut sc = TerrainScorchFxNugget::new();
    sc.scorch = 1;
    sc.radius = 8.0;
    do_fx_pos(
        &FxNugget::TerrainScorch(sc),
        &mut m,
        &mut h,
        &ctx,
        Some(&at),
        None,
        0.0,
        None,
        0.0,
    );
    assert_eq!(h.shakes, vec![2]);
    assert_eq!(h.scorches, vec![(8.0, 1)]);
}

#[test]
fn a_random_scorch_draws_one_value_from_the_client_stream() {
    let (mut m, mut h, ctx) = setup();
    m.rng.init_random_with_seed(5);
    let mut twin = m.rng.clone();
    let at = Coord3D::default();
    let n = FxNugget::TerrainScorch(TerrainScorchFxNugget::new());
    do_fx_pos(&n, &mut m, &mut h, &ctx, Some(&at), None, 0.0, None, 0.0);
    let want = twin.get_game_client_random_value(SCORCH_1, SCORCH_4);
    assert_eq!(h.scorches[0].1, want);
    assert_eq!(m.rng, twin);
}
