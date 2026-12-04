//! `TintEnvelope` (`Drawable.h` and `Drawable.cpp` of vendor/GeneralsX): the colour a drawable adds
//! to its lighting, rising to a peak, holding and decaying to rest like an ADSR envelope, and the
//! selection flash (`Drawable::flashAsSelected`) that plays one.
//!
//! `TintEnvelope::update` runs once per client frame, scaled by
//! `FramePacer::getActualLogicTimeScaleOverFpsRatio` (logic frames per client frame), so a flash
//! lasts the same number of logic frames at any render rate.

use crate::model_scene::ObjectDraw;

/// `DEF_ATTACK_FRAMES`, `DEF_SUSTAIN_FRAMES` and `DEF_DECAY_FRAMES`.
pub const DEF_ATTACK_FRAMES: u32 = 1;
pub const DEF_SUSTAIN_FRAMES: u32 = 1;
pub const DEF_DECAY_FRAMES: u32 = 4;
/// `FADE_RATE_EPSILON`.
const FADE_RATE_EPSILON: f32 = 0.001;
/// The frames `flashAsSelected` decays over (its attack is 0, so one step).
pub const SELECTION_FLASH_DECAY_FRAMES: u32 = 4;

type Vec3 = [f32; 3];

fn length(v: Vec3) -> f32 {
    zh_common::math::gm_sqrtf(v[0] * v[0] + v[1] * v[1] + v[2] * v[2])
}

fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale(a: Vec3, s: f32) -> Vec3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

/// `EnvelopeStatesEnum`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum State {
    #[default]
    Rest,
    Attack,
    Decay,
    Sustain,
}

/// `TintEnvelope`: rest is `(0, 0, 0)`, the decay target.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TintEnvelope {
    attack_rate: Vec3,
    decay_rate: Vec3,
    peak: Vec3,
    current: Vec3,
    sustain_counter: f64,
    state: State,
    /// `m_affect`: the envelope has some colour.
    affect: bool,
}

impl TintEnvelope {
    pub fn new() -> Self {
        Self::default()
    }

    /// `play`: head for `peak` in `attack_frames`, hold for `sustain_at_peak` frames, and decay
    /// to rest in `decay_frames`.
    pub fn play(
        &mut self,
        peak: Vec3,
        attack_frames: u32,
        decay_frames: u32,
        sustain_at_peak: u32,
    ) {
        self.peak = peak;
        // `setAttackFrames`: from where the colour is now.
        let recip = 1.0 / attack_frames.max(1) as f32;
        self.attack_rate = scale(sub(self.peak, self.current), recip);
        // `setDecayFrames`.
        let recip = -1.0 / decay_frames.max(1) as f32;
        self.decay_rate = scale(self.peak, recip);
        self.state = State::Attack;
        self.sustain_counter = f64::from(sustain_at_peak);
        self.affect = true;
        // Practically at this colour already.
        if length(sub(self.current, self.peak)) <= FADE_RATE_EPSILON {
            self.state = State::Sustain;
        }
    }

    /// `sustain`.
    pub fn sustain(&mut self) {
        self.state = State::Sustain;
    }

    /// `release`: decay from where the colour is.
    pub fn release(&mut self) {
        self.state = State::Decay;
    }

    /// `rest`: gone now.
    pub fn rest(&mut self) {
        self.state = State::Rest;
    }

    /// `isEffective`.
    pub fn is_effective(&self) -> bool {
        self.affect
    }

    /// `getColor`.
    pub fn color(&self) -> Vec3 {
        self.current
    }

    /// `update`, `time_scale` being the logic frames since the last call.
    pub fn update(&mut self, time_scale: f32) {
        match self.state {
            State::Rest => {
                self.current = [0.0; 3];
                self.affect = false;
            }
            State::Decay => {
                let rate = scale(self.decay_rate, time_scale);
                if length(rate) > length(self.current) || length(self.current) <= FADE_RATE_EPSILON
                {
                    self.state = State::Rest;
                    self.affect = false;
                } else {
                    self.current = add(rate, self.current);
                    self.affect = true;
                }
            }
            State::Attack => {
                let rate = scale(self.attack_rate, time_scale);
                let delta = length(sub(self.current, self.peak));
                if length(rate) > delta || delta <= FADE_RATE_EPSILON {
                    // At the peak.
                    self.state = if self.sustain_counter != 0.0 {
                        State::Sustain
                    } else {
                        State::Decay
                    };
                } else {
                    self.current = add(rate, self.current);
                    self.affect = true;
                }
            }
            State::Sustain => {
                if self.sustain_counter > 0.0 {
                    self.sustain_counter -= f64::from(time_scale);
                } else {
                    self.release();
                }
            }
        }
    }
}

