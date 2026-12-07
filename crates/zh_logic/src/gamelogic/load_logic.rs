//! `CHUNK_GameLogic` loading (`GameLogic::xfer`, `Object::xfer` and
//! `GameLogic::loadPostProcess`, packet `PKT-440`; golden test
//! `crates/zh_logic/tests/world/golden_load_game.rs`).
//!
//! Every object is made as a new one on the neutral team and then loaded over.
//! What was loaded is checked by saving each object again ([`verify_objects`]):
//! a module whose bytes differ, or that does not read its block to the end, is
//! listed as failed. The pathfind map is made again after the objects.

use std::collections::BTreeMap;

use zh_common::math::Coord3D;
use zh_common::types::{
    Bool, DrawableId, Int, ObjectId, TeamId, UnsignedInt, UnsignedShort, XferVersion, FALSE,
};
use zh_common::xfer::bit_flags::BitFlags;
use zh_common::xfer::game_state::CampaignState;
use zh_common::xfer::{Snapshot, Xfer, XferError, XferLoad};

use crate::player::build_assistant::ObjectSellInfo;
use crate::arena::{ModuleSlot, ObjectSlot};
use crate::gamelogic::save_object::{module_list, save_object, ObjectSaveEnv};
use crate::modules::behavior::propaganda_tower_behavior::PropagandaTowerBehavior;
use crate::modules::update::ai_update::{AiCall, AiUpdate};
use crate::object::weapon_set::WeaponSetConditionType;
use crate::rules::kind_of::KindOfType;
use crate::pathfinder::pathfind_constants::PathfindLayerEnum;
use crate::player::team::TeamFactory;
use crate::rules::combat_types::{WeaponSetFlags, WEAPON_SET_NAMES};
use crate::rules::disabled_types::DISABLED_TYPE_NAMES;
use crate::rules::object_status_types::OBJECT_STATUS_NAMES;
use crate::rules::special_power_types::{SPECIALPOWER_COUNT, SPECIAL_POWER_NAMES};
use crate::sim::SimContext;
use crate::sim::prelude::*;

/// An object's bytes as the file has them, to check the loaded one against.
#[derive(Debug, Clone)]
struct FileObject {
    id: ObjectId,
    template: String,
    head: Vec<u8>,
    /// Tag and block of each module.
    modules: Vec<(String, Vec<u8>)>,
    tail: Vec<u8>,
    /// Weapon slots the new object filled and the file has empty.
    kept_weapons: Vec<usize>,
    /// `m_containedByFrame` as the file has it.
    contained_by_frame: UnsignedInt,
}

/// Why modules of one class did not load.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModuleFailure {
    pub count: usize,
    /// The first failure.
    pub first: String,
}

/// What loading the objects left behind.
#[derive(Debug, Clone, Default)]
pub struct LoadedLogic {
    pub objects: usize,
    pub modules: usize,
    pub drawable_ids: BTreeMap<ObjectId, DrawableId>,
    /// Module classes (also `object head` and `object tail`) that failed.
    pub failed: BTreeMap<String, ModuleFailure>,
    file: Vec<FileObject>,
    /// `m_nextObjID` while the objects are made.
    counter: Int,
    /// The highest id of an object a constructor made while loading.
    highest_extra: Int,
    /// Weapons the reference's loader leaves too, which its next save would write.
    pub kept_weapons: usize,
}

impl LoadedLogic {
    fn fail(&mut self, class: &str, why: impl FnOnce() -> String) {
        let failure = self.failed.entry(class.to_owned()).or_default();
        if failure.count == 0 {
            failure.first = why();
        }
        failure.count += 1;
    }
}

fn require(ok: bool) -> Result<(), XferError> {
    if ok {
        Ok(())
    } else {
        Err(XferError::InvalidData)
    }
}

fn read_block(x: &mut XferLoad<'_>) -> Result<Vec<u8>, XferError> {
    let size = x.begin_block()?;
    let size = usize::try_from(size).map_err(|_| XferError::InvalidData)?;
    let mut bytes = vec![0; size];
    x.xfer_user(&mut bytes)?;
    x.end_block()?;
    Ok(bytes)
}

fn reader(bytes: &[u8], wide_chars_32: bool) -> XferLoad<'_> {
    if wide_chars_32 {
        XferLoad::with_wide_chars_32(bytes)
    } else {
        XferLoad::new(bytes)
    }
}

/// What `Object::xfer` applies after the fields.
struct Head {
    team: TeamId,
    contained_by: ObjectId,
    drawable: DrawableId,
    module_count: UnsignedShort,
}

