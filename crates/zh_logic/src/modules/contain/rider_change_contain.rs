//! `PKT-294`: `RiderChangeContain`, the combat bike: one rider at a time, who gives the bike
//! its weapon, command set and experience, and a scuttle when the rider leaves.
//!
//! Packet: `packets/phase5/PKT-294_RiderChangeContain.md`. Golden test:
//! `golden_rider_change_contain`.

use crate::arena::{ModuleContext, ObjectSlot};
use crate::combat::locomotor_set::{LocomotorSetType, LOCOMOTOR_SET_NAMES};
use crate::modules::behavior::behavior_module::xfer_module_version;
use crate::modules::contain::open_contain::{
    apply_contain_deferred_op, exit_object_via_door, impl_contain_module, kill_object, ContainBehavior, OpenContainCore,
    OpenContainModuleData,
};
use crate::modules::contain::transport_contain::{
    transport_is_valid_container_for, transport_kill_riders_not_free_to_exit,
    transport_on_capture, transport_on_containing, transport_on_removing,
    transport_passenger_allowed_to_fire, transport_reserve_door, transport_update, transport_xfer,
    TransportBehavior, TransportContainModuleData, TransportContainState,
};
use crate::modules::module::{
    BehaviorModule, CommandSourceType, ExitDoorType, ModuleData,
};
use crate::modules::module_data::module_data;
use crate::modules::module_data::parse::duration;
use crate::modules::module_data::{push, DataPart, FieldList};
use crate::modules::module_factory::ModuleParseContext;
use crate::rules::combat_types::{DamageType, DeathType, WeaponSetType, WEAPON_SET_NAMES};
use crate::rules::disabled_types::DisabledType;
use crate::rules::kind_of::KindOfType;
use crate::rules::model_state::{
    ModelConditionFlagType, ModelConditionFlags, MODEL_CONDITION_NAMES,
};
use crate::rules::object_status_types::{ObjectStatusType, OBJECT_STATUS_NAMES};
use crate::sim::{SimApi, SimView};
use zh_common::ini::{IniError, IniReader, SEPS_DEFAULT};
use zh_common::types::{
    Bool, Int, ObjectId, Real, TeamId, UnsignedInt, UpdateSleepTime, FALSE, TRUE,
};
use zh_common::xfer::{Xfer, XferError};

pub const MAX_RIDERS: usize = 8;

/// `RiderInfo`; the enum members are indices into their name tables.
#[derive(Debug, Clone, Default)]
pub struct RiderInfo {
    pub template_name: String,
    pub weapon_set_flag: Int,
    pub model_condition_flag_type: Int,
    pub object_status_type: Int,
    pub command_set: String,
    pub locomotor_set_type: Int,
}

/// `Rider1` to `Rider8`.
#[derive(Debug, Clone, Default)]
pub struct Riders(pub [RiderInfo; MAX_RIDERS]);

fn model_condition(
    v: &mut Int,
    r: &mut IniReader<'_>,
    _: &ModuleParseContext<'_>,
) -> Result<(), IniError> {
    r.parse_index_list(v, &MODEL_CONDITION_NAMES)
}

/// `parseRiderInfo`: template, model condition, weapon set flag, status, command set,
/// locomotor set.
fn rider(info: &mut RiderInfo, r: &mut IniReader<'_>) -> Result<(), IniError> {
    info.template_name = r.next_token(SEPS_DEFAULT)?.to_owned();
    r.parse_index_list(&mut info.model_condition_flag_type, &MODEL_CONDITION_NAMES)?;
    r.parse_index_list(&mut info.weapon_set_flag, &WEAPON_SET_NAMES)?;
    r.parse_index_list(&mut info.object_status_type, &OBJECT_STATUS_NAMES)?;
    info.command_set = r.next_token(SEPS_DEFAULT)?.to_owned();
    r.parse_index_list(&mut info.locomotor_set_type, &LOCOMOTOR_SET_NAMES)
}

fn rider_index(field: &str) -> Option<usize> {
    let number = field.strip_prefix("Rider")?;
    (0..MAX_RIDERS).find(|i| number == (i + 1).to_string())
}

