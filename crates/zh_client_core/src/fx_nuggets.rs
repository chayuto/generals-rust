//! What the `FXList` nuggets do on the client: `doFXPos` and `doFXObj` of
//! `vendor/GeneralsX/Core/GameEngine/Source/GameClient/FXList.cpp`.
//!
//! * `ParticleSystemFXNugget` (line 513) makes particle systems in the
//!   [`ParticleSystemManager`](crate::particle_sys::ParticleSystemManager); its placement,
//!   random draws and settings are checked against the reference by
//!   `tests/cpp_harness/gen_fx_nuggets.cpp` (`docs/golden_vectors/FxNuggets.json`,
//!   `tests/golden_fx_nuggets.rs`).
//! * `SoundFXNugget`, `TracerFXNugget`, `LightPulseFXNugget`, `ViewShakeFXNugget` and
//!   `TerrainScorchFXNugget` end in a call on the display, the view, the terrain visual, the
//!   audio or the drawable factory: those are the [`FxHost`] methods. Their own draws of the
//!   client random stream (the tracer's probability, a random scorch) are made here.
//!   They have unit tests but no oracle: they need a display, a view and drawables.
//! * `RayEffectFXNugget` and `FXListAtBonePosFXNugget` need an object's bones and the ray effect
//!   system and are not here.

use zh_assets::client_ini::fx_list::{
    FxNugget, LightPulseFxNugget, ParticleSystemFxNugget, TerrainScorchFxNugget, TracerFxNugget,
};
use zh_common::ini::convert_duration_from_msecs_to_frames;
use zh_common::math::{gm_ceilf, Coord3D, Matrix3D, RGBColor, PI};
use zh_common::types::{Int, Real, UnsignedInt};

use crate::particle_sys::{random_variable_value, ParticleSystemManager};

/// `Scorches`: `SCORCH_1` to `SCORCH_4` are 0 to 3.
pub const SCORCH_1: Int = 0;
pub const SCORCH_4: Int = 3;

/// The primary object of `doFXObj`: what the nuggets read from it.
#[derive(Debug, Clone, Copy)]
pub struct FxObject {
    pub id: u32,
    pub position: Coord3D,
    pub transform: Matrix3D,
    /// `getGeometryInfo().getBoundingCircleRadius()`.
    pub bounding_circle_radius: Real,
    /// `getControllingPlayer()->getPlayerIndex()`.
    pub player_index: Int,
}

/// A tracer for the host to build: `TheThingFactory->newDrawable(template)`, placed at
/// `position` facing `direction` (unit length), given its parameters
/// (`TracerDrawInterface::setTracerParms(speed, length, width, color, 1.0)`) and expiring at
/// `expiration_frame` on the logic clock (`setExpirationDate`).
#[derive(Debug, Clone, PartialEq)]
pub struct TracerRequest {
    pub template: String,
    pub position: Coord3D,
    pub direction: Coord3D,
    pub speed: Real,
    pub length: Real,
    pub width: Real,
    pub color: RGBColor,
    pub expiration_frame: UnsignedInt,
}

/// The calls the nuggets make outside the particle manager.
pub trait FxHost {
    /// `TheAudio->addAudioEvent` for the named sound, at a position when there is one, for a
    /// player when the effect has an object.
    fn play_sound(&mut self, name: &str, position: Option<&Coord3D>, player_index: Option<Int>);
    /// A tracer drawable.
    fn create_tracer(&mut self, request: &TracerRequest);
    /// `TheDisplay->createLightPulse(pos, color, innerRadius, attenuationWidth, increase, decrease)`.
    fn create_light_pulse(
        &mut self,
        pos: &Coord3D,
        color: &RGBColor,
        inner_radius: Real,
        attenuation_width: Real,
        increase_frames: UnsignedInt,
        decrease_frames: UnsignedInt,
    );
    /// `TheTacticalView->shake(pos, type)`.
    fn shake_view(&mut self, pos: &Coord3D, shake: Int);
    /// `TheGameClient->addScorch(pos, radius, scorch)`.
    fn add_scorch(&mut self, pos: &Coord3D, radius: Real, scorch: Int);
    /// `TheTerrainLogic->getLayerHeight` on `getLayerForDestination(pos)`.
    fn layer_height(&self, pos: &Coord3D) -> Real;
    /// `GlobalData::isExplosionDynamicLights`.
    fn explosion_dynamic_lights(&self) -> bool {
        true
    }
}