/// `Drawable::saturateRGB`.
pub fn saturate_rgb(color: Vec3, factor: f32) -> Vec3 {
    let half = factor * 0.5;
    color.map(|c| c * factor - half)
}

/// `RGBColor::setFromInt`: `0xAARRGGBB` to channels in `0..=1`.
pub fn rgb_from_int(color: i32) -> Vec3 {
    let c = color as u32;
    [
        ((c >> 16) & 255) as f32 / 255.0,
        ((c >> 8) & 255) as f32 / 255.0,
        (c & 255) as f32 / 255.0,
    ]
}

/// The peak of `Drawable::flashAsSelected` without a colour: the object's indicator colour when
/// `SelectionFlashHouseColor` is set (a custom one counts, `Object::getIndicatorColor`), else
/// white, saturated by `SelectionFlashSaturationFactor`.
pub fn selection_flash_peak(indicator_color: i32, house_color: bool, saturation: f32) -> Vec3 {
    let base = if house_color {
        rgb_from_int(indicator_color)
    } else {
        [1.0; 3]
    };
    saturate_rgb(base, saturation)
}

/// `Drawable::flashAsSelected`: plays the flash on `slot`, making the envelope the first time.
pub fn flash_as_selected(slot: &mut Option<TintEnvelope>, peak: Vec3) {
    slot.get_or_insert_with(TintEnvelope::new).play(
        peak,
        0,
        SELECTION_FLASH_DECAY_FRAMES,
        DEF_SUSTAIN_FRAMES,
    );
}

