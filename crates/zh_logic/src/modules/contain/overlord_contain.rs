//! `OverlordContain` (`PKT-284`): a transport whose portable structure, once carried, answers
//! for its contents.
//!
//! Packet: `packets/phase5/PKT-284_OverlordContain.md`. Golden suite:
//! `crates/zh_logic/tests/updates/golden_overlord_contain.rs`.
//!
//! While redirection is on and the first rider has a contain module, the contain and exit
//! interfaces forward to that module. Not ported: pips, control bar display and the selection
//! flash (client only). The rally point stays on the outer module.

use crate::arena::{ModuleContext, ObjectSlot, ThingTemplateId};
use crate::combat::damage::DamageInfo;
use crate::gamelogic::global_data::BodyDamageType;
use crate::modules::behavior::behavior_module::xfer_module_version;
use crate::modules::contain::open_contain::{
    add_or_remove_obj_from_world, add_to_contain, exit_object_via_door, impl_contain_module,
    kill_object, on_die, remove_all_contained, remove_from_contain, ContainBehavior,
    OpenContainCore, OpenContainModuleData,
};
use crate::modules::contain::transport_contain::{
    transport_exit_busy, transport_is_rider_free_to_exit, transport_is_valid_container_for,
    transport_kill_riders_not_free_to_exit, transport_on_containing, transport_on_removing,
    transport_passenger_allowed_to_fire, transport_reserve_door, transport_update, transport_xfer,
    TransportBehavior, TransportContainModuleData, TransportContainState,
};
use crate::modules::module::{BehaviorModule, ExitDoorType, ModuleData};
use crate::modules::module_data::module_data;
use crate::modules::module_data::parse::{boolean, string_vec_append};
use crate::rules::combat_types::{DamageType, DeathType};
use crate::rules::kind_of::KindOfType;
use crate::rules::object_status_types::ObjectStatusType;
use crate::sim::{SimApi, SimView};
use zh_common::math::Coord3D;
use zh_common::types::{Bool, Int, ObjectId, TeamId, UnsignedInt, UpdateSleepTime, FALSE, TRUE};
use zh_common::xfer::{Xfer, XferError};

module_data! {
    /// `OverlordContainModuleData`.
    OverlordContainModuleData = "OverlordContain";
    part transport: TransportContainModuleData = TransportContainModuleData::new;
    "PayloadTemplateName" => payload_template_names: Vec<String> = Vec::new(),
        string_vec_append;
    "ExperienceSinkForRider" => experience_sink_for_rider: Bool = TRUE, boolean;
}

/// Runtime instance of `OverlordContain`.
pub struct OverlordContain {
    pub data: OverlordContainModuleData,
    pub state: TransportContainState,
    pub redirection_activated: Bool,
    /// Slots of listed riders: `isEnclosingContainerFor` receives no view to look them up.
    slots: Vec<(ObjectId, ObjectSlot)>,
}

fn is_portable(sim: &dyn SimView, obj: ObjectSlot) -> bool {
    sim.object_is_kind_of(obj, KindOfType::PortableStructure) != FALSE
}

impl OverlordContain {
    pub fn new(data: OverlordContainModuleData) -> Self {
        let state = TransportContainState::new(data.transport.open.passengers_allowed_to_fire);
        Self {
            data,
            state,
            redirection_activated: FALSE,
            slots: Vec::new(),
        }
    }

    /// `m_containList.front()`.
    fn front(&self, sim: &dyn SimView) -> Option<ObjectSlot> {
        sim.find_object(*self.state.core.contain_list.first()?)
    }

    /// `getRedirectedContain`, as the object whose contain module it is.
    pub fn redirect(&self, sim: &dyn SimView) -> Option<ObjectSlot> {
        if self.redirection_activated == FALSE {
            return None;
        }
        self.front(sim)
            .filter(|&r| sim.object(r).is_some_and(|o| o.contain_slot.is_some()))
    }

