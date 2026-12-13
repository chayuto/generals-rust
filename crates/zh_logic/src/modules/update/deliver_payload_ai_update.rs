//! `PKT-317`: `DeliverPayloadAIUpdate`: the module data, the delivery state
//! machine (approach, delivering, consider new approach, recover from off map,
//! head off map, clean up), the dive, the payload drop, save and checksum.
//!
//! Packet doc: `packets/phase5/PKT-317_DeliverPayloadAIUpdate.md`. Golden test:
//! `tests/ai/golden_s18_deliver_payload.rs`.
//!
//! The module is an `AIUpdateInterface` with [`DerivedAi::DeliverPayload`].
//!
//! Showing and hiding sub objects is client only, as are the delivery decal, the
//! dive sound and `StrafeWeaponFX`, which are not here. A save loads, the machine
//! with it; `loadPostProcess` adds only the base class's. Where the reference reads the front of an empty contain list
//! (visible payload left, contain empty) the port drops nothing from it.

use std::any::Any;
use std::sync::Arc;

use crate::arena::{ModuleContext, ObjectSlot};
use crate::object::weapon_set::{WeaponLockType, WeaponSlotType};
use crate::ai::ai_state_machine::state_id;
use crate::modules::module::{BehaviorModule, CommandSourceType, ModuleData};
use crate::modules::module_data::module_data;
use crate::modules::module_data::parse::{ascii, coord3d, duration, int, real};
use crate::modules::module_data::{radius_decal, RadiusDecalTemplate};
use crate::modules::update::ai_update::{
    self, ai, AiCommandParms, AiCommandType, AiUpdate, AiUpdateModuleData, DerivedAi,
};
use crate::modules::update::physics_update;
use crate::object::object_creation_list as ocl;
use crate::object::object_creation_list::DeliverPayloadData;
use crate::object::weapon_actions;
use crate::rules::combat_types::{DamageType, DeathType};
use crate::rules::model_state::{ModelConditionFlagType, ModelConditionFlags};
use crate::sim::SimApi;
use crate::spatial::partition_query::DistanceCalculationType;
use zh_common::math::{gm_atan2f, gm_ceilf, gm_sqrtf, Coord2D, Coord3D};
use zh_common::types::{
    Bool, Int, ObjectId, Real, UnsignedInt, UpdateSleepTime, XferVersion, FALSE, TRUE,
};
use zh_common::xfer::{Xfer, XferError, XferMode};

module_data! {
    /// `DeliverPayloadAIUpdateModuleData`.
    DeliverPayloadAIUpdateModuleData = "DeliverPayloadAIUpdate";
    part ai: AiUpdateModuleData = AiUpdateModuleData::new;
    "DoorDelay" => door_delay: UnsignedInt = 0, duration;
    "PutInContainer" => put_in_container_name: String = String::new(), ascii;
    "DeliveryDistance" => max_distance_to_target: Real = 0.0, real;
    "MaxAttempts" => max_number_attempts: Int = 0, int;
    "DropDelay" => drop_delay: UnsignedInt = 0, duration;
    "DropOffset" => drop_offset: Coord3D = Coord3D::default(), coord3d;
    "DropVariance" => drop_variance: Coord3D = Coord3D::default(), coord3d;
    "DeliveryDecal" => delivery_decal: RadiusDecalTemplate = RadiusDecalTemplate::default(),
        radius_decal;
    "DeliveryDecalRadius" => delivery_decal_radius: Real = 0.0, real;
}

// The delivery states.
const APPROACH: u32 = 0;
const DELIVERING: u32 = 1;
const CONSIDER_NEW_APPROACH: u32 = 2;
const RECOVER_FROM_OFF_MAP: u32 = 3;
const HEAD_OFF_MAP: u32 = 4;
const CLEAN_UP: u32 = 5;

// `DiveState`.
const PREDIVE: Int = 0;
const DIVING: Int = 1;
const POSTDIVE: Int = 2;

/// What a state answered.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Answer {
    Continue,
    Success,
    Failure,
}

/// `DeliverPayloadStateMachine` and the members of its states.
#[derive(Debug, Clone, Default)]
pub struct DeliverMachine {
    /// The current state; the default is the approach.
    pub current: u32,
    drop_delay_left: UnsignedInt,
    did_open: Bool,
    entries: Int,
    re_entry_frame: UnsignedInt,
}