/// Everything of `Object::xfer` before the module list, past the id.
fn load_head(
    sim: &mut SimContext,
    slot: ObjectSlot,
    teams: &TeamFactory,
    x: &mut XferLoad<'_>,
) -> Result<Head, XferError> {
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

    let mut transform = *object.thing.get_transform_matrix();
    x.xfer_matrix3d(&mut transform)?;
    let mut reactor = crate::object::thing::NoopTransformReactor;
    object.thing.set_transform_matrix(&transform, &mut reactor);
    let mut team = object.team_id.0.to_le_bytes();
    x.xfer_user(&mut team)?;
    let team = TeamId(UnsignedInt::from_le_bytes(team) as _);
    x.xfer_object_id(&mut object.producer_id)?;
    x.xfer_object_id(&mut object.builder_id)?;
    let mut drawable = DrawableId(0);
    x.xfer_drawable_id(&mut drawable)?;
    // The script engine's block holds the named objects too.
    let mut name = String::new();
    x.xfer_ascii_string(&mut name)?;
    object.status = Default::default();
    object.status.xfer_named(x, &OBJECT_STATUS_NAMES)?;
    x.xfer_unsigned_byte(&mut object.script_status)?;
    x.xfer_unsigned_byte(&mut object.private_status)?;
    object.geometry.xfer(x)?;
    object.partition_last_look.xfer(x)?;
    object.partition_reveal_all_last_look.xfer(x)?;
    object.partition_last_shroud.xfer(x)?;
    for count in &mut object.vision_spied_by {
        x.xfer_int(count)?;
    }
    let mut spied = object.vision_spied_mask.to_le_bytes();
    x.xfer_user(&mut spied)?;
    object.vision_spied_mask = crate::combat::damage::PlayerMaskType::from_le_bytes(spied);
    x.xfer_real(&mut object.vision_range)?;
    x.xfer_real(&mut object.shroud_clearing_range)?;
    x.xfer_real(&mut object.shroud_range)?;
    object.disabled_mask = Default::default();
    object.disabled_mask.xfer_named(x, &DISABLED_TYPE_NAMES)?;
    x.xfer_bool(&mut object.single_use_command_used)?;
    for frame in &mut object.disabled_till_frame {
        x.xfer_unsigned_int(frame)?;
    }
    x.xfer_unsigned_int(&mut object.special_model_condition_until)?;
    object.experience_tracker.xfer(x)?;
    let mut contained_by = ObjectId::INVALID;
    x.xfer_object_id(&mut contained_by)?;
    object.contained_by = None;
    x.xfer_unsigned_int(&mut object.contained_by_frame)?;
    x.xfer_real(&mut object.construction_percent)?;
    object.upgrades_completed = Default::default();
    crate::player::player::xfer_upgrade_mask(x, &upgrades, &mut object.upgrades_completed)?;
    let mut team_name = String::new();
    x.xfer_ascii_string(&mut team_name)?;
    // A name other than the team's own is kept: `setTemporaryTeam` has no port to make one,
    // but a save can hold it.
    let expected = teams.prototype_of(team).map(|p| p.name.clone()).unwrap_or_default();
    object.original_team_name = (team_name != expected).then_some(team_name);
    x.xfer_color(&mut object.indicator_color)?;
    x.xfer_coord3d(&mut object.health_box_offset)?;
    let triggers = sim
        .terrain
        .terrain_logic()
        .map(|logic| logic.triggers().triggers())
        .unwrap_or_default();
    object.trigger_state.xfer_load(triggers, x)?;
    for layer in [&mut object.layer, &mut object.destination_layer] {
        let mut raw = [0; 4];
        x.xfer_user(&mut raw)?;
        *layer =
            PathfindLayerEnum::from_i32(Int::from_le_bytes(raw)).ok_or(XferError::InvalidData)?;
    }
    // The height above the terrain is measured from `m_layer` (a unit on a bridge from
    // the bridge); the port keeps a copy of it with the transform.
    object.thing.set_height_layer(object.layer);
    let mut selectable: Bool = 0;
    x.xfer_bool(&mut selectable)?;
    object.selectable = Some(selectable);
    x.xfer_unsigned_int(&mut object.safe_occlusion_frame)?;
    let mut formation = object.formation_id.to_le_bytes();
    x.xfer_user(&mut formation)?;
    object.formation_id = UnsignedInt::from_le_bytes(formation);
    if object.formation_id != crate::ai::ai_group::NO_FORMATION_ID {
        x.xfer_coord2d(&mut object.formation_offset)?;
    }
    let mut module_count: UnsignedShort = 0;
    x.xfer_unsigned_short(&mut module_count)?;

    *sim.world
        .objects
        .get_mut(slot)
        .ok_or(XferError::InvalidData)? = object;
    Ok(Head {
        team,
        contained_by,
        drawable,
        module_count,
    })
}