    fn sync_portable(&self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        let Some(portable) = self.front(sim).filter(|&p| is_portable(sim, p)) else {
            return;
        };
        let Some((pos, angle)) = sim
            .object(ctx.owner_slot)
            .map(|o| (*o.thing.get_position(), o.thing.get_orientation()))
        else {
            return;
        };
        sim.set_object_position(portable, &pos);
        sim.set_object_orientation(portable, angle);
    }

    fn create_payload(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.state.core.load_sounds_enabled = FALSE;
        for name in self.data.payload_template_names.clone() {
            let template = sim.rules().thing_factory.find_template_id(&name);
            let team = sim.object(ctx.owner_slot).map(|o| o.team_id);
            if let (Some(template), Some(team)) = (template, team) {
                let payload = sim.spawn_object(template, team, Coord3D::default(), 0.0);
                if self.is_valid_container(sim, ctx, payload, TRUE) != FALSE {
                    self.admit(sim, ctx, payload);
                }
            }
        }
        self.state.core.load_sounds_enabled = TRUE;
        self.state.payload_created = TRUE;
    }

    fn record_slot(&mut self, sim: &dyn SimView, rider: ObjectSlot) {
        if let Some(id) = sim.object(rider).map(|o| o.id) {
            self.slots.retain(|&(known, _)| known != id);
            self.slots.push((id, rider));
        }
    }
}

impl TransportBehavior for OverlordContain {
    fn transport_data(&self) -> &TransportContainModuleData {
        &self.data.transport
    }
    fn transport(&self) -> &TransportContainState {
        &self.state
    }
    fn transport_mut(&mut self) -> &mut TransportContainState {
        &mut self.state
    }
    fn rider_free_to_exit(&self, sim: &dyn SimView, ctx: ModuleContext, rider: ObjectSlot) -> bool {
        !is_portable(sim, rider) && transport_is_rider_free_to_exit(sim, ctx, Some(rider))
    }
}

impl ContainBehavior for OverlordContain {
    /// `OverlordContain::friend_getRider`: the front of the list, past the redirection.
    fn rider_view(&self, sim: &dyn SimView) -> Option<ObjectSlot> {
        self.front(sim)
    }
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
    fn is_immune_to_clear(&self) -> Bool {
        TRUE
    }
    fn special_overlord_style(&self) -> Bool {
        TRUE
    }

    fn object_created(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.state.core.schedule.bind(ctx);
        let sidecar = self
            .state
            .core
            .sidecar(self.contain_max_value(), TRUE, FALSE);
        sim.set_module_sidecar(ctx.mod_slot, sidecar);
        self.create_payload(sim, ctx);
    }

    fn delete(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        if let Some(inner) = self.redirect(sim) {
            sim.contain_remove_all(inner, FALSE);
            self.redirection_activated = FALSE;
            remove_all_contained(self, sim, ctx, FALSE);
        }
        for id in self.state.core.contain_list.clone() {
            if let Some(rider) = sim.find_object(id) {
                sim.destroy_object(rider);
                self.remove_one(sim, ctx, rider, FALSE);
            }
        }
    }

    /// `onCapture` does not extend the transport.
    fn capture(
        &mut self,
        sim: &mut dyn SimApi,
        _ctx: ModuleContext,
        old_team: TeamId,
        new_team: TeamId,
    ) {
        if sim.player_index(old_team) == sim.player_index(new_team) {
            return;
        }
        if let Some(front) = self.front(sim) {
            let team = sim.player_default_team(new_team);
            sim.set_object_team(front, team);
        }
    }

    fn xfer_module(&mut self, xfer: &mut dyn Xfer, sim: &dyn SimView) -> Result<(), XferError> {
        let _ = xfer_module_version(xfer, 1)?;
        transport_xfer(&mut self.state, xfer, sim)?;
        xfer.xfer_bool(&mut self.redirection_activated)
    }

