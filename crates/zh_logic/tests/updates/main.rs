//! Update and behavior modules in a small world, and behavior scenarios.
//!
//! One test binary for these suites, so that `zh_logic` is linked once for them
//! instead of once per suite. Each suite is a module named after its former
//! top-level file; run one with
//! `cargo test -p zh_logic --test updates <suite>::`.
//! The shared helpers are declared here once and each suite `use`s them.

#[allow(dead_code)]
#[path = "../support/resident_ai.rs"]
mod resident_ai;
#[allow(dead_code)]
#[path = "../l9_world/mod.rs"]
mod l9_world;

mod academy_records_sim;
mod assault_transport_sim;
mod bridge_attack_points_sim;
mod chinook_airfield_heal_sim;
mod chinook_drop_sim;
mod create_object_die_transfer;
mod garrison_fire_sim;
mod garrison_points_retail;
mod golden_bone_fx_update;
mod golden_bridge_behavior;
mod golden_checkpoint_update;
mod golden_cleanup_hazard_update;
mod golden_countermeasures_behavior;
mod golden_demo_trap_update;
mod golden_emp_update;
mod golden_enemy_near_update;
mod golden_fire_ocl_after_weapon_cooldown_update;
mod golden_hijacker_update;
mod golden_joins2_modules;
mod golden_joins_modules;
mod golden_overlord_contain;
mod golden_particle_uplink_cannon_update;
mod golden_pilot_find_vehicle_update;
mod golden_rebuild_hole_behavior;
mod golden_rider_change_contain;
mod golden_spectre_gunship_update;
mod golden_sticky_bomb_update;
mod golden_structure_collapse_update;
mod kill_garrisoned_estimate;
mod object_name_transfer_sim;
mod open_contain_drawable_conditions;
mod portable_rider_disabled;
mod radar_events_sim;
mod rappel_kill_scoring_sim;
mod rebuild_hole_expose_transfer;
mod sniped_vehicle_experience;
mod spectre_gunship_science;
mod squish_collide_rules;
mod wave_guide_sim;
