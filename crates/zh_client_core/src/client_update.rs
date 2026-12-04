//! The client update modules of a drawable (`ClientUpdateModule`): the small modules a
//! template lists as `ClientUpdate = <Module> <Tag>`, stepped once per client frame by
//! `Drawable::updateDrawable` before the drawable fades or draws.
//!
//! Ported from `Common/ClientUpdateModule.h`, `Drawable.cpp` (`Drawable::Drawable` builds them
//! from the template's `ClientUpdate` entries, `updateDrawable` calls each `clientUpdate`) and
//! `GameClient/Drawable/Update/` (`BeaconClientUpdate.cpp`, `SwayClientUpdate.cpp`,
//! `AnimatedParticleSysBoneClientUpdate.cpp`) of vendor/GeneralsX. The retail data lists
//! `AnimatedParticleSysBoneClientUpdate` (32 templates), `LaserUpdate` (24), `SwayClientUpdate`
//! (4, which the trees inherit) and `BeaconClientUpdate` (1).
//!
//! * [`BeaconClientUpdate`]: the beacon's smoke (the `BeaconSmoke<RRGGBB>` system of its
//!   indicator colour, attached to the drawable), a radar pulse every
//!   `RadarPulseFrequency` frames while it shows, and `hideBeacon` for a beacon the local
//!   player is not to see.
//! * [`SwayClientUpdate`]: the breeze swings the drawable about its instance matrix, so the
//!   tree leans and sways. A burned object stops.
//! * [`AnimatedParticleSysBoneClientUpdate`]: counts its life; the repositioning of the
//!   drawable's bone particle systems on the animated bones is
//!   `LiveEffects::update_animated_bone_systems`, which asks the drawable for the module.
//!
//! `LaserUpdate` is a module of the logic's (`zh_logic::modules::update::laser_update`); the
//! reference's drawable keeps it among its client updates for `findClientUpdateModule`, which
//! the logic answers on its own, so the client makes nothing of it.
//!
//! Tests: the unit tests below; `zh_app/tests/retail_offscreen.rs` for the trees and a beacon
//! in a frame.

use zh_common::math::{gm_cosf, gm_sinf, Coord3D, PI};
use zh_common::random_value::PrngState;
use zh_common::types::{Int, ObjectId, Real, UnsignedInt};
use zh_logic::scripts::script_engine::BreezeInfo;

use crate::drawable::Drawable;
use crate::particle_sys::ParticleSystemManager;
use crate::pose::Matrix3D;

/// `SECONDS_PER_LOGICFRAME_REAL`.
pub const SECONDS_PER_LOGICFRAME_REAL: Real = 1.0 / 30.0;

/// `Matrix3D::In_Place_Pre_Rotate_X`: the rotation about x applied before the matrix, on its
/// rotation part only.
pub fn pre_rotate_x(m: &mut Matrix3D, theta: Real) {
    let (c, s) = (gm_cosf(theta), gm_sinf(theta));
    for col in 0..3 {
        let (t1, t2) = (m.0[1][col], m.0[2][col]);
        m.0[1][col] = c * t1 - s * t2;
        m.0[2][col] = s * t1 + c * t2;
    }
}

/// `Matrix3D::In_Place_Pre_Rotate_Y`.
pub fn pre_rotate_y(m: &mut Matrix3D, theta: Real) {
    let (c, s) = (gm_cosf(theta), gm_sinf(theta));
    for col in 0..3 {
        let (t1, t2) = (m.0[0][col], m.0[2][col]);
        m.0[0][col] = c * t1 + s * t2;
        m.0[2][col] = -s * t1 + c * t2;
    }
}

/// A radar event a module asks for (`TheRadar->createEvent(pos, RADAR_EVENT_BEACON_PULSE, s)`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RadarPulse {
    pub position: Coord3D,
    pub seconds_to_live: Real,
}

/// What the app gives [`crate::live_client::LiveClient::update_client_modules`] for one client
/// frame.
pub struct ClientFrameInput<'a> {
    /// `TheGameLogic->getFrame()`.
    pub frame: UnsignedInt,
    /// `TheFramePacer->getActualLogicTimeScaleOverFpsRatio()`.
    pub time_scale: Real,
    /// `TheScriptEngine->getBreezeInfo()`; `None` without a script engine (no sway).
    pub breeze: Option<BreezeInfo>,
    /// `TheParticleSystemManager`; without it no smoke is made.
    pub particles: Option<&'a mut ParticleSystemManager>,
}

