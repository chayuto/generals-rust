//! Pathfinding, terrain, locomotors and movement.
//!
//! One test binary for these suites, so that `zh_logic` is linked once for them
//! instead of once per suite. Each suite is a module named after its former
//! top-level file; run one with
//! `cargo test -p zh_logic --test pathfind <suite>::`.
//! The shared helpers are declared here once and each suite `use`s them.

#[allow(dead_code)]
#[path = "../game_start_support/mod.rs"]
mod game_start_support;
#[allow(dead_code)]
#[path = "../pathfind_scene/mod.rs"]
mod pathfind_scene;

mod defect_keeps_locomotor_goal;
mod golden_pkt143_locomotor;
mod golden_pkt413_pathfind_cell;
mod golden_pkt418_zone_manager;
mod golden_s10_movement_states;
mod golden_s11_container_states;
mod golden_s11_waypoint_states;
mod golden_s1_terrain;
mod golden_s2_pathfind_map;
mod golden_s3_path;
mod golden_s4_reservations;
mod golden_s5_search;
mod golden_s6_attack_path;
mod golden_s6_other_searches;
mod golden_s7_locomotor_movement;
mod golden_s8_ai_orders;
mod golden_s9_path_follow;
mod golden_terrain_los;
mod locomotor_choice_sim;
mod move_order_retail;
mod path_follow_sim;
mod path_search_orders_sim;
mod pathfind_reservations_sim;
mod wander_steering_update;
