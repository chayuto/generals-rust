//! `PKT-401`: `ActionManager` (`Common/RTS/ActionManager.cpp`). Packet doc:
//! `packets/phase6/PKT-401_ActionManager.md`. Golden test:
//! `tests/ai/golden_s19_action_manager.rs` (direct vectors over pairs of objects).
//!
//! Ported elsewhere: `canDoSpecialPowerAtLocation` without the source requirements, in
//! `ai::command_button_target::can_do_special_power_at_location` (the form a command button asks).
//!
//! `canDoSpecialPower` without the source requirements is
//! `ai::command_button_target::can_do_special_power`; a group order adds them
//! ([`special_power_source_ready`]).
//!
//! Not ported: `canOverrideSpecialPowerDestination`,
//! `canFireWeapon` and its forms (client questions, and the last needs the attack
//! check for a named weapon slot). `canPickUpPrisoner` is compiled out of the
//! reference. `canBribeUnit` and `canCutBuildingPower` always refuse.

use crate::ai::ai_player::FACTION_STRUCTURE_KINDS;
use crate::ai::seams::{ai_seams, AiActionQuery};
use crate::arena::ObjectSlot;
use crate::modules::contain::transport_contain::transport_slot_count;
use crate::modules::module::{CommandSourceType, SupplyRole};
use crate::modules::update::dozer_ai_update::{dozer_task_of, DOZER_TASK_BUILD};
use crate::modules::update::supply_truck_ai_update;
use crate::object::weapon_set::{CanAttackResult, WeaponSlotType, ATTACK_NEW_TARGET};
use crate::rules::combat_types::DamageType;
use crate::rules::disabled_types::DisabledType;
use crate::rules::kind_of::KindOfType;
use crate::rules::object_status_types::ObjectStatusType;
use crate::rules::special_power_types::SpecialPowerType;
use crate::sim::{ObjectShroud, SimApi, SimView};
use zh_common::types::{Bool, Int, ObjectId, Relationship, TeamId, UnsignedInt, FALSE, TRUE};

/// `CanEnterType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CanEnterType {
    CheckCapacity,
    DontCheckCapacity,
    CombatDropInto,
}

fn status(sim: &dyn SimView, object: ObjectSlot, status: ObjectStatusType) -> bool {
    sim.object(object)
        .is_some_and(|o| o.status.test(status.as_i32()) != FALSE)
}

fn under_construction(sim: &dyn SimView, object: ObjectSlot) -> bool {
    status(sim, object, ObjectStatusType::UnderConstruction)
}

fn effectively_dead(sim: &dyn SimView, object: ObjectSlot) -> bool {
    sim.object(object)
        .is_some_and(|o| o.is_effectively_dead() != FALSE)
}

fn kind(sim: &dyn SimView, object: ObjectSlot, kind: KindOfType) -> bool {
    sim.object_is_kind_of(object, kind) != FALSE
}

fn disabled(sim: &dyn SimView, object: ObjectSlot, by: DisabledType) -> bool {
    sim.object(object)
        .is_some_and(|o| o.is_disabled_by_type(by) != FALSE)
}

fn player_of(sim: &dyn SimView, object: ObjectSlot) -> Option<Int> {
    sim.object(object).map(|o| sim.player_index(o.team_id))
}

fn same_player(sim: &dyn SimView, a: ObjectSlot, b: ObjectSlot) -> bool {
    player_of(sim, a) == player_of(sim, b)
}

fn is_faction_structure(sim: &dyn SimView, object: ObjectSlot) -> bool {
    FACTION_STRUCTURE_KINDS
        .iter()
        .any(|&k| kind(sim, object, k))
}

/// The shroud status of `target` for the player of `source`, when that player is
/// human.
fn shroud_for_human(
    sim: &dyn SimView,
    source: ObjectSlot,
    target: ObjectSlot,
) -> Option<ObjectShroud> {
    let team = sim.object(source)?.team_id;
    (sim.player_is_human(team) != FALSE)
        .then(|| sim.object_shroud_status(target, sim.player_index(team)))
}

/// `isObjectShroudedForAction`.
fn shrouded_for_action(
    sim: &dyn SimView,
    source: ObjectSlot,
    target: ObjectSlot,
    command: CommandSourceType,
) -> bool {
    command != CommandSourceType::FromScript
        && shroud_for_human(sim, source, target)
            .is_some_and(|s| !matches!(s, ObjectShroud::Clear | ObjectShroud::PartialClear))
}

