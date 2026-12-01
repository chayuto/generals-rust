//! Which `ModelConditionInfo` a `W3DModelDraw` shows: `findBestInfo` over the
//! module's condition states, and the `m_curState` / `m_nextState` pair that
//! `setModelState` maintains across changes, including the transition states and
//! the allow-to-finish wait (`W3DModelDraw.cpp`).
//!
//! The reference compares states by pointer; here a [`StateId`] does the same.
//! What depends on the playing animation is passed in: `animation_complete` is
//! `isAnimationComplete(m_renderObject)`, true when there is no animation or the
//! render object has no bones.
//!
//! Golden test: `tests/golden_model_state.rs` (`findBestInfo` and the transition
//! lookup against the reference); the sequencing is covered by the unit tests below,
//! as it depends on the animation clock.

use zh_logic::object::model_draw::{ModelConditionBoneSpec, ModelDrawSpec, StateId};
use zh_logic::rules::model_state::{ModelConditionFlagType, ModelConditionFlags};

/// What `setModelState` did with a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateChange {
    /// The state was current or already pending: nothing changed.
    Ignored,
    /// The current state's animation is left to finish; the new state waits in
    /// `next` (`WaitForStateToFinishIfPossible`).
    Deferred,
    /// `cur` is now the requested state, or the transition state leading to it.
    Switched {
        previous: Option<StateId>,
        /// The render object is made anew: the model or the turret bones differ.
        new_render_object: bool,
    },
}

/// `m_curState` and `m_nextState` of one `W3DModelDraw`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ModelDrawState {
    cur: Option<StateId>,
    next: Option<StateId>,
}

impl ModelDrawState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cur(&self) -> Option<StateId> {
        self.cur
    }

    pub fn next(&self) -> Option<StateId> {
        self.next
    }

    /// `W3DModelDrawModuleData::findBestInfo`.
    pub fn find_best_info(
        spec: &ModelDrawSpec,
        conditions: &ModelConditionFlags,
    ) -> Option<StateId> {
        spec.find_best_info(conditions).map(StateId::Condition)
    }

    /// `W3DModelDraw::replaceModelConditionState`: the best state for the flags is
    /// requested. (The headlights follow `NIGHT`; see [`headlights_hidden`].)
    pub fn replace_model_condition_state(
        &mut self,
        spec: &ModelDrawSpec,
        conditions: &ModelConditionFlags,
        animation_complete: bool,
    ) -> Option<StateChange> {
        let info = Self::find_best_info(spec, conditions)?;
        Some(self.set_model_state(spec, info, animation_complete))
    }

    /// `W3DModelDraw::setModelState`.
    pub fn set_model_state(
        &mut self,
        spec: &ModelDrawSpec,
        new_state: StateId,
        animation_complete: bool,
    ) -> StateChange {
        let mut new_state = new_state;
        let mut next_state = None;
        if let Some(cur) = self.cur {
            if (cur == new_state && self.next.is_none()) || self.next == Some(new_state) {
                return StateChange::Ignored;
            }
            let (c, n) = (spec.state(cur), spec.state(new_state));
            // No model name, no render object.
            let has_render_object = !c.model_name.is_empty();
            if new_state != cur
                && !n.allow_to_finish_key.is_empty()
                && n.allow_to_finish_key == c.transition_key
                && has_render_object
                && !animation_complete
            {
                self.next = Some(new_state);
                return StateChange::Deferred;
            }
            if new_state != cur && !c.transition_key.is_empty() && !n.transition_key.is_empty() {
                if let Some(t) = spec.find_transition(&c.transition_key, &n.transition_key) {
                    next_state = Some(new_state);
                    new_state = StateId::Transition(t);
                }
            }
        }
        let previous = self.cur;
        let new_render_object = match previous {
            None => true,
            Some(p) => render_object_differs(spec.state(new_state), spec.state(p)),
        };
        self.cur = Some(new_state);
        self.next = next_state;
        StateChange::Switched {
            previous,
            new_render_object,
        }
    }

    /// The block of `W3DModelDraw::doDrawModule` that runs when the animation is
    /// complete: a pending state takes over. Returns what it did, if anything.
    pub fn animation_completed(&mut self, spec: &ModelDrawSpec) -> Option<StateChange> {
        self.cur?;
        let next = self.next.take()?;
        Some(self.set_model_state(spec, next, true))
    }

    /// `m_nextState = nullptr`, returning what it was.
    pub fn take_next(&mut self) -> Option<StateId> {
        self.next.take()
    }

    /// `replaceIndicatorColor`: the state is set again from nothing, so the render
    /// object is rebuilt and no transition is taken.
    pub fn reset_to_current(&mut self, spec: &ModelDrawSpec) -> Option<StateChange> {
        let cur = self.cur.take()?;
        self.next = None;
        Some(self.set_model_state(spec, cur, true))
    }
}

/// `newState->m_modelName != m_curState->m_modelName || turretNamesDiffer(..)`,
/// with every state's turret bones taken as validated.
fn render_object_differs(a: &ModelConditionBoneSpec, b: &ModelConditionBoneSpec) -> bool {
    a.model_name != b.model_name
        || a.turrets
            .iter()
            .zip(&b.turrets)
            .any(|(x, y)| x.angle_bone != y.angle_bone || x.pitch_bone != y.pitch_bone)
}