impl DeliverMachine {
    fn xfer(&mut self, xfer: &mut dyn Xfer) -> Result<(), XferError> {
        // `DeliverPayloadStateMachine::xfer`, then `StateMachine::xfer`.
        let mut version: XferVersion = 1;
        xfer.xfer_version(&mut version, 1)?;
        let mut version: XferVersion = 1;
        xfer.xfer_version(&mut version, 1)?;
        let mut zero: UnsignedInt = 0;
        xfer.xfer_unsigned_int(&mut zero)?; // m_sleepTill
        xfer.xfer_unsigned_int(&mut zero)?; // m_defaultStateID
        xfer.xfer_unsigned_int(&mut self.current)?;
        let mut all = FALSE;
        xfer.xfer_bool(&mut all)?;
        // The state's own version.
        let mut version: XferVersion = 1;
        xfer.xfer_version(&mut version, 1)?;
        match self.current {
            DELIVERING => {
                xfer.xfer_unsigned_int(&mut self.drop_delay_left)?;
                xfer.xfer_bool(&mut self.did_open)?;
            }
            CONSIDER_NEW_APPROACH => xfer.xfer_int(&mut self.entries)?,
            RECOVER_FROM_OFF_MAP => xfer.xfer_unsigned_int(&mut self.re_entry_frame)?,
            _ => {}
        }
        let mut goal = ObjectId::INVALID;
        xfer.xfer_object_id(&mut goal)?;
        let mut goal_pos = Coord3D::default();
        xfer.xfer_coord3d(&mut goal_pos)?;
        let mut locked = FALSE;
        xfer.xfer_bool(&mut locked)?;
        let mut inited = TRUE;
        xfer.xfer_bool(&mut inited)
    }
}

/// The members `DeliverPayloadAIUpdate` adds.
#[derive(Debug, Clone)]
pub struct DeliverPayloadAi {
    pub data: Arc<DeliverPayloadAIUpdateModuleData>,
    pub machine: Option<DeliverMachine>,
    pub target_pos: Coord3D,
    pub move_to_pos: Coord3D,
    /// `m_data`.
    pub payload: DeliverPayloadData,
    pub visible_items_delivered: Int,
    previous_distance_sqr: Real,
    pub free_to_exit: Bool,
    pub accepting_commands: Bool,
    dive_state: Int,
    /// Of the head off map state; not saved.
    facing: Coord3D,
}

impl DeliverPayloadAi {
    fn new(data: Arc<DeliverPayloadAIUpdateModuleData>) -> Self {
        Self {
            data,
            machine: None,
            target_pos: Coord3D::default(),
            move_to_pos: Coord3D::default(),
            payload: DeliverPayloadData::default(),
            visible_items_delivered: 0,
            previous_distance_sqr: 0.0,
            free_to_exit: FALSE,
            accepting_commands: TRUE,
            dive_state: PREDIVE,
            facing: Coord3D::default(),
        }
    }