/// What the modules of one client frame read and write besides their drawable.
pub struct ClientFrame<'a> {
    /// `TheGameLogic->getFrame()`.
    pub frame: UnsignedInt,
    /// `TheFramePacer->getActualLogicTimeScaleOverFpsRatio()`.
    pub time_scale: Real,
    /// `TheScriptEngine->getBreezeInfo()`; `None` without a script engine (no sway).
    pub breeze: Option<BreezeInfo>,
    /// `GameClientRandomValue`'s stream.
    pub rng: &'a mut PrngState,
    /// `TheParticleSystemManager`; without it no smoke is made.
    pub particles: Option<&'a mut ParticleSystemManager>,
    /// The radar events asked for, in order.
    pub radar_pulses: Vec<RadarPulse>,
}

/// What the module of a drawable reads of the drawable's object.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawableFacts {
    pub object: ObjectId,
    /// `Drawable::getPosition`.
    pub position: Coord3D,
    /// `Object::getIndicatorColor`.
    pub indicator_color: Int,
    /// `OBJECT_STATUS_BURNED`.
    pub burned: bool,
    /// `Drawable::isVisible`: in the view as last drawn.
    pub visible: bool,
}

/// `BeaconClientUpdate`.
#[derive(Debug, Clone, PartialEq)]
pub struct BeaconClientUpdate {
    /// `m_particleSystemID`.
    pub particle_system: Option<u32>,
    /// `m_lastRadarPulse`.
    pub last_radar_pulse: UnsignedInt,
    /// `m_framesBetweenRadarPulses` of the module data (30 by default).
    pub frames_between_radar_pulses: UnsignedInt,
    /// `m_radarPulseDuration` of the module data (15 by default), in frames.
    pub radar_pulse_duration: UnsignedInt,
}

impl BeaconClientUpdate {
    /// The constructor takes `TheGameLogic->getFrame()` as the last pulse.
    pub fn new(
        frame: UnsignedInt,
        frames_between_radar_pulses: UnsignedInt,
        radar_pulse_duration: UnsignedInt,
    ) -> Self {
        Self {
            particle_system: None,
            last_radar_pulse: frame,
            frames_between_radar_pulses,
            radar_pulse_duration,
        }
    }

    /// `createParticleSystem`: the `BeaconSmoke<RRGGBB>` of the indicator colour, else the white
    /// one tinted by it, attached to the drawable.
    fn create_particle_system(
        facts: &DrawableFacts,
        particles: &mut ParticleSystemManager,
    ) -> Option<u32> {
        let name = format!("BeaconSmoke{:06X}", 0xff_ffff & facts.indicator_color);
        let (id, tint) = match particles.create_particle_system(&name, true) {
            Some(id) => (id, false),
            // The failsafe: the template of a colour someone added is not there.
            None => (
                particles.create_particle_system("BeaconSmokeFFFFFF", true)?,
                true,
            ),
        };
        let system = particles.system_mut(id)?;
        system.attach_to_drawable(facts.object.0 as u32);
        if tint {
            system.tint_all_colors(facts.indicator_color);
        }
        Some(id)
    }

    /// `BeaconClientUpdate::hideBeacon`: the drawable is hidden without a shadow and the smoke
    /// (made if it was not yet) is stopped.
    pub fn hide_beacon(
        &mut self,
        drawable: &mut Drawable,
        facts: &DrawableFacts,
        frame: &mut ClientFrame,
    ) {
        drawable.set_hidden(true);
        drawable.shadows_enabled = false;
        if self.particle_system.is_none() {
            if let Some(particles) = frame.particles.as_deref_mut() {
                self.particle_system = Self::create_particle_system(facts, particles);
            }
        }
        if let (Some(id), Some(particles)) = (self.particle_system, frame.particles.as_deref_mut())
        {
            if let Some(system) = particles.system_mut(id) {
                system.stop();
            }
        }
    }

