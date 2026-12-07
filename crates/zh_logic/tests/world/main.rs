//! Partition and shroud, objects, players, and game start, save and load.
//!
//! One test binary for these suites, so that `zh_logic` is linked once for them
//! instead of once per suite. Each suite is a module named after its former
//! top-level file; run one with
//! `cargo test -p zh_logic --test world <suite>::`.
//! The shared helpers are declared here once and each suite `use`s them.

#[allow(dead_code)]
#[path = "../game_start_support/mod.rs"]
mod game_start_support;
#[allow(dead_code)]
#[path = "../load_game_support/mod.rs"]
mod load_game_support;
#[allow(dead_code)]
#[path = "../support/resident_ai.rs"]
mod resident_ai;

mod golden_game_start;
mod golden_l10_dispatch;
mod golden_load_game;
mod golden_object_count_frame;
mod golden_object_lifecycle;
mod golden_ocl_runtime;
mod golden_partition_collide;
mod golden_partition_grid;
mod golden_partition_object_shroud;
mod golden_partition_query;
mod golden_partition_shroud;
mod golden_partition_wiring;
mod golden_player_holdings;
mod golden_player_state;
mod golden_player_update;
mod golden_player_xfer;
mod golden_players_teams;
mod golden_s0_frame_driver;
mod golden_save_game;
mod golden_science_purchase;
mod golden_shroud_updates;
mod object_count_changed;
mod object_shroud_cells;
mod partition_nested_search;
mod start_game_selection;
mod start_superweapon_restriction;