/// Everything of `Object::xfer` after the module list.
fn load_tail(
    sim: &mut SimContext,
    slot: ObjectSlot,
    x: &mut XferLoad<'_>,
) -> Result<Vec<usize>, XferError> {
    let template = sim.object_template_id(slot);
    let mut object = sim
        .world
        .objects
        .get(slot)
        .ok_or(XferError::InvalidData)?
        .clone();
    x.xfer_object_id(&mut object.sole_healing_benefactor_id)?;
    x.xfer_unsigned_int(&mut object.sole_healing_benefactor_expiration_frame)?;
    object.weapon_set_flags = WeaponSetFlags::new();
    object.weapon_set_flags.xfer_named(x, &WEAPON_SET_NAMES)?;
    x.xfer_unsigned_int(&mut object.weapon_bonus_condition)?;
    for condition in &mut object.last_weapon_condition {
        let mut raw = [0];
        x.xfer_user(&mut raw)?;
        *condition = WeaponSetConditionType::from_i32(Int::from(raw[0] as i8))
            .ok_or(XferError::InvalidData)?;
    }
    // `WeaponSet::xfer` takes the template set of the saved flags, which follow its
    // version and template name.
    let mut peek = x.clone();
    let mut version: XferVersion = 0;
    peek.xfer_version(&mut version, 1)?;
    let mut name = String::new();
    peek.xfer_ascii_string(&mut name)?;
    let mut flags = WeaponSetFlags::new();
    flags.xfer_named(&mut peek, &WEAPON_SET_NAMES)?;
    let set = template
        .and_then(|id| {
            sim.rules
                .thing_factory
                .find_by_template_id_final(id.0 as u16)
        })
        .and_then(|t| t.find_weapon_template_set(&flags));
    object.weapon_set.cur_weapon_template_set = set.cloned();
    // `WeaponSet::xfer` asks whether a slot holds a weapon, reads the file's answer
    // over that and does nothing on "no" (`WeaponSet.cpp` 268 to 284): a weapon the
    // new object was made with stays. A set without weapons finds which those are.
    let mut file_set = object.weapon_set.clone();
    for weapon in &mut file_set.weapons {
        *weapon = None;
    }
    file_set.xfer(&mut x.clone())?;
    object.weapon_set.xfer(x)?;
    // `Weapon::xfer` takes the template its saved name finds (`Weapon.cpp` 3466 to 3476):
    // a weapon the new object was made with keeps the file's template, so a weapon set
    // upgraded before the save keeps its upgraded weapons.
    for weapon in object.weapon_set.weapons.iter_mut().flatten() {
        if weapon.template.name != weapon.template_name {
            let found = sim.rules.weapon_store.find_weapon_template(&weapon.template_name);
            weapon.template = found.ok_or(XferError::InvalidData)?.clone();
        }
    }
    let kept: Vec<usize> = object
        .weapon_set
        .weapons
        .iter()
        .zip(&file_set.weapons)
        .enumerate()
        .filter(|(_, (now, file))| now.is_some() && file.is_none())
        .map(|(slot, _)| slot)
        .collect();
    // The reference's loader leaves such a weapon in place, which makes a loaded
    // dozer differ from the one that was saved. A saved game must play on as it
    // was, so the slot the file has empty is emptied (a retail file's weapons are
    // then not the reference's, which is the reference's defect).
    for &at in &kept {
        object.weapon_set.weapons[at] = None;
    }
    // The power bits follow from the modules; saving again checks them.
    let mut powers = BitFlags::<SPECIALPOWER_COUNT>::new();
    powers.xfer_named(x, &SPECIAL_POWER_NAMES)?;
    x.xfer_ascii_string(&mut object.command_set_override)?;
    let mut ready: Bool = 0;
    x.xfer_bool(&mut ready)?;
    require(ready != 0)?;
    // Every object follows the script engine's flag, which its block holds.
    let mut bonus: Bool = 0;
    x.xfer_bool(&mut bonus)?;
    *sim.world
        .objects
        .get_mut(slot)
        .ok_or(XferError::InvalidData)? = object;
    Ok(kept)
}

