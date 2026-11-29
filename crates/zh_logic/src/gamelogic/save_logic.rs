//! `CHUNK_GameLogic` (`GameLogic::xfer`, packet `PKT-440`; golden test
//! `crates/zh_logic/tests/golden_save_game.rs`).
//!
//! The block holds a header (version, frame, object table of contents and object
//! count), each object behind its table id, and a tail. The objects are written by
//! `save_object`; some module blocks still differ from the reference's.
//!
//! A retail transfer build writes version 10 with the objects in list order, any
//! other build version 11 with the last object first.

use zh_common::types::{Bool, Int, UnsignedInt, UnsignedShort, XferVersion, TRUE};
use zh_common::xfer::game_state::CampaignState;
use zh_common::xfer::{Snapshot, Xfer, XferError};

use crate::gamelogic::save_object::{save_object, ObjectSaveEnv};
use crate::sim::{SimApi, SimContext};

/// `GameLogic::xfer`'s `currentVersion`.
const VERSION: XferVersion = if cfg!(feature = "retail-xfer-save") {
    10
} else {
    11
};

/// `GameLogic::reset`'s rank level limit. Only scripts change it, and the port does
/// not run those actions.
const RANK_LEVEL_LIMIT: Int = 1000;

/// `m_rankPointsToAddAtGameStart`, which only a campaign sets.
const RANK_POINTS_AT_START: Int = 0;

/// The template names of the objects, in the order of the logic's object list.
fn object_names(sim: &SimContext) -> Result<Vec<String>, XferError> {
    sim.world
        .objects
        .world_iter()
        .map(|slot| {
            sim.object_template_id(slot)
                .and_then(|id| {
                    sim.rules
                        .thing_factory
                        .find_by_template_id_final(id.0 as u16)
                })
                .map(|t| t.get_name().to_owned())
                .ok_or(XferError::InvalidData)
        })
        .collect()
}

/// The names in the order the list first has them: the table of contents, whose
/// ids count from 1.
fn contents_of(names: &[String]) -> Vec<&String> {
    let mut contents: Vec<&String> = Vec::new();
    for name in names {
        if !contents.contains(&name) {
            contents.push(name);
        }
    }
    contents
}

/// Saves what comes before the first object.
pub fn save_logic_header(sim: &SimContext, xfer: &mut dyn Xfer) -> Result<(), XferError> {
    let mut version = VERSION;
    xfer.xfer_version(&mut version, VERSION)?;
    let mut frame: UnsignedInt = sim.world.frame;
    xfer.xfer_unsigned_int(&mut frame)?;

    // `xferObjectTOC`.
    let names = object_names(sim)?;
    let contents = contents_of(&names);
    let mut version: XferVersion = 1;
    xfer.xfer_version(&mut version, 1)?;
    let mut count = contents.len() as UnsignedInt;
    xfer.xfer_unsigned_int(&mut count)?;
    for (index, name) in contents.into_iter().enumerate() {
        let mut name = name.clone();
        xfer.xfer_ascii_string(&mut name)?;
        let mut id = (index + 1) as UnsignedShort;
        xfer.xfer_unsigned_short(&mut id)?;
    }

    let mut objects = names.len() as UnsignedInt;
    xfer.xfer_unsigned_int(&mut objects)
}

/// Saves what follows the last object.
pub fn save_logic_tail(
    sim: &mut SimContext,
    campaign: &CampaignState,
    xfer: &mut dyn Xfer,
) -> Result<(), XferError> {
    campaign.clone().xfer(xfer)?;
    sim.world.cave_system.xfer(xfer)?;
    let mut scoring = sim.world.scoring_enabled;
    xfer.xfer_bool(&mut scoring)?;

    let triggers = sim
        .terrain
        .terrain_logic()
        .ok_or(XferError::InvalidData)?
        .triggers()
        .triggers();
    let mut count = triggers.len() as UnsignedInt;
    xfer.xfer_unsigned_int(&mut count)?;
    for trigger in triggers {
        let mut id = trigger.trigger_id;
        xfer.xfer_int(&mut id)?;
        trigger.clone().xfer(xfer)?;
    }

    let mut limit = RANK_LEVEL_LIMIT;
    xfer.xfer_int(&mut limit)?;
    // `BuildAssistant::xferTheSellList`.
    let mut sold = sim.world.sell_list.len() as Int;
    xfer.xfer_int(&mut sold)?;
    for info in &sim.world.sell_list {
        let (mut id, mut frame) = (info.id, info.sell_frame);
        xfer.xfer_object_id(&mut id)?;
        xfer.xfer_unsigned_int(&mut frame)?;
    }

    // The reference keeps both override maps in hash maps, whose order for more than
    // one entry is not ported, and the names of control bar overrides are not either.
    if sim.world.buildable_overrides.len() > 1 || !sim.world.control_bar_overrides.is_empty() {
        return Err(XferError::InvalidData);
    }
    for (name, status) in &sim.world.buildable_overrides {
        let mut name = name.clone();
        xfer.xfer_ascii_string(&mut name)?;
        xfer.xfer_user(&mut (*status as Int).to_le_bytes())?;
    }
    xfer.xfer_ascii_string(&mut String::new())?;

    // The two markers only script actions change, which the port does not run.
    let mut behind_markers: Bool = TRUE;
    xfer.xfer_bool(&mut behind_markers)?;
    let mut draw_icons = sim.world.draw_icon_ui;
    xfer.xfer_bool(&mut draw_icons)?;
    let mut dynamic_lod: Bool = TRUE;
    xfer.xfer_bool(&mut dynamic_lod)?;
    let mut hulk = sim.world.hulk_max_lifetime_override;
    xfer.xfer_int(&mut hulk)?;
    // No control bar override: only the end of the list.
    xfer.xfer_ascii_string(&mut String::new())?;

    let mut points = RANK_POINTS_AT_START;
    xfer.xfer_int(&mut points)?;
    let mut restriction = sim.world.superweapon_restriction;
    xfer.xfer_unsigned_short(&mut restriction)
}

/// `GameLogic::xfer`, saving: the header, the objects and the tail.
pub fn save_logic(
    sim: &mut SimContext,
    env: &ObjectSaveEnv<'_>,
    campaign: &CampaignState,
    xfer: &mut dyn Xfer,
) -> Result<(), XferError> {
    save_logic_header(sim, xfer)?;
    let names = object_names(sim)?;
    let contents = contents_of(&names);
    let ids = names
        .iter()
        .map(|name| contents.iter().position(|&n| n == name).unwrap_or(0) + 1);
    let mut objects: Vec<_> = sim.world.objects.world_iter().zip(ids).collect();
    if !cfg!(feature = "retail-xfer-save") {
        objects.reverse();
    }
    for (slot, id) in objects {
        let object = save_object(sim, env, slot)?;
        let mut id = id as UnsignedShort;
        xfer.xfer_unsigned_short(&mut id)?;
        xfer.begin_block()?;
        object.xfer(xfer)?;
        xfer.end_block()?;
    }
    save_logic_tail(sim, campaign, xfer)
}