/// Stealthed, and neither detected nor disguised.
fn hidden(sim: &dyn SimView, object: ObjectSlot) -> bool {
    status(sim, object, ObjectStatusType::Stealthed)
        && !status(sim, object, ObjectStatusType::Detected)
        && !status(sim, object, ObjectStatusType::Disguised)
}

/// `appearsToContainFriendlies`.
fn appears_to_contain_friendlies(sim: &dyn SimView, obj: ObjectSlot, other: ObjectSlot) -> bool {
    if sim.object_has_contain(other) == FALSE {
        return false;
    }
    let Some(team) = sim.object(obj).map(|o| o.team_id) else {
        return false;
    };
    sim.contain_apparent_controlling_player(other, sim.player_index(team))
        .is_some_and(|p| sim.team_to_player_relationship(team, p) != Relationship::Enemies)
}

/// `findSpecialPowerModuleInterface(type)->getPercentReady() >= 1`.
fn power_ready(sim: &mut dyn SimApi, obj: ObjectSlot, power: SpecialPowerType) -> bool {
    let Some(module) = sim.find_special_power_module_of_type(obj, power) else {
        return false;
    };
    let mut percent = 0.0;
    sim.with_special_power_module(module, &mut |sp, sim, ctx| {
        percent = sp.get_percent_ready(sim, ctx);
    });
    percent >= 1.0
}

/// [`power_ready`] for a reader that cannot change the world: the module's percent
/// ready from `special_power_percent_ready_peek`.
fn power_ready_peek(sim: &dyn SimView, obj: ObjectSlot, power: SpecialPowerType) -> bool {
    sim.find_special_power_module_of_type(obj, power)
        .is_some_and(|module| sim.special_power_percent_ready_peek(module) >= 1.0)
}

/// The source requirements of `canDoSpecialPower` and `canDoSpecialPowerAtLocation`:
/// `Object::hasSpecialPower` of the type, then the module of the template with id
/// `template_id` fully charged.
pub fn special_power_source_ready(
    sim: &mut dyn SimApi,
    obj: ObjectSlot,
    template_id: UnsignedInt,
    power: SpecialPowerType,
) -> bool {
    if sim.find_special_power_module_of_type(obj, power).is_none() {
        return false;
    }
    let Some(module) = sim.find_special_power_module(obj, template_id) else {
        return false;
    };
    let mut percent = 0.0;
    sim.with_special_power_module(module, &mut |sp, sim, ctx| {
        percent = sp.get_percent_ready(sim, ctx);
    });
    percent >= 1.0
}

/// `canRepairObject`.
pub fn can_repair_object(
    sim: &dyn SimApi,
    obj: ObjectSlot,
    target: Option<ObjectSlot>,
    command: CommandSourceType,
) -> Bool {
    let Some(target) = target else {
        return FALSE;
    };
    if sim.player_relationship(obj, target) == Relationship::Enemies {
        return FALSE;
    }
    if effectively_dead(sim, target) {
        return FALSE;
    }
    if kind(sim, target, KindOfType::Bridge) || kind(sim, target, KindOfType::BridgeTower) {
        return FALSE;
    }
    if under_construction(sim, obj) || under_construction(sim, target) {
        return FALSE;
    }
    if kind(sim, target, KindOfType::RebuildHole)
        || !kind(sim, obj, KindOfType::Dozer)
        || !kind(sim, target, KindOfType::Structure)
    {
        return FALSE;
    }
    if sim.object_health(target) == sim.object_max_health(target)
        || shrouded_for_action(sim, obj, target, command)
    {
        return FALSE;
    }
    if sim.object(obj).is_some_and(|o| o.contained_by.is_some()) {
        return FALSE;
    }
    TRUE
}

/// `canResumeConstructionOf`.
pub fn can_resume_construction_of(
    sim: &dyn SimView,
    obj: ObjectSlot,
    target: Option<ObjectSlot>,
    command: CommandSourceType,
) -> Bool {
    let Some(target) = target else {
        return FALSE;
    };
    if !kind(sim, obj, KindOfType::Dozer) {
        return FALSE;
    }
    if cfg!(feature = "retail-crc") {
        if sim.player_relationship(obj, target) != Relationship::Allies {
            return FALSE;
        }
    } else if !same_player(sim, obj, target) {
        return FALSE;
    }
    if !under_construction(sim, target) || effectively_dead(sim, obj) {
        return FALSE;
    }
    let Some((builder_id, target_id)) = sim.object(target).map(|o| (o.builder_id, o.id)) else {
        return FALSE;
    };
    if let Some(builder) = sim.find_object(builder_id) {
        if (cfg!(feature = "retail-crc") || !effectively_dead(sim, builder))
            && dozer_task_of(sim, builder) == Some((DOZER_TASK_BUILD, target_id))
        {
            return FALSE;
        }
    }
    Bool::from(!shrouded_for_action(sim, obj, target, command))
}

