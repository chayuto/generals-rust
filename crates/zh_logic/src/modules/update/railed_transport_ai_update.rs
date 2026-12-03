//! `PKT-360`: `RailedTransportAIUpdate`, the AI of a train that runs between the
//! waypoint paths `<prefix>StartNN` and `<prefix>EndNN` and opens its dock at the
//! end of each run. Reference: `RailedTransportAIUpdate.cpp`
//! (`vendor/GeneralsX/GeneralsMD/Code/GameEngine/Source/GameLogic/Object/Update/AIUpdate/`).
//! Packet: `packets/phase5/PKT-360_RailedTransportAIUpdate.md`. Tests: this module.

use std::any::Any;
use std::sync::Arc;

use crate::arena::ModuleContext;
use crate::modules::module::{BehaviorModule, CommandSourceType, ModuleData};
use crate::modules::module_data::module_data;
use crate::modules::module_data::parse::ascii;
use crate::modules::update::ai_update::{
    self, AiCommandParms, AiCommandType, AiUpdate, AiUpdateModuleData, DerivedAi,
};
use crate::sim::SimApi;
use zh_common::math::Coord3D;
use zh_common::types::{Bool, Int, UnsignedInt, UpdateSleepTime, XferVersion, FALSE, TRUE};
use zh_common::xfer::{Xfer, XferError};

module_data! {
    /// `RailedTransportAIUpdateModuleData`.
    RailedTransportAIUpdateModuleData = "RailedTransportAIUpdate";
    part ai: AiUpdateModuleData = AiUpdateModuleData::new;
    "PathPrefixName" => path_prefix_name: String = String::new(), ascii;
}

/// `MAX_WAYPOINT_PATHS`.
pub const MAX_WAYPOINT_PATHS: usize = 32;
/// `INVALID_PATH`.
pub const INVALID_PATH: Int = -1;

/// The members `RailedTransportAIUpdate` adds.
#[derive(Debug, Clone)]
pub struct RailedTransportAi {
    pub data: Arc<RailedTransportAIUpdateModuleData>,
    /// `m_inTransit`.
    pub in_transit: Bool,
    /// `m_path`: the start and end waypoint ids of each path.
    pub path: [(UnsignedInt, UnsignedInt); MAX_WAYPOINT_PATHS],
    /// `m_numPaths`.
    pub num_paths: Int,
    /// `m_currentPath`.
    pub current_path: Int,
    /// `m_waypointDataLoaded`.
    pub waypoint_data_loaded: Bool,
}

impl RailedTransportAi {
    pub fn new(data: Arc<RailedTransportAIUpdateModuleData>) -> Self {
        Self {
            data,
            in_transit: FALSE,
            path: [(0, 0); MAX_WAYPOINT_PATHS],
            num_paths: 0,
            current_path: INVALID_PATH,
            waypoint_data_loaded: FALSE,
        }
    }

    /// What `RailedTransportAIUpdate::xfer` writes after the base.
    pub fn xfer(&mut self, xfer: &mut dyn Xfer) -> Result<(), XferError> {
        xfer.xfer_bool(&mut self.in_transit)?;
        xfer.xfer_int(&mut self.num_paths)?;
        // The reference throws past the limit.
        let count = usize::try_from(self.num_paths).map_err(|_| XferError::InvalidData)?;
        if count > MAX_WAYPOINT_PATHS {
            return Err(XferError::InvalidData);
        }
        for path in &mut self.path[..count] {
            xfer.xfer_unsigned_int(&mut path.0)?;
            xfer.xfer_unsigned_int(&mut path.1)?;
        }
        xfer.xfer_int(&mut self.current_path)?;
        xfer.xfer_bool(&mut self.waypoint_data_loaded)
    }

    /// The derived class's version byte.
    pub fn xfer_version(xfer: &mut dyn Xfer) -> Result<(), XferError> {
        let mut version: XferVersion = 1;
        xfer.xfer_version(&mut version, 1)
    }
}

fn members(sim: &mut dyn SimApi, ctx: ModuleContext) -> &mut RailedTransportAi {
    match &mut ai_update::ai(sim, ctx).derived {
        DerivedAi::RailedTransport(rail) => rail,
        _ => panic!("a module without the railed transport members"),
    }
}

/// `aiFollowWaypointPath(waypoint, CMD_FROM_AI)`: the order goes through the
/// module's own `aiDoCommand`.
fn follow_waypoint_path(sim: &mut dyn SimApi, ctx: ModuleContext, id: UnsignedInt) {
    let Some(name) = sim
        .terrain()
        .terrain_logic()
        .and_then(|t| t.waypoint_by_id(id))
        .map(|w| w.name.clone())
    else {
        return;
    };
    let mut parms =
        AiCommandParms::new(AiCommandType::FollowWaypointPath, CommandSourceType::FromAi);
    parms.waypoint = Some((id, name));
    ai_update::execute_command(sim, ctx, &parms);
}

