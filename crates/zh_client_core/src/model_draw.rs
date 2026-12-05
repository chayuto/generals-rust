//! `W3DModelDraw` as the client runs it each frame: the condition state
//! ([`ModelDrawState`]), the render object's animation, which animation of a state
//! plays and from which frame (`adjustAnimation`), the frame-rate adjustments and
//! the per-frame `doDrawModule` step (`W3DModelDraw.cpp`).
//!
//! What the reference reads off the render object and the asset manager comes in
//! through [`RenderEnv`]: whether a model makes a skeletal render object, and the
//! frame count and rate of an animation. Random draws use the client stream of
//! [`PrngState`] (`GameClientRandomValue`), in the reference's order.
//!
//! The render object's clock only moves when its transforms are updated (drawing
//! or a bone query), so [`ModelDraw::update_transforms`] stands for that call:
//! `Single_Anim_Progress`. `isAnimationComplete` reads the frame it last stored.
//!
//! Golden test: `tests/golden_model_anim.rs`. Packet: none (device code, slice R1).

use zh_common::math::gm_ceilf;
use zh_common::random_value::PrngState;
use zh_common::types::{Int, Real, UnsignedInt};
use zh_logic::object::model_draw::{anim_flags, ModelDrawSpec, StateId};
use zh_logic::rules::model_state::ModelConditionFlags;

use crate::model_state::{headlights_hidden, ModelDrawState, StateChange};
use crate::pose::{AnimClock, AnimMode};

/// `MSEC_PER_LOGICFRAME_REAL`.
pub const MSEC_PER_LOGICFRAME_REAL: Real = 1000.0 / 30.0;

/// What `Create_Render_Obj` gave the draw module.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RenderKind {
    /// No render object: no model, or the asset is missing.
    #[default]
    None,
    /// Not an `HLodClass` (no skeleton): animations do not apply.
    Static,
    /// An `HLodClass`.
    Hlod,
}

/// The frame count and rate of an `HAnimClass`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnimInfo {
    pub num_frames: u32,
    pub frame_rate: Real,
}

/// The asset manager, as the draw module asks it.
pub trait RenderEnv {
    /// `Create_Render_Obj(model)` for a non-empty, lower case model name.
    fn render_kind(&mut self, model: &str) -> RenderKind;
    /// `Get_HAnim(name)`; `None` when the animation does not exist.
    fn anim(&mut self, name: &str) -> Option<AnimInfo>;
}

/// An animation set on the render object (`ModeAnim`).
#[derive(Debug, Clone, PartialEq)]
pub struct Playing {
    /// The animation's name as the state gives it.
    pub name: String,
    pub anim: AnimInfo,
    pub clock: AnimClock,
}

impl Playing {
    /// The frame the render object is posed at when it is drawn at `now_ms`: what
    /// `Update_Sub_Object_Transforms` computes (`Compute_Current_Frame`) before it stores it.
    /// [`ModelDraw::update_transforms`] then stores it for the objects that were drawn.
    pub fn frame_at(&self, now_ms: UnsignedInt) -> Real {
        if self.clock.mode == AnimMode::Manual {
            return self.clock.frame;
        }
        self.clock
            .current_frame(self.anim.num_frames, self.anim.frame_rate, now_ms)
            .0
    }
}

/// What `Drawable` tells the draw module each frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawInputs {
    /// `Drawable::getShouldAnimate(m_animationsRequirePower)`.
    pub should_animate: bool,
    /// The object's `PhysicsBehavior::getVelocityMagnitude()`; `None` without an
    /// object or physics.
    pub velocity: Option<Real>,
}

impl Default for DrawInputs {
    fn default() -> Self {
        Self {
            should_animate: true,
            velocity: None,
        }
    }
}

/// `REAL_TO_INT`.
fn real_to_int(x: Real) -> Int {
    x as Int
}

