//! The client's drawables: one per object, each holding the state of its model
//! draw modules. No rendering and no write back to the simulation.
//!
//! A drawable here is what `Drawable` keeps of `W3DModelDraw` (`m_curState`,
//! `m_nextState`, the animation clock). The client updates it from the object's
//! `ModelConditionFlags` once per frame ([`DrawableArena::sync_conditions`]) and
//! reads its state, bones and animation frame to draw.
//!
//! This is a skeleton: no module registry, no `Drawable::update`, and the render
//! object (what `isAnimationComplete` asks) is the caller's to report.

use std::collections::BTreeMap;

use zh_common::types::ObjectId;
use zh_logic::object::model_draw::{ModelDrawSpec, StateId};
use zh_logic::rules::model_state::ModelConditionFlags;

use crate::model_state::{ModelDrawState, StateChange};
use crate::pose::AnimClock;

/// One `W3DModelDraw` module of a drawable.
#[derive(Debug, Clone, Default)]
pub struct ModelDrawModule {
    pub state: ModelDrawState,
    /// The playing animation; `None` for a state without one.
    pub clock: Option<AnimClock>,
    /// `m_hideHeadlights`.
    pub hide_headlights: bool,
}

/// A `Drawable`: the modules of the template, in draw module order.
#[derive(Debug, Clone)]
pub struct Drawable {
    pub object: ObjectId,
    pub modules: Vec<ModelDrawModule>,
}

impl Drawable {
    pub fn state(&self, module: usize) -> Option<StateId> {
        self.modules.get(module)?.state.cur()
    }
}

/// What `Drawable::setModelConditionState` did to one module.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModuleChange {
    pub module: usize,
    pub change: StateChange,
}

/// The drawables by the id of their object, in id order.
#[derive(Debug, Clone, Default)]
pub struct DrawableArena {
    drawables: BTreeMap<ObjectId, Drawable>,
}

impl DrawableArena {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.drawables.len()
    }

    pub fn is_empty(&self) -> bool {
        self.drawables.is_empty()
    }

    /// `ThingFactory::newDrawable`: a drawable of `modules` model draw modules, in no
    /// state yet. A drawable already there for the object is replaced.
    pub fn create(&mut self, object: ObjectId, modules: usize) -> &mut Drawable {
        let drawable = Drawable {
            object,
            modules: vec![
                ModelDrawModule {
                    hide_headlights: true,
                    ..Default::default()
                };
                modules
            ],
        };
        self.drawables.insert(object, drawable);
        self.drawables.get_mut(&object).expect("just inserted")
    }

    /// `TheGameClient->destroyDrawable`.
    pub fn destroy(&mut self, object: ObjectId) -> Option<Drawable> {
        self.drawables.remove(&object)
    }

    pub fn get(&self, object: ObjectId) -> Option<&Drawable> {
        self.drawables.get(&object)
    }

    pub fn get_mut(&mut self, object: ObjectId) -> Option<&mut Drawable> {
        self.drawables.get_mut(&object)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Drawable> {
        self.drawables.values()
    }

    /// `Drawable::replaceModelConditionState` on every model draw module: each picks
    /// the state for the flags. `specs` are the drawable's module data, in module
    /// order; `animation_complete(module)` is `isAnimationComplete` of its render
    /// object. Returns the modules that changed state.
    pub fn sync_conditions(
        &mut self,
        object: ObjectId,
        specs: &[&ModelDrawSpec],
        conditions: &ModelConditionFlags,
        mut animation_complete: impl FnMut(usize) -> bool,
    ) -> Vec<ModuleChange> {
        let Some(drawable) = self.drawables.get_mut(&object) else {
            return Vec::new();
        };
        let mut changes = Vec::new();
        for (i, (module, spec)) in drawable.modules.iter_mut().zip(specs).enumerate() {
            module.hide_headlights = crate::model_state::headlights_hidden(conditions);
            let complete = animation_complete(i);
            if let Some(change) = module
                .state
                .replace_model_condition_state(spec, conditions, complete)
            {
                if matches!(change, StateChange::Switched { .. }) {
                    // `adjustAnimation` starts the new state's animation over.
                    module.clock = None;
                }
                if change != StateChange::Ignored {
                    changes.push(ModuleChange { module: i, change });
                }
            }
        }
        changes
    }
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

    #[test]
    fn one_drawable_per_object_follows_the_condition_flags() {
        let s = spec(
            "DefaultConditionState\n Model = A\nEnd\nConditionState = MOVING\n Model = B\nEnd\nEnd\n",
        );
        let mut arena = DrawableArena::new();
        arena.create(ObjectId(7), 1);
        assert_eq!(arena.len(), 1);
        let mut flags = ModelConditionFlags::default();
        let first = arena.sync_conditions(ObjectId(7), &[&s], &flags, |_| true);
        assert_eq!(first.len(), 1);
        assert_eq!(
            arena.get(ObjectId(7)).unwrap().state(0),
            Some(StateId::Condition(0))
        );
        // Nothing changed: nothing reported.
        assert!(arena
            .sync_conditions(ObjectId(7), &[&s], &flags, |_| true)
            .is_empty());
        let moving = MODEL_CONDITION_NAMES.iter().position(|n| *n == "MOVING");
        flags.set(moving.unwrap() as i32, 1);
        arena.sync_conditions(ObjectId(7), &[&s], &flags, |_| true);
        assert_eq!(
            arena.get(ObjectId(7)).unwrap().state(0),
            Some(StateId::Condition(1))
        );
        assert!(arena.destroy(ObjectId(7)).is_some());
        assert!(arena.is_empty());
    }
}