/// What `RTS3DScene::renderOneObject` does with `Drawable::getSelectionColor`: the colour is added
/// to every light, which shows as an addition to the lit colour of every vertex.
pub fn tint_object_draw(draw: &mut ObjectDraw, tint: Vec3) {
    if draw.unlit || tint == [0.0; 3] {
        return;
    }
    for mesh in &mut draw.meshes {
        for v in &mut mesh.vertices {
            for (c, t) in v.color.iter_mut().zip(tint) {
                *c += t;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Vec3, b: Vec3) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() < 1e-5)
    }

    const PEAK: Vec3 = [0.25, 0.25, 0.25];

    #[test]
    fn a_new_envelope_is_at_rest_and_has_no_effect() {
        let mut e = TintEnvelope::new();
        assert!(!e.is_effective());
        e.update(1.0);
        assert_eq!(e.color(), [0.0; 3]);
        assert!(!e.is_effective());
    }

    #[test]
    fn the_selection_flash_jumps_to_the_peak_holds_and_decays_in_four_frames() {
        let mut e = TintEnvelope::new();
        e.play(PEAK, 0, 4, 1);
        assert!(e.is_effective());
        // The attack is one step, the peak holds through the attack check and the sustain.
        let mut seen = Vec::new();
        for _ in 0..12 {
            e.update(1.0);
            seen.push(e.color());
        }
        for frame in 0..4 {
            assert!(close(seen[frame], PEAK), "frame {frame}: {:?}", seen[frame]);
        }
        // Then a quarter of the peak goes each frame.
        assert!(close(seen[4], scale(PEAK, 0.75)), "{:?}", seen[4]);
        assert!(close(seen[5], scale(PEAK, 0.5)), "{:?}", seen[5]);
        assert!(close(seen[6], scale(PEAK, 0.25)), "{:?}", seen[6]);
        // And it is over, with no colour left, within a frame or two.
        assert!(!e.is_effective());
        assert_eq!(e.color(), [0.0; 3]);
    }

    #[test]
    fn the_flash_lasts_the_same_logic_frames_at_half_the_time_scale_per_update() {
        // A client twice as fast as the logic updates with a scale of one half.
        let mut slow = TintEnvelope::new();
        let mut fast = TintEnvelope::new();
        slow.play(PEAK, 0, 4, 1);
        fast.play(PEAK, 0, 4, 1);
        let (mut slow_updates, mut fast_updates) = (0, 0);
        while slow.is_effective() || slow_updates == 0 {
            slow.update(1.0);
            slow_updates += 1;
        }
        while fast.is_effective() || fast_updates == 0 {
            fast.update(0.5);
            fast_updates += 1;
        }
        let ratio = fast_updates as f32 / slow_updates as f32;
        assert!(
            (1.6..=2.4).contains(&ratio),
            "{slow_updates} {fast_updates}"
        );
    }

    #[test]
    fn sustain_holds_until_release_and_rest_clears_at_once() {
        let mut e = TintEnvelope::new();
        e.play(PEAK, 1, 4, 0);
        e.update(1.0);
        e.update(1.0);
        e.sustain();
        // `sustain` leaves the counter at zero, so the next update releases.
        e.update(1.0);
        e.update(1.0);
        assert!(e.color()[0] < PEAK[0]);
        e.rest();
        e.update(1.0);
        assert!(!e.is_effective());
        assert_eq!(e.color(), [0.0; 3]);
    }

    #[test]
    fn playing_again_from_the_peak_goes_straight_to_sustain() {
        let mut e = TintEnvelope::new();
        e.play(PEAK, 0, 4, 1);
        e.update(1.0);
        // Already at the colour: no attack, the hold restarts.
        e.play(PEAK, 0, 4, 1);
        for _ in 0..2 {
            e.update(1.0);
            assert!(close(e.color(), PEAK));
        }
    }

    #[test]
    fn the_flash_colour_is_white_or_the_indicator_colour_saturated() {
        // `SelectionFlashSaturationFactor` defaults to 0.5, `SelectionFlashHouseColor` to off.
        assert!(close(selection_flash_peak(0x00ff_0000, false, 0.5), PEAK));
        // With the house colour a custom indicator colour is what flashes.
        assert!(close(
            selection_flash_peak(0x00ff_0000, true, 0.5),
            [0.25, -0.25, -0.25]
        ));
        assert!(close(rgb_from_int(0x0080_ff00), [128.0 / 255.0, 1.0, 0.0]));
    }

    #[test]
    fn a_flash_is_made_on_first_use_and_replayed_after() {
        let mut slot = None;
        flash_as_selected(&mut slot, PEAK);
        let e = slot.as_mut().expect("made");
        assert!(e.is_effective());
        for _ in 0..12 {
            e.update(1.0);
        }
        assert!(!e.is_effective());
        flash_as_selected(&mut slot, PEAK);
        assert!(slot.as_ref().is_some_and(TintEnvelope::is_effective));
    }

    #[test]
    fn a_drawable_flashes_and_goes_back_to_no_selection_colour() {
        use crate::drawable::DrawableArena;
        use zh_common::types::ObjectId;
        let mut arena = DrawableArena::new();
        let id = ObjectId(7);
        arena.create(id, 1);
        assert_eq!(arena.get(id).and_then(|d| d.selection_color()), None);
        arena.get_mut(id).expect("drawable").flash_as_selected(PEAK);
        arena.update_tints(1.0);
        let at = arena
            .get(id)
            .and_then(|d| d.selection_color())
            .expect("flashing");
        assert!(close(at, PEAK));
        for _ in 0..12 {
            arena.update_tints(1.0);
        }
        assert_eq!(arena.get(id).and_then(|d| d.selection_color()), None);
    }

    #[test]
    fn the_tint_adds_to_the_vertex_colours_of_a_lit_draw_only() {
        use crate::model_scene::{DrawVertex, MeshDraw};
        let vertex = DrawVertex {
            pos: [0.0; 3],
            normal: [0.0, 0.0, 1.0],
            uv: [0.0; 2],
            color: [0.5, 0.5, 0.5, 1.0],
        };
        let mesh = MeshDraw {
            casts_shadow: false,
            vertices: vec![vertex],
            groups: Vec::new(),
        };
        let mut lit = ObjectDraw {
            meshes: vec![mesh.clone()],
            ..Default::default()
        };
        tint_object_draw(&mut lit, PEAK);
        assert_eq!(lit.meshes[0].vertices[0].color, [0.75, 0.75, 0.75, 1.0]);
        let mut unlit = ObjectDraw {
            meshes: vec![mesh],
            unlit: true,
            ..Default::default()
        };
        tint_object_draw(&mut unlit, PEAK);
        assert_eq!(unlit.meshes[0].vertices[0].color, [0.5, 0.5, 0.5, 1.0]);
    }
}
