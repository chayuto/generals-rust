//! Remaining methods of `SimContext`.
//!
//! Moved out of `sim/mod.rs` without change. The `SimView` / `SimApi` impls there forward to these
//! methods under the same names; a method of the same name on the type wins over the trait one.

use super::{SimApi, SimContext};
use crate::arena::ObjectSlot;
use crate::modules::update::ai_update::AiUpdate;
use crate::modules::AttitudeType;

impl SimContext {
    /// `AIUpdateInterface::setAttitude`.
    pub(crate) fn write_ai_attitude(&mut self, owner: ObjectSlot, attitude: AttitudeType) {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        obj.ai_attitude = attitude;
        let Some(ai_ms) = obj.ai_slot else {
            return;
        };
        if let Some(ai) = self
            .resident_state_mut(ai_ms)
            .and_then(|state| state.downcast_mut::<AiUpdate>())
        {
            ai.attitude = attitude;
        } else if !self.world.modules.is_executing(ai_ms) {
            let _ = self.dispatch_module(ai_ms, |m, _, _| {
                if let Some(ai) = m.as_ai_mut() {
                    ai.set_attitude(attitude);
                }
            });
        }
    }
}