/// The logic frame `TheGameLogic->getFrame()`, which a tracer's expiry is measured from.
#[derive(Debug, Clone, Copy)]
pub struct FxContext {
    pub logic_frame: UnsignedInt,
}

/// `FXNugget::doFXObj`'s default: the object's position and transform, speed 0.
pub fn do_fx_obj(
    nugget: &FxNugget,
    mgr: &mut ParticleSystemManager,
    host: &mut dyn FxHost,
    ctx: &FxContext,
    primary: Option<&FxObject>,
    secondary: Option<&FxObject>,
) {
    match nugget {
        FxNugget::Sound(n) => {
            // `SoundFXNugget::doFXObj`.
            host.play_sound(
                &n.sound_name,
                primary.map(|p| &p.position),
                primary.map(|p| p.player_index),
            );
        }
        FxNugget::LightPulse(n) => light_pulse_obj(n, host, primary),
        FxNugget::ParticleSystem(n) => {
            // `ParticleSystemFXNugget::doFXObj`.
            let Some(p) = primary else {
                return;
            };
            if n.ricochet != 0 && secondary.is_some() {
                let s = secondary.unwrap();
                let delta_x = p.position.x - s.position.x;
                let delta_y = p.position.y - s.position.y;
                let aiming_angle = platform_atan2f(delta_y, delta_x);
                let mut aiming = Matrix3D::identity();
                aiming.rotate_z(aiming_angle);
                particle_nugget(n, mgr, host, &p.position, Some(&aiming), Some(p.id), 0.0);
            } else {
                particle_nugget(
                    n,
                    mgr,
                    host,
                    &p.position,
                    Some(&p.transform),
                    Some(p.id),
                    0.0,
                );
            }
        }
        _ => do_fx_pos(
            nugget,
            mgr,
            host,
            ctx,
            primary.map(|p| &p.position),
            primary.map(|p| &p.transform),
            0.0,
            secondary.map(|s| &s.position),
            0.0,
        ),
    }
}

/// `doFXPos` of one nugget.
#[allow(clippy::too_many_arguments)]
pub fn do_fx_pos(
    nugget: &FxNugget,
    mgr: &mut ParticleSystemManager,
    host: &mut dyn FxHost,
    ctx: &FxContext,
    primary: Option<&Coord3D>,
    primary_mtx: Option<&Matrix3D>,
    primary_speed: Real,
    secondary: Option<&Coord3D>,
    override_radius: Real,
) {
    match nugget {
        FxNugget::Sound(n) => host.play_sound(&n.sound_name, primary, None),
        FxNugget::Tracer(n) => tracer(n, mgr, host, ctx, primary, primary_speed, secondary),
        FxNugget::LightPulse(n) => {
            if !host.explosion_dynamic_lights() {
                return;
            }
            if let Some(p) = primary {
                host.create_light_pulse(
                    p,
                    &n.color,
                    1.0,
                    n.radius,
                    n.increase_frames,
                    n.decrease_frames,
                );
            }
        }
        FxNugget::ViewShake(n) => {
            if let Some(p) = primary {
                host.shake_view(p, n.shake);
            }
        }
        FxNugget::TerrainScorch(n) => terrain_scorch(n, mgr, host, primary),
        FxNugget::ParticleSystem(n) => {
            if let Some(p) = primary {
                particle_nugget(n, mgr, host, p, primary_mtx, None, override_radius);
            }
        }
        FxNugget::RayEffect(_) | FxNugget::FxListAtBonePos(_) => {}
    }
}

/// `atan2(float, float)` of the reference: the platform's.
fn platform_atan2f(y: Real, x: Real) -> Real {
    y.atan2(x) // determinism-ok: client-only effect; the reference calls the platform libm here
}

/// `adjustVector`: rotate by the transform, when there is one.
fn adjust_vector(v: &Coord3D, mtx: Option<&Matrix3D>) -> Coord3D {
    match mtx {
        Some(m) => Matrix3D::rotate_vector(m, v),
        None => *v,
    }
}

fn light_pulse_obj(n: &LightPulseFxNugget, host: &mut dyn FxHost, primary: Option<&FxObject>) {
    if !host.explosion_dynamic_lights() {
        return;
    }
    if let Some(p) = primary {
        let mut radius = n.radius;
        if n.bounding_circle_pct > 0.0 {
            radius = p.bounding_circle_radius * n.bounding_circle_pct;
        }
        host.create_light_pulse(
            &p.position,
            &n.color,
            1.0,
            radius,
            n.increase_frames,
            n.decrease_frames,
        );
    }
}