/// `canTransferSuppliesAt` without the questions to the truck's availability and
/// the shroud, for a unit with a `SupplyTruckAIInterface` that carries
/// `number_boxes`: what the resource gathering searches ask.
pub fn can_transfer_supplies_at(
    sim: &dyn SimView,
    obj: ObjectSlot,
    number_boxes: Int,
    dest: ObjectSlot,
) -> bool {
    if effectively_dead(sim, dest)
        || under_construction(sim, obj)
        || under_construction(sim, dest)
        || status(sim, dest, ObjectStatusType::Sold)
    {
        return false;
    }
    match sim.dock_supply_role(dest) {
        SupplyRole::Warehouse(boxes) => {
            boxes != 0 && sim.player_relationship(dest, obj) != Relationship::Enemies
        }
        SupplyRole::Center => number_boxes != 0 && same_player(sim, obj, dest),
        SupplyRole::None => false,
    }
}

/// `canTransferSuppliesAt`, with the truck read from `obj`'s AI.
pub fn can_transfer_supplies(sim: &dyn SimView, obj: ObjectSlot, dest: ObjectSlot) -> bool {
    let Some((boxes, ai)) = supply_truck_ai_update::truck_boxes(sim, obj) else {
        return false;
    };
    can_transfer_supplies_at(sim, obj, boxes, dest)
        && supply_truck_ai_update::available(sim, ai, obj)
        // Only a dock wholly under shroud refuses; a fogged one does not.
        && shroud_for_human(sim, obj, dest) != Some(ObjectShroud::Shrouded)
}

/// `canDockAt`: supplies dock, and so do vehicles and infantry at a
/// `RailedTransportDockUpdate`. A supply role or that module implies a dock
/// interface.
pub fn can_dock_at(sim: &dyn SimView, obj: ObjectSlot, dest: ObjectSlot) -> bool {
    if can_transfer_supplies(sim, obj, dest) {
        return true;
    }
    sim.object_has_template_module(dest, "RailedTransportDockUpdate") != FALSE
        && (kind(sim, obj, KindOfType::Vehicle) || kind(sim, obj, KindOfType::Infantry))
}

/// `canGetRepairedAt`.
pub fn can_get_repaired_at(
    sim: &dyn SimView,
    obj: ObjectSlot,
    dest: ObjectSlot,
    command: CommandSourceType,
) -> bool {
    if sim.player_relationship(obj, dest) != Relationship::Allies || effectively_dead(sim, obj) {
        return false;
    }
    let mobile = !kind(sim, obj, KindOfType::Immobile)
        && sim
            .object(obj)
            .is_some_and(|o| o.disabled_mask.to_unsigned_int() == 0);
    if !mobile
        || under_construction(sim, obj)
        || under_construction(sim, dest)
        || status(sim, dest, ObjectStatusType::Sold)
        || !kind(sim, obj, KindOfType::Vehicle)
    {
        return false;
    }
    if kind(sim, obj, KindOfType::Aircraft) {
        if sim.object_is_above_terrain(obj) == FALSE || !kind(sim, dest, KindOfType::FsAirfield) {
            return false;
        }
    } else if !kind(sim, dest, KindOfType::RepairPad) {
        return false;
    }
    sim.object_health(obj) != sim.object_max_health(obj)
        && !shrouded_for_action(sim, obj, dest, command)
}

/// `canGetHealedAt`.
pub fn can_get_healed_at(
    sim: &dyn SimView,
    obj: ObjectSlot,
    dest: ObjectSlot,
    command: CommandSourceType,
) -> bool {
    sim.player_relationship(obj, dest) == Relationship::Allies
        && !effectively_dead(sim, dest)
        && !under_construction(sim, obj)
        && !under_construction(sim, dest)
        && !status(sim, dest, ObjectStatusType::Sold)
        && kind(sim, obj, KindOfType::Infantry)
        && kind(sim, dest, KindOfType::HealPad)
        && !shrouded_for_action(sim, obj, dest, command)
        && sim.object_health(obj) != sim.object_max_health(obj)
}

/// `canEnterObject`.
pub fn can_enter_object(
    sim: &mut dyn SimApi,
    obj: ObjectSlot,
    target: ObjectSlot,
    command: CommandSourceType,
    mode: CanEnterType,
) -> bool {
    // The airfield question starts a dispatch to the parking module and puts it back.
    let landing = kind(sim, obj, KindOfType::Aircraft)
        && kind(sim, target, KindOfType::FsAirfield)
        && can_land_at_airfield(sim, obj, target);
    can_enter_object_view(sim, obj, target, command, mode, landing)
}