    fn post_process(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        let reloading = self.state.core.contain_list.is_empty();
        let data = self.data.transport.open.clone();
        // The first rider is not enclosed; the others are.
        self.state.core.load_post_process(&data, FALSE, sim, ctx);
        for (index, id) in self.state.core.contain_list.clone().into_iter().enumerate() {
            let Some(rider) = sim.find_object(id) else {
                continue;
            };
            self.record_slot(sim, rider);
            if reloading && index > 0 {
                add_or_remove_obj_from_world(sim, rider, FALSE);
            }
        }
    }

    fn update_module(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
        self.sync_portable(sim, ctx);
        // `TransportContain::update` calls the virtual `createPayload`.
        if self.state.payload_created == FALSE {
            #[cfg(feature = "retail-crc")]
            self.create_payload(sim, ctx);
            #[cfg(not(feature = "retail-crc"))]
            if sim
                .object(ctx.owner_slot)
                .is_some_and(|o| !o.is_destroyed())
            {
                self.create_payload(sim, ctx);
            }
        }
        transport_update(self, sim, ctx)
    }

    fn react_to_transform(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.redeploy(sim, ctx);
        self.sync_portable(sim, ctx);
    }

    fn redeploy(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        let any_other = self
            .state
            .core
            .contain_list
            .iter()
            .any(|&id| sim.find_object(id).is_some_and(|r| !is_portable(sim, r)));
        if any_other {
            let enclosing: Vec<Bool> = self
                .state
                .core
                .contain_list
                .iter()
                .map(|&id| sim.find_object(id).map_or(TRUE, |r| self.encloses(r)))
                .collect();
            self.state.core.redeploy_occupants(sim, ctx, &enclosing);
        }
    }

    fn admit(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext, rider: ObjectSlot) {
        match self.redirect(sim) {
            Some(inner) => sim.contain_add(inner, rider),
            None => add_to_contain(self, sim, ctx, rider),
        }
    }

    fn add_to_list(&mut self, sim: &mut dyn SimApi, _ctx: ModuleContext, rider: ObjectSlot) {
        if let Some(inner) = self.redirect(sim) {
            sim.with_contain(inner, &mut |m, s, c| {
                if let Some(contain) = m.as_contain_mut() {
                    contain.add_to_contain_list(s, c, rider);
                }
            });
            return;
        }
        self.record_slot(sim, rider);
        self.state.core.add_to_contain_list(sim, rider);
    }

    fn remove_one(
        &mut self,
        sim: &mut dyn SimApi,
        ctx: ModuleContext,
        rider: ObjectSlot,
        expose_stealthed: Bool,
    ) {
        match self.redirect(sim) {
            Some(inner) => sim.contain_remove(inner, rider, expose_stealthed),
            None => remove_from_contain(self, sim, ctx, rider, expose_stealthed),
        }
    }

    fn remove_all(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext, expose_stealthed: Bool) {
        let Some(inner) = self.redirect(sim) else {
            remove_all_contained(self, sim, ctx, expose_stealthed);
            return;
        };
        for id in sim.contain_items(inner) {
            if let Some(rider) = sim.find_object(id) {
                self.remove_one(sim, ctx, rider, expose_stealthed);
            }
        }
    }

    /// Without a redirection `killAllContained` does nothing at all.
    fn kill_all(&mut self, sim: &mut dyn SimApi, _ctx: ModuleContext) {
        if let Some(inner) = self.redirect(sim) {
            sim.contain_kill_all(inner);
        }
    }

    fn encloses(&self, rider: ObjectSlot) -> Bool {
        let front = self.state.core.contain_list.first();
        let front_slot = front.and_then(|&id| self.slots.iter().find(|&&(known, _)| known == id));
        Bool::from(front_slot.is_none_or(|&(_, slot)| slot != rider))
    }

    fn is_valid_container(
        &self,
        sim: &dyn SimView,
        ctx: ModuleContext,
        rider: ObjectSlot,
        check_capacity: Bool,
    ) -> Bool {
        match self.redirect(sim) {
            Some(inner) => sim.is_valid_container_for(inner, rider, check_capacity),
            None => transport_is_valid_container_for(self, sim, ctx, rider, check_capacity),
        }
    }