/// One object block: `TheThingFactory->newObject` and `Object::xfer`.
fn load_object(
    sim: &mut SimContext,
    teams: &TeamFactory,
    template: &str,
    data: &[u8],
    wide_chars_32: bool,
    loaded: &mut LoadedLogic,
    contained: &mut Vec<(ObjectSlot, ObjectId)>,
) -> Result<(), XferError> {
    // `newObject` gives the object the counter's id before its own is loaded.
    let counter = ObjectId(loaded.counter);
    loaded.counter = loaded.counter.wrapping_add(1);
    let mut x = reader(data, wide_chars_32);
    let mut version: XferVersion = 9;
    x.xfer_version(&mut version, 9)?;
    require(version == 9)?;
    let mut id = ObjectId::INVALID;
    x.xfer_object_id(&mut id)?;
    require(id != ObjectId::INVALID && sim.world.objects.slot_by_id(id).is_none())?;

    // The reference skips an object without a template; here it is an error.
    let template_id = sim
        .rules
        .thing_factory
        .find_template_id(template)
        .ok_or(XferError::InvalidData)?;
    sim.world.next_object_id = id.0;
    sim.world.counter_after_loaded_object = Some(loaded.counter);
    let neutral = sim.player_default_team(sim.world.neutral_team_id);
    let listed = sim.resource_list_lengths();
    let slot = sim.spawn_object_with_status(
        template_id,
        neutral,
        Coord3D::default(),
        0.0,
        Default::default(),
    );
    sim.rename_new_resource_entries(&listed, counter);
    // What the constructor made besides took counter ids: an Avenger's turret, or the
    // mines of an Infantry General's bunker (`GrantUpgradeCreate::onCreate` gives the
    // new bunker its upgrade, and `GenerateMinefieldBehavior` places neutral mines).
    let mut extras = Vec::new();
    for extra in loaded.counter..sim.world.next_object_id {
        let extra = sim.find_object(ObjectId(extra));
        let extra = extra.ok_or(XferError::InvalidData)?;
        // `OpenContain::xfer` destroys what a new container already holds. The
        // reference's load leaves any other such object in the world, where the saved
        // game had none; the file holds the objects it had, so these go too.
        extras.push(extra);
    }
    loaded.counter = sim.world.next_object_id;

    let head = load_head(sim, slot, teams, &mut x)?;
    require(teams.team(head.team).is_some())?;
    sim.restore_object_team(slot, head.team);
    contained.push((slot, head.contained_by));
    loaded.drawable_ids.insert(id, head.drawable);
    let head_end = x.position();
    let contained_by_frame = sim
        .world
        .objects
        .get(slot)
        .map_or(0, |o| o.contained_by_frame);

    let list = module_list(sim, slot);
    let mut modules = Vec::new();
    for _ in 0..head.module_count {
        let mut tag = String::new();
        x.xfer_ascii_string(&mut tag)?;
        let block = read_block(&mut x)?;
        loaded.modules += 1;
        // A module the template no longer has is skipped.
        if let Some((_, class, module)) = list.iter().find(|m| m.0.eq_ignore_ascii_case(&tag)) {
            match module {
                None => loaded.fail(class, || "no port".to_owned()),
                Some(ms) => {
                    let mut sub = reader(&block, wide_chars_32);
                    let read = sim
                        .dispatch_hook(Some("xfer"), *ms, |module, sim, _| module.xfer(&mut sub, &*sim))
                        .unwrap_or(Err(XferError::InvalidData));
                    let left = block.len() - sub.position();
                    match read {
                        Err(error) => loaded.fail(class, || format!("{error:?}")),
                        Ok(()) if left != 0 => loaded.fail(class, || format!("{left} bytes left")),
                        Ok(()) => {}
                    }
                }
            }
        }
        modules.push((tag, block));
    }
    // The destroyed ones stay in the object list until the next frame's destroy
    // list. The cleared contain list no longer knows them.
    for extra in extras {
        loaded.highest_extra = loaded.highest_extra.max(
            sim.world.objects.id_of(extra).map_or(0, |id| id.0),
        );
        sim.set_contained_by(extra, None);
        sim.destroy_object(extra);
    }
    let tail_start = x.position();
    let kept_weapons = load_tail(sim, slot, &mut x)?;
    require(x.position() == data.len())?;

    // `GameLogic::xfer` lists a loaded wall piece with the pathfinder.
    let wall = sim
        .rules
        .thing_factory
        .find_by_template_id_final(template_id.0 as u16)
        .is_some_and(|t| t.is_kind_of(KindOfType::WalkOnTopOfWall) != 0);
    if let Some(pathfinder) = sim.world.pathfinder.as_mut().filter(|_| wall) {
        pathfinder.add_wall_piece(id);
    }

    // `Object::xfer` takes the object off the radar, which loads its own block.
    sim.world.radar.remove_radar_object(id.0);
    loaded.objects += 1;
    loaded.file.push(FileObject {
        id,
        template: template.to_owned(),
        head: data[..head_end].to_vec(),
        modules,
        tail: data[tail_start..].to_vec(),
        kept_weapons,
        contained_by_frame,
    });
    Ok(())
}

/// What follows the last object.
fn load_tail_of_logic(
    sim: &mut SimContext,
    campaign: &mut CampaignState,
    x: &mut XferLoad<'_>,
) -> Result<(), XferError> {
    campaign.xfer(x)?;
    sim.world.cave_system.xfer(x)?;
    x.xfer_bool(&mut sim.world.scoring_enabled)?;

    let triggers = sim
        .terrain
        .terrain_logic_mut()
        .ok_or(XferError::InvalidData)?
        .triggers_mut()
        .triggers_mut();
    let mut count = triggers.len() as UnsignedInt;
    x.xfer_unsigned_int(&mut count)?;
    require(count as usize == triggers.len())?;
    for _ in 0..count {
        let mut id = 0;
        x.xfer_int(&mut id)?;
        triggers
            .iter_mut()
            .find(|t| t.trigger_id == id)
            .ok_or(XferError::InvalidData)?
            .xfer(x)?;
    }
    // Water and map objects: the pathfind map is made again over the objects.
    let extent = sim
        .terrain
        .terrain_logic()
        .map_or_else(Default::default, |t| t.maximum_pathfind_extent());
    let wall_height = sim.rules.ai_data.wall_height;
    sim.new_pathfind_map(&extent, wall_height);

    // What the port does not hold must be as `save_logic_tail` writes it.
    let mut limit: Int = 0;
    x.xfer_int(&mut limit)?;
    sim.world.rank_level_limit = limit;
    // `BuildAssistant::xferTheSellList`.
    let mut sold: Int = 0;
    x.xfer_int(&mut sold)?;
    sim.world.sell_list.clear();
    for _ in 0..sold {
        let mut info = ObjectSellInfo {
            id: ObjectId::INVALID,
            sell_frame: 0,
        };
        x.xfer_object_id(&mut info.id)?;
        x.xfer_unsigned_int(&mut info.sell_frame)?;
        sim.world.sell_list.push(info);
    }
    // The port writes no buildable override it could not order: none loads.
    let mut name = String::new();
    x.xfer_ascii_string(&mut name)?;
    require(name.is_empty())?;
    sim.world.buildable_overrides.clear();
    let mut behind_markers: Bool = 0;
    x.xfer_bool(&mut behind_markers)?;
    require(behind_markers != 0)?;
    x.xfer_bool(&mut sim.world.draw_icon_ui)?;
    let mut dynamic_lod: Bool = 0;
    x.xfer_bool(&mut dynamic_lod)?;
    require(dynamic_lod != 0)?;
    x.xfer_int(&mut sim.world.hulk_max_lifetime_override)?;
    sim.world.control_bar_overrides.clear();
    let mut control_bar = String::new();
    x.xfer_ascii_string(&mut control_bar)?;
    require(control_bar.is_empty())?;
    let mut points: Int = 0;
    x.xfer_int(&mut points)?;
    require(points == 0)?;
    x.xfer_unsigned_short(&mut sim.world.superweapon_restriction)
}

