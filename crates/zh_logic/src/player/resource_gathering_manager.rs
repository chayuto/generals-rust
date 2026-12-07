//! `PKT-407`: the queries of `ResourceGatheringManager`
//! (`Common/RTS/ResourceGatheringManager.cpp`). The two lists are
//! `Player::supply_warehouses` and `supply_centers`; `Player` saves them and adds
//! to and removes from them. Packet doc:
//! `packets/phase6/PKT-407_ResourceGatheringManager.md`. Golden test:
//! `tests/ai/golden_s15_supply_gather.rs`.

use crate::arena::ObjectSlot;
use crate::player::action_manager::can_transfer_supplies_at;
use crate::sim::SimApi;
use crate::spatial::partition_query::DistanceCalculationType;
use zh_common::math::Coord3D;
use zh_common::types::{Bool, Int, ObjectId, Real, FALSE, TRUE};

/// What the queries ask the `SupplyTruckAIInterface` of the asking unit. The
/// caller reads it, as its AI module may be borrowed while this runs.
#[derive(Debug, Clone, Copy)]
pub struct Gatherer {
    pub unit: ObjectSlot,
    pub number_boxes: Int,
    pub preferred_dock: ObjectId,
    /// `getWarehouseScanDistance`.
    pub scan_distance: Real,
}

/// `computeRelativeCost`: the squared distance, or `None` for no use.
fn cost(sim: &mut dyn SimApi, who: &Gatherer, dest: ObjectSlot) -> Option<Real> {
    if !can_transfer_supplies_at(sim, who.unit, who.number_boxes, dest) {
        return None;
    }
    let me = sim.object(who.unit)?.id;
    let mut clear = FALSE;
    sim.with_dock(dest, &mut |dock, _, _| clear = dock.is_clear_to_approach(me));
    if clear == FALSE {
        return None;
    }
    Some(sim.partition_distance_squared(
        who.unit,
        Some(dest),
        &Coord3D::default(),
        DistanceCalculationType::FromCenter3d,
    ))
}

/// The player's choice of dock, if it is one of this kind and usable.
fn preferred(sim: &mut dyn SimApi, who: &Gatherer, module: &str) -> Option<ObjectId> {
    let dock = sim.find_object(who.preferred_dock)?;
    if sim.object_has_template_module(dock, module) == FALSE {
        return None;
    }
    cost(sim, who, dock).map(|_| who.preferred_dock)
}

fn best(
    sim: &mut dyn SimApi,
    who: &Gatherer,
    warehouses: Bool,
    max_distance_squared: Real,
) -> Option<ObjectId> {
    let team = sim.object(who.unit)?.team_id;
    let mut best = None;
    let mut best_cost = Real::MAX;
    for id in sim.live_supply_docks(team, warehouses) {
        let Some(slot) = sim.find_object(id) else {
            continue;
        };
        let Some(cost) = cost(sim, who, slot) else {
            continue;
        };
        if cost < best_cost && (warehouses == FALSE || cost < max_distance_squared) {
            best = Some(id);
            best_cost = cost;
        }
    }
    best
}

/// `findBestSupplyWarehouse`. A usable preferred dock ends it before the list is
/// looked at (and pruned).
pub fn find_best_supply_warehouse(sim: &mut dyn SimApi, who: &Gatherer) -> Option<ObjectId> {
    if let Some(id) = preferred(sim, who, "SupplyWarehouseDockUpdate") {
        return Some(id);
    }
    best(sim, who, TRUE, who.scan_distance * who.scan_distance)
}

/// `findBestSupplyCenter`.
pub fn find_best_supply_center(sim: &mut dyn SimApi, who: &Gatherer) -> Option<ObjectId> {
    if let Some(id) = preferred(sim, who, "SupplyCenterDockUpdate") {
        return Some(id);
    }
    best(sim, who, FALSE, 0.0)
}