/// [`can_enter_object`] for a reader that cannot change the world. An aircraft that
/// would land on an airfield asks the parking module, which needs the changeable
/// world: `landing` is that answer, and a reader without it passes `FALSE`.
pub fn can_enter_object_view(
    sim: &dyn SimView,
    obj: ObjectSlot,
    target: ObjectSlot,
    command: CommandSourceType,
    mode: CanEnterType,
    landing: bool,
) -> bool {
    if obj == target
        || effectively_dead(sim, target)
        || shrouded_for_action(sim, obj, target, command)
        || under_construction(sim, obj)
        || under_construction(sim, target)
        || status(sim, target, ObjectStatusType::Sold)
        || kind(sim, obj, KindOfType::IgnoredInGui)
        || kind(sim, obj, KindOfType::MobNexus)
        || kind(sim, target, KindOfType::IgnoredInGui)
        || disabled(sim, target, DisabledType::Subdued)
        || kind(sim, obj, KindOfType::Structure)
        || kind(sim, obj, KindOfType::Immobile)
    {
        return false;
    }
    // Infantry may take an unmanned vehicle.
    if kind(sim, obj, KindOfType::Infantry)
        && disabled(sim, target, DisabledType::Unmanned)
        && !kind(sim, obj, KindOfType::RejectUnmanned)
    {
        return true;
    }
    if kind(sim, obj, KindOfType::Aircraft) && kind(sim, target, KindOfType::FsAirfield) {
        return landing;
    }
    // A unit that collides to some end (a hijacker, a saboteur, a crate maker).
    if sim.would_like_to_collide(obj, target) {
        return true;
    }
    if sim.object_has_contain(target) == FALSE {
        return false;
    }
    let heals = sim.contain_is_heal(target) != FALSE;
    if heals && sim.object_health(obj) == sim.object_max_health(obj) {
        return false;
    }
    if mode == CanEnterType::CombatDropInto {
        return !is_faction_structure(sim, target);
    }
    let mut check_capacity = mode == CanEnterType::CheckCapacity;
    let stealthed = sim.contain_stealth_units_contained(target);
    let seen = sim.contain_count(target).wrapping_sub(stealthed) as Int;
    if !same_player(sim, obj, target) {
        if seen > 0 || is_faction_structure(sim, target) {
            return false;
        }
        if stealthed > 0 && seen == 0 {
            // Only stealthed units hold it: entering shows them.
            check_capacity = false;
        }
    }
    if check_capacity && transport_slot_count(sim, obj) == 0 {
        return false;
    }
    sim.is_valid_container_for(target, obj, Bool::from(check_capacity)) != FALSE
}

/// The aircraft branch of `canEnterObject`.
fn can_land_at_airfield(sim: &mut dyn SimApi, obj: ObjectSlot, airfield: ObjectSlot) -> bool {
    let Some((id, height)) = sim.object(obj).map(|o| (o.id, o.thing.get_position().z)) else {
        return false;
    };
    if status(sim, obj, ObjectStatusType::DeckHeightOffset) && sim.carrier_deck_height(obj) >= height
    {
        return false;
    }
    if sim.object_is_above_terrain(obj) == FALSE || !same_player(sim, obj, airfield) {
        return false;
    }
    let Some(template) = sim.object_template_id(obj) else {
        return false;
    };
    let mut allowed = false;
    sim.with_parking_place(airfield, &mut |pp, sim, _| {
        allowed = pp.has_reserved_space(id) != FALSE
            || (pp.should_reserve_door_when_queued(&*sim, template) != FALSE
                && pp.has_available_space_for(&*sim, template) != FALSE);
    });
    allowed
}