/// The location of a waypoint by its id.
fn waypoint_location(sim: &mut dyn SimApi, id: UnsignedInt) -> Option<Coord3D> {
    sim.terrain()
        .terrain_logic()
        .and_then(|t| t.waypoint_by_id(id))
        .map(|w| w.location)
}

/// `Coord3D::length` of `to - from`.
fn distance(from: &Coord3D, to: &Coord3D) -> f32 {
    Coord3D {
        x: to.x - from.x,
        y: to.y - from.y,
        z: to.z - from.z,
    }
    .length()
}

/// `RailedTransportAIUpdate::loadWaypointData`.
fn load_waypoint_data(sim: &mut dyn SimApi, ctx: ModuleContext) {
    let prefix = members(sim, ctx).data.path_prefix_name.clone();
    let mut found = Vec::new();
    if let Some(terrain) = sim.terrain().terrain_logic() {
        for i in 0..MAX_WAYPOINT_PATHS {
            let start = terrain.waypoint_by_name(&format!("{prefix}Start{:02}", i + 1));
            let end = terrain.waypoint_by_name(&format!("{prefix}End{:02}", i + 1));
            if let (Some(start), Some(end)) = (start, end) {
                found.push((i, start.id, end.id));
            }
        }
    }
    let own = members(sim, ctx);
    for (i, start, end) in found {
        own.path[i] = (start, end);
        own.num_paths += 1;
    }
    own.waypoint_data_loaded = TRUE;
}

/// `RailedTransportAIUpdate::setInTransit`: the dock is open when not in transit.
fn set_in_transit(sim: &mut dyn SimApi, ctx: ModuleContext, in_transit: Bool) {
    sim.set_dock_open(ctx.owner_slot, Bool::from(in_transit == FALSE));
    members(sim, ctx).in_transit = in_transit;
}

/// `RailedTransportAIUpdate::pickAndMoveToInitialLocation`.
fn pick_and_move_to_initial_location(sim: &mut dyn SimApi, ctx: ModuleContext) {
    let Some(our_pos) = sim.object(ctx.owner_slot).map(|o| *o.thing.get_position()) else {
        return;
    };
    let (count, paths) = {
        let own = members(sim, ctx);
        (own.num_paths, own.path)
    };
    // The path whose end is closest to where we stand.
    let mut closest: Option<(Int, UnsignedInt)> = None;
    let mut closest_dist: f32 = 99999999.9;
    for (i, path) in paths
        .iter()
        .enumerate()
        .take(usize::try_from(count).unwrap_or(0))
    {
        if let Some(location) = waypoint_location(sim, path.1) {
            let dist = distance(&our_pos, &location);
            if dist < closest_dist {
                closest_dist = dist;
                closest = Some((i as Int, path.1));
            }
        }
    }
    // `DEBUG_ASSERTCRASH` in the reference when none is found.
    if let Some((_, end)) = closest {
        follow_waypoint_path(sim, ctx, end);
    }
    members(sim, ctx).current_path = closest.map_or(INVALID_PATH, |(i, _)| i);
    set_in_transit(sim, ctx, TRUE);
}

/// `RailedTransportAIUpdate::update`.
pub fn update(sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
    if members(sim, ctx).waypoint_data_loaded == FALSE {
        load_waypoint_data(sim, ctx);
    }

    let _ = ai_update::update(sim, ctx);

    // Railed transports move ultra accurate like.
    if let Some(locomotor) = ai_update::ai(sim, ctx).cur_locomotor_mut() {
        locomotor.set_ultra_accurate(TRUE);
    }

    // With no path chosen yet, go to the end of the closest one so that things can
    // be loaded.
    let (current, num_paths) = {
        let own = members(sim, ctx);
        (own.current_path, own.num_paths)
    };
    if current == INVALID_PATH && num_paths > 0 {
        pick_and_move_to_initial_location(sim, ctx);
    }

    let (in_transit, current) = {
        let own = members(sim, ctx);
        (own.in_transit, own.current_path)
    };
    if in_transit != FALSE {
        let end = usize::try_from(current)
            .ok()
            .and_then(|i| members(sim, ctx).path.get(i).map(|p| p.1));
        match end.and_then(|id| waypoint_location(sim, id)) {
            Some(target) => {
                let pos = sim
                    .object(ctx.owner_slot)
                    .map(|o| *o.thing.get_position())
                    .unwrap_or_default();
                // Close enough, or the run has ended without arriving.
                if distance(&pos, &target) <= 5.0 || ai_update::ai(sim, ctx).is_idle() != FALSE {
                    set_in_transit(sim, ctx, FALSE);
                }
            }
            None => set_in_transit(sim, ctx, FALSE),
        }
    }
    UpdateSleepTime::NONE
}

/// `RailedTransportAIUpdate::aiDoCommand`.
pub fn do_command(sim: &mut dyn SimApi, ctx: ModuleContext, parms: &AiCommandParms) {
    if !ai_update::is_allowed_to_respond(sim, ctx, parms) {
        return;
    }
    // Players may only start a run or unload.
    if parms.source == CommandSourceType::FromPlayer
        && parms.cmd != AiCommandType::ExecuteRailedTransport
        && parms.cmd != AiCommandType::Evacuate
    {
        return;
    }
    ai_update::base_command(sim, ctx, parms);
}