/// `TunnelTracker::loadPostProcess` of every player: the ids the players block left
/// go into the tunnel again, in order, and their objects out of the world. It runs
/// before the modules' own post processing, as the players block comes first.
fn restore_tunnel_contents(sim: &mut SimContext) -> Result<(), XferError> {
    let players: Vec<_> = sim.world.tunnel_trackers.keys().copied().collect();
    for player in players {
        let Some(tracker) = sim.world.tunnel_trackers.get_mut(&player) else {
            continue;
        };
        let ids = std::mem::take(&mut tracker.contain_list);
        tracker.contain_list_size = 0;
        tracker.hero_units_contained = 0;
        for id in ids {
            let slot = sim.find_object(id).ok_or(XferError::InvalidData)?;
            let hero = sim.object_is_kind_of(slot, KindOfType::Hero);
            if let Some(tracker) = sim.world.tunnel_trackers.get_mut(&player) {
                tracker.add_to_contain_list(id, hero);
            }
            sim.leave_ai_group(slot);
            sim.set_in_partition(slot, FALSE);
            sim.pathfinder_remove_object(slot);
        }
    }
    Ok(())
}

/// `GameLogic::xfer` in `XFER_LOAD`, into a world without objects. Version 10 is
/// what a retail transfer build writes (objects in list order), version 11 what any
/// other build writes (the last object first, so the list needs no turning).
pub fn load_logic(
    sim: &mut SimContext,
    teams: &TeamFactory,
    campaign: &mut CampaignState,
    x: &mut XferLoad<'_>,
    wide_chars_32: bool,
) -> Result<LoadedLogic, XferError> {
    require(sim.world.objects.world_iter().next().is_none())?;
    let mut version: XferVersion = 11;
    x.xfer_version(&mut version, 11)?;
    require(version == 10 || version == 11)?;
    x.xfer_unsigned_int(&mut sim.world.frame)?;

    let mut toc_version: XferVersion = 1;
    x.xfer_version(&mut toc_version, 1)?;
    let mut count: UnsignedInt = 0;
    x.xfer_unsigned_int(&mut count)?;
    let mut contents = BTreeMap::new();
    for _ in 0..count {
        let mut name = String::new();
        x.xfer_ascii_string(&mut name)?;
        let mut id: UnsignedShort = 0;
        x.xfer_unsigned_short(&mut id)?;
        contents.insert(id, name);
    }

    let mut objects: UnsignedInt = 0;
    x.xfer_unsigned_int(&mut objects)?;
    let mut loaded = LoadedLogic {
        counter: sim.world.next_object_id,
        ..LoadedLogic::default()
    };
    let mut contained = Vec::new();
    for _ in 0..objects {
        let mut toc: UnsignedShort = 0;
        x.xfer_unsigned_short(&mut toc)?;
        let name = contents.get(&toc).ok_or(XferError::InvalidData)?;
        let data = read_block(x)?;
        load_object(
            sim,
            teams,
            name,
            &data,
            wide_chars_32,
            &mut loaded,
            &mut contained,
        )?;
    }
    // Each object went to the head of the list; version 10 turns it around.
    if version <= 10 {
        sim.world.objects.reverse_world_list();
    }
    load_tail_of_logic(sim, campaign, x)?;

    // `Object::loadPostProcess`.
    for (slot, container) in contained {
        let container = sim.world.objects.slot_by_id(container);
        let generation = crate::arena::HeldGeneration::of_opt(&sim.world.objects, container);
        if let Some(object) = sim.world.objects.get_mut(slot) {
            object.contained_by = container;
            object.contained_by_generation = generation;
        }
    }
    restore_tunnel_contents(sim)?;
    let modules: Vec<_> = sim
        .world
        .objects
        .world_iter()
        .filter_map(|slot| sim.world.objects.get(slot))
        .flat_map(|o| o.behaviors.iter().map(|&(ms, _)| ms))
        .collect();
    for ms in modules {
        let _ = sim.dispatch_hook(Some("loadPostProcess"), ms, |module, sim, ctx| module.load_post_process(sim, ctx));
    }
    // `GameLogic::loadPostProcess`.
    let highest = loaded.file.iter().map(|o| o.id.0).max().unwrap_or(0);
    sim.world.next_object_id = highest.max(loaded.highest_extra).wrapping_add(1);
    sim.rebuild_sleepy_updates_after_load();
    Ok(loaded)
}

/// `AIUpdateInterface::loadPostProcess` of every object, in list order: path goals
/// and queued paths. It changes what the modules save, so it follows
/// [`verify_objects`].
pub fn post_process_ai(sim: &mut SimContext) {
    post_process_ai_as(sim, false);
}

