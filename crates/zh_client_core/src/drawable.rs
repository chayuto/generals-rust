//! The client's drawables: one per object, each holding the state of its model
//! draw modules. No rendering and no write back to the simulation.
//!
//! A drawable here is what `Drawable` keeps of its `W3DModelDraw` modules
//! ([`ModelDraw`]: condition state, playing animation). The client updates it from
//! the object's `ModelConditionFlags` once per frame ([`DrawableArena::update`]:
//! `Drawable::replaceModelConditionState`, then each module's `doDrawModule`) and
//! reads its state, bones and animation frame to draw.
//!
//! The derived draw modules keep their own state next to this (see `tank_draw` and
//! the other modules of the crate); there is no module registry yet.

use std::collections::BTreeMap;

use zh_common::random_value::PrngState;
use zh_common::types::{ObjectId, UnsignedInt};
use zh_logic::object::model_draw::{ModelDrawSpec, StateId};
use zh_logic::rules::model_state::ModelConditionFlags;

use crate::client_update::ClientUpdateModule;
use crate::model_draw::{DrawInputs, ModelDraw, RenderEnv};
use crate::model_state::StateChange;
use crate::pose::Matrix3D;
use crate::tint_envelope::{flash_as_selected, TintEnvelope};

/// A `Drawable`: the modules of the template, in draw module order.
#[derive(Debug, Clone)]
pub struct Drawable {
    pub object: ObjectId,
    pub modules: Vec<ModelDraw>,
    /// `m_selectionFlashEnvelope`, made the first time the drawable flashes.
    pub selection_flash: Option<TintEnvelope>,
    /// The `ClientUpdate` modules of the template, in the template's order
    /// (`Drawable::m_modules[MODULETYPE_CLIENT_UPDATE]`).
    pub client_updates: Vec<ClientUpdateModule>,
    /// `m_hidden`: `Drawable::setDrawableHidden`.
    hidden: bool,
    /// `m_shadowsEnabled` (`Drawable::setShadowsEnabled`).
    pub shadows_enabled: bool,
    /// `m_instance`, `None` while it is the identity (`m_instanceIsIdentity`).
    instance: Option<Matrix3D>,
}

impl Drawable {
    /// A drawable of `modules` model draw modules and no client updates, shown, with its
    /// shadows on and the identity for its instance matrix.
    pub fn new(object: ObjectId, modules: usize) -> Self {
        Self {
            object,
            modules: vec![ModelDraw::new(); modules],
            selection_flash: None,
            client_updates: Vec::new(),
            hidden: false,
            shadows_enabled: true,
            instance: None,
        }
    }

    /// `Drawable::setDrawableHidden`.
    pub fn set_hidden(&mut self, hidden: bool) {
        self.hidden = hidden;
    }

    /// `Drawable::isDrawableEffectivelyHidden`: hidden, or hidden by stealth (the client has no
    /// stealth look yet, so only the first).
    pub fn is_effectively_hidden(&self) -> bool {
        self.hidden
    }

    /// `Drawable::getInstanceMatrix`: the identity when none is set.
    pub fn instance_matrix(&self) -> Matrix3D {
        self.instance.unwrap_or(Matrix3D::IDENTITY)
    }

    /// `Drawable::setInstanceMatrix`; `None` makes the identity again.
    pub fn set_instance_matrix(&mut self, instance: Option<Matrix3D>) {
        self.instance = instance;
    }

    /// `Drawable::isInstanceIdentity`.
    pub fn is_instance_identity(&self) -> bool {
        self.instance.is_none()
    }

    /// `Drawable::findClientUpdateModule(AnimatedParticleSysBoneClientUpdate)`.
    pub fn has_animated_bone_updates(&self) -> bool {
        self.client_updates
            .iter()
            .any(|m| matches!(m, ClientUpdateModule::AnimatedParticleSysBone(_)))
    }

    /// `Drawable::flashAsSelected` with `peak` made by [`selection_flash_peak`].
    pub fn flash_as_selected(&mut self, peak: [f32; 3]) {
        flash_as_selected(&mut self.selection_flash, peak);
    }

    /// `Drawable::getSelectionColor`: what the flash adds to the lights, if it has any effect.
    pub fn selection_color(&self) -> Option<[f32; 3]> {
        self.selection_flash
            .as_ref()
            .filter(|e| e.is_effective())
            .map(TintEnvelope::color)
    }

    pub fn state(&self, module: usize) -> Option<StateId> {
        self.modules.get(module)?.state.cur()
    }
}