/// `getCanAttackObject`. It only reads the world, so the client asks it for the attack cursor.
pub fn get_can_attack_object(
    sim: &dyn SimView,
    obj: ObjectSlot,
    target: ObjectSlot,
    command: CommandSourceType,
    attack_type: UnsignedInt,
) -> CanAttackResult {
    use CanAttackResult::{InvalidShot, NotPossible};
    if effectively_dead(sim, obj)
        || effectively_dead(sim, target)
        || obj == target
        || sim.object_is_able_to_attack(obj) == FALSE
    {
        return NotPossible;
    }
    let result = sim.able_to_attack_specific_object(obj, attack_type, target, command);
    if result != NotPossible {
        let Some(me) = sim.object(obj) else {
            return NotPossible;
        };
        let slots = [
            WeaponSlotType::Primary,
            WeaponSlotType::Secondary,
            WeaponSlotType::Tertiary,
        ];
        if command == CommandSourceType::FromPlayer
            && slots
                .into_iter()
                .all(|slot| me.weapon_set.get_nth_command_source_mask(slot) == 0)
        {
            return NotPossible;
        }
        if result == InvalidShot && kind(sim, obj, KindOfType::Dozer) {
            let current = me.weapon_set.get_cur_weapon_slot();
            if me
                .weapon_set
                .get_weapon_in_weapon_slot(current)
                .is_some_and(|w| w.template.damage_type == DamageType::Disarm)
            {
                return NotPossible;
            }
        }
        return result;
    }
    let Some(pos) = sim.object(target).map(|o| *o.thing.get_position()) else {
        return NotPossible;
    };
    if !kind(sim, obj, KindOfType::SpawnsAreTheWeapons) {
        return NotPossible;
    }
    // A mob asks the member nearest the victim; a container that counts as one
    // without being a spawner asks its nearest rider.
    let proxy = match sim.spawn_closest_slave(obj, &pos) {
        Some(slave) => slave,
        None => sim.contain_closest_rider(obj, &pos).flatten(),
    };
    proxy.map_or(NotPossible, |p| {
        sim.able_to_attack_specific_object(p, attack_type, target, command)
    })
}

/// `canConvertObjectToCarBomb`.
pub fn can_convert_object_to_car_bomb(
    sim: &dyn SimView,
    obj: ObjectSlot,
    target: ObjectSlot,
    command: CommandSourceType,
) -> bool {
    !effectively_dead(sim, target)
        && !shrouded_for_action(sim, obj, target, command)
        && sim.would_like_to_collide_as(obj, target, |c| c.is_car_bomb_crate_collide())
}

/// `canHijackVehicle`.
pub fn can_hijack_vehicle(
    sim: &dyn SimView,
    obj: ObjectSlot,
    target: ObjectSlot,
    command: CommandSourceType,
) -> bool {
    !effectively_dead(sim, target)
        && !shrouded_for_action(sim, obj, target, command)
        && sim.player_relationship(obj, target) == Relationship::Enemies
        && kind(sim, target, KindOfType::Vehicle)
        && !kind(sim, target, KindOfType::Aircraft)
        && !kind(sim, target, KindOfType::Drone)
        && sim.would_like_to_collide_as(obj, target, |c| c.is_hijacked_vehicle_crate_collide())
}

/// `canSabotageBuilding`.
pub fn can_sabotage_building(
    sim: &dyn SimView,
    obj: ObjectSlot,
    target: ObjectSlot,
    command: CommandSourceType,
) -> bool {
    !effectively_dead(sim, target)
        && !shrouded_for_action(sim, obj, target, command)
        && sim.player_relationship(obj, target) == Relationship::Enemies
        && sim.would_like_to_collide_as(obj, target, |c| c.is_sabotage_building_crate_collide())
}

/// `canMakeObjectDefector`.
pub fn can_make_object_defector(
    sim: &dyn SimView,
    obj: ObjectSlot,
    target: ObjectSlot,
    command: CommandSourceType,
) -> bool {
    sim.player_relationship(obj, target) == Relationship::Enemies
        && !effectively_dead(sim, target)
        && !shrouded_for_action(sim, obj, target, command)
}

/// `canCaptureBuilding`.
pub fn can_capture_building(
    sim: &mut dyn SimApi,
    obj: ObjectSlot,
    target: ObjectSlot,
    command: CommandSourceType,
) -> bool {
    if kind(sim, target, KindOfType::ImmuneToCapture) {
        return false;
    }
    let power = capture_power(sim, obj);
    power_ready(sim, obj, power) && capture_targets(sim, obj, target, command)
}

/// [`can_capture_building`] for a reader that cannot change the world.
pub fn can_capture_building_peek(
    sim: &dyn SimView,
    obj: ObjectSlot,
    target: ObjectSlot,
    command: CommandSourceType,
) -> bool {
    !kind(sim, target, KindOfType::ImmuneToCapture)
        && power_ready_peek(sim, obj, capture_power(sim, obj))
        && capture_targets(sim, obj, target, command)
}

fn capture_power(sim: &dyn SimView, obj: ObjectSlot) -> SpecialPowerType {
    use SpecialPowerType::{BlackLotusCaptureBuilding, InfantryCaptureBuilding};
    if sim
        .find_special_power_module_of_type(obj, InfantryCaptureBuilding)
        .is_some()
    {
        InfantryCaptureBuilding
    } else {
        BlackLotusCaptureBuilding
    }
}

