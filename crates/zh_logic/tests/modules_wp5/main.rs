//! The WP-5.1 to WP-5.5 behavior module waves.
//!
//! One test binary for these suites, so that `zh_logic` is linked once for them
//! instead of once per suite. Each suite is a module named after its former
//! top-level file; run one with
//! `cargo test -p zh_logic --test modules_wp5 <suite>::`.
//! The shared helpers are declared here once and each suite `use`s them.

#[allow(dead_code)]
#[path = "../support/resident_ai.rs"]
mod resident_ai;

mod golden_wp51_body;
mod golden_wp51_create;
mod golden_wp51_damage_destroy;
mod golden_wp51_helper;
mod golden_wp52_collide_crates;
mod golden_wp52_collide_sabotage;
mod golden_wp52_die;
mod golden_wp52_special_power;
mod golden_wp52_upgrade;
mod golden_wp53_a;
mod golden_wp53_b;
mod golden_wp53_c1;
mod golden_wp53_c2;
mod golden_wp53_c3;
mod golden_wp53_c4;
mod golden_wp54_a;
mod golden_wp54_b;
mod golden_wp54_c;
mod golden_wp55_fire;