    /// `BeaconClientUpdate::clientUpdate`.
    pub fn client_update(
        &mut self,
        drawable: &Drawable,
        facts: &DrawableFacts,
        frame: &mut ClientFrame,
    ) {
        if self.particle_system.is_none() {
            if let Some(particles) = frame.particles.as_deref_mut() {
                self.particle_system = Self::create_particle_system(facts, particles);
            }
        }
        if !drawable.is_effectively_hidden()
            && frame.frame
                > self
                    .last_radar_pulse
                    .wrapping_add(self.frames_between_radar_pulses)
        {
            frame.radar_pulses.push(RadarPulse {
                position: facts.position,
                seconds_to_live: self.radar_pulse_duration as Real * SECONDS_PER_LOGICFRAME_REAL,
            });
            self.last_radar_pulse = frame.frame;
        }
    }
}

/// `SwayClientUpdate`.
#[derive(Debug, Clone, PartialEq)]
pub struct SwayClientUpdate {
    pub cur_value: Real,
    pub cur_angle: Real,
    pub cur_delta: Real,
    pub cur_angle_limit: Real,
    /// The angle the tree leans away from the wind.
    pub lean_angle: Real,
    /// `m_curVersion`; -1 so that the first update never matches.
    pub cur_version: i16,
    pub swaying: bool,
}

impl Default for SwayClientUpdate {
    fn default() -> Self {
        Self {
            cur_value: 0.0,
            cur_angle: 0.0,
            cur_delta: 0.0,
            cur_angle_limit: 0.0,
            lean_angle: 0.0,
            cur_version: -1,
            swaying: true,
        }
    }
}

impl SwayClientUpdate {
    /// `SwayClientUpdate::updateSway`: new sway parameters from the breeze, each randomised.
    pub fn update_sway(&mut self, info: &BreezeInfo, rng: &mut PrngState) {
        if info.randomness == 0.0 {
            self.cur_value = 0.0;
        }
        let delta = info.randomness * 0.5;
        self.cur_angle_limit =
            info.intensity * rng.get_game_client_random_value_real(1.0 - delta, 1.0 + delta);
        self.cur_delta = 2.0 * PI / Real::from(info.period)
            * rng.get_game_client_random_value_real(1.0 - delta, 1.0 + delta);
        self.lean_angle =
            info.lean * rng.get_game_client_random_value_real(1.0 - delta, 1.0 + delta);
        self.cur_version = info.version;
    }

    /// `SwayClientUpdate::stopSway`.
    pub fn stop_sway(&mut self) {
        self.swaying = false;
    }

    /// `SwayClientUpdate::clientUpdate`.
    pub fn client_update(
        &mut self,
        drawable: &mut Drawable,
        facts: &DrawableFacts,
        frame: &mut ClientFrame,
    ) {
        if !self.swaying {
            return;
        }
        // Without a breeze there is nothing to sway in (and a period of 0 would divide by it).
        let Some(info) = frame.breeze.filter(|b| b.period != 0) else {
            return;
        };
        // A breeze that changed is always taken, even by what is out of view, so that nothing
        // pops when it comes into view.
        if info.version != self.cur_version {
            self.update_sway(&info, frame.rng);
        } else if !facts.visible {
            return;
        }
        self.cur_value += self.cur_delta * frame.time_scale;
        if self.cur_value > 2.0 * PI {
            self.cur_value -= 2.0 * PI;
        }
        let cosine = gm_cosf(self.cur_value);
        let target = cosine * self.cur_angle_limit + self.lean_angle;
        let delta = target - self.cur_angle;
        let mut xfrm = drawable.instance_matrix();
        pre_rotate_x(&mut xfrm, -delta * info.direction_x);
        pre_rotate_y(&mut xfrm, delta * info.direction_y);
        drawable.set_instance_matrix(Some(xfrm));
        self.cur_angle = target;
        // Burned things don't sway.
        if facts.burned {
            self.stop_sway();
        }
    }
}

/// `AnimatedParticleSysBoneClientUpdate`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AnimatedParticleSysBoneClientUpdate {
    /// `m_life`: the client frames it has lived.
    pub life: UnsignedInt,
}