    /// `DeliverPayloadAIUpdate::xfer` after the base.
    pub fn xfer(&mut self, xfer: &mut dyn Xfer) -> Result<(), XferError> {
        xfer.xfer_coord3d(&mut self.target_pos)?;
        xfer.xfer_coord3d(&mut self.move_to_pos)?;
        xfer.xfer_int(&mut self.visible_items_delivered)?;
        xfer.xfer_int(&mut self.dive_state)?;
        let d = &mut self.payload;
        xfer.xfer_ascii_string(&mut d.visible_drop_bone_name)?;
        xfer.xfer_ascii_string(&mut d.visible_sub_object_name)?;
        xfer.xfer_ascii_string(&mut d.visible_payload_template_name)?;
        xfer.xfer_real(&mut d.dist_to_target)?;
        xfer.xfer_real(&mut d.pre_open_distance)?;
        xfer.xfer_int(&mut d.max_attempts)?;
        xfer.xfer_coord3d(&mut d.drop_offset)?;
        xfer.xfer_coord3d(&mut d.drop_variance)?;
        xfer.xfer_unsigned_int(&mut d.drop_delay)?;
        xfer.xfer_bool(&mut d.fire_weapon)?;
        xfer.xfer_bool(&mut d.self_destruct_object)?;
        xfer.xfer_int(&mut d.visible_num_bones)?;
        xfer.xfer_real(&mut d.dive_start_distance)?;
        xfer.xfer_real(&mut d.dive_end_distance)?;
        xfer.xfer_int(&mut d.strafing_weapon_slot)?;
        xfer.xfer_int(&mut d.visible_items_dropped_per_interval)?;
        xfer.xfer_bool(&mut d.inherit_transport_velocity)?;
        xfer.xfer_bool(&mut d.is_parachute_directly)?;
        xfer.xfer_real(&mut d.exit_pitch_rate)?;
        xfer.xfer_real(&mut d.strafe_length)?;
        xfer.xfer_ascii_string(&mut d.visible_payload_weapon)?;
        // `RadiusDecalTemplate::xferRadiusDecalTemplate`.
        let mut version: XferVersion = 1;
        xfer.xfer_version(&mut version, 1)?;
        let t = &mut d.delivery_decal;
        xfer.xfer_ascii_string(&mut t.name)?;
        xfer.xfer_unsigned_int(&mut t.shadow_type)?;
        xfer.xfer_real(&mut t.min_opacity)?;
        xfer.xfer_real(&mut t.max_opacity)?;
        xfer.xfer_unsigned_int(&mut t.opacity_throb_time)?;
        xfer.xfer_unsigned_int(&mut t.color)?;
        xfer.xfer_bool(&mut t.only_visible_to_owning_player)?;
        xfer.xfer_real(&mut d.delivery_decal_radius)?;
        let mut has_machine = Bool::from(self.machine.is_some());
        xfer.xfer_bool(&mut has_machine)?;
        if xfer.mode() == XferMode::Load {
            self.machine = (has_machine != FALSE).then(DeliverMachine::default);
        }
        // The machine's `crc` adds nothing. `RadiusDecal::xferRadiusDecal`
        // writes nothing.
        if let Some(machine) = &mut self.machine {
            if xfer.mode() != XferMode::Crc {
                machine.xfer(xfer)?;
            }
        }
        xfer.xfer_bool(&mut self.free_to_exit)?;
        xfer.xfer_bool(&mut self.accepting_commands)?;
        xfer.xfer_real(&mut self.previous_distance_sqr)
    }
}

fn deliver(ai: &mut AiUpdate) -> &mut DeliverPayloadAi {
    match &mut ai.derived {
        DerivedAi::DeliverPayload(d) => d,
        _ => panic!("a module without the delivery states"),
    }
}

impl DeliverPayloadAi {
    /// `HeadOffMapState::facingDirectionUponDelivery`, which the state's `xfer` leaves
    /// out: a plane loaded on its way off the map compared its heading with a zero
    /// vector and blew up at its first turn. The port's extra save block holds it.
    pub fn xfer_hidden(&mut self, xfer: &mut dyn Xfer) -> Result<(), XferError> {
        xfer.xfer_coord3d(&mut self.facing)
    }
}

fn dp(sim: &mut dyn SimApi, ctx: ModuleContext) -> &mut DeliverPayloadAi {
    deliver(ai(sim, ctx))
}

fn position(sim: &dyn SimApi, owner: ObjectSlot) -> Coord3D {
    sim.object(owner)
        .map_or_else(Coord3D::default, |o| *o.thing.get_position())
}

fn direction_2d(sim: &dyn SimApi, owner: ObjectSlot) -> Coord3D {
    sim.object(owner)
        .map_or_else(Coord3D::default, |o| o.thing.get_unit_direction_vector_2d())
}

fn direction_3d(sim: &dyn SimApi, owner: ObjectSlot) -> Coord3D {
    sim.object(owner)
        .map_or_else(Coord3D::default, |o| o.thing.get_unit_direction_vector_3d())
}

fn order_move(sim: &mut dyn SimApi, ctx: ModuleContext, pos: Coord3D) {
    let mut parms = AiCommandParms::new(AiCommandType::MoveToPosition, CommandSourceType::FromAi);
    parms.pos = pos;
    ai_update::execute_command(sim, ctx, &parms);
}

fn doors(
    sim: &mut dyn SimApi,
    owner: ObjectSlot,
    clear: ModelConditionFlagType,
    set: ModelConditionFlagType,
) {
    let mut clear_mask = ModelConditionFlags::new();
    clear_mask.set(clear.as_i32(), 1);
    let mut set_mask = ModelConditionFlags::new();
    set_mask.set(set.as_i32(), 1);
    sim.clear_and_set_model_condition_flags(owner, &clear_mask, &set_mask);
}

