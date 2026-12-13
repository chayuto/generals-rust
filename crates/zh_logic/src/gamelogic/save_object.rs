//! `Object::xfer`, saving (packet `PKT-440` writes the list it belongs to; golden test
//! `crates/zh_logic/tests/world/golden_save_game.rs`).
//!
//! The port keeps no client, so the object's drawable id is an input. A module class
//! the port does not know (none of the retail templates lists one: `retail_module_usage`),
//! or a module whose `xfer` refuses its data where the reference throws, is listed with its
//! error: an object with one is not written at all. Loading is `load_logic.rs`.

use std::collections::BTreeMap;

use zh_common::types::{Bool, DrawableId, ObjectId, UnsignedShort, XferVersion};
use zh_common::xfer::bit_flags::BitFlags;
use zh_common::xfer::{Snapshot, Xfer, XferError, XferSave};

use crate::arena::{ModuleSlot, ObjectSlot};
use crate::modules::module::ModuleType;
use crate::player::team::TeamFactory;
use crate::rules::combat_types::WEAPON_SET_NAMES;
use crate::rules::disabled_types::DISABLED_TYPE_NAMES;
use crate::rules::object_status_types::OBJECT_STATUS_NAMES;
use crate::rules::special_power_types::{
    SpecialPowerType, SPECIALPOWER_COUNT, SPECIAL_POWER_NAMES,
};
use crate::sim::SimContext;
use crate::sim::prelude::*;

/// `Object::xfer`'s `currentVersion` (Zero Hour).
const VERSION: XferVersion = 9;

/// What an object's save reads from outside the simulation.
#[derive(Debug, Clone, Copy)]
pub struct ObjectSaveEnv<'a> {
    pub teams: &'a TeamFactory,
    /// The names of the script engine's named objects (`Object::m_name`).
    pub named_objects: &'a [(String, ObjectId)],
    /// `getDrawable()->getID()`; an object without an entry has no drawable.
    pub drawable_ids: &'a BTreeMap<ObjectId, DrawableId>,
    /// `ScriptEngine::m_objectsShouldReceiveDifficultyBonus`, which every object
    /// follows.
    pub difficulty_bonus: Bool,
}

/// One entry of the object's module list.
#[derive(Debug, Clone)]
pub struct SavedModule {
    /// The module tag.
    pub tag: String,
    /// The module's class name in the INI files, or the helper's tag.
    pub class: String,
    pub data: Result<Vec<u8>, XferError>,
}

/// An object as saved, cut at the module blocks.
#[derive(Debug, Clone)]
pub struct SavedObject {
    /// Everything up to and including the module count.
    pub head: Vec<u8>,
    pub modules: Vec<SavedModule>,
    /// Everything after the last module.
    pub tail: Vec<u8>,
}

impl SavedObject {
    /// Writes the object as `Object::xfer` does, or the first module's error.
    pub fn xfer(&self, xfer: &mut dyn Xfer) -> Result<(), XferError> {
        xfer.xfer_user(&mut self.head.clone())?;
        for module in &self.modules {
            let mut tag = module.tag.clone();
            xfer.xfer_ascii_string(&mut tag)?;
            let mut data = module.data.clone()?;
            xfer.begin_block()?;
            xfer.xfer_user(&mut data)?;
            xfer.end_block()?;
        }
        xfer.xfer_user(&mut self.tail.clone())
    }
}

/// The module list in `m_behaviors` order: the helpers, then the template's modules.
pub(crate) fn module_list(sim: &SimContext, slot: ObjectSlot) -> Vec<(String, String, Option<ModuleSlot>)> {
    let Some(object) = sim.world.objects.get(slot) else {
        return Vec::new();
    };
    let attached: Vec<(ModuleSlot, zh_common::types::NameKeyType)> = object
        .behaviors
        .iter()
        .map(|&(ms, _)| (ms, sim.world.modules.meta(ms).tag_key))
        .collect();
    let nuggets: Vec<_> = sim
        .object_template_id(slot)
        .and_then(|id| {
            sim.rules
                .thing_factory
                .find_by_template_id_final(id.0 as u16)
        })
        .map(|t| t.get_behavior_module_info().nuggets().to_vec())
        .unwrap_or_default();
    let name_of = |key| sim.rules.name_keys.key_to_name(key).to_owned();

    let mut list: Vec<_> = attached
        .iter()
        .filter(|(_, key)| !nuggets.iter().any(|n| n.tag_key == *key))
        .map(|&(ms, key)| (name_of(key), name_of(key), Some(ms)))
        .collect();
    for nugget in &nuggets {
        let behavior = sim
            .rules
            .module_registry
            .find_descriptor(&nugget.name, ModuleType::Behavior);
        if nugget.name.is_empty() || behavior.is_none() {
            continue;
        }
        let found = attached.iter().find(|(_, key)| *key == nugget.tag_key);
        list.push((
            name_of(nugget.tag_key),
            nugget.name.clone(),
            found.map(|&(ms, _)| ms),
        ));
    }
    list
}