/// One entry of a drawable's `ClientUpdate` list that the client makes something of.
#[derive(Debug, Clone, PartialEq)]
pub enum ClientUpdateModule {
    Beacon(BeaconClientUpdate),
    Sway(SwayClientUpdate),
    AnimatedParticleSysBone(AnimatedParticleSysBoneClientUpdate),
}

impl ClientUpdateModule {
    /// `ClientUpdateModule::clientUpdate`.
    pub fn client_update(
        &mut self,
        drawable: &mut Drawable,
        facts: &DrawableFacts,
        frame: &mut ClientFrame,
    ) {
        match self {
            Self::Beacon(m) => m.client_update(drawable, facts, frame),
            Self::Sway(m) => m.client_update(drawable, facts, frame),
            // The bones are moved by `LiveEffects::update_animated_bone_systems`.
            Self::AnimatedParticleSysBone(m) => m.life = m.life.wrapping_add(1),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zh_assets::client_ini::particle::ParticleSystemTemplate;

    fn facts(object: i32) -> DrawableFacts {
        DrawableFacts {
            object: ObjectId(object),
            position: Coord3D::new(10.0, 20.0, 0.0),
            indicator_color: 0x00ff_0000,
            burned: false,
            visible: true,
        }
    }

    fn breeze() -> BreezeInfo {
        BreezeInfo {
            direction: 0.0,
            direction_x: 1.0,
            direction_y: 0.0,
            intensity: 0.1,
            lean: 0.05,
            randomness: 0.2,
            period: 150,
            version: 0,
        }
    }

    fn frame<'a>(
        n: UnsignedInt,
        rng: &'a mut PrngState,
        particles: Option<&'a mut ParticleSystemManager>,
    ) -> ClientFrame<'a> {
        ClientFrame {
            frame: n,
            time_scale: 1.0,
            breeze: Some(breeze()),
            rng,
            particles,
            radar_pulses: Vec::new(),
        }
    }

    #[test]
    fn a_beacon_pulses_on_the_radar_after_its_frequency_and_not_while_hidden() {
        let mut rng = PrngState::new();
        let mut d = Drawable::new(ObjectId(5), 0);
        let mut b = BeaconClientUpdate::new(100, 30, 15);
        let f = facts(5);
        // Not yet: the frame must pass last pulse + frequency.
        let mut fr = frame(130, &mut rng, None);
        b.client_update(&d, &f, &mut fr);
        assert!(fr.radar_pulses.is_empty());
        let mut fr = frame(131, &mut rng, None);
        b.client_update(&d, &f, &mut fr);
        assert_eq!(fr.radar_pulses.len(), 1);
        assert_eq!(fr.radar_pulses[0].position, f.position);
        assert!((fr.radar_pulses[0].seconds_to_live - 0.5).abs() < 1e-6);
        assert_eq!(b.last_radar_pulse, 131);
        // Hidden for the player: no pulse, however long it waits.
        d.set_hidden(true);
        let mut fr = frame(500, &mut rng, None);
        b.client_update(&d, &f, &mut fr);
        assert!(fr.radar_pulses.is_empty());
    }

    #[test]
    fn a_beacon_makes_the_smoke_of_its_colour_and_hiding_stops_it() {
        let mut particles = ParticleSystemManager::new();
        particles.add_template("BeaconSmokeFF0000", ParticleSystemTemplate::default());
        let mut rng = PrngState::new();
        let mut d = Drawable::new(ObjectId(5), 0);
        let mut b = BeaconClientUpdate::new(0, 30, 15);
        let f = facts(5);
        let mut fr = frame(1, &mut rng, Some(&mut particles));
        b.client_update(&d, &f, &mut fr);
        let id = b.particle_system.expect("the smoke of the colour");
        assert_eq!(particles.system(id).unwrap().attached_to_drawable, 5);
        assert!(!particles.system(id).unwrap().is_stopped);
        let mut fr = frame(2, &mut rng, Some(&mut particles));
        b.hide_beacon(&mut d, &f, &mut fr);
        assert!(d.is_effectively_hidden());
        assert!(!d.shadows_enabled);
        assert!(particles.system(id).unwrap().is_stopped);
    }