fn terrain_scorch(
    n: &TerrainScorchFxNugget,
    mgr: &mut ParticleSystemManager,
    host: &mut dyn FxHost,
    primary: Option<&Coord3D>,
) {
    if let Some(p) = primary {
        let mut scorch = n.scorch;
        if scorch < 0 {
            scorch = mgr.rng.get_game_client_random_value(SCORCH_1, SCORCH_4);
        }
        host.add_scorch(p, n.radius, scorch);
    }
}

fn tracer(
    n: &TracerFxNugget,
    mgr: &mut ParticleSystemManager,
    host: &mut dyn FxHost,
    ctx: &FxContext,
    primary: Option<&Coord3D>,
    primary_speed: Real,
    secondary: Option<&Coord3D>,
) {
    if n.probability <= mgr.rng.get_game_client_random_value_real(0.0, 1.0) {
        return;
    }
    let (Some(p), Some(s)) = (primary, secondary) else {
        return;
    };
    let mut dir = Coord3D::new(s.x - p.x, s.y - p.y, s.z - p.z);
    dir.normalize_ww_vector3();
    let speed = if n.speed == 0.0 {
        primary_speed
    } else {
        n.speed
    };
    // `calcDist`.
    let (dx, dy, dz) = (s.x - p.x, s.y - p.y, s.z - p.z);
    let dist = Coord3D::new(dx, dy, dz).length() - n.length;
    let frames: Real = if dist >= 0.0 && speed >= 0.0 {
        dist / speed
    } else {
        1.0
    };
    let adjusted = gm_ceilf(frames * n.decay_at) as Int;
    host.create_tracer(&TracerRequest {
        template: n.tracer_name.clone(),
        position: *p,
        direction: dir,
        speed,
        length: n.length,
        width: n.width,
        color: n.color,
        expiration_frame: ctx.logic_frame.wrapping_add(adjusted as UnsignedInt),
    });
}

/// `ParticleSystemFXNugget::reallyDoFX`.
fn particle_nugget(
    n: &ParticleSystemFxNugget,
    mgr: &mut ParticleSystemManager,
    host: &mut dyn FxHost,
    primary: &Coord3D,
    mtx: Option<&Matrix3D>,
    thing_to_attach_to: Option<u32>,
    override_radius: Real,
) {
    let offset = adjust_vector(&n.offset, mtx);
    let Some(tmpl) = mgr.find_template(&n.name).cloned() else {
        return;
    };
    for _ in 0..n.count {
        let id = mgr.create_from_template(&tmpl, true);
        let radius = random_variable_value(&mut mgr.rng, &n.radius);
        let angle = mgr.rng.get_game_client_random_value_real(0.0, 2.0 * PI);
        let mut new_pos = Coord3D::new(
            primary.x + offset.x + radius * crate::particle_sys::platform_cosf(angle),
            primary.y + offset.y + radius * crate::particle_sys::platform_sinf(angle),
            primary.z + offset.z,
        );
        if n.create_at_ground_height != 0 {
            new_pos.z = host.layer_height(&new_pos);
        } else {
            new_pos.z += random_variable_value(&mut mgr.rng, &n.height);
        }
        let height_done = new_pos;
        let mut delay_msec = None;
        {
            let sys = mgr.system_mut(id).expect("just created");
            if n.orient_to_object != 0 {
                if let Some(m) = mtx {
                    sys.set_local_transform(m);
                }
            }
            if n.rotate_x != 0.0 {
                sys.rotate_local_transform_x(n.rotate_x);
            }
            if n.rotate_y != 0.0 {
                sys.rotate_local_transform_y(n.rotate_y);
            }
            if n.rotate_z != 0.0 {
                sys.rotate_local_transform_z(n.rotate_z);
            }
            match thing_to_attach_to {
                Some(obj) if n.attach_to_object != 0 => sys.attach_to_object(obj),
                _ => sys.set_position(&height_done),
            }
        }
        let delay = random_variable_value(&mut mgr.rng, &n.delay);
        if delay >= 0.0 {
            delay_msec = Some(delay);
        }
        let sys = mgr.system_mut(id).expect("just created");
        if let Some(msec) = delay_msec {
            let frames = gm_ceilf(convert_duration_from_msecs_to_frames(msec)) as UnsignedInt;
            sys.set_initial_delay(frames);
        }
        if n.use_callers_radius != 0 && override_radius != 0.0 {
            sys.set_emission_volume_sphere_radius(override_radius);
            sys.set_emission_volume_cylinder_radius(override_radius);
        }
    }
}