/// `m_specialPowerBits`: the types of the object's special power modules.
fn special_power_bits(sim: &SimContext, slot: ObjectSlot) -> BitFlags<SPECIALPOWER_COUNT> {
    let mut bits = BitFlags::<SPECIALPOWER_COUNT>::new();
    let Some(object) = sim.world.objects.get(slot) else {
        return bits;
    };
    for &(ms, _) in &object.behaviors {
        let Some(power) = sim
            .world
            .modules
            .payload(ms)
            .and_then(|p| p.as_special_power())
        else {
            continue;
        };
        let ctx = sim.world.modules.meta(ms).context(ms);
        for index in 1..SPECIALPOWER_COUNT {
            if power.has_special_power(sim, ctx, SpecialPowerType::from_i32(index as i32)) != 0 {
                bits.set(index as i32, 1);
            }
        }
    }
    bits
}

/// Everything before the module list.
fn xfer_head(
    sim: &mut SimContext,
    env: &ObjectSaveEnv<'_>,
    slot: ObjectSlot,
    module_count: usize,
    xfer: &mut dyn Xfer,
) -> Result<(), XferError> {
    let upgrades: Vec<_> = sim
        .rules
        .upgrade_center
        .templates()
        .iter()
        .map(|u| (u.upgrade_name().to_owned(), u.upgrade_mask().clone()))
        .collect();
    let mut object = sim
        .world
        .objects
        .get(slot)
        .ok_or(XferError::InvalidData)?
        .clone();

    let mut version = VERSION;
    xfer.xfer_version(&mut version, VERSION)?;
    let mut id = object.id;
    xfer.xfer_object_id(&mut id)?;
    let mut transform = *object.thing.get_transform_matrix();
    xfer.xfer_matrix3d(&mut transform)?;
    let team = object.team_id.0;
    xfer.xfer_user(&mut team.to_le_bytes())?;
    xfer.xfer_object_id(&mut object.producer_id)?;
    xfer.xfer_object_id(&mut object.builder_id)?;
    let mut drawable = env
        .drawable_ids
        .get(&object.id)
        .copied()
        .unwrap_or(DrawableId(0));
    xfer.xfer_drawable_id(&mut drawable)?;
    let mut name = env
        .named_objects
        .iter()
        .find(|(_, id)| *id == object.id)
        .map(|(name, _)| name.clone())
        .unwrap_or_default();
    xfer.xfer_ascii_string(&mut name)?;
    object.status.xfer_named(xfer, &OBJECT_STATUS_NAMES)?;
    xfer.xfer_unsigned_byte(&mut object.script_status)?;
    xfer.xfer_unsigned_byte(&mut object.private_status)?;
    object.geometry.xfer(xfer)?;
    object.partition_last_look.xfer(xfer)?;
    object.partition_reveal_all_last_look.xfer(xfer)?;
    object.partition_last_shroud.xfer(xfer)?;
    for count in &mut object.vision_spied_by {
        xfer.xfer_int(count)?;
    }
    xfer.xfer_user(&mut object.vision_spied_mask.to_le_bytes())?;
    xfer.xfer_real(&mut object.vision_range)?;
    xfer.xfer_real(&mut object.shroud_clearing_range)?;
    xfer.xfer_real(&mut object.shroud_range)?;
    object
        .disabled_mask
        .xfer_named(xfer, &DISABLED_TYPE_NAMES)?;
    // `m_singleUseCommandUsed`.
    xfer.xfer_bool(&mut object.single_use_command_used)?;
    for frame in &mut object.disabled_till_frame {
        xfer.xfer_unsigned_int(frame)?;
    }
    xfer.xfer_unsigned_int(&mut object.special_model_condition_until)?;
    object.experience_tracker.xfer(xfer)?;
    let mut contained_by = object
        .contained_by
        .and_then(|container| sim.world.objects.id_of(container))
        .unwrap_or(ObjectId::INVALID);
    xfer.xfer_object_id(&mut contained_by)?;
    xfer.xfer_unsigned_int(&mut object.contained_by_frame)?;
    xfer.xfer_real(&mut object.construction_percent)?;
    crate::player::player::xfer_upgrade_mask(xfer, &upgrades, &mut object.upgrades_completed)?;
    // `m_originalTeamName`: the name of the team the object is on, unless a save said
    // otherwise (`setTemporaryTeam` has no port).
    let mut team_name = object.original_team_name.clone().unwrap_or_else(|| {
        env.teams
            .prototype_of(object.team_id)
            .map(|p| p.name.clone())
            .unwrap_or_default()
    });
    xfer.xfer_ascii_string(&mut team_name)?;
    // `m_indicatorColor`.
    xfer.xfer_color(&mut object.indicator_color)?;
    xfer.xfer_coord3d(&mut object.health_box_offset)?;
    let triggers = sim
        .terrain
        .terrain_logic()
        .map(|logic| logic.triggers().triggers())
        .unwrap_or_default();
    object.trigger_state.xfer_save(triggers, xfer)?;
    xfer.xfer_user(&mut (object.layer as i32).to_le_bytes())?;
    xfer.xfer_user(&mut (object.destination_layer as i32).to_le_bytes())?;
    let mut selectable = object.selectable.unwrap_or_else(|| {
        sim.object_is_kind_of(slot, crate::rules::kind_of::KindOfType::Selectable)
    });
    xfer.xfer_bool(&mut selectable)?;
    xfer.xfer_unsigned_int(&mut object.safe_occlusion_frame)?;
    xfer.xfer_user(&mut object.formation_id.to_le_bytes())?;
    if object.formation_id != crate::ai::ai_group::NO_FORMATION_ID {
        xfer.xfer_coord2d(&mut object.formation_offset)?;
    }
    let mut count = module_count as UnsignedShort;
    xfer.xfer_unsigned_short(&mut count)
}