/// `deliverPayload`: what the creation lists call.
pub fn deliver_payload(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    move_to_pos: Coord3D,
    target_pos: Coord3D,
    data: &DeliverPayloadData,
) {
    // The old machine's state exits as it is destroyed.
    if dp(sim, ctx).machine.is_some() {
        on_exit(sim, ctx);
        dp(sim, ctx).machine = None;
    }
    let d = dp(sim, ctx);
    d.move_to_pos = move_to_pos;
    d.target_pos = target_pos;
    d.payload = data.clone();
    d.dive_state = if data.dive_start_distance <= 0.0 {
        POSTDIVE
    } else {
        PREDIVE
    };
    d.visible_items_delivered = 0;
    d.machine = Some(DeliverMachine::default());
    set_state(sim, ctx, APPROACH, 0);
}

/// `deliverPayloadViaModuleData`: scripted reinforcements.
pub fn deliver_payload_via_module_data(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    move_to_pos: Coord3D,
) {
    let module = dp(sim, ctx).data.clone();
    let decal = &module.delivery_decal;
    let data = DeliverPayloadData {
        drop_offset: module.drop_offset,
        drop_variance: module.drop_variance,
        dist_to_target: module.max_distance_to_target,
        max_attempts: module.max_number_attempts,
        drop_delay: module.drop_delay,
        delivery_decal: ocl::RadiusDecalTemplate {
            name: decal.texture.clone(),
            shadow_type: decal.shadow_type,
            min_opacity: decal.min_opacity,
            max_opacity: decal.max_opacity,
            opacity_throb_time: decal.opacity_throb_time,
            color: decal.color as UnsignedInt,
            only_visible_to_owning_player: decal.only_visible_to_owning_player,
        },
        delivery_decal_radius: module.delivery_decal_radius,
        ..DeliverPayloadData::default()
    };
    deliver_payload(sim, ctx, move_to_pos, move_to_pos, &data);
}

fn current(sim: &mut dyn SimApi, ctx: ModuleContext) -> Option<u32> {
    dp(sim, ctx).machine.as_ref().map(|m| m.current)
}

fn machine(sim: &mut dyn SimApi, ctx: ModuleContext) -> &mut DeliverMachine {
    dp(sim, ctx)
        .machine
        .as_mut()
        .expect("a delivery state without its machine")
}

/// `internalSetState`, without the exit of the state being left.
fn set_state(sim: &mut dyn SimApi, ctx: ModuleContext, state: u32, depth: u32) {
    machine(sim, ctx).current = state;
    let answer = on_enter(sim, ctx, state);
    transitions(sim, ctx, state, answer, depth);
}

fn transitions(sim: &mut dyn SimApi, ctx: ModuleContext, state: u32, answer: Answer, depth: u32) {
    if current(sim, ctx) != Some(state) || depth >= 20 {
        return;
    }
    let (success, failure) = match state {
        APPROACH => (DELIVERING, CONSIDER_NEW_APPROACH),
        DELIVERING => (HEAD_OFF_MAP, CONSIDER_NEW_APPROACH),
        CONSIDER_NEW_APPROACH => (APPROACH, HEAD_OFF_MAP),
        RECOVER_FROM_OFF_MAP => (APPROACH, APPROACH),
        _ => (CLEAN_UP, CLEAN_UP),
    };
    let next = match answer {
        Answer::Success => success,
        Answer::Failure => failure,
        Answer::Continue => {
            if state != CONSIDER_NEW_APPROACH || !is_off_map(sim, ctx.owner_slot) {
                return;
            }
            RECOVER_FROM_OFF_MAP
        }
    };
    on_exit(sim, ctx);
    set_state(sim, ctx, next, depth + 1);
}

/// `DeliverPayloadAIUpdate::isOffMap`.
fn is_off_map(sim: &dyn SimApi, owner: ObjectSlot) -> bool {
    let region = sim
        .terrain()
        .terrain_logic()
        .map(|t| t.extent_including_border())
        .unwrap_or_else(|| sim.terrain_extent());
    let pos = position(sim, owner);
    region.contains_within_coord2d(&Coord2D { x: pos.x, y: pos.y }) == FALSE
}

/// `isCloseEnoughToTarget`: the doors may open early on the way in.
fn is_close_enough(sim: &mut dyn SimApi, ctx: ModuleContext) -> bool {
    let target = dp(sim, ctx).target_pos;
    let current = sim.partition_distance_squared(
        ctx.owner_slot,
        None,
        &target,
        DistanceCalculationType::FromCenter2d,
    );
    let d = dp(sim, ctx);
    let mut allowed = d.payload.dist_to_target * d.payload.dist_to_target;
    let inbound = d.previous_distance_sqr > current;
    d.previous_distance_sqr = current;
    if inbound {
        let early = d.payload.dist_to_target + d.payload.pre_open_distance;
        allowed = early * early;
    }
    allowed > current
}