    fn contain_count_view(&self, sim: &dyn SimView, _ctx: ModuleContext) -> UnsignedInt {
        self.redirect(sim)
            .map_or(self.state.core.contain_list_size, |r| sim.contain_count(r))
    }
    fn contain_max_view(&self, sim: &dyn SimView, _ctx: ModuleContext) -> Int {
        self.redirect(sim)
            .map_or(self.contain_max_value(), |r| sim.contain_max(r))
    }
    fn contained_view<'a>(&'a self, sim: &'a dyn SimView, _ctx: ModuleContext) -> &'a [ObjectId] {
        let Some(inner) = self.redirect(sim) else {
            return &self.state.core.contain_list;
        };
        let Some((module, ctx)) = sim.contain_module(inner) else {
            return &[];
        };
        match module.as_contain() {
            Some(contain) => contain.get_contained_items(sim, ctx),
            None => &[],
        }
    }
    fn contains_view(&self, sim: &dyn SimView, ctx: ModuleContext, id: ObjectId) -> Bool {
        let owner = match self.redirect(sim) {
            Some(inner) => match sim.contain_module(inner) {
                Some((module, inner_ctx)) => {
                    return module
                        .as_contain()
                        .map_or(FALSE, |c| c.is_contained(sim, inner_ctx, id));
                }
                None => inner,
            },
            None => ctx.owner_slot,
        };
        Bool::from(
            sim.find_object(id)
                .and_then(|slot| sim.object(slot))
                .is_some_and(|o| o.container(|c| sim.object_generation(c)) == Some(owner)),
        )
    }
    fn garrisonable_view(&self, sim: &dyn SimView, _ctx: ModuleContext) -> Bool {
        self.redirect(sim)
            .map_or(FALSE, |r| sim.contain_is_garrisonable(r))
    }
    fn kicks_out_view(&self, sim: &dyn SimView, _ctx: ModuleContext) -> Bool {
        let Some((module, ctx)) = self.redirect(sim).and_then(|r| sim.contain_module(r)) else {
            return FALSE;
        };
        module
            .as_contain()
            .map_or(FALSE, |c| c.is_kick_out_on_capture(sim, ctx))
    }

    fn passenger_allowed_to_fire(
        &self,
        sim: &dyn SimView,
        ctx: ModuleContext,
        id: ObjectId,
    ) -> Bool {
        if let Some(rider) = sim.find_object(id) {
            if sim.object_is_kind_of(rider, KindOfType::Infantry) == FALSE
                && !is_portable(sim, rider)
            {
                return FALSE;
            }
        }
        // Nested containment voids firing.
        if sim
            .object(ctx.owner_slot)
            .is_some_and(|o| o.contained_by.is_some())
        {
            return FALSE;
        }
        // `TransportContain::isPassengerAllowedToFire` with no passenger.
        transport_passenger_allowed_to_fire(&self.state.core, sim, ctx, ObjectId::INVALID)
    }

    fn contained(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext, rider: ObjectSlot) {
        if let Some(inner) = self.redirect(sim) {
            sim.with_contain(inner, &mut |m, s, c| {
                if let Some(contain) = m.as_contain_mut() {
                    contain.on_containing(s, c, rider);
                }
            });
            return;
        }
        transport_on_containing(self, sim, ctx, rider);
        if !is_portable(sim, rider) {
            return;
        }
        self.redirection_activated = TRUE;
        if self.data.experience_sink_for_rider != FALSE {
            if let Some(o) = sim.object_mut(rider) {
                o.experience_tracker.experience_sink = ctx.owner_id;
            }
        }
        if sim
            .object(ctx.owner_slot)
            .is_some_and(|o| o.status.test(ObjectStatusType::Stealthed.as_i32()) != FALSE)
        {
            sim.receive_stealth_grant(rider, TRUE, 0);
        }
    }