/// What `canCaptureBuilding` asks of the building once the unit's power is ready.
fn capture_targets(
    sim: &dyn SimView,
    obj: ObjectSlot,
    target: ObjectSlot,
    command: CommandSourceType,
) -> bool {
    if effectively_dead(sim, target)
        || !kind(sim, target, KindOfType::Structure)
        || under_construction(sim, target)
        || status(sim, target, ObjectStatusType::Sold)
        || shrouded_for_action(sim, obj, target, command)
    {
        return false;
    }
    let relation = sim.player_relationship(obj, target);
    if !(relation == Relationship::Enemies
        || (kind(sim, target, KindOfType::Capturable) && relation != Relationship::Allies))
        || hidden(sim, target)
    {
        return false;
    }
    if sim.contain_is_garrisonable(target) != FALSE {
        let seen = sim
            .contain_count(target)
            .wrapping_sub(sim.contain_stealth_units_contained(target)) as Int;
        if seen > 0 {
            return false;
        }
    }
    !appears_to_contain_friendlies(sim, obj, target)
}

/// `canDisableVehicleViaHacking`.
pub fn can_disable_vehicle_via_hacking(
    sim: &mut dyn SimApi,
    obj: ObjectSlot,
    target: ObjectSlot,
    command: CommandSourceType,
    check_source: bool,
) -> bool {
    if check_source && !power_ready(sim, obj, SpecialPowerType::BlackLotusDisableVehicleHack) {
        return false;
    }
    disable_vehicle_targets(sim, obj, target, command)
}

/// [`can_disable_vehicle_via_hacking`] for a reader that cannot change the world.
pub fn can_disable_vehicle_via_hacking_peek(
    sim: &dyn SimView,
    obj: ObjectSlot,
    target: ObjectSlot,
    command: CommandSourceType,
    check_source: bool,
) -> bool {
    if check_source && !power_ready_peek(sim, obj, SpecialPowerType::BlackLotusDisableVehicleHack) {
        return false;
    }
    disable_vehicle_targets(sim, obj, target, command)
}

fn disable_vehicle_targets(
    sim: &dyn SimView,
    obj: ObjectSlot,
    target: ObjectSlot,
    command: CommandSourceType,
) -> bool {
    !effectively_dead(sim, target)
        && !kind(sim, target, KindOfType::Aircraft)
        && !status(sim, target, ObjectStatusType::AirborneTarget)
        && !shrouded_for_action(sim, obj, target, command)
        && sim.player_relationship(obj, target) == Relationship::Enemies
        && kind(sim, target, KindOfType::Vehicle)
        && !hidden(sim, target)
        && !appears_to_contain_friendlies(sim, obj, target)
}

/// `canStealCashViaHacking`.
pub fn can_steal_cash_via_hacking(
    sim: &mut dyn SimApi,
    obj: ObjectSlot,
    target: ObjectSlot,
    command: CommandSourceType,
) -> bool {
    power_ready(sim, obj, SpecialPowerType::BlackLotusStealCashHack)
        && steal_cash_targets(sim, obj, target, command)
}

/// [`can_steal_cash_via_hacking`] for a reader that cannot change the world.
pub fn can_steal_cash_via_hacking_peek(
    sim: &dyn SimView,
    obj: ObjectSlot,
    target: ObjectSlot,
    command: CommandSourceType,
) -> bool {
    power_ready_peek(sim, obj, SpecialPowerType::BlackLotusStealCashHack)
        && steal_cash_targets(sim, obj, target, command)
}

fn steal_cash_targets(
    sim: &dyn SimView,
    obj: ObjectSlot,
    target: ObjectSlot,
    command: CommandSourceType,
) -> bool {
    !effectively_dead(sim, target)
        && !under_construction(sim, target)
        && !shrouded_for_action(sim, obj, target, command)
        && sim.player_relationship(obj, target) == Relationship::Enemies
        && kind(sim, target, KindOfType::CashGenerator)
        && kind(sim, target, KindOfType::Capturable)
        && !kind(sim, target, KindOfType::RebuildHole)
        && !hidden(sim, target)
        && !appears_to_contain_friendlies(sim, obj, target)
}

/// `canDisableBuildingViaHacking`.
pub fn can_disable_building_via_hacking(
    sim: &mut dyn SimApi,
    obj: ObjectSlot,
    target: ObjectSlot,
    command: CommandSourceType,
) -> bool {
    power_ready(sim, obj, SpecialPowerType::HackerDisableBuilding)
        && disable_building_targets(sim, obj, target, command)
}