/// `calcMinTurnRadius`: the radius and the frames to travel it.
fn min_turn_radius(sim: &mut dyn SimApi, ctx: ModuleContext) -> (Real, Real) {
    let condition = sim.object_body_damage_state(ctx.owner_slot);
    let penalty = sim.rules().global_data.movement_penalty_damage_state;
    let Some((speed, turn)) = ai(sim, ctx).cur_locomotor().map(|l| {
        (
            l.get_max_speed_for_condition(condition, penalty),
            l.get_max_turn_rate(condition, penalty, FALSE),
        )
    }) else {
        return (0.0, 0.0);
    };
    #[cfg(feature = "retail-crc")]
    let radius = if turn > 0.0 { speed / turn } else { 999999.0 };
    #[cfg(not(feature = "retail-crc"))]
    let radius = zh_common::math::gamemath::div_safe_f32(speed, turn);
    (radius, zh_common::math::gamemath::div_safe_f32(radius, speed))
}

fn on_enter(sim: &mut dyn SimApi, ctx: ModuleContext, state: u32) -> Answer {
    let owner = ctx.owner_slot;
    match state {
        APPROACH => {
            if ai(sim, ctx).is_ai_dead != FALSE {
                return Answer::Failure;
            }
            let to = dp(sim, ctx).move_to_pos;
            order_move(sim, ctx, to);
        }
        DELIVERING => {
            doors(
                sim,
                owner,
                ModelConditionFlagType::Door1Closing,
                ModelConditionFlagType::Door1Opening,
            );
            let delay = dp(sim, ctx).data.door_delay;
            let m = machine(sim, ctx);
            m.drop_delay_left = delay;
            m.did_open = FALSE;
        }
        CONSIDER_NEW_APPROACH => {
            let m = machine(sim, ctx);
            m.entries = m.entries.wrapping_add(1);
            let entries = m.entries;
            if entries > dp(sim, ctx).payload.max_attempts {
                return Answer::Failure;
            }
            // Fly far enough on to be able to turn back.
            let (radius, _) = min_turn_radius(sim, ctx);
            let distance = radius * 2.2;
            let dir = direction_2d(sim, owner);
            let pos = position(sim, owner);
            let point = Coord3D::new(pos.x + dir.x * distance, pos.y + dir.y * distance, 0.0);
            order_move(sim, ctx, point);
            allow_invalid_position(sim, ctx);
        }
        RECOVER_FROM_OFF_MAP => {
            let pos = position(sim, owner);
            order_move(sim, ctx, pos);
            let (_, frames) = min_turn_radius(sim, ctx);
            let frame = sim.frame();
            machine(sim, ctx).re_entry_frame =
                frame.wrapping_add(gm_ceilf(frames) as Int as UnsignedInt);
            physics_update::reset_dynamic_physics(sim, owner);
            sim.set_in_partition(owner, FALSE);
        }
        HEAD_OFF_MAP => {
            if dp(sim, ctx).payload.self_destruct_object != FALSE {
                sim.destroy_object(owner);
                return Answer::Continue;
            }
            // Straight on until off the map.
            let mut exit = position(sim, owner);
            let dir = direction_2d(sim, owner);
            let extent = sim.terrain_extent();
            let width = extent.hi.x - extent.lo.x;
            let height = extent.hi.y - extent.lo.y;
            let far = 1.2 * gm_sqrtf(width * width + height * height);
            exit.x += dir.x * far;
            exit.y += dir.y * far;
            allow_invalid_position(sim, ctx);
            if let Some(locomotor) = ai(sim, ctx).cur_locomotor_mut() {
                locomotor.set_ultra_accurate(TRUE);
            }
            order_move(sim, ctx, exit);
            // Nothing more is listened to.
            let facing = direction_3d(sim, owner);
            let d = dp(sim, ctx);
            d.accepting_commands = FALSE;
            d.facing = facing;
        }
        _ => sim.destroy_object(owner),
    }
    Answer::Continue
}

fn allow_invalid_position(sim: &mut dyn SimApi, ctx: ModuleContext) {
    if let Some(locomotor) = ai(sim, ctx).cur_locomotor_mut() {
        locomotor.set_allow_invalid_position(TRUE);
    }
}