impl DataPart for Riders {
    fn parse_part(
        &mut self,
        field: &str,
        reader: &mut IniReader<'_>,
        _: &ModuleParseContext<'_>,
    ) -> Option<Result<(), IniError>> {
        let index = rider_index(field)?;
        Some(rider(&mut self.0[index], reader))
    }

    fn part_fields(&self, _: Real, out: &mut FieldList) {
        for (i, info) in self.0.iter().enumerate() {
            let text = format!(
                "{}|{}|{}|{}|{}|{}",
                info.template_name,
                info.model_condition_flag_type,
                info.weapon_set_flag,
                info.object_status_type,
                info.command_set,
                info.locomotor_set_type
            );
            push(out, &format!("Rider{}", i + 1), &text);
        }
    }
}

module_data! {
    /// `RiderChangeContainModuleData`.
    RiderChangeContainModuleData = "RiderChangeContain";
    part riders: Riders = |_, _| Riders::default();
    part transport: TransportContainModuleData = TransportContainModuleData::new;
    "ScuttleDelay" => scuttle_frames: UnsignedInt = 0, duration;
    /// `MODELCONDITION_TOPPLED`.
    "ScuttleStatus" => scuttle_state: Int = ModelConditionFlagType::Toppled as Int, model_condition;
}

/// Runtime instance of `RiderChangeContain`.
pub struct RiderChangeContain {
    pub data: RiderChangeContainModuleData,
    /// The `TransportContain` base, whose own copies of the two members below are the ones
    /// that count.
    pub state: TransportContainState,
    /// The class's own `m_extraSlotsInUse` and `m_frameExitNotBusy` shadow the base's:
    /// nothing changes them, but they are saved.
    extra_slots_in_use: Int,
    frame_exit_not_busy: UnsignedInt,
    scuttled_on_frame: UnsignedInt,
    containing: Bool,
}

impl RiderChangeContain {
    pub fn new(data: RiderChangeContainModuleData) -> Self {
        let state = TransportContainState::new(data.transport.open.passengers_allowed_to_fire);
        Self {
            data,
            state,
            extra_slots_in_use: 0,
            frame_exit_not_busy: 0,
            scuttled_on_frame: 0,
            containing: FALSE,
        }
    }

    /// The first rider entry whose template is equivalent to the object's.
    fn rider_info(&self, sim: &dyn SimView, obj: ObjectSlot) -> Option<RiderInfo> {
        let factory = &sim.rules().thing_factory;
        let template = sim.object(obj)?.thing.template_override().get_final(factory)?;
        self.data
            .riders
            .0
            .iter()
            .find(|info| {
                factory
                    .find_template(&info.template_name)
                    .is_some_and(|t| t.is_equivalent_to(template) != FALSE)
            })
            .cloned()
    }

    /// `aiEvacuateInstantly(TRUE, CMD_FROM_AI)` on the bike, from inside its own contain
    /// module. The AI takes the command, but its calls back into this module find it busy,
    /// so what they would do to the riders is done here.
    fn evacuate_instantly(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        let owner = ctx.owner_slot;
        if sim.has_ai(owner) == FALSE {
            return;
        }
        sim.ai_evacuate_instantly(owner, CommandSourceType::FromAi);
        let subdued = sim
            .object(owner)
            .is_none_or(|o| o.is_disabled_by_type(DisabledType::Subdued) != FALSE);
        if subdued {
            return;
        }
        let riders = self.state.core.contain_list.clone();
        for &id in &riders {
            if let Some(rider) = sim.find_object(id) {
                if sim.object_is_kind_of(rider, KindOfType::StealthGarrison) != FALSE {
                    sim.mark_stealth_detected(rider, 0);
                }
            }
        }
        for id in riders {
            let Some(rider) = sim.find_object(id) else {
                continue;
            };
            if sim.has_ai(rider) == FALSE {
                continue;
            }
            // The arriving rider is not yet contained, and refuses the order.
            let held = sim
                .object(rider)
                .is_some_and(|o| o.container(|c| sim.object_generation(c)) == Some(owner));
            sim.order_ai_exit_instantly(rider, owner, CommandSourceType::FromAi);
            if held {
                exit_object_via_door(self, sim, ctx, rider);
            }
        }
    }