    fn removing(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext, rider: ObjectSlot) {
        match self.redirect(sim) {
            Some(inner) => {
                sim.with_contain(inner, &mut |m, s, c| {
                    if let Some(contain) = m.as_contain_mut() {
                        contain.on_removing(s, c, rider);
                    }
                });
            }
            None => transport_on_removing(self, sim, ctx, rider),
        }
    }

    fn kill_riders_not_free_to_exit(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        transport_kill_riders_not_free_to_exit(self, sim, ctx);
    }

    fn die(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext, dmg: &DamageInfo) {
        if self.redirect(sim).is_some() {
            self.redirection_activated = FALSE;
            if let Some(front) = self.front(sim) {
                kill_object(sim, front, DamageType::Unresistable, DeathType::Normal);
            }
        }
        on_die(self, sim, ctx, dmg);
    }

    fn body_damage_state_changed(
        &mut self,
        sim: &mut dyn SimApi,
        _ctx: ModuleContext,
        _old_state: BodyDamageType,
        new_state: BodyDamageType,
    ) {
        if new_state == BodyDamageType::Rubble || self.state.core.contain_list_size != 1 {
            return;
        }
        if let Some(front) = self.front(sim) {
            sim.set_body_damage_state(front, new_state);
        }
    }

    fn exit_busy(&self, sim: &dyn SimView, ctx: ModuleContext) -> Bool {
        let Some(inner) = self.redirect(sim) else {
            return transport_exit_busy(self, sim, ctx);
        };
        let Some((module, inner_ctx)) = sim.contain_module(inner) else {
            return FALSE;
        };
        module
            .as_exit()
            .map_or(FALSE, |e| e.is_exit_busy(sim, inner_ctx))
    }

    fn reserve_door(
        &mut self,
        sim: &mut dyn SimApi,
        _ctx: ModuleContext,
        specific_obj: Option<ObjectSlot>,
    ) -> ExitDoorType {
        if let Some(inner) = self.redirect(sim) {
            let mut door = ExitDoorType::DoorNoneAvailable;
            sim.with_contain(inner, &mut |m, s, c| {
                if let Some(exit) = m.as_exit_mut() {
                    let none = ThingTemplateId(0);
                    door = exit.reserve_door_for_exit(s, c, none, specific_obj);
                }
            });
            return door;
        }
        if specific_obj.is_some_and(|r| is_portable(sim, r)) {
            return ExitDoorType::DoorNoneAvailable;
        }
        transport_reserve_door(sim, _ctx, specific_obj)
    }

    fn exit_via_door(
        &mut self,
        sim: &mut dyn SimApi,
        ctx: ModuleContext,
        obj: ObjectSlot,
        door: ExitDoorType,
    ) {
        if let Some(inner) = self.redirect(sim) {
            sim.with_contain(inner, &mut |m, s, c| {
                if let Some(exit) = m.as_exit_mut() {
                    exit.exit_object_via_door(s, c, obj, door);
                }
            });
        } else if !is_portable(sim, obj) {
            exit_object_via_door(self, sim, ctx, obj);
        }
    }

    fn exit_hurry(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext, obj: ObjectSlot) {
        if let Some(inner) = self.redirect(sim) {
            sim.with_contain(inner, &mut |m, s, c| {
                if let Some(exit) = m.as_exit_mut() {
                    exit.exit_object_in_a_hurry(s, c, obj);
                }
            });
        } else {
            exit_object_via_door(self, sim, ctx, obj);
        }
    }
}

impl_contain_module!(OverlordContain);

pub fn create_overlord_contain(
    data: &dyn ModuleData,
    _ctx: ModuleContext,
) -> Box<dyn BehaviorModule> {
    let typed = data
        .as_any()
        .downcast_ref::<OverlordContainModuleData>()
        .expect("OverlordContain data type mismatch")
        .clone();
    Box::new(OverlordContain::new(typed))
}