fn on_exit(sim: &mut dyn SimApi, ctx: ModuleContext) {
    match current(sim, ctx) {
        Some(DELIVERING) => {
            dp(sim, ctx).free_to_exit = FALSE;
            doors(
                sim,
                ctx.owner_slot,
                ModelConditionFlagType::Door1Opening,
                ModelConditionFlagType::Door1Closing,
            );
        }
        // The reference sets the flag again instead of clearing it.
        Some(CONSIDER_NEW_APPROACH) => allow_invalid_position(sim, ctx),
        _ => {}
    }
}

fn update_state(sim: &mut dyn SimApi, ctx: ModuleContext, state: u32) -> Answer {
    let owner = ctx.owner_slot;
    match state {
        APPROACH => {
            if ai(sim, ctx).is_ai_dead != FALSE {
                return Answer::Failure;
            }
            if is_close_enough(sim, ctx) {
                return Answer::Success;
            }
            let doing = ai(sim, ctx).machine.current_state_id();
            if doing != state_id::MOVE_TO {
                // Told to idle from outside: try the approach again.
                if doing == state_id::IDLE {
                    return Answer::Failure;
                }
                let to = dp(sim, ctx).move_to_pos;
                order_move(sim, ctx, to);
            }
            Answer::Continue
        }
        DELIVERING => delivering(sim, ctx),
        CONSIDER_NEW_APPROACH => {
            if ai(sim, ctx).machine.current_state_id() != state_id::MOVE_TO {
                Answer::Success
            } else {
                Answer::Continue
            }
        }
        RECOVER_FROM_OFF_MAP => {
            if sim.frame() < machine(sim, ctx).re_entry_frame {
                return Answer::Continue;
            }
            sim.set_in_partition(owner, TRUE);
            let pos = position(sim, owner);
            let mut enter = sim
                .terrain()
                .terrain_logic()
                .map_or(pos, |t| t.closest_edge_point(&pos));
            if sim.object_is_above_terrain(owner) != FALSE {
                enter.z = pos.z;
            }
            sim.set_object_position(owner, &enter);
            let to = dp(sim, ctx).move_to_pos;
            sim.set_object_orientation(owner, gm_atan2f(to.y - enter.y, to.x - enter.x));
            physics_update::reset_dynamic_physics(sim, owner);
            Answer::Success
        }
        HEAD_OFF_MAP => {
            if is_off_map(sim, owner) {
                return Answer::Success;
            }
            // Turned away from the way out: blow up instead of circling.
            if physics_update::physics(sim, owner).is_some_and(|p| p.turning != 0) {
                let now = direction_3d(sim, owner);
                let was = dp(sim, ctx).facing;
                let dot = was.x * now.x + was.y * now.y + was.z * now.z;
                if dot < 0.3 {
                    crate::modules::contain::open_contain::kill_object(
                        sim,
                        owner,
                        DamageType::Unresistable,
                        DeathType::Normal,
                    );
                }
            }
            Answer::Continue
        }
        _ => Answer::Continue,
    }
}

/// `DeliveringState::update`: one drop every so often.
fn delivering(sim: &mut dyn SimApi, ctx: ModuleContext) -> Answer {
    let m = machine(sim, ctx);
    if m.drop_delay_left > 0 {
        m.drop_delay_left -= 1;
        return Answer::Continue;
    }
    let delay = dp(sim, ctx).payload.drop_delay;
    dp(sim, ctx).free_to_exit = TRUE;
    let m = machine(sim, ctx);
    m.did_open = TRUE;
    m.drop_delay_left = delay;
    if !is_close_enough(sim, ctx) {
        return Answer::Failure;
    }
    let owner = ctx.owner_slot;
    let items = sim
        .object(owner)
        .is_some_and(|o| o.contain_slot.is_some())
        .then(|| sim.contain_items(owner));
    let d = dp(sim, ctx);
    if items.as_ref().map_or(true, Vec::is_empty)
        && d.visible_items_delivered == d.payload.visible_num_bones
    {
        return Answer::Success;
    }
    let first = items
        .and_then(|list| list.first().copied())
        .and_then(|id| sim.find_object(id));
    if let Some(item) = first {
        drop_item(sim, ctx, item);
    }
    drop_visible_items(sim, ctx);
    Answer::Continue
}

