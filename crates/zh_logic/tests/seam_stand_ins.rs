//! Guards that a real game answers from the engine, not from a constant
//! `AiSeams` stand-in, and that refused re-entrant dispatches are counted.
//!
//! The counters come from `SimContext::new` (`CountedNoAiSeams` and
//! `SimWorld::refused_dispatches`); `zh-sim` prints them at the end of a run.

use zh_common::math::{Coord3D, Region3D};
use zh_logic::ai::seams::{map_extent, seam_call_counts};
use zh_logic::sim::SimContext;
use zh_logic::terrain::TerrainLogic;

fn calls(sim: &SimContext, method: &str) -> u64 {
    seam_call_counts(&sim.ai_seams)
        .into_iter()
        .find(|(name, _)| *name == method)
        .map_or(0, |(_, n)| n)
}

fn region(hi_x: f32, hi_y: f32, hi_z: f32) -> Region3D {
    Region3D {
        lo: Coord3D::new(0.0, 0.0, 0.0),
        hi: Coord3D::new(hi_x, hi_y, hi_z),
    }
}

/// `TerrainLogic::getExtent` / `getMaximumPathfindExtent` come from the map's
/// boundaries, not from the partition's extent passed through the seam.
#[test]
fn map_extent_reads_the_terrain_logic() {
    let mut sim = SimContext::new();
    let mut map = TerrainLogic::new();
    map.set_synthetic_bounds(10, 12, 50.0);
    sim.terrain = Box::new(map);
    // A partition larger than the boundary: the seam's default would answer this.
    sim.init_partition(10.0, region(1000.0, 1000.0, 50.0));

    let expect = region(100.0, 120.0, 50.0);
    for maximum in [false, true] {
        let got = map_extent(&sim, maximum);
        assert_eq!(
            (got.lo, got.hi),
            (expect.lo, expect.hi),
            "maximum_pathfind={maximum}"
        );
    }
    assert_eq!(calls(&sim, "map_extent"), 0);
}

/// Without a terrain logic (a harness world) the seam still answers.
#[test]
fn map_extent_without_terrain_logic_asks_the_seam() {
    let mut sim = SimContext::new();
    sim.init_partition(10.0, region(300.0, 200.0, 0.0));
    let got = map_extent(&sim, true);
    assert_eq!(got.hi.x, 300.0);
    assert_eq!(calls(&sim, "map_extent"), 1);
}

use zh_common::types::{NameKeyType, TeamId};
use zh_logic::arena::{FacetMask, ModuleDataId};
use zh_logic::modules::BehaviorModule;
use zh_logic::scheduler::SleepyUpdatePhase;
use zh_logic::sim::{prelude::*, reentry_is_accounted};

struct Named(NameKeyType);

impl BehaviorModule for Named {
    fn module_name_key(&self) -> NameKeyType {
        self.0
    }

    fn xfer(
        &mut self,
        _xfer: &mut dyn zh_common::xfer::Xfer,
        _sim: &dyn zh_logic::sim::SimView,
    ) -> Result<(), zh_common::xfer::XferError> {
        Ok(())
    }
}

/// A module that, while executing, makes the sim call the hook `extendRadar` on its
/// own object: the refusal is counted under the hook with both module names.
fn refusals_while_executing(name: &str) -> Vec<((String, String, String), u64)> {
    let mut sim = SimContext::new();
    let key = sim.rules.name_keys.name_to_key(name);
    let tag = sim.rules.name_keys.name_to_key("ModuleTag_01");
    let owner = <SimContext as LifecycleApi>::spawn_object(
        &mut sim,
        Default::default(),
        TeamId(1),
        Coord3D::default(),
        0.0,
    );
    let slot = sim.world.attach_module(
        owner,
        tag,
        ModuleDataId::INVALID,
        FacetMask::UPDATE,
        SleepyUpdatePhase::Normal,
        Box::new(Named(key)),
    );
    sim.dispatch_module(slot, |_, api, ctx| api.extend_radar_update(ctx.owner_slot))
        .expect("the module runs");
    sim.world.refused_dispatches.into_iter().collect()
}

#[test]
fn a_refused_reentrant_hook_is_counted_and_classified() {
    let radar = refusals_while_executing("RadarUpdate");
    let key = (
        "extendRadar".to_owned(),
        "RadarUpdate".to_owned(),
        "RadarUpdate".to_owned(),
    );
    assert_eq!(radar, vec![(key, 1)]);
    // The reference's `extendRadar` would have run on the radar: a possible miss.
    assert!(!reentry_is_accounted("extendRadar", "RadarUpdate"));

    let upgrade = refusals_while_executing("RadarUpgrade");
    assert_eq!(upgrade.len(), 1);
    // `RadarUpgrade` asks only the `RadarUpdate`: refusing the upgrade itself is exact.
    assert!(reentry_is_accounted("extendRadar", "RadarUpgrade"));
}

#[test]
fn on_capture_refusals_follow_the_reference_overrides() {
    // OpenContain.h:104 is an empty override; ParachuteContain keeps it.
    assert!(reentry_is_accounted("onCapture", "OpenContain"));
    assert!(reentry_is_accounted("onCapture", "ParachuteContain"));
    // TransportContain.h:81 overrides it to empty itself: a refusal can miss that.
    assert!(!reentry_is_accounted("onCapture", "TransportContain"));
    // The other overrides in GameLogic/Module/*.h.
    for module in [
        "BattlePlanUpdate",
        "TunnelContain",
        "HelixContain",
        "RiderChangeContain",
        "SpyVisionUpdate",
        "CostModifierUpgrade",
        "PropagandaTowerBehavior",
        "OverchargeBehavior",
        "OverlordContain",
        "RadarUpgrade",
        "PowerPlantUpgrade",
    ] {
        assert!(!reentry_is_accounted("onCapture", module), "{module}");
    }
    // TechBuildingBehavior's wake-up comes from its own `onDie`; bodies have no override.
    assert!(reentry_is_accounted("onCapture", "TechBuildingBehavior"));
    assert!(reentry_is_accounted("onCapture", "ActiveBody"));
    assert!(reentry_is_accounted("onCapture", "AutoHealBehavior"));
}