/// One `W3DModelDraw`.
#[derive(Debug, Clone)]
pub struct ModelDraw {
    pub state: ModelDrawState,
    /// `m_renderObject`.
    pub render: RenderKind,
    /// The render object's animation, when one is set.
    pub playing: Option<Playing>,
    /// `m_whichAnimInCurState`.
    pub which_anim: Int,
    /// `m_pauseAnimation`.
    pub paused: bool,
    /// `m_animationMode`, the mode to restore when unpaused.
    pub animation_mode: Int,
    /// `m_nextStateAnimLoopDuration`; `None` is `NO_NEXT_DURATION`.
    pub next_duration: Option<UnsignedInt>,
    /// `m_hideHeadlights`.
    pub hide_headlights: bool,
    /// The `Set_Hidden` calls `doHideShowSubObjs` made on the render object since it was made,
    /// in order: each sub-object name (lower case) and whether it hides. A name named again
    /// moves to the end. Applied with [`crate::model_scene::hidden_sub_objects`].
    pub sub_object_hiding: Vec<(String, bool)>,
}

impl Default for ModelDraw {
    fn default() -> Self {
        Self {
            state: ModelDrawState::new(),
            render: RenderKind::None,
            playing: None,
            which_anim: -1,
            paused: false,
            animation_mode: AnimMode::Loop as Int,
            next_duration: None,
            hide_headlights: true,
            sub_object_hiding: Vec::new(),
        }
    }
}

fn anim_mode(raw: Int) -> AnimMode {
    match raw {
        0 => AnimMode::Manual,
        1 => AnimMode::Loop,
        3 => AnimMode::LoopPingPong,
        4 => AnimMode::LoopBackwards,
        5 => AnimMode::OnceBackwards,
        _ => AnimMode::Once,
    }
}

impl ModelDraw {
    pub fn new() -> Self {
        Self::default()
    }

    /// `isAnimationComplete(m_renderObject)`.
    pub fn is_animation_complete(&self) -> bool {
        if self.render != RenderKind::Hlod {
            return true;
        }
        match &self.playing {
            Some(p) => p.clock.is_complete(p.anim.num_frames),
            None => false,
        }
    }

    /// `Update_Sub_Object_Transforms` of the render object: `Single_Anim_Progress`
    /// stores the frame the clock has reached. Done whenever the object is drawn
    /// or a bone is asked for.
    pub fn update_transforms(&mut self, now_ms: UnsignedInt) {
        if self.render != RenderKind::Hlod {
            return;
        }
        if let Some(p) = &mut self.playing {
            if p.clock.mode != AnimMode::Manual {
                let (frame, direction) =
                    p.clock
                        .current_frame(p.anim.num_frames, p.anim.frame_rate, now_ms);
                p.clock.frame = frame;
                p.clock.direction = direction;
                p.clock.last_sync_ms = now_ms;
            }
        }
    }

    /// `Set_Animation(anim, frame, mode)` on an `HLodClass`.
    fn set_animation(
        &mut self,
        name: String,
        anim: AnimInfo,
        frame: Real,
        mode: AnimMode,
        now_ms: UnsignedInt,
    ) {
        if self.render == RenderKind::Hlod {
            self.playing = Some(Playing {
                name,
                anim,
                clock: AnimClock::new(frame, mode, now_ms),
            });
        }
    }

    /// `getCurrentAnimFraction`.
    pub fn current_anim_fraction(&self, spec: &ModelDrawSpec) -> Real {
        let maintain = self
            .state
            .cur()
            .is_some_and(|c| spec.state(c).flags() & anim_flags::ALL_MAINTAIN_FRAME_FLAGS != 0);
        if maintain && self.render == RenderKind::Hlod {
            // A render object without an animation leaves the frame unset in the
            // reference; -1 here.
            if let Some(p) = &self.playing {
                let frame = p.clock.frame;
                let n = p.anim.num_frames as Int;
                return if frame < 0.0 {
                    0.0
                } else if frame >= n as Real {
                    1.0
                } else {
                    frame / (n as Real - 1.0)
                };
            }
        }
        -1.0
    }