/// [`post_process_ai`] for a file with the port's own extra block, which holds what
/// the reference's loader loses: the goal cells are reserved as they were.
pub fn post_process_ai_as(sim: &mut SimContext, exact: bool) {
    let call = if exact {
        AiCall::LoadPostProcessExact
    } else {
        AiCall::LoadPostProcess
    };
    let slots: Vec<ObjectSlot> = sim.world.objects.world_iter().collect();
    for &slot in &slots {
        sim.call_ai(slot, &call);
    }
    // The object keeps a copy of its AI's last command source (which other modules read
    // through `ai_last_command_source`), attitude and locomotor set (the reference asks
    // the AI for `getCurLocomotorSetType`); the module's loaded values are the ones the
    // saved game had.
    for &slot in &slots {
        let Some(ai) = sim.world.objects.get(slot).and_then(|o| o.ai_slot) else {
            continue;
        };
        let mut read = None;
        let _ = sim.dispatch_hook(Some("postProcessAiAs"), ai, |module, _, _| {
            let ai = module.as_any_mut().and_then(|any| any.downcast_mut::<AiUpdate>());
            read = ai.map(|ai| (ai.last_command_source, ai.attitude, ai.cur_locomotor_set));
        });
        if let (Some((source, attitude, set)), Some(object)) = (read, sim.world.objects.get_mut(slot)) {
            object.ai_last_command_source = source;
            object.ai_attitude = attitude;
            object.cur_locomotor_set = set;
        }
    }
    // A chinook's AI mirrors whether its contain module has riders waiting to board
    // or leave; the reference asks the module each time, so no block holds it.
    for slot in slots {
        let Some(contain) = sim.world.objects.get(slot).and_then(|o| o.contain_slot) else {
            continue;
        };
        let mut waiting = None;
        let _ = sim.dispatch_hook(Some("hasObjectsWantingToEnterOrExit"), contain, |module, _, _| {
            if let Some(contain) = module.as_contain_mut() {
                waiting = Some(contain.has_objects_wanting_to_enter_or_exit() != FALSE);
            }
        });
        if let Some(waiting) = waiting {
            crate::modules::update::chinook_ai_update::note_passengers_waiting(sim, slot, waiting);
        }
    }
}

/// `PropagandaTowerBehavior::xfer` puts each loaded id at the head of
/// `m_insideList`, so a loaded tower holds the list turned around and the
/// reference's next save writes it so. This turns it for the comparison with the
/// file, and back.
fn reverse_tower_lists(sim: &mut SimContext, list: &[(String, String, Option<ModuleSlot>)]) {
    for ms in list.iter().filter_map(|m| m.2) {
        let _ = sim.dispatch_hook(Some("reverse"), ms, |module, _, _| {
            let tower = module
                .as_any_mut()
                .and_then(|any| any.downcast_mut::<PropagandaTowerBehavior>());
            if let Some(tower) = tower {
                tower.inside_list.reverse();
            }
        });
    }
}

/// Turns each propaganda tower's list back to the file's order: the port's own file,
/// loaded to play on as it was saved, keeps the order the saved game held.
pub fn keep_saved_tower_order(sim: &mut SimContext, loaded: &LoadedLogic) {
    for expected in &loaded.file {
        if let Some(slot) = sim.world.objects.slot_by_id(expected.id) {
            let classes = module_list(sim, slot);
            reverse_tower_lists(sim, &classes);
        }
    }
}

/// Gives each rider the `m_containedByFrame` the file has. `OpenContain::loadPostProcess`
/// records each rider again with `friend_setContainedBy`, which takes the frame of the
/// load; the port's own file, loaded to play on as it was saved, keeps the saved frame.
pub fn keep_saved_contained_frames(sim: &mut SimContext, loaded: &LoadedLogic) {
    let frame = sim.world.frame;
    for expected in &loaded.file {
        let Some(slot) = sim.world.objects.slot_by_id(expected.id) else {
            continue;
        };
        if let Some(object) = sim.world.objects.get_mut(slot) {
            if object.contained_by.is_some() && object.contained_by_frame == frame {
                object.contained_by_frame = expected.contained_by_frame;
            }
        }
    }
}

