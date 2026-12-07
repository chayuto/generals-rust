//! Behavior module packets (contains, docks, exits, production, physics, ...).
//!
//! One test binary for these suites, so that `zh_logic` is linked once for them
//! instead of once per suite. Each suite is a module named after its former
//! top-level file; run one with
//! `cargo test -p zh_logic --test modules_pkt <suite>::`.
//! The shared helpers are declared here once and each suite `use`s them.

#[allow(dead_code)]
#[path = "../support/resident_ai.rs"]
mod resident_ai;

mod golden_pkt264_cave;
mod golden_pkt272_279_minefield;
mod golden_pkt286_parking_place;
mod golden_pkt296_365_spawn_slaved;
mod golden_pkt300_tunnel;
mod golden_pkt315_379_357_367_exits;
mod golden_pkt320_381_378_363_docks;
mod golden_pkt330_327_fire;
mod golden_pkt334_267_382_346_misc;
mod golden_pkt336_370_306_304_leaves;
mod golden_pkt341_350_309_support;
mod golden_pkt348_physics;
mod golden_pkt354_production;
mod golden_pkt358_351_radar_power;
mod golden_pkt362_railroad;
mod golden_pkt368_314_ability;
mod golden_pkt374_373_stealth;
mod golden_pkt383_377_305_topple;
