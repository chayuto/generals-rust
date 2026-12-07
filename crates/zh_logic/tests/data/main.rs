//! Rules, INI and template data, name keys, the sleepy heap and economy leaves.
//!
//! One test binary for these suites, so that `zh_logic` is linked once for them
//! instead of once per suite. Each suite is a module named after its former
//! top-level file; run one with
//! `cargo test -p zh_logic --test data <suite>::`.
//! The shared helpers are declared here once and each suite `use`s them.

#[allow(dead_code)]
#[path = "../game_start_support/mod.rs"]
mod game_start_support;

mod client_ini_corpus;
mod golden_build_variations;
mod golden_client_ini;
mod golden_contain_fire_points;
mod golden_firestorm_geometry;
mod golden_fixes_object_weapon;
mod golden_game_data_load;
mod golden_garrison_fire_points;
mod golden_garrison_relations;
mod golden_kill_scoring;
mod golden_laser_radius;
mod golden_logic_module_data;
mod golden_model_bones;
mod golden_model_bones_retail;
mod golden_name_keys;
mod golden_pkt003;
mod golden_pkt116_academy_stats;
mod golden_pkt154_sides_list;
mod golden_pkt164_module_factory;
mod golden_pkt388;
mod golden_pkt398_thing_template;
mod golden_pkt399_weapon;
mod golden_pkt399_weapon_effects;
mod golden_pkt406_radar;
mod golden_pkt442_global_data;
mod golden_pkt444_messagestream;
mod golden_relation_filters;
mod golden_sleepy_heap;
mod golden_wp3_1_economy;
mod golden_wp3_1b_stats;
mod golden_wp3_2a_rules;
mod golden_wp3_2b_tech_tree;
mod golden_wp3_2c_rules;
mod golden_wp3_3a_combat;
mod golden_wp3_3b_combat_leaves;
mod golden_wp4_1_spatial_leaves;