/// Saves every loaded object again and lists what differs from the file. Call once
/// all blocks are loaded.
pub fn verify_objects(sim: &mut SimContext, env: &ObjectSaveEnv<'_>, loaded: &mut LoadedLogic) {
    let file = std::mem::take(&mut loaded.file);
    for expected in &file {
        let Some(slot) = sim.world.objects.slot_by_id(expected.id) else {
            loaded.fail("object", || format!("{} is gone", expected.template));
            continue;
        };
        let classes = module_list(sim, slot);
        // The weapons the loader leaves are taken away while the object is saved.
        let mut kept = Vec::new();
        if let Some(object) = sim.world.objects.get_mut(slot) {
            for &at in &expected.kept_weapons {
                kept.push((at, object.weapon_set.weapons[at].take()));
            }
        }
        loaded.kept_weapons += kept.len();
        // `OpenContain::loadPostProcess` records each rider again with
        // `friend_setContainedBy`, which takes the frame of the load.
        let frame = sim.world.frame;
        let mut recorded_again = false;
        if let Some(object) = sim.world.objects.get_mut(slot) {
            if object.contained_by.is_some() && object.contained_by_frame == frame {
                object.contained_by_frame = expected.contained_by_frame;
                recorded_again = true;
            }
        }
        reverse_tower_lists(sim, &classes);
        let saved = save_object(sim, env, slot);
        reverse_tower_lists(sim, &classes);
        if let Some(object) = sim.world.objects.get_mut(slot) {
            if recorded_again {
                object.contained_by_frame = frame;
            }
            for (at, weapon) in kept {
                object.weapon_set.weapons[at] = weapon;
            }
        }
        let saved = match saved {
            Ok(saved) => saved,
            Err(error) => {
                loaded.fail("object", || format!("{}: {error:?}", expected.template));
                continue;
            }
        };
        let differ = |a: &[u8], b: &[u8]| {
            let at = a.iter().zip(b).position(|(a, b)| a != b);
            format!(
                "{}: {} bytes, {} again, first difference {at:?}",
                expected.template,
                a.len(),
                b.len()
            )
        };
        if saved.head != expected.head {
            loaded.fail("object head", || differ(&expected.head, &saved.head));
        }
        if saved.tail != expected.tail {
            loaded.fail("object tail", || differ(&expected.tail, &saved.tail));
        }
        for (tag, block) in &expected.modules {
            let Some(index) = classes.iter().position(|c| c.0.eq_ignore_ascii_case(tag)) else {
                continue;
            };
            let class = &classes[index].1;
            match saved.modules.get(index).map(|m| &m.data) {
                Some(Ok(data)) if data == block => {}
                Some(Ok(data)) => loaded.fail(class, || differ(block, data)),
                Some(Err(error)) => loaded.fail(class, || format!("saving: {error:?}")),
                None => loaded.fail(class, || "not saved".to_owned()),
            }
        }
    }
    loaded.file = file;
}

#[cfg(test)]
mod object_field_tests {
    //! The three fields `Object::xfer` writes that nothing in a skirmish sets: the custom
    //! indicator colour (`m_indicatorColor`), `m_singleUseCommandUsed` and
    //! `m_originalTeamName`. A save writes them from the object and a load puts them back.

    use super::*;
    use zh_common::ini::IniLoadType;
    use zh_common::math::Region3D;
    use zh_common::xfer::XferSave;

    use crate::gamelogic::game_engine::GameDataLoader;

    const INI: &str = "Object F_Unit\n  KindOf = INFANTRY\n  Body = ActiveBody B\n    MaxHealth = 100\n    InitialHealth = 100\n  End\nEnd\n";
    const YES: Bool = 1;

    fn unit() -> (SimContext, ObjectSlot) {
        let mut loader = GameDataLoader::new();
        loader.load_bytes("f.ini", INI.as_bytes(), IniLoadType::Overwrite);
        assert!(loader.report.failures.is_empty());
        let mut sim = SimContext::new();
        sim.rules = loader.rules;
        sim.init_partition(
            20.0,
            Region3D {
                lo: Coord3D::new(0.0, 0.0, 0.0),
                hi: Coord3D::new(1000.0, 1000.0, 100.0),
            },
        );
        let template = sim
            .rules
            .thing_factory
            .find_template_id("F_Unit")
            .expect("template");
        let slot = sim.spawn_object(template, TeamId(1), Coord3D::new(100.0, 100.0, 0.0), 0.0);
        (sim, slot)
    }

    fn head_of(sim: &mut SimContext, slot: ObjectSlot, teams: &TeamFactory) -> Vec<u8> {
        let drawables = BTreeMap::new();
        let env = ObjectSaveEnv {
            teams,
            named_objects: &[],
            drawable_ids: &drawables,
            difficulty_bonus: FALSE,
        };
        let saved = save_object(sim, &env, slot).expect("save");
        let mut out = XferSave::new();
        out.xfer_user(&mut saved.head.clone()).expect("head");
        out.into_bytes()
    }

    #[test]
    fn indicator_colour_single_use_and_original_team_name_round_trip() {
        let teams = TeamFactory::new();
        let (mut sim, slot) = unit();
        let plain = head_of(&mut sim, slot, &teams);
        {
            let o = sim.world.objects.get_mut(slot).expect("object");
            o.indicator_color = 0x1122_3344;
            o.single_use_command_used = YES;
            o.original_team_name = Some("Brainwashed".to_owned());
        }
        let saved = head_of(&mut sim, slot, &teams);
        assert_ne!(plain, saved);
        // The colour is a little-endian int in the bytes, and the name is a string.
        assert!(saved.windows(4).any(|w| w == 0x1122_3344_i32.to_le_bytes()));
        assert!(saved.windows(11).any(|w| w == b"Brainwashed"));

        // Load them into the same object after clearing them: version and id come first.
        {
            let o = sim.world.objects.get_mut(slot).expect("object");
            o.indicator_color = 0;
            o.single_use_command_used = FALSE;
            o.original_team_name = None;
        }
        let mut x = XferLoad::new(&saved[5..]);
        load_head(&mut sim, slot, &teams, &mut x).expect("load");
        let o = sim.world.objects.get(slot).expect("object");
        assert_eq!(o.indicator_color, 0x1122_3344);
        assert_eq!(o.single_use_command_used, YES);
        assert_eq!(o.original_team_name.as_deref(), Some("Brainwashed"));
        // And they are written back as they were read.
        assert_eq!(head_of(&mut sim, slot, &teams), saved);
    }