/// [`can_disable_building_via_hacking`] for a reader that cannot change the world.
pub fn can_disable_building_via_hacking_peek(
    sim: &dyn SimView,
    obj: ObjectSlot,
    target: ObjectSlot,
    command: CommandSourceType,
) -> bool {
    power_ready_peek(sim, obj, SpecialPowerType::HackerDisableBuilding)
        && disable_building_targets(sim, obj, target, command)
}

fn disable_building_targets(
    sim: &dyn SimView,
    obj: ObjectSlot,
    target: ObjectSlot,
    command: CommandSourceType,
) -> bool {
    if effectively_dead(sim, target)
        || shrouded_for_action(sim, obj, target, command)
        || sim.player_relationship(obj, target) != Relationship::Enemies
        || !kind(sim, target, KindOfType::Structure)
    {
        return false;
    }
    let rebuild_hole = kind(sim, target, KindOfType::RebuildHole);
    let capturable = kind(sim, target, KindOfType::Capturable) && !rebuild_hole;
    let technology = kind(sim, target, KindOfType::FsTechnology)
        && !kind(sim, target, KindOfType::ImmuneToCapture);
    (capturable || technology)
        && !rebuild_hole
        && !under_construction(sim, target)
        && !hidden(sim, target)
        && !appears_to_contain_friendlies(sim, obj, target)
}

/// `canSnipeVehicle`.
pub fn can_snipe_vehicle(
    sim: &dyn SimView,
    obj: ObjectSlot,
    target: ObjectSlot,
    command: CommandSourceType,
) -> bool {
    !effectively_dead(sim, target)
        && !shrouded_for_action(sim, obj, target, command)
        && sim.player_relationship(obj, target) == Relationship::Enemies
        && kind(sim, target, KindOfType::Vehicle)
        && !kind(sim, target, KindOfType::Drone)
        && !status(sim, target, ObjectStatusType::AirborneTarget)
        && !disabled(sim, target, DisabledType::Unmanned)
        && !(sim.contain_is_rider_change(target) != FALSE && sim.contain_count(target) == 0)
}

/// `canGarrison`.
pub fn can_garrison(sim: &dyn SimView, obj: ObjectSlot, target: ObjectSlot) -> bool {
    if !kind(sim, obj, KindOfType::Infantry)
        || kind(sim, obj, KindOfType::NoGarrison)
        || !kind(sim, target, KindOfType::Structure)
        // The reference asks the unit for a contain module too.
        || sim.object_has_contain(obj) == FALSE
        || sim.object_has_contain(target) == FALSE
        || sim.contain_is_garrisonable(target) == FALSE
    {
        return false;
    }
    if same_player(sim, obj, target) {
        return sim.is_valid_container_for(target, obj, TRUE) != FALSE;
    }
    let (Some(mine), Some(theirs)) = (
        sim.object(obj).map(|o| o.team_id),
        sim.object(target).map(|o| o.team_id),
    ) else {
        return false;
    };
    player_relation_to_team(sim, mine, theirs) == Relationship::Neutral
        && sim.contain_count(target) == 0
        && sim.is_valid_container_for(target, obj, TRUE) != FALSE
}

/// `canPlayerGarrison` for the player of `player_team`.
pub fn can_player_garrison(sim: &dyn SimView, player_team: TeamId, target: ObjectSlot) -> bool {
    let Some(team) = sim.object(target).map(|o| o.team_id) else {
        return false;
    };
    if effectively_dead(sim, target)
        || !kind(sim, target, KindOfType::Structure)
        || sim.object_has_contain(target) == FALSE
        || sim.contain_is_garrisonable(target) == FALSE
    {
        return false;
    }
    sim.player_index(player_team) == sim.player_index(team)
        || (player_relation_to_team(sim, player_team, team) == Relationship::Neutral
            && sim.contain_count(target) == 0)
}

/// `getControllingPlayer()->getRelationship(team)` for the player of `mine`.
fn player_relation_to_team(sim: &dyn SimView, mine: TeamId, team: TeamId) -> Relationship {
    sim.player_to_team_relationship(sim.player_index(mine), team)
}