/// Whether the object's railed dock is busy; `None` without one. The reference
/// walks the object's modules for the interface.
fn dock_busy(sim: &mut dyn SimApi, ctx: ModuleContext) -> Option<Bool> {
    let mut busy = None;
    sim.with_dock(ctx.owner_slot, &mut |dock, _, _| {
        busy = dock.railed_is_loading_or_unloading();
    });
    busy
}

/// `RailedTransportAIUpdate::privateExecuteRailedTransport`.
pub fn execute_railed_transport(sim: &mut dyn SimApi, ctx: ModuleContext) {
    // Nothing starts while anything is loading or unloading.
    if dock_busy(sim, ctx) != Some(FALSE) {
        return;
    }
    let start = {
        let own = members(sim, ctx);
        own.current_path += 1;
        if own.current_path >= own.num_paths {
            own.current_path = 0;
        }
        usize::try_from(own.current_path)
            .ok()
            .and_then(|i| own.path.get(i).map(|p| p.0))
    };
    if let Some(start) = start {
        follow_waypoint_path(sim, ctx, start);
    }
    set_in_transit(sim, ctx, TRUE);
}

/// `RailedTransportAIUpdate::privateEvacuate`.
pub fn evacuate(sim: &mut dyn SimApi, ctx: ModuleContext) {
    let Some(busy) = dock_busy(sim, ctx) else {
        return;
    };
    // No unloading in transit, or while anything is loading or unloading.
    if members(sim, ctx).in_transit != FALSE || busy != FALSE {
        return;
    }
    sim.with_dock(ctx.owner_slot, &mut |dock, sim, dock_ctx| {
        dock.railed_unload_all(sim, dock_ctx);
    });
}

pub fn create_railed_transport_ai_update(
    data: &dyn ModuleData,
    _ctx: ModuleContext,
) -> Box<dyn BehaviorModule> {
    let data: &dyn Any = data.as_any();
    let typed = data
        .downcast_ref::<RailedTransportAIUpdateModuleData>()
        .expect("RailedTransportAIUpdate data type mismatch");
    let mut ai = AiUpdate::new(Arc::new(typed.ai.clone()));
    ai.derived =
        DerivedAi::RailedTransport(Box::new(RailedTransportAi::new(Arc::new(typed.clone()))));
    Box::new(ai)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::module_data::DataOnly;
    use zh_common::types::NameKeyType;
    use zh_common::xfer::{XferLoad, XferSave};

    fn data() -> Arc<RailedTransportAIUpdateModuleData> {
        Arc::new(RailedTransportAIUpdateModuleData::new(
            NameKeyType(0),
            NameKeyType(0),
        ))
    }

    #[test]
    fn a_new_module_has_no_paths_and_is_not_in_transit() {
        let ai = RailedTransportAi::new(data());
        assert_eq!(ai.num_paths, 0);
        assert_eq!(ai.current_path, INVALID_PATH);
        assert_eq!(ai.in_transit, FALSE);
        assert_eq!(ai.waypoint_data_loaded, FALSE);
        assert!(ai.data.path_prefix_name.is_empty());
    }

    #[test]
    fn xfer_writes_the_paths_in_use_and_loads_them_back() {
        let mut ai = RailedTransportAi::new(data());
        ai.in_transit = TRUE;
        ai.num_paths = 2;
        ai.path[0] = (11, 12);
        ai.path[1] = (21, 22);
        ai.path[2] = (31, 32);
        ai.current_path = 1;
        ai.waypoint_data_loaded = TRUE;

        let mut save = XferSave::new();
        ai.xfer(&mut save).unwrap();
        // bool, int, four ids, int, bool.
        assert_eq!(save.as_bytes().len(), 1 + 4 + 4 * 4 + 4 + 1);
        let mut load = XferLoad::new(save.as_bytes());
        let mut back = RailedTransportAi::new(data());
        back.xfer(&mut load).unwrap();
        assert_eq!(back.in_transit, TRUE);
        assert_eq!(back.num_paths, 2);
        assert_eq!(&back.path[..2], &[(11, 12), (21, 22)]);
        assert_eq!(back.path[2], (0, 0));
        assert_eq!(back.current_path, 1);
        assert_eq!(back.waypoint_data_loaded, TRUE);
    }

    #[test]
    fn a_saved_path_count_beyond_the_limit_is_refused() {
        let mut ai = RailedTransportAi::new(data());
        ai.num_paths = MAX_WAYPOINT_PATHS as Int + 1;
        let mut save = XferSave::new();
        let _ = save.xfer_bool(&mut ai.in_transit);
        let _ = save.xfer_int(&mut ai.num_paths);
        let mut load = XferLoad::new(save.as_bytes());
        assert!(RailedTransportAi::new(data()).xfer(&mut load).is_err());
    }
}
