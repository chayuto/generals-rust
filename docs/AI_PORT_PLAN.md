# Unit AI port: the slices

The unit AI was ported in slices S0 to S21 between 2026-11-28 and 2026-12-02. Every slice is
done. All 24 recorded games and all 300 generated games now match the reference engine over
their whole length, so whole-game comparison is the check now, not these slices. This page
stays because tests and sources name their slice (`golden_s<N>_*.rs`, "slice S9"). The
original plan, with its estimates and order of work, is in the git history of this file.

Each slice was checked as `tests/cpp_harness/README.md` describes. The harness links the stock
`libz_gameengine.a` through `scripts/build_oracle.py`, and the C++ is never edited. Three kinds
of oracle were used:
- **Direct:** call a function, then compare returns, save bytes, CRC and the logic random seed.
- **Dump:** after a scripted setup, compare every cell, node or list.
- **Trace:** give orders, step frames, then compare the position and angle bits, AI save
  bytes, CRC and random seed for each frame.

| Slice | What it covers | Tests |
|---|---|---|
| S0 | Scenario oracle, frame driver, AI seams | `golden_s0_frame_driver.rs` |
| S1 | Terrain queries and height sampling | `golden_s1_terrain.rs` |
| S2 | Pathfind map: classification, footprints, layers, bridges | `golden_s2_pathfind_map.rs` |
| S3 | Path objects and movement-surface queries | `golden_s3_path.rs` |
| S4 | Goal reservations and destination adjustment | `golden_s4_reservations.rs` |
| S5 | Core search: queue, hierarchical pass, ground A* | `golden_s5_search.rs` |
| S6 | Other searches | `golden_s6_other_searches.rs`, `golden_s6_attack_path.rs` |
| S7 | Locomotor movement | `golden_s7_locomotor_movement.rs` |
| S8 | AI module shell, orders, state machine, idle | `golden_s8_ai_orders.rs` |
| S9 | Path following inside the AI update | `golden_s9_path_follow.rs` |
| S10 | Movement states | `golden_s10_movement_states.rs`, `move_order_retail.rs` |
| S11 | Other non-combat states: waypoints, boarding and leaving | `golden_s11_waypoint_states.rs`, `golden_s11_container_states.rs` |
| S12 | Targeting and mood | `golden_s12_targeting.rs` |
| S13 | Weapon firing | `golden_s13_weapon_firing.rs` |
| S14 | Attack states and turrets | `golden_s14_attack_states.rs`, `attack_sim.rs` |
| S15 | Supply, dock, transport and hacker AI | `golden_s15_supply_gather.rs` |
| S16 | Dozer and worker AI | `golden_s16_dozer_worker_frames.rs`, `dozer_build_sim.rs` |
| S17 | Aircraft and missiles | `golden_s17_jet_ai.rs`, `golden_s17_flight_deck.rs`, `golden_s17_missile_ai.rs`, `golden_s17_neutron_missile.rs` |
| S18 | Guard states and the remaining AI classes | `golden_s14_attack_states.rs` (guard cases), `golden_s18_deliver_payload.rs`, `golden_s18_deploy_style.rs` |
| S19 | Action manager and groups | `golden_s19_action_manager.rs` |
| S20 | Player command dispatch | the human-order games (`tests/cpp_harness/gen_orders.py`) |
| S21 | Computer opponent | whole-game comparison |

The tests are in `crates/zh_logic/tests/`. "Whole-game comparison" means the 24 recorded games
(`golden_game_crc_long.rs`) and the generated games (`tests/cpp_harness/gen_games.py`), which
the merge gate runs ([MERGE_GATE.md](MERGE_GATE.md)).

Facts found while porting that still matter:
- `AIUpdateInterface::crc` calls its `xfer`, so the module's own members are in the game CRC.
  The state machine, path, locomotor set and turrets are not: `xfer` reaches them through
  `xferSnapshot`, which in CRC mode calls their empty `crc`.
- The reference build sets `RETAIL_COMPATIBLE_PATHFINDING=1`, `..._ALLOCATION=1`,
  `..._AIGROUP=1` and `..._XFER_SAVE=1`. So `AIUpdateInterface` saves version 4, where a default
  build would write 5.
- A state object lives as long as its unit. Entering a state again keeps members from its last
  use, and a save records only the current state. The port's save keeps them in its hidden AI
  state, so a loaded game re-enters a state the way the saved one would have.