/// Everything after the module list.
fn xfer_tail(
    sim: &SimContext,
    env: &ObjectSaveEnv<'_>,
    slot: ObjectSlot,
    xfer: &mut dyn Xfer,
) -> Result<(), XferError> {
    let mut object = sim
        .world
        .objects
        .get(slot)
        .ok_or(XferError::InvalidData)?
        .clone();
    xfer.xfer_object_id(&mut object.sole_healing_benefactor_id)?;
    xfer.xfer_unsigned_int(&mut object.sole_healing_benefactor_expiration_frame)?;
    object
        .weapon_set_flags
        .xfer_named(xfer, &WEAPON_SET_NAMES)?;
    xfer.xfer_unsigned_int(&mut object.weapon_bonus_condition)?;
    for condition in object.last_weapon_condition {
        xfer.xfer_user(&mut [condition as i8 as u8])?;
    }
    object.weapon_set.xfer(xfer)?;
    special_power_bits(sim, slot).xfer_named(xfer, &SPECIAL_POWER_NAMES)?;
    xfer.xfer_ascii_string(&mut object.command_set_override)?;
    // `m_modulesReady`: only unset while the object is being made.
    let mut ready: Bool = 1;
    xfer.xfer_bool(&mut ready)?;
    let mut bonus = env.difficulty_bonus;
    xfer.xfer_bool(&mut bonus)
}

/// The object in `slot` as `Object::xfer` writes it.
pub fn save_object(
    sim: &mut SimContext,
    env: &ObjectSaveEnv<'_>,
    slot: ObjectSlot,
) -> Result<SavedObject, XferError> {
    let list = module_list(sim, slot);
    let mut head = XferSave::new();
    xfer_head(sim, env, slot, list.len(), &mut head)?;

    let mut modules = Vec::with_capacity(list.len());
    for (tag, class, module) in list {
        let data = match module {
            // The class has no port.
            None => Err(XferError::InvalidData),
            Some(ms) => sim
                .dispatch_hook(Some("xfer"), ms, |module, sim, _| {
                    let mut xfer = XferSave::new();
                    module.xfer(&mut xfer, &*sim).map(|()| xfer.into_bytes())
                })
                .unwrap_or(Err(XferError::InvalidData)),
        };
        modules.push(SavedModule { tag, class, data });
    }

    let mut tail = XferSave::new();
    xfer_tail(sim, env, slot, &mut tail)?;
    Ok(SavedObject {
        head: head.into_bytes(),
        modules,
        tail: tail.into_bytes(),
    })
}