/// One contained passenger leaves, or is spent as a shot.
fn drop_item(sim: &mut dyn SimApi, ctx: ModuleContext, item: ObjectSlot) {
    let owner = ctx.owner_slot;
    let d = dp(sim, ctx);
    let (data, target, move_to) = (d.payload.clone(), d.target_pos, d.move_to_pos);
    let offset = data.drop_offset;
    if data.fire_weapon != FALSE {
        let pos = Coord3D::new(target.x + offset.x, target.y + offset.y, target.z + offset.z);
        weapon_actions::fire_current_weapon_at_position(sim, owner, &pos);
        sim.destroy_object(item);
        return;
    }
    let item_has_ai = sim.has_ai(item) != FALSE;
    if item_has_ai {
        sim.order_ai_exit(item, owner, CommandSourceType::FromAi);
    }
    let mut pos = position(sim, item);
    let variance = data.drop_variance;
    if variance.x > 0.0 {
        pos.x += sim.rng_logic_real(-variance.x, variance.x);
    }
    if variance.y > 0.0 {
        pos.y += sim.rng_logic_real(-variance.y, variance.y);
    }
    if variance.z > 0.0 {
        pos.z += sim.rng_logic_real(-variance.z, variance.z);
    }
    pos.x += offset.x;
    pos.y += offset.y;
    pos.z += offset.z;
    sim.set_object_position(item, &pos);
    let overridden = data.is_parachute_directly != FALSE
        && sim.contain_set_override_destination(item, &target) != FALSE;
    if !overridden && item_has_ai {
        // Most likely ignored: the item is still held.
        sim.ai_move_to_position(item, &move_to, CommandSourceType::FromAi);
    }
    sim.set_delivered_payload_targets(item, &move_to);
    if data.inherit_transport_velocity != FALSE {
        let velocity = sim.physics_velocity(owner);
        sim.physics_apply_force(item, &velocity);
    }
}

/// The payload shown on the model, created only as it leaves.
fn drop_visible_items(sim: &mut dyn SimApi, ctx: ModuleContext) {
    let d = dp(sim, ctx);
    if d.visible_items_delivered >= d.payload.visible_num_bones {
        return;
    }
    let data = d.payload.clone();
    let mut attempts = data.visible_items_dropped_per_interval;
    while attempts != 0 && dp(sim, ctx).visible_items_delivered < data.visible_num_bones {
        if sim.object_has_drawable(ctx.owner_slot) != FALSE
            && !data.visible_payload_template_name.is_empty()
        {
            create_visible_item(sim, ctx, &data);
        }
        attempts = attempts.wrapping_sub(1);
        let d = dp(sim, ctx);
        d.visible_items_delivered = d.visible_items_delivered.wrapping_add(1);
    }
}

fn create_visible_item(sim: &mut dyn SimApi, ctx: ModuleContext, data: &DeliverPayloadData) {
    let owner = ctx.owner_slot;
    let Some(template) = sim
        .rules()
        .thing_factory
        .find_template_id(&data.visible_payload_template_name)
    else {
        return;
    };
    let Some(team) = sim.object(owner).map(|o| o.team_id) else {
        return;
    };
    let team = sim.player_default_team(team);
    let payload = sim.factory_new_object(template, team);
    if let Some(o) = sim.object_mut(payload) {
        o.producer_id = ctx.owner_id;
    }
    // From the drop's bone of the model, else from the transport.
    let mut pos = position(sim, owner);
    if !data.visible_drop_bone_name.is_empty() {
        let index = dp(sim, ctx).visible_items_delivered.wrapping_add(1);
        let bone = sim
            .pristine_bone_transforms_indexed(owner, &data.visible_drop_bone_name, index, 1)
            .first()
            .map(|m| m.get_translation());
        if let (Some(bone), Some(o)) = (bone, sim.object(owner)) {
            o.thing
                .convert_bone_pos_to_world_pos(Some(&bone), None, Some(&mut pos), None);
        }
    }
    sim.set_object_position(payload, &pos);
    let angle = sim.object_orientation(owner).unwrap_or(0.0);
    sim.set_object_orientation(payload, angle);
    if data.inherit_transport_velocity != FALSE {
        let mut force = sim.physics_velocity(owner);
        force.scale(sim.physics_mass(payload));
        sim.physics_apply_motive_force(payload, &force);
        let mut back = sim.physics_velocity(owner);
        back.scale(-1.0);
        back.add(&position(sim, payload));
        sim.set_object_position(payload, &back);
    }
    // A missile is fired at the target. Without a weapon template to fire it with, it is
    // dropped like a bomb.
    if sim.projectile_launcher_id(payload).is_some() {
        let veterancy = sim.object_veterancy_level(owner) as usize;
        let exhaust = sim
            .rules()
            .weapon_store
            .find_weapon_template(&data.visible_payload_weapon)
            .map(|w| w.projectile_exhaust[veterancy].clone());
        if let Some(exhaust) = exhaust {
            let target = dp(sim, ctx).target_pos;
            if sim.fire_projectile(payload, None, &target, &data.visible_payload_weapon, &exhaust)
                != FALSE
            {
                return;
            }
        }
    }
    if data.exit_pitch_rate != 0.0 {
        let rate = sim.physics_center_of_mass_offset(payload) * data.exit_pitch_rate;
        sim.physics_set_pitch_rate(payload, rate);
    }
    if sim.has_ai(payload) != FALSE {
        let to = dp(sim, ctx).move_to_pos;
        sim.ai_move_to_position(payload, &to, CommandSourceType::FromAi);
    }
}

