//! AI players, AI states, targeting, weapons and orders.
//!
//! One test binary for these suites, so that `zh_logic` is linked once for them
//! instead of once per suite. Each suite is a module named after its former
//! top-level file; run one with
//! `cargo test -p zh_logic --test ai <suite>::`.
//! The shared helpers are declared here once and each suite `use`s them.

#[allow(dead_code)]
#[path = "../game_start_support/mod.rs"]
mod game_start_support;
#[allow(dead_code)]
#[path = "../support/resident_ai.rs"]
mod resident_ai;

mod aircraft_attack_destination;
mod attack_sim;
mod command_button_order;
mod dozer_build_sim;
mod firing_tracker_live_next_shot;
mod golden_ai_new_map;
mod golden_ai_player_ops;
mod golden_ai_player_teams;
mod golden_ai_priority;
mod golden_pkt145_turret_ai;
mod golden_pkt423_ai_group;
mod golden_s12_targeting;
mod golden_s13_weapon_firing;
mod golden_s14_attack_states;
mod golden_s15_supply_gather;
mod golden_s16_dozer_worker;
mod golden_s16_dozer_worker_frames;
mod golden_s17_flight_deck;
mod golden_s17_jet_ai;
mod golden_s17_missile_ai;
mod golden_s17_neutron_missile;
mod golden_s18_deliver_payload;
mod golden_s18_deploy_style;
mod golden_s19_action_manager;
mod group_special_power_sim;
mod hijack_guard_sim;
mod line_build_sim;
mod orders_construct;
mod select_object;
mod sell_list;
mod worker_construct_leaves_supply_truck;