    fn on_containing(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext, rider: ObjectSlot) {
        let owner = ctx.owner_slot;
        self.containing = TRUE;
        if self.state.payload_created != FALSE {
            self.evacuate_instantly(sim, ctx);
        }
        if let Some(info) = self.rider_info(&*sim, rider) {
            sim.set_model_condition_state(
                owner,
                ModelConditionFlagType::from_i32(info.model_condition_flag_type),
            );
            if let Some(flag) = WeaponSetType::from_i32(info.weapon_set_flag) {
                sim.set_weapon_set_flag(owner, flag, TRUE);
            }
            if let Some(status) = ObjectStatusType::from_i32(info.object_status_type) {
                sim.set_status(owner, status);
            }
            sim.set_command_set(owner, &info.command_set);
            if sim.has_ai(owner) != FALSE {
                if let Some(set) = LocomotorSetType::from_i32(info.locomotor_set_type) {
                    sim.ai_choose_locomotor_set(owner, set);
                }
            }
            let stealthed = sim.object(owner).is_some_and(|o| {
                o.status.test(ObjectStatusType::Stealthed as Int) != FALSE && o.stealth_slot.is_some()
            });
            if stealthed {
                sim.mark_stealth_detected(owner, 0);
            }
            // The bike takes over the rider's experience.
            let level = sim.object_veterancy_level(rider);
            #[cfg(not(feature = "retail-crc"))]
            {
                let trainable = sim.object_is_trainable(rider);
                if let Some(bike) = sim.object_mut(owner) {
                    bike.experience_tracker.set_trainable(trainable);
                }
            }
            sim.set_veterancy_level(owner, level, FALSE, FALSE);
            sim.set_experience_and_level(rider, 0);
        }
        transport_on_containing(self, sim, ctx, rider);
        self.containing = FALSE;
    }

    fn on_removing(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext, rider: ObjectSlot) {
        let owner = ctx.owner_slot;
        if sim
            .object(owner)
            .is_none_or(|o| o.is_effectively_dead() != FALSE)
        {
            sim.destroy_object(rider);
            return;
        }
        if self.state.payload_created != FALSE {
            transport_on_removing(self, sim, ctx, rider);
        }
        if let Some(info) = self.rider_info(&*sim, rider) {
            let mut clear = ModelConditionFlags::new();
            clear.set(info.model_condition_flag_type, TRUE as Int);
            clear.set(ModelConditionFlagType::Door1Closing as Int, TRUE as Int);
            sim.clear_and_set_model_condition_flags(owner, &clear, &ModelConditionFlags::new());
            if let Some(flag) = WeaponSetType::from_i32(info.weapon_set_flag) {
                sim.set_weapon_set_flag(owner, flag, FALSE);
            }
            if let Some(status) = ObjectStatusType::from_i32(info.object_status_type) {
                sim.clear_status(owner, status);
            }
            // The rider gets the bike's experience back.
            let trainable = sim.object(owner).and_then(|o| {
                o.thing
                    .template_override()
                    .get_final(&sim.rules().thing_factory)
                    .map(|t| t.is_trainable())
            });
            if let (Some(trainable), Some(bike)) = (trainable, sim.object_mut(owner)) {
                bike.experience_tracker.set_trainable(trainable);
            }
            let level = sim.object_veterancy_level(owner);
            sim.set_veterancy_level(rider, level, FALSE, FALSE);
            sim.set_experience_and_level(owner, 0);
        }
        // The rest is a rider leaving rather than being replaced.
        if self.containing == FALSE
            && sim.object_has_drawable(owner) != FALSE
            && sim.object_has_drawable(rider) != FALSE
        {
            self.scuttled_on_frame = sim.frame();
            sim.set_status(owner, ObjectStatusType::Unselectable);
            sim.set_model_condition_state(
                owner,
                ModelConditionFlagType::from_i32(self.data.scuttle_state),
            );
            if sim.has_ai(owner) != FALSE && sim.ai_is_moving(owner) == FALSE {
                sim.set_status(owner, ObjectStatusType::Immobile);
            }
        }
    }
}