/// The question an AI asks before it takes an order. A test tape answers first;
/// otherwise the checks above do.
pub fn ai_may_act_on(
    sim: &mut dyn SimApi,
    query: AiActionQuery,
    owner: ObjectId,
    target: ObjectId,
    command: CommandSourceType,
) -> bool {
    let taped = ai_seams(sim).can_act_on(query, owner, target, command);
    if let Some(answer) = taped {
        return answer != FALSE;
    }
    let (Some(obj), Some(dest)) = (sim.find_object(owner), sim.find_object(target)) else {
        return false;
    };
    match query {
        AiActionQuery::GetHealedAt => can_get_healed_at(sim, obj, dest, command),
        AiActionQuery::GetRepairedAt => can_get_repaired_at(sim, obj, dest, command),
        AiActionQuery::Enter => {
            can_enter_object(sim, obj, dest, command, CanEnterType::DontCheckCapacity)
        }
        AiActionQuery::EnterWithRoom => {
            can_enter_object(sim, obj, dest, command, CanEnterType::CheckCapacity)
        }
        AiActionQuery::CombatDropInto => {
            can_enter_object(sim, obj, dest, command, CanEnterType::CombatDropInto)
        }
        AiActionQuery::AttackNewTarget => matches!(
            get_can_attack_object(sim, obj, dest, command, ATTACK_NEW_TARGET),
            CanAttackResult::PossibleAfterMoving | CanAttackResult::Possible
        ),
    }
}

/// `canDoSpecialPowerAtObject`: whether `obj` may aim the special power with
/// template id `template_id` and type `power` at `target`.
pub fn can_do_special_power_at_object(
    sim: &mut dyn SimApi,
    obj: ObjectSlot,
    target: ObjectSlot,
    command: CommandSourceType,
    template_id: UnsignedInt,
    power: SpecialPowerType,
    check_source: bool,
) -> bool {
    use SpecialPowerType as P;
    if check_source && sim.find_special_power_module_of_type(obj, power).is_none() {
        return false;
    }
    if effectively_dead(sim, target) {
        return false;
    }
    let relation = sim.player_relationship(obj, target);
    let Some(module) = sim.find_special_power_module(obj, template_id) else {
        return false;
    };
    if check_source {
        let mut percent = 0.0;
        sim.with_special_power_module(module, &mut |sp, sim, ctx| {
            percent = sp.get_percent_ready(sim, ctx);
        });
        if percent < 1.0 {
            return false;
        }
    }
    if shrouded_for_action(sim, obj, target, command) {
        return false;
    }
    let structure = kind(sim, target, KindOfType::Structure);
    let vehicle = kind(sim, target, KindOfType::Vehicle);
    let aircraft = kind(sim, target, KindOfType::Aircraft);
    let enemy = relation == Relationship::Enemies;
    let capturable_building =
        kind(sim, target, KindOfType::Capturable) && !kind(sim, target, KindOfType::RebuildHole);
    match power {
        P::BattleshipBombardment => relation != Relationship::Allies,
        P::TankHunterTntAttack => structure || (vehicle && !aircraft),
        P::BoobyTrap => {
            structure && (relation == Relationship::Neutral || relation == Relationship::Allies)
        }
        P::MissileDefenderLaserGuidedMissiles => vehicle && enemy,
        P::HackerDisableBuilding => structure && enemy && capturable_building,
        P::InfantryCaptureBuilding | P::BlackLotusCaptureBuilding => {
            can_capture_building(sim, obj, target, command)
        }
        P::BlackLotusDisableVehicleHack => {
            can_disable_vehicle_via_hacking(sim, obj, target, command, false)
        }
        P::BlackLotusStealCashHack => can_steal_cash_via_hacking(sim, obj, target, command),
        P::CashHack => {
            structure
                && enemy
                && capturable_building
                && !under_construction(sim, target)
                && kind(sim, target, KindOfType::CashGenerator)
        }
        P::DisguiseAsVehicle => {
            vehicle
                && !aircraft
                && !kind(sim, target, KindOfType::Boat)
                && !kind(sim, target, KindOfType::CliffJumper)
                && sim.object(target).is_some_and(|o| o.railroad.is_none())
        }
        P::Defector => !structure && enemy && can_make_object_defector(sim, obj, target, command),
        P::RemoteCharges | P::TimedCharges | P::HelixNapalmBomb => {
            if kind(sim, target, KindOfType::Bridge)
                || kind(sim, target, KindOfType::BridgeTower)
                || !(structure || vehicle)
            {
                return false;
            }
            let Some(producer) = sim.object(target).map(|o| o.id) else {
                return false;
            };
            let charges = |sim: &dyn SimView, power| {
                sim.find_special_ability_update(obj, power)
                    .and_then(|m| sim.special_ability_charges(m, producer))
            };
            let Some((count, max, placed)) = charges(sim, power) else {
                return false;
            };
            // One charge of either sort per target.
            let other = match power {
                P::RemoteCharges => Some(P::TimedCharges),
                P::TimedCharges => Some(P::RemoteCharges),
                _ => None,
            };
            let placed_other = match other {
                Some(other) => charges(sim, other).is_some_and(|c| c.2),
                None => placed,
            };
            count < max && !placed && !placed_other
        }
        _ => false,
    }
}