    #[test]
    fn a_colour_without_smoke_takes_the_white_one_tinted() {
        let mut particles = ParticleSystemManager::new();
        let mut white = ParticleSystemTemplate::default();
        white.color_key[1].color.red = 1.0;
        white.color_key[1].color.green = 1.0;
        white.color_key[1].color.blue = 1.0;
        particles.add_template("BeaconSmokeFFFFFF", white);
        let mut rng = PrngState::new();
        let d = Drawable::new(ObjectId(7), 0);
        let mut b = BeaconClientUpdate::new(0, 30, 15);
        let mut f = facts(7);
        f.indicator_color = 0x0080_4020;
        let mut fr = frame(1, &mut rng, Some(&mut particles));
        b.client_update(&d, &f, &mut fr);
        let id = b.particle_system.expect("the failsafe smoke");
        let key = particles.system(id).unwrap().t.color_key[1].color;
        // `setFromInt` gives 0..1 and the reference divides by 255 once more.
        assert!((key.red - (128.0 / 255.0) / 255.0).abs() < 1e-6, "{key:?}");
        assert!(key.green < key.red && key.blue < key.green);
    }

    #[test]
    fn a_tree_takes_the_breeze_then_swings_about_its_lean() {
        let mut rng = PrngState::new();
        let mut d = Drawable::new(ObjectId(3), 0);
        let mut s = SwayClientUpdate::default();
        let f = facts(3);
        assert_eq!(s.cur_version, -1);
        let mut fr = frame(1, &mut rng, None);
        s.client_update(&mut d, &f, &mut fr);
        // The new breeze was taken: its version, and the parameters randomised about it.
        assert_eq!(s.cur_version, 0);
        assert!(
            s.cur_angle_limit > 0.09 && s.cur_angle_limit < 0.111,
            "{}",
            s.cur_angle_limit
        );
        assert!(s.lean_angle > 0.044 && s.lean_angle < 0.056);
        let m = d.instance_matrix();
        // A lean about x (direction x = 1): the rotation part has moved, the translation not.
        assert!(m.0[2][1].abs() > 1e-4, "{m:?}");
        assert_eq!((m.0[0][3], m.0[1][3], m.0[2][3]), (0.0, 0.0, 0.0));
        // The accumulated rotation is the target angle: cos(value) * limit + lean.
        let want = gm_cosf(s.cur_value) * s.cur_angle_limit + s.lean_angle;
        assert!((s.cur_angle - want).abs() < 1e-6);
        // `Pre_Rotate_X(-angle)` of the identity puts `sin(angle)` in row 2, column 1.
        assert!((m.0[2][1] - gm_sinf(-s.cur_angle)).abs() < 1e-5);
    }

    #[test]
    fn a_tree_out_of_view_waits_unless_the_breeze_changed_and_a_burned_one_stops() {
        let mut rng = PrngState::new();
        let mut d = Drawable::new(ObjectId(3), 0);
        let mut s = SwayClientUpdate::default();
        let mut f = facts(3);
        f.visible = false;
        let mut fr = frame(1, &mut rng, None);
        // A new breeze is always taken, even out of view, so nothing pops when it is seen.
        s.client_update(&mut d, &f, &mut fr);
        assert_eq!(s.cur_version, 0);
        let before = s.clone();
        let mut fr = frame(2, &mut rng, None);
        s.client_update(&mut d, &f, &mut fr);
        assert_eq!(s, before, "an unchanged breeze does nothing out of view");
        f.visible = true;
        f.burned = true;
        let mut fr = frame(3, &mut rng, None);
        s.client_update(&mut d, &f, &mut fr);
        assert!(!s.swaying);
        let kept = d.instance_matrix();
        let mut fr = frame(4, &mut rng, None);
        s.client_update(&mut d, &f, &mut fr);
        assert_eq!(d.instance_matrix(), kept, "a burned tree is left as it was");
    }

    #[test]
    fn pre_rotation_turns_the_rotation_part_and_leaves_the_position() {
        let mut m = Matrix3D::IDENTITY;
        m.0[0][3] = 5.0;
        pre_rotate_x(&mut m, std::f32::consts::FRAC_PI_2);
        // Rotation about x by a quarter turn: the y axis column goes to z.
        assert!((m.0[2][1] - 1.0).abs() < 1e-6 && m.0[1][1].abs() < 1e-6);
        assert_eq!(m.0[0][3], 5.0);
    }
}