impl TransportBehavior for RiderChangeContain {
    fn transport_data(&self) -> &TransportContainModuleData {
        &self.data.transport
    }
    fn transport(&self) -> &TransportContainState {
        &self.state
    }
    fn transport_mut(&mut self) -> &mut TransportContainState {
        &mut self.state
    }
}

impl ContainBehavior for RiderChangeContain {
    fn open_data(&self) -> &OpenContainModuleData {
        &self.data.transport.open
    }
    fn open_core(&self) -> &OpenContainCore {
        &self.state.core
    }
    fn open_core_mut(&mut self) -> &mut OpenContainCore {
        &mut self.state.core
    }
    fn contain_max_value(&self) -> Int {
        self.data.transport.slot_capacity
    }
    fn is_rider_change(&self) -> Bool {
        TRUE
    }
    /// `friend_getRider`.
    fn rider_view(&self, sim: &dyn SimView) -> Option<ObjectSlot> {
        sim.find_object(*self.state.core.contain_list.first()?)
    }
    fn xfer_module(&mut self, xfer: &mut dyn Xfer, sim: &dyn SimView) -> Result<(), XferError> {
        let _ = xfer_module_version(xfer, 1)?;
        transport_xfer(&mut self.state, xfer, sim)?;
        xfer.xfer_bool(&mut self.state.payload_created)?;
        xfer.xfer_int(&mut self.extra_slots_in_use)?;
        xfer.xfer_unsigned_int(&mut self.frame_exit_not_busy)
    }
    fn update_module(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
        if self.scuttled_on_frame != 0
            && self.scuttled_on_frame.wrapping_add(self.data.scuttle_frames) <= sim.frame()
        {
            kill_object(
                sim,
                ctx.owner_slot,
                DamageType::Unresistable,
                DeathType::Toppled,
            );
            // The bike dies, and empties itself, before the transport's own update.
            for op in sim.take_deferred_ops(ctx.mod_slot) {
                apply_contain_deferred_op(self, op, sim, ctx);
            }
        }
        transport_update(self, sim, ctx)
    }
    fn is_valid_container(
        &self,
        sim: &dyn SimView,
        ctx: ModuleContext,
        rider: ObjectSlot,
        _check_capacity: Bool,
    ) -> Bool {
        // Capacity is never checked: a new rider replaces the old one.
        if transport_is_valid_container_for(self, sim, ctx, rider, FALSE) == FALSE
            || self.scuttled_on_frame != 0
        {
            return FALSE;
        }
        Bool::from(self.rider_info(sim, rider).is_some())
    }
    fn passenger_allowed_to_fire(
        &self,
        sim: &dyn SimView,
        ctx: ModuleContext,
        id: ObjectId,
    ) -> Bool {
        transport_passenger_allowed_to_fire(&self.state.core, sim, ctx, id)
    }
    fn contained(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext, rider: ObjectSlot) {
        self.on_containing(sim, ctx, rider);
    }
    fn removing(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext, rider: ObjectSlot) {
        self.on_removing(sim, ctx, rider);
    }
    fn kill_riders_not_free_to_exit(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        transport_kill_riders_not_free_to_exit(self, sim, ctx);
    }
    fn capture(
        &mut self,
        sim: &mut dyn SimApi,
        ctx: ModuleContext,
        old_team: TeamId,
        new_team: TeamId,
    ) {
        transport_on_capture(self, sim, ctx, old_team, new_team);
    }
    /// `isExitBusy` does not space the exits out.
    fn exit_busy(&self, _sim: &dyn SimView, _ctx: ModuleContext) -> Bool {
        FALSE
    }
    fn reserve_door(
        &mut self,
        sim: &mut dyn SimApi,
        ctx: ModuleContext,
        specific_obj: Option<ObjectSlot>,
    ) -> ExitDoorType {
        transport_reserve_door(sim, ctx, specific_obj)
    }
}

impl_contain_module!(RiderChangeContain);

pub fn create_rider_change_contain(
    data: &dyn ModuleData,
    _ctx: ModuleContext,
) -> Box<dyn BehaviorModule> {
    let typed = data
        .as_any()
        .downcast_ref::<RiderChangeContainModuleData>()
        .expect("RiderChangeContain data type mismatch")
        .clone();
    Box::new(RiderChangeContain::new(typed))
}
