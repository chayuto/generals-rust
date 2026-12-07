//! The script engine, its conditions and actions, and the EVA announcer.
//!
//! One test binary for these suites, so that `zh_logic` is linked once for them
//! instead of once per suite. Each suite is a module named after its former
//! top-level file; run one with
//! `cargo test -p zh_logic --test scripts <suite>::`.
//! The shared helpers are declared here once and each suite `use`s them.

#[allow(dead_code)]
#[path = "../game_start_support/mod.rs"]
mod game_start_support;
#[allow(dead_code)]
#[path = "../script_host/mod.rs"]
mod script_host;

mod beacon_self_destruct_sim;
mod eva_announcer_sim;
mod eva_feedback_sim;
mod generic_scripts_count_changes;
mod golden_pkt434_scripts;
mod golden_script_areas;
mod golden_script_conditions;
mod golden_script_create;
mod golden_script_engine;
mod golden_script_kill;
mod golden_script_named_orders;
mod golden_script_orders;
mod golden_script_power_tech;
mod golden_script_reinforce;
mod golden_script_relations;
mod golden_script_science;
mod golden_script_shroud;
mod golden_script_sighted;
mod golden_script_team_move;
mod golden_script_team_transfer;
mod golden_script_world;
mod golden_spawn_upgrades;
mod golden_victory_conditions;
mod script_custom_color;
mod script_event_delivery;
mod script_unit_health_sim;
