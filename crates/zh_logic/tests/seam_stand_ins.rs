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