    /// `setModelState`: the state change, a new render object when the model or
    /// the turret bones differ, and the new state's animation.
    pub fn set_model_state(
        &mut self,
        spec: &ModelDrawSpec,
        new_state: StateId,
        env: &mut dyn RenderEnv,
        rng: &mut PrngState,
        now_ms: UnsignedInt,
    ) -> StateChange {
        let complete = self.is_animation_complete();
        let prev_fraction = self.current_anim_fraction(spec);
        let change = self.state.set_model_state(spec, new_state, complete);
        if let StateChange::Switched {
            previous,
            new_render_object,
        } = change
        {
            if new_render_object {
                self.playing = None;
                self.sub_object_hiding.clear();
                let model = &spec.state(self.state.cur().expect("switched")).model_name;
                self.render = if model.is_empty() {
                    RenderKind::None
                } else {
                    env.render_kind(model)
                };
            }
            // `doHideShowSubObjs(&newState->m_hideShowVec)`, on the new or the kept render object.
            let info = spec.state(self.state.cur().expect("switched"));
            for (name, hide) in &info.hide_show {
                self.sub_object_hiding.retain(|(n, _)| n != name);
                self.sub_object_hiding.push((name.clone(), *hide));
            }
            self.next_duration = None;
            self.adjust_animation(spec, previous, prev_fraction, env, rng, now_ms);
        }
        change
    }

    /// `replaceModelConditionState`.
    pub fn replace_model_condition_state(
        &mut self,
        spec: &ModelDrawSpec,
        conditions: &ModelConditionFlags,
        env: &mut dyn RenderEnv,
        rng: &mut PrngState,
        now_ms: UnsignedInt,
    ) -> Option<StateChange> {
        self.hide_headlights = headlights_hidden(conditions);
        let info = ModelDrawState::find_best_info(spec, conditions)?;
        Some(self.set_model_state(spec, info, env, rng, now_ms))
    }

    /// `adjustAnimation`: which animation of the current state plays, from which
    /// frame, at which speed.
    pub fn adjust_animation(
        &mut self,
        spec: &ModelDrawSpec,
        prev: Option<StateId>,
        prev_anim_fraction: Real,
        env: &mut dyn RenderEnv,
        rng: &mut PrngState,
        now_ms: UnsignedInt,
    ) {
        let Some(cur) = self.state.cur() else {
            return;
        };
        let info = spec.state(cur);
        let num_anims = info.animations.len() as Int;
        if num_anims == 0 {
            self.which_anim = -1;
            return;
        }
        if num_anims == 1 {
            self.which_anim = 0;
        } else if prev == Some(cur) {
            // An idle animation other than the one playing.
            let avoid = self.which_anim;
            while self.which_anim == avoid {
                self.which_anim = rng.get_game_client_random_value(0, num_anims - 1);
            }
        } else {
            self.which_anim = rng.get_game_client_random_value(0, num_anims - 1);
        }
        if self.render == RenderKind::None {
            return;
        }
        let name = &info.animations[self.which_anim as usize];
        let Some(anim) = env.anim(name) else {
            return;
        };
        let n = anim.num_frames as Int;
        let mode = info.anim_mode();
        let mut start = 0;
        // ONCE_BACKWARDS, LOOP_BACKWARDS
        if mode == AnimMode::OnceBackwards as Int || mode == AnimMode::LoopBackwards as Int {
            start = n - 1;
        }
        let flags = info.flags();
        if flags & anim_flags::RANDOMIZE_START_FRAME != 0 {
            start = rng.get_game_client_random_value(0, n - 1);
        } else if flags & anim_flags::START_FRAME_FIRST != 0 {
            start = 0;
        } else if flags & anim_flags::START_FRAME_LAST != 0 {
            start = n - 1;
        } else if flags & anim_flags::ALL_MAINTAIN_FRAME_FLAGS != 0
            && prev.is_some_and(|p| {
                p != cur && {
                    let pf = spec.state(p).flags();
                    pf & anim_flags::ALL_MAINTAIN_FRAME_FLAGS != 0
                        && (flags & pf & anim_flags::ALL_MAINTAIN_FRAME_FLAGS) != 0
                }
            })
            && prev_anim_fraction >= 0.0
        {
            start = real_to_int(prev_anim_fraction * n as Real - 1.0);
        }
        self.set_animation(name.clone(), anim, start as Real, anim_mode(mode), now_ms);
        if self.render == RenderKind::Hlod {
            let (lo, hi) = info.anim_speed_range();
            let factor = rng.get_game_client_random_value_real(lo, hi);
            if let Some(p) = &mut self.playing {
                p.clock.frame_rate_multiplier = factor;
            }
        }
    }