/// What `Drawable::replaceModelConditionState` did to one module.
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
        let drawable = Drawable::new(object, modules);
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

    /// `TintEnvelope::update` of each drawable's selection flash.
    pub fn update_tints(&mut self, time_scale: f32) {
        for d in self.drawables.values_mut() {
            if let Some(e) = d.selection_flash.as_mut() {
                e.update(time_scale);
            }
        }
    }

    pub fn get_mut(&mut self, object: ObjectId) -> Option<&mut Drawable> {
        self.drawables.get_mut(&object)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Drawable> {
        self.drawables.values()
    }

    /// `Drawable::replaceModelConditionState` on every model draw module: each picks
    /// the state for the flags. `specs` are the drawable's module data, in module
    /// order. Returns the modules that changed state.
    pub fn sync_conditions(
        &mut self,
        object: ObjectId,
        specs: &[&ModelDrawSpec],
        conditions: &ModelConditionFlags,
        env: &mut dyn RenderEnv,
        rng: &mut PrngState,
        now_ms: UnsignedInt,
    ) -> Vec<ModuleChange> {
        let Some(drawable) = self.drawables.get_mut(&object) else {
            return Vec::new();
        };
        let mut changes = Vec::new();
        for (i, (module, spec)) in drawable.modules.iter_mut().zip(specs).enumerate() {
            if let Some(change) =
                module.replace_model_condition_state(spec, conditions, env, rng, now_ms)
            {
                if change != StateChange::Ignored {
                    changes.push(ModuleChange { module: i, change });
                }
            }
        }
        changes
    }

    /// One client frame of a drawable: the condition flags are applied, then each
    /// module runs `doDrawModule`. The animation clocks move only when the drawable is
    /// drawn ([`DrawableArena::sync_transforms`]).
    pub fn update(
        &mut self,
        object: ObjectId,
        specs: &[&ModelDrawSpec],
        conditions: &ModelConditionFlags,
        inputs: &DrawInputs,
        env: &mut dyn RenderEnv,
        rng: &mut PrngState,
        now_ms: UnsignedInt,
    ) -> Vec<ModuleChange> {
        let changes = self.sync_conditions(object, specs, conditions, env, rng, now_ms);
        if let Some(drawable) = self.drawables.get_mut(&object) {
            for (module, spec) in drawable.modules.iter_mut().zip(specs) {
                module.do_draw_module(spec, inputs, env, rng, now_ms);
            }
        }
        changes
    }

    /// The render objects of a drawn drawable update their transforms
    /// (`Animatable3DObjClass::Render` calls `Update_Sub_Object_Transforms`), which is what
    /// moves their animation clocks: an object that is not drawn keeps its last frame and sync
    /// time, and a loop unseen for more than two periods starts again at frame 0
    /// (`Compute_Current_Frame`).
    pub fn sync_transforms(&mut self, object: ObjectId, now_ms: UnsignedInt) {
        if let Some(drawable) = self.drawables.get_mut(&object) {
            for module in drawable.modules.iter_mut() {
                module.update_transforms(now_ms);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model_draw::{AnimInfo, RenderKind};
    use zh_common::ini::{IniLoadType, IniReader};
    use zh_logic::rules::model_state::MODEL_CONDITION_NAMES;

    struct Env;
    impl RenderEnv for Env {
        fn render_kind(&mut self, _: &str) -> RenderKind {
            RenderKind::Hlod
        }
        fn anim(&mut self, _: &str) -> Option<AnimInfo> {
            None
        }
    }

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
        let mut rng = PrngState::new();
        arena.create(ObjectId(7), 1);
        assert_eq!(arena.len(), 1);
        let mut flags = ModelConditionFlags::default();
        let first = arena.sync_conditions(ObjectId(7), &[&s], &flags, &mut Env, &mut rng, 0);
        assert_eq!(first.len(), 1);
        assert_eq!(
            arena.get(ObjectId(7)).unwrap().state(0),
            Some(StateId::Condition(0))
        );
        // Nothing changed: nothing reported.
        assert!(arena
            .sync_conditions(ObjectId(7), &[&s], &flags, &mut Env, &mut rng, 0)
            .is_empty());
        let moving = MODEL_CONDITION_NAMES.iter().position(|n| *n == "MOVING");
        flags.set(moving.unwrap() as i32, 1);
        arena.update(
            ObjectId(7),
            &[&s],
            &flags,
            &DrawInputs::default(),
            &mut Env,
            &mut rng,
            33,
        );
        assert_eq!(
            arena.get(ObjectId(7)).unwrap().state(0),
            Some(StateId::Condition(1))
        );
        assert!(arena.destroy(ObjectId(7)).is_some());
        assert!(arena.is_empty());
    }
}