    #[test]
    fn a_name_equal_to_the_teams_own_is_not_kept() {
        let teams = TeamFactory::new();
        let (mut sim, slot) = unit();
        let saved = head_of(&mut sim, slot, &teams);
        load_head(&mut sim, slot, &teams, &mut XferLoad::new(&saved[5..])).expect("load");
        let o = sim.world.objects.get(slot).expect("object");
        assert_eq!(o.original_team_name, None);
        assert_eq!(o.indicator_color, 0);
        assert_eq!(o.single_use_command_used, FALSE);
    }
}

#[cfg(test)]
mod team_order_tests {
    //! The order of a team's members after a load. `Team::xfer` writes the member ids,
    //! but `Team::loadPostProcess` only checks them: each object makes the list again as
    //! it loads. `GameLogic::xfer` makes the object on the neutral player's default team,
    //! then `Object::xfer` calls `setOrRestoreTeam`, which puts it at the head of its
    //! team's list (`prependTo_TeamMemberList`). The objects load oldest first (version
    //! 11), so after a load a team's list is in object list order, newest first,
    //! whatever order it had before the save.

    use super::*;
    use zh_common::ini::IniLoadType;
    use zh_common::math::Region3D;
    use zh_common::xfer::XferSave;

    use crate::gamelogic::game_engine::GameDataLoader;

    const INI: &str = "Object F_Unit\n  KindOf = INFANTRY\n  Body = ActiveBody B\n    MaxHealth = 100\n    InitialHealth = 100\n  End\nEnd\n";

    fn world() -> SimContext {
        let mut loader = GameDataLoader::new();
        loader.load_bytes("f.ini", INI.as_bytes(), IniLoadType::Overwrite);
        assert!(loader.report.failures.is_empty());
        let mut sim = SimContext::new();
        sim.rules = loader.rules;
        sim.init_partition(
            20.0,
            Region3D {
                lo: Coord3D::new(0.0, 0.0, 0.0),
                hi: Coord3D::new(1000.0, 1000.0, 100.0),
            },
        );
        sim
    }

    fn members(sim: &SimContext, team: TeamId) -> Vec<ObjectId> {
        sim.world.team_member_list(&team).map_or_else(Vec::new, |list| {
            list.iter().filter_map(|&s| sim.world.objects.id_of(s)).collect()
        })
    }

    #[test]
    fn a_loaded_teams_members_follow_the_object_list() {
        let (one, two) = (TeamId(1), TeamId(2));
        let mut teams = TeamFactory::new();
        teams.add_bare_team_for_test("TeamOne", one);
        teams.add_bare_team_for_test("TeamTwo", two);
        let mut sim = world();
        let template = sim
            .rules
            .thing_factory
            .find_template_id("F_Unit")
            .expect("template");
        let spawn = |sim: &mut SimContext, team| {
            let slot = sim.spawn_object(template, team, Coord3D::new(100.0, 100.0, 0.0), 0.0);
            sim.world.objects.id_of(slot).expect("id")
        };
        let a = spawn(&mut sim, one);
        let b = spawn(&mut sim, two);
        let c = spawn(&mut sim, one);
        let d = spawn(&mut sim, two);
        // The oldest object joins team two last: it is at the head of that list.
        let slot_a = sim.world.objects.slot_by_id(a).expect("slot");
        sim.restore_object_team(slot_a, two);
        assert_eq!(members(&sim, two), vec![a, d, b]);
        assert_eq!(members(&sim, one), vec![c]);

        // Save the objects as `GameLogic::xfer` does (oldest first) and load them.
        let drawables = BTreeMap::new();
        let env = ObjectSaveEnv {
            teams: &teams,
            named_objects: &[],
            drawable_ids: &drawables,
            difficulty_bonus: FALSE,
        };
        let mut slots: Vec<_> = sim.world.objects.world_iter().collect();
        slots.reverse();
        let blocks: Vec<Vec<u8>> = slots
            .into_iter()
            .map(|slot| {
                let object = save_object(&mut sim, &env, slot).expect("save");
                let mut out = XferSave::new();
                object.xfer(&mut out).expect("xfer");
                out.into_bytes()
            })
            .collect();

        let mut back = world();
        let mut loaded = LoadedLogic {
            counter: back.world.next_object_id,
            ..LoadedLogic::default()
        };
        let mut contained = Vec::new();
        for data in &blocks {
            load_object(&mut back, &teams, "F_Unit", data, false, &mut loaded, &mut contained)
                .expect("load");
        }
        let listed: Vec<ObjectId> = back
            .world
            .objects
            .world_iter()
            .filter_map(|s| back.world.objects.id_of(s))
            .collect();
        assert_eq!(listed, vec![d, c, b, a]);
        // Team two is in object list order now, not in the order it was saved in.
        assert_eq!(members(&back, two), vec![d, b, a]);
        assert_eq!(members(&back, one), vec![c]);
    }
}