    /// `getCurAnimDistanceCovered`.
    pub fn cur_anim_distance_covered(&self, spec: &ModelDrawSpec) -> Real {
        match self.state.cur() {
            Some(c) if self.which_anim >= 0 => spec
                .state(c)
                .animation_distance
                .get(self.which_anim as usize)
                .copied()
                .unwrap_or(0.0),
            _ => 0.0,
        }
    }

    /// `setCurAnimDurationInMsec`: the playing animation is stretched to last
    /// `desired_msec`. False when there is no animation to adjust.
    pub fn set_cur_anim_duration_in_msec(&mut self, desired_msec: Real) -> bool {
        if self.render == RenderKind::Hlod {
            if let Some(p) = &mut self.playing {
                let natural = p.anim.num_frames as Real * 1000.0 / p.anim.frame_rate;
                if natural > 0.0 && desired_msec > 0.0 {
                    p.clock.frame_rate_multiplier = natural / desired_msec;
                    return true;
                }
            }
        }
        false
    }

    /// `adjustAnimSpeedToMovementSpeed`.
    fn adjust_anim_speed_to_movement_speed(
        &mut self,
        spec: &ModelDrawSpec,
        velocity: Option<Real>,
    ) {
        let dist = self.cur_anim_distance_covered(spec);
        if dist > 0.0 {
            if let Some(speed) = velocity {
                if speed > 0.0 {
                    let desired = dist / speed * MSEC_PER_LOGICFRAME_REAL;
                    self.set_cur_anim_duration_in_msec(desired);
                }
            }
        }
    }

    /// `setAnimationLoopDuration`.
    pub fn set_animation_loop_duration(&mut self, num_frames: UnsignedInt) {
        self.next_duration = None;
        let desired = gm_ceilf(num_frames as Real * MSEC_PER_LOGICFRAME_REAL);
        self.set_cur_anim_duration_in_msec(desired);
    }

    /// `setPauseAnimation`.
    pub fn set_pause_animation(&mut self, pause: bool, now_ms: UnsignedInt) {
        if self.paused == pause {
            return;
        }
        self.paused = pause;
        if self.render == RenderKind::Hlod {
            if let Some(p) = self.playing.clone() {
                if pause {
                    self.animation_mode = p.clock.mode as Int;
                    self.set_animation(p.name, p.anim, p.clock.frame, AnimMode::Manual, now_ms);
                } else {
                    let mode = anim_mode(self.animation_mode);
                    self.set_animation(p.name, p.anim, p.clock.frame, mode, now_ms);
                }
            }
        }
    }