/// The dive, with its strafing run.
fn dive(sim: &mut dyn SimApi, ctx: ModuleContext) {
    let owner = ctx.owner_slot;
    let d = dp(sim, ctx);
    let (state, target) = (d.dive_state, d.target_pos);
    if state == POSTDIVE {
        return;
    }
    let start = d.payload.dive_start_distance;
    let end = d.payload.dive_end_distance;
    let slot = d.payload.strafing_weapon_slot;
    if state == PREDIVE {
        let now = sim.partition_distance_squared(
            owner,
            None,
            &target,
            DistanceCalculationType::FromCenter2d,
        );
        if now <= start * start {
            dp(sim, ctx).dive_state = DIVING;
            if let Some(locomotor) = ai(sim, ctx).cur_locomotor_mut() {
                locomotor.set_use_precise_z_pos(TRUE);
            }
        }
        return;
    }
    let end_sqr = end * end;
    let now = sim.partition_distance_squared(
        owner,
        None,
        &target,
        DistanceCalculationType::FromCenter3d,
    );
    if now <= end_sqr {
        dp(sim, ctx).dive_state = POSTDIVE;
        if let Some(locomotor) = ai(sim, ctx).cur_locomotor_mut() {
            locomotor.set_use_precise_z_pos(FALSE);
        }
    }
    if slot == -1 {
        return;
    }
    let mut velocity = sim.physics_velocity(owner);
    if velocity.z >= 5.0 {
        return;
    }
    let ratio = (start - gm_sqrtf(now)) / (start - gm_sqrtf(end_sqr));
    velocity.z = 0.0;
    velocity.normalize();
    velocity.scale(ratio * 100.0);
    let mut backwards = velocity;
    backwards.scale(0.33);
    let mut point = target;
    point.sub(&backwards);
    point.add(&velocity);
    point.z = sim.terrain().get_ground_height(point.x, point.y, None);
    // Locked only until the clip is empty or the attack is done.
    if let Some(slot) = WeaponSlotType::from_i32(slot) {
        sim.lock_weapon_slot(owner, slot, WeaponLockType::LockedTemporarily);
    }
    weapon_actions::fire_current_weapon_at_position(sim, owner, &point);
}

/// `DeliverPayloadAIUpdate::update`: never sleeps.
pub fn update(sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
    if ai(sim, ctx).is_ai_dead == FALSE {
        if let Some(state) = current(sim, ctx) {
            let answer = update_state(sim, ctx, state);
            transitions(sim, ctx, state, answer, 0);
        }
    }
    dive(sim, ctx);
    let _ = ai_update::update(sim, ctx);
    UpdateSleepTime::NONE
}

pub fn create_deliver_payload_ai_update(
    data: &dyn ModuleData,
    _ctx: ModuleContext,
) -> Box<dyn BehaviorModule> {
    let data: &dyn Any = data.as_any();
    let typed = data
        .downcast_ref::<DeliverPayloadAIUpdateModuleData>()
        .expect("DeliverPayloadAIUpdate data type mismatch");
    let mut ai = AiUpdate::new(Arc::new(typed.ai.clone()));
    ai.derived = DerivedAi::DeliverPayload(Box::new(DeliverPayloadAi::new(Arc::new(typed.clone()))));
    Box::new(ai)
}