/// `W3DModelDraw::replaceModelConditionState`: `m_hideHeadlights` is set unless `NIGHT`.
pub fn headlights_hidden(conditions: &ModelConditionFlags) -> bool {
    conditions.test(ModelConditionFlagType::Night.as_i32()) == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use zh_common::ini::{IniLoadType, IniReader};
    use zh_logic::rules::model_state::MODEL_CONDITION_NAMES;

    fn spec(text: &str) -> ModelDrawSpec {
        let mut ini = IniReader::new("t.ini", text.as_bytes(), IniLoadType::Overwrite);
        ModelDrawSpec::parse(&mut ini).expect("spec")
    }

    fn flags(names: &[&str]) -> ModelConditionFlags {
        let mut f = ModelConditionFlags::default();
        for n in names {
            let i = MODEL_CONDITION_NAMES
                .iter()
                .position(|x| x == n)
                .expect("flag");
            f.set(i as i32, 1);
        }
        f
    }

    const DOORS: &str = "\
DefaultConditionState
  Model = M_CLOSED
  TransitionKey = Closed
End
ConditionState = DOOR_1_OPENING
  Model = M_OPEN
  TransitionKey = Open
End
ConditionState = DOOR_1_WAITING_OPEN
  Model = M_OPEN
  WaitForStateToFinishIfPossible = Closed
End
TransitionState = Closed Open
  Model = M_OPENING
  Animation = anim_open
  AnimationMode = ONCE
End
End
";

    #[test]
    fn best_state_prefers_more_matching_flags_then_fewer_extra() {
        let s = spec(DOORS);
        assert_eq!(s.condition_states.len(), 3);
        assert_eq!(s.transitions.len(), 1);
        let pick = |names: &[&str]| ModelDrawState::find_best_info(&s, &flags(names));
        assert_eq!(pick(&[]), Some(StateId::Condition(0)));
        assert_eq!(pick(&["DOOR_1_OPENING"]), Some(StateId::Condition(1)));
        assert_eq!(
            pick(&["DOOR_1_OPENING", "MOVING"]),
            Some(StateId::Condition(1))
        );
    }

    #[test]
    fn a_transition_state_runs_before_the_requested_state() {
        let s = spec(DOORS);
        let mut st = ModelDrawState::new();
        let first = st.replace_model_condition_state(&s, &flags(&[]), true);
        assert!(matches!(
            first,
            Some(StateChange::Switched {
                previous: None,
                new_render_object: true
            })
        ));
        let go = st.replace_model_condition_state(&s, &flags(&["DOOR_1_OPENING"]), true);
        assert!(matches!(
            go,
            Some(StateChange::Switched {
                new_render_object: true,
                ..
            })
        ));
        assert_eq!(st.cur(), Some(StateId::Transition(0)));
        assert_eq!(st.next(), Some(StateId::Condition(1)));
        // The same request again is already pending.
        assert_eq!(
            st.replace_model_condition_state(&s, &flags(&["DOOR_1_OPENING"]), true),
            Some(StateChange::Ignored)
        );
        st.animation_completed(&s).expect("takes over");
        assert_eq!(st.cur(), Some(StateId::Condition(1)));
        assert_eq!(st.next(), None);
        assert_eq!(st.animation_completed(&s), None);
    }

    #[test]
    fn a_state_that_waits_for_the_key_defers_while_the_animation_plays() {
        let s = spec(DOORS);
        let mut st = ModelDrawState::new();
        st.replace_model_condition_state(&s, &flags(&[]), true);
        // `WaitForStateToFinishIfPossible = Closed` matches the current key.
        let c = st.replace_model_condition_state(&s, &flags(&["DOOR_1_WAITING_OPEN"]), false);
        assert_eq!(c, Some(StateChange::Deferred));
        assert_eq!(st.cur(), Some(StateId::Condition(0)));
        assert_eq!(st.next(), Some(StateId::Condition(2)));
        st.animation_completed(&s);
        assert_eq!(st.cur(), Some(StateId::Condition(2)));
    }

    #[test]
    fn a_finished_animation_does_not_defer() {
        let s = spec(DOORS);
        let mut st = ModelDrawState::new();
        st.replace_model_condition_state(&s, &flags(&[]), true);
        let c = st.replace_model_condition_state(&s, &flags(&["DOOR_1_WAITING_OPEN"]), true);
        assert!(matches!(c, Some(StateChange::Switched { .. })));
        assert_eq!(st.cur(), Some(StateId::Condition(2)));
    }

    #[test]
    fn ignored_flags_do_not_choose() {
        let s = spec(
            "IgnoreConditionStates = MOVING\nDefaultConditionState\n Model = A\nEnd\nConditionState = DAMAGED\n Model = B\nEnd\nEnd\n",
        );
        let pick = |n: &[&str]| ModelDrawState::find_best_info(&s, &flags(n));
        assert_eq!(pick(&["MOVING"]), Some(StateId::Condition(0)));
        assert_eq!(pick(&["MOVING", "DAMAGED"]), Some(StateId::Condition(1)));
    }

    #[test]
    fn same_model_keeps_the_render_object() {
        let s = spec(
            "DefaultConditionState\n Model = A\nEnd\nConditionState = DAMAGED\n Model = A\nEnd\nEnd\n",
        );
        let mut st = ModelDrawState::new();
        st.replace_model_condition_state(&s, &flags(&[]), true);
        assert_eq!(
            st.replace_model_condition_state(&s, &flags(&["DAMAGED"]), true),
            Some(StateChange::Switched {
                previous: Some(StateId::Condition(0)),
                new_render_object: false
            })
        );
    }
}