    /// `doDrawModule`, what it does to the state and animation: pausing, a pending
    /// state taking over once the animation completes, a new idle animation or a
    /// restart, and the animation speed following the object's speed.
    pub fn do_draw_module(
        &mut self,
        spec: &ModelDrawSpec,
        inputs: &DrawInputs,
        env: &mut dyn RenderEnv,
        rng: &mut PrngState,
        now_ms: UnsignedInt,
    ) {
        self.set_pause_animation(!inputs.should_animate, now_ms);
        if self.is_animation_complete() {
            if self.state.cur().is_some() {
                if let Some(next) = self.state.take_next() {
                    let duration = self.next_duration.take();
                    self.set_model_state(spec, next, env, rng, now_ms);
                    if let Some(d) = duration {
                        self.set_animation_loop_duration(d);
                    }
                }
            }
            if self.render != RenderKind::None && self.which_anim != -1 {
                if let Some(cur) = self.state.cur() {
                    let info = spec.state(cur);
                    let idle = info
                        .animation_idle
                        .get(self.which_anim as usize)
                        .copied()
                        .unwrap_or(false);
                    if idle || info.flags() & anim_flags::RESTART_ANIM_WHEN_COMPLETE != 0 {
                        // (The state passed as the previous one is the current one.)
                        self.adjust_animation(spec, Some(cur), -1.0, env, rng, now_ms);
                    }
                }
            }
        }
        self.adjust_anim_speed_to_movement_speed(spec, inputs.velocity);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zh_common::ini::{IniLoadType, IniReader};
    use zh_logic::rules::model_state::MODEL_CONDITION_NAMES;

    struct Env;
    impl RenderEnv for Env {
        fn render_kind(&mut self, _: &str) -> RenderKind {
            RenderKind::Hlod
        }
        fn anim(&mut self, name: &str) -> Option<AnimInfo> {
            (name != "missing").then_some(AnimInfo {
                num_frames: 31,
                frame_rate: 30.0,
            })
        }
    }

    fn spec(text: &str) -> ModelDrawSpec {
        let mut ini = IniReader::new("t.ini", text.as_bytes(), IniLoadType::Overwrite);
        ModelDrawSpec::parse(&mut ini).expect("spec")
    }

    fn flags(name: &str) -> ModelConditionFlags {
        let mut f = ModelConditionFlags::default();
        let i = MODEL_CONDITION_NAMES.iter().position(|n| *n == name);
        f.set(i.unwrap() as i32, 1);
        f
    }

    #[test]
    fn a_random_idle_animation_is_chosen_and_changes_when_it_completes() {
        let s = spec(
            "DefaultConditionState\n Model = A\n IdleAnimation = a.i1\n IdleAnimation = a.i2\n IdleAnimation = a.i3\nEnd\nEnd\n",
        );
        let mut d = ModelDraw::new();
        let mut rng = PrngState::new();
        rng.init_random_with_seed(5);
        let none = ModelConditionFlags::default();
        d.replace_model_condition_state(&s, &none, &mut Env, &mut rng, 0);
        let first = d.which_anim;
        assert!((0..3).contains(&first));
        assert_eq!(d.render, RenderKind::Hlod);
        let p = d.playing.clone().expect("playing");
        assert_eq!(p.clock.mode, AnimMode::Once);
        // Not complete yet: nothing changes.
        let inputs = DrawInputs::default();
        d.update_transforms(500);
        d.do_draw_module(&s, &inputs, &mut Env, &mut rng, 500);
        assert_eq!(d.which_anim, first);
        // After the last frame it plays a different idle animation.
        d.update_transforms(5000);
        assert!(d.is_animation_complete());
        d.do_draw_module(&s, &inputs, &mut Env, &mut rng, 5000);
        assert_ne!(d.which_anim, first);
        assert!(!d.is_animation_complete());
    }

    #[test]
    fn condition_states_hide_and_show_sub_objects_until_the_model_changes() {
        // The CARRYING state inherits the default's list and flips it (`parseShowHideSubObject`
        // updates a name already listed); a new model starts a new render object, and `None`
        // empties the inherited list.
        let s = spec(
            "DefaultConditionState\n Model = A\n HideSubObject = Cargo01 Lid\nEnd\n\
             ConditionState = CARRYING\n ShowSubObject = CARGO01\nEnd\n\
             ConditionState = MOVING\n Model = B\n ShowSubObject = None\nEnd\nEnd\n",
        );
        assert_eq!(
            s.condition_states[1].hide_show,
            vec![("cargo01".to_string(), false), ("lid".to_string(), true)]
        );
        let mut rng = PrngState::new();
        let mut d = ModelDraw::new();
        d.replace_model_condition_state(&s, &ModelConditionFlags::default(), &mut Env, &mut rng, 0);
        assert_eq!(
            d.sub_object_hiding,
            vec![("cargo01".to_string(), true), ("lid".to_string(), true)]
        );
        d.replace_model_condition_state(&s, &flags("CARRYING"), &mut Env, &mut rng, 0);
        assert_eq!(
            d.sub_object_hiding,
            vec![("cargo01".to_string(), false), ("lid".to_string(), true)]
        );
        d.replace_model_condition_state(&s, &flags("MOVING"), &mut Env, &mut rng, 0);
        assert!(d.sub_object_hiding.is_empty());
    }

    #[test]
    fn backwards_modes_start_on_the_last_frame_and_start_flags_override() {
        let s = spec(
            "DefaultConditionState\n Model = A\n Animation = a.a\n AnimationMode = LOOP_BACKWARDS\nEnd\nConditionState = MOVING\n Animation = a.a\n AnimationMode = LOOP\n Flags = START_FRAME_LAST\nEnd\nEnd\n",
        );
        let mut rng = PrngState::new();
        let mut d = ModelDraw::new();
        d.replace_model_condition_state(&s, &ModelConditionFlags::default(), &mut Env, &mut rng, 0);
        assert_eq!(d.playing.clone().unwrap().clock.frame, 30.0);
        assert_eq!(d.playing.clone().unwrap().clock.direction, -1.0);
        d.replace_model_condition_state(&s, &flags("MOVING"), &mut Env, &mut rng, 0);
        assert_eq!(d.playing.clone().unwrap().clock.frame, 30.0);
        assert_eq!(d.playing.clone().unwrap().clock.mode, AnimMode::Loop);
    }

    #[test]
    fn a_pending_state_starts_when_the_transition_animation_is_done() {
        let s = spec(
            "DefaultConditionState\n Model = A\n Animation = a.idle\n AnimationMode = LOOP\n TransitionKey = Rest\nEnd\n\
             ConditionState = MOVING\n Animation = a.go\n AnimationMode = LOOP\n TransitionKey = Go\nEnd\n\
             TransitionState = Rest Go\n Animation = a.start\n AnimationMode = ONCE\nEnd\nEnd\n",
        );
        let mut rng = PrngState::new();
        let mut d = ModelDraw::new();
        d.replace_model_condition_state(&s, &ModelConditionFlags::default(), &mut Env, &mut rng, 0);
        let moving = flags("MOVING");
        d.replace_model_condition_state(&s, &moving, &mut Env, &mut rng, 100);
        assert!(matches!(d.state.cur(), Some(StateId::Transition(_))));
        assert!(d.state.next().is_some());
        let inputs = DrawInputs::default();
        d.update_transforms(150);
        d.do_draw_module(&s, &inputs, &mut Env, &mut rng, 150);
        assert!(matches!(d.state.cur(), Some(StateId::Transition(_))));
        d.update_transforms(5000);
        d.do_draw_module(&s, &inputs, &mut Env, &mut rng, 5000);
        assert_eq!(d.state.cur(), Some(StateId::Condition(1)));
        assert!(d.state.next().is_none());
    }

    #[test]
    fn distance_covered_stretches_the_animation_to_the_object_speed() {
        let s = spec(
            "DefaultConditionState\n Model = A\n Animation = a.walk 30\n AnimationMode = LOOP\nEnd\nEnd\n",
        );
        let mut rng = PrngState::new();
        let mut d = ModelDraw::new();
        d.replace_model_condition_state(&s, &ModelConditionFlags::default(), &mut Env, &mut rng, 0);
        let inputs = DrawInputs {
            should_animate: true,
            velocity: Some(1.0),
        };
        d.do_draw_module(&s, &inputs, &mut Env, &mut rng, 10);
        // 31 frames at 30 fps = 1033 ms natural; 30 units at 1 unit per frame = 1000 ms.
        let m = d.playing.clone().unwrap().clock.frame_rate_multiplier;
        assert!((m - 1.0333).abs() < 1e-3, "{m}");
    }

    #[test]
    fn pausing_stops_the_clock_and_resuming_restores_the_mode() {
        let s = spec("DefaultConditionState\n Model = A\n Animation = a.a\n AnimationMode = LOOP\nEnd\nEnd\n");
        let mut rng = PrngState::new();
        let mut d = ModelDraw::new();
        d.replace_model_condition_state(&s, &ModelConditionFlags::default(), &mut Env, &mut rng, 0);
        let off = DrawInputs {
            should_animate: false,
            velocity: None,
        };
        d.do_draw_module(&s, &off, &mut Env, &mut rng, 100);
        assert_eq!(d.playing.clone().unwrap().clock.mode, AnimMode::Manual);
        assert_eq!(d.animation_mode, AnimMode::Loop as Int);
        d.do_draw_module(&s, &DrawInputs::default(), &mut Env, &mut rng, 200);
        assert_eq!(d.playing.clone().unwrap().clock.mode, AnimMode::Loop);
    }
}
