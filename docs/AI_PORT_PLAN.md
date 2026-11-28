# Unit AI port plan

A plan only; nothing here is ported yet. Reference: `vendor/GeneralsX` at the pinned commit. "Lines" means C++ lines that are not blank or comment, counted by script, rounded. "One worker" means about 500k tokens. Past ports cost about 305k tokens for 900 lines and 270k for 450 (`HANDOFF.md`), so one worker is capped near 1,400 lines.

## What the plan rests on

- No Rust module implements `AiUpdateFacet` or `SupplyTruckAiFacet`. The AI is imitated in `sim/mod.rs` (`ai_construct`, `ai_init_state_machine`, `ai_idle`), and orders are only recorded (`ai_commands`, `exit_path_orders`).
- Some "implemented" packets are only partly there. `PKT-143 Locomotor` has templates and setters, no movement. `PKT-399 Weapon` had no `fireWeaponTemplate` when this was written; it has since been ported, so the weapons slice below is largely done.
- Already usable: pathfind cell, cell info, cell list and zone manager (`PKT-413..418`), partition grid, physics, the sleepy-update heap, `zh_common::core::state_machine`.
- Ground height is computed in device code that is **not in the manifest**: `W3DTerrainLogic.cpp`, `BaseHeightMap.cpp`, `WorldHeightMap.cpp`. Rust has only `FlatTerrain`, and no map loader.
- The Rust sim has no frame driver and no game-wide CRC.
- `AIUpdateInterface::crc` calls its `xfer`, so the module's own members are in the game CRC. The state machine, path, locomotor set and turrets are **not**: `xfer` reaches them through `xferSnapshot`, which in CRC mode calls their empty `crc` (found in S8). `AI::crc` adds the pathfinder, AI data and every group.
- The reference build has `RETAIL_COMPATIBLE_PATHFINDING=1`, `..._ALLOCATION=1`, `..._AIGROUP=1` and `..._XFER_SAVE=1`. `AIUpdateInterface` therefore saves version 4, while a default Rust build would write 5.
- The local replays create `AIUpdateInterface` 178 times, Dozer 45, Worker 30, SupplyTruck 26, Chinook 18, Transport 11, HackInternet 8 (`MODULE_USAGE.md`).

## How every slice is checked

The C++ is never edited. The harness links the stock `libz_gameengine.a` through `scripts/build_oracle.py` and `oracle_wp51_world.h`, which already creates `TheAI` and calls `pathfinder()->newMap()`. Because the library is linked whole, the C++ side always runs the real code around the slice. "Stubbed" therefore means two things:

- **C++ side:** only virtual overrides in the harness (synthetic `TerrainLogic`, null client objects, a recording AI subclass, as `gen_pkt296_365` does).
- **Rust side:** a callee that is not ported yet sits behind a trait. The test answers it from a **tape**: the calls and results the harness recorded from C++. The Rust test also fails if the calls differ in order or arguments. A later slice replaces the tape with real code and reruns the same vectors.

Three kinds of oracle: **Direct** (call a function; compare returns, save bytes, CRC, logic RNG seed), **Dump** (compare every cell, node or list after a scripted setup), **Trace** (give orders, step frames, compare per frame position and angle bits, AI save bytes, CRC and RNG seed).

All slices also follow `tests/cpp_harness/README.md`: identical output at `-O0`, `-O2` and sanitizers, source hashes, per-field first-seed diagnostics, and planted-bug checks on the Rust suite.

## Slices

### S0. Scenario oracle, frame driver, AI seams
- C++: `AI.cpp` `update`, the order inside `GameLogic::update`. Small. One worker (top tier).
- Oracle: Trace over a world with no AI behaviour. Must first prove two unknowns: that a real AI module runs headless in the oracle world, and whether real `GameLogic::update` can be called (otherwise the harness reproduces its order).
- Rust: one frame step (sleepy modules, AI and path queue, players, grid, destroy list); terrain, path and unit-query traits; AI code in new files, not in `sim/mod.rs`. Decide how a module calls back into an executing AI: today such calls are skipped or answer FALSE, which AI states would hit all the time.
- Risks: update order. Seen: scripted frames run in Rust and match C++ object by object.
- **Done.** Both unknowns hold: a real `AIUpdateInterface` paths and drives headless, and the real `GameLogic::update` can be called (it also needs `TheFramePacer`, `TheRecorder`, `TheCommandList`). The S1 question too: the device library links; cliff queries need a `TheTerrainRenderObject`.
  - Frame step: `gamelogic::frame::run_frame`; unported subsystems are `FrameSeams` methods. Trace: `golden_s0_frame_driver`.
  - Call-back decision: the AI is a **resident** module, never moved out of the arena (`crate::ai`). Its orders still arrive through `&mut self` facet methods; S8 must turn the orders that act into entry points.
  - The path queue (ring and cell budget) stays behind `ai::seams::PathServices` for S5. `PathUnitQueries` and `MapTerrain` are signatures only, unchecked.
  - For S8: the AI constructor asks for the next frame (the Rust `ai_construct` stand-in does not), and `doPathfind` ends in `wakeUpNow`.

### S1. Terrain queries and height sampling
- C++: `TerrainLogic.cpp` without bridges (about 1,400); height, cliff and map-data reading from the three device files (about 700). Two workers; the second, for the device code, is a small one.
- Oracle: Direct on synthetic height grids. Linking `libz_gameenginedevice.a` headless is untried; check it first. Map files: Dump of heights and cliff flags (local only, retail data).
- Seams: `ThingTerrainAccess` (ground and layer height, underwater, cliff), `CliffMap`, waypoints. Risks: float interpolation, waypoint list order.
- Seen: sloped and wet ground; waypoints can be looked up.
- **Done.** `zh_logic::terrain` (`TerrainLogic`, `HeightMap`) and `zh_common::io::map_object` load a map file and answer ground and layer height, cliff, line of sight, water and waypoint questions, with water changes, flattening, craters and the snapshot. Dump and Direct: `golden_s1_terrain` (synthetic maps of every height and blend chunk version, written by the reference; digests of the 116 maps in `MapsZH.big`, local only).
  - Seams: `ElevatedLayers` (bridges and the wall, S2), `WaterGrid` (the deformable water mesh), `TerrainEffects` (pathfind recalculation, water damage). `set_active_boundary` changes the boundary only.
  - Not done: `Bridge` and the bridge functions (S2), loading bridges and roads, the water grid settings, `loadPostProcess`, the `SidesList` chunk (parsed elsewhere). `GameLogic` does not own a `TerrainLogic` yet.

### S2. Pathfind map: classification, footprints, layers, bridges
- C++: `AIPathfind.cpp` map half (850), `PathfindLayer.cpp` (550), bridge code in `TerrainLogic.cpp` (about 600). Two workers: ground cells, then bridges and walls.
- Oracle: Dump of every cell type, layer and zone after placing structures, fences and bridges; `Pathfinder::crc`. Stubbed: terrain only.
- Seams: footprint add and remove already used by minefields and toppling; `link_bridge_tower` (open item 8). Risks: float-to-cell rounding, object order, zone numbering.
- Seen: buildings block cells; bridges open and close them.
- **Done**, ground, bridges and walls. `pathfinder::Pathfinder` (map half), `PathfindLayer` and `terrain::bridge` build the map, take footprints and fences, change bridge states and number zones. Dump: `golden_s2_pathfind_map` (every cell field, layer, effective and block zone, `Pathfinder::crc`, bridge queries; synthetic terrain).
  - Reached from the sim: `pathfinder_add_object`, `pathfinder_remove_object`, the footprint walls and `pathfind_cell_type`, once `SimContext::new_pathfind_map` has run. `TerrainEffects::force_map_recalculation` now takes the terrain (`PathfindEffects`).
  - Not done: `removeUnitFromPathfindMap` (S4), searches and queue processing (S5), object creation, destruction and `ActiveBody` rubble calling the map, and `GameLogic` calling `add_wall_piece`, `new_map`, `begin_path_queue` and the wall surface hand-over.
  - Bridge and tower objects, `BridgeBehavior` (`PKT-260`) and the bridges drawn into a map are done: `terrain/bridge_load.rs`, `sim/bridges.rs`, `golden_bridge_behavior`, and `golden_game_start` on four retail maps. Open item 8 is settled.
  - Found with them: `Bridge(BridgeInfo&)` makes no towers (`BRIDGE_TOWERS` is not defined); the deck width comes from the bridge model; `ActiveBody::setIndestructible` on a bridge passes to its towers; a tower killed by its bridge kills the bridge again from inside the damage call.
  - Found: zones marked dirty before frame 2 are due on frame 2 (`PathfindZoneManager` had 300 for frame 0, fitted to a mis-recorded input of the `PKT-418` test). The layer margin `PATHFIND_CELL_SIZE/100` is zero. `ActiveBody::setDamageState(RUBBLE)` takes a structure off the map and puts it back twice. A layer keeps its destroyed flag across `reset`.

### S3. Path objects and movement-surface queries
- C++: `Path.cpp`, `PathNode.cpp` (730), validity, line-walking and passability parts of `AIPathfind.cpp` (about 700). One worker.
- Oracle: Direct on hand-built paths and S2 maps; path save bytes. Stubbed: none beyond terrain.
- Seams: `valid_movement_terrain`. Risks: segment math (`sqrt`), cell visit order along a line.
- Seen: "can this unit stand or pass here" answers match.
- **Done.** `pathfinder::Path` and `PathNode`, and the queries in `pathfinder/ai_pathfind/queries.rs`: surface validity, destination and movement checks, line and ground passability, view lines, the quick zone test, tall buildings and the aircraft path. Direct: `golden_s3_path` (maps without bridges; occupancy written with the cell setters).
  - Wired: `SimView::pathfinder`, `valid_movement_terrain`, the locomotor's terrain question and the AI's locomotor choice use the map once it exists.
  - Units and buildings are asked through `PathUnits` and `TallBuildings`, which the sim does not implement yet.
  - Left: `clip`, `slowDoesPathExist` (S5). Gaps: `OPEN_DECISIONS.md`.
  - Found: `INFANTRY_MOVES_THROUGH_INFANTRY` is defined; `validMovementPosition` at a world position truncates where the rest floors; `Object::setLayer` rewrites unit occupancy.

### S4. Goal reservations and destination adjustment
- C++: the rest of the query half of `AIPathfind.cpp` (about 1,200): goal and position updates, `adjust*`, spiral search, `moveAllies`. One worker.
- Oracle: Dump of reservations after scripted places and moves. Stubbed: unit queries (moving, idle, radius) from tape.
- Seams: `pathfinder_adjust_destination`, `pathfinder_adjust_to_possible_destination`, the cliff and path checks missing from `find_position_around`. Risks: spiral order, ownership of shared cells.
- Seen: produced units and exits get the right landing cells.
- **Done.** `pathfinder/ai_pathfind/goals.rs`: goal, aircraft goal and position reservations, `removeUnitFromPathfindMap`, `updateLayer`, snapping, the four `adjust*` searches over the spiral, `tightenPath`, `moveAllies` and `moveAlliesAwayFromDestination`. Dump and Direct: `golden_s4_reservations` (every changed cell and unit after each operation).
  - Wired once a map exists: `pathfinder_adjust_destination`, `pathfinder_adjust_to_possible_destination`, `pathfinder_update_goal`.
  - Seams: `PathCost` (`checkPathCost`, S5), a weapon range closure, `MoveAlliesWorld`. Gaps: `OPEN_DECISIONS.md`.
  - Found: `removeGoal` clears one cell more than a footprint of radius 0 reserved; a failed `adjustToPossibleDestination` can leave the destination moved; `updateAircraftGoal` compares with the goal it has just cleared; `adjustDestination` looks at more than 400 cells (the budget is checked per ring).

### S5. Core search: queue, hierarchical pass, ground A*
- C++: `AIPathfind.cpp` `findPath`, hierarchical search, `internalFindPath`, neighbour and movement checks, path building, `processPathfindQueue` (about 1,500). Two workers (a ground move needs both parts).
- Oracle: Direct, comparing path nodes, cells examined and cell state afterwards. Stubbed: `doPathfind` and unit queries from tape.
- Risks: open-list tie order; 5,000 cells per frame budget and a 512-entry ring queue decide **which frame** a unit gets its path; the retail path switches to a fixed path at runtime when the old code would crash. The cell code must match that too.
- Seen: a requested path matches node for node.
- **Done.** `pathfinder/ai_pathfind/search.rs`: the open and closed lists with `forceCleanCells` and the fixed switch, `examineNeighboringCells`, `internalFindPath`, `prependCells`, `clip` and `checkPathCost`. `pathfinder/ai_pathfind/hierarchical.rs`: the hierarchical searches, `findPath`, `findGroundPath`, `slowDoesPathExist`, `queueForPath` and the budgeted queue loop. Direct and Dump: `golden_s5_search` (every cell info record, the free list, every cell and the passable flags after each call; maps with bridges and one that runs out of records).
  - Wired once a map exists: `queue_for_path` and the frame step use the pathfinder's queue (the `PathServices` seam serves worlds without a map). `doPathfind` itself is S9.
  - Seams: `SearchUnit` and `PathUnits` (no sim implementation of a search yet); `SearchPathCost` answers `PathCost`.
  - Found: cell info records are allocated once for the whole process and a released record keeps its fields, which retail list links can still read; the hierarchical pass only steps from cells that already have a record; in the compiled reference a parent chain ending in a bare cell takes the crash exit even after the fixed switch (undefined behaviour in the source, not vectored).

### S6. Other searches
- C++: closest, attack, safe, ground-group, patch and move-away searches (about 1,500). One worker, split by search if the bundle is too large.
- Oracle and stubs as S5; weapon range and view-blocked questions from tape.
- Seen: blocked, attacking and fleeing units get matching paths.
- **Done.** `pathfinder/ai_pathfind/{closest,attack,escape}.rs`: `find_closest_path`, `patch_path`, `find_attack_path`, `find_safe_path` and `get_move_away_from_path`; the ground path for a group is S5's `find_ground_path`. Direct: `golden_s6_other_searches` (path and every cell and record after each call).
  - Not yet called by the sim: S9 passes the unit as a `SearchUnit` plus its position, and the weapon as an `AttackProbe`. `PathUnits` gained `goal_object` (airfield check) and `is_idle`, both with defaults.
  - Found: `patchPath` and `getMoveAwayFromPath` offset the start cell in `x` twice and never in `y`; `findSafePath` and `findAttackPath` run with whatever tunneling flag the previous search left; under the fixed code `patchPath` with nothing to rejoin leaves the start on the open list; the AI states move goal reservations as they change, so the harness sets them before building the map.

### S7. Locomotor movement
- C++: `Locomotor.cpp` movement (1,240, of which air and hover 450). One worker; split ground and air if needed.
- Oracle: Direct per appearance with the real physics module; compare transform, forces, locomotor save bytes. Stubbed: `validMovementTerrain` from tape.
- Seams: `set_locomotor_*`, the unused `LocomotorSet`. Closes `PKT-143` properly.
- Risks: the most trigonometry in the plan (use `gm_*` only), `min`/`max` macro NaN order, three constructor draws already ported.
- Seen: a unit given one goal point drives, turns and brakes.
- **Done.** The movement functions are in `combat/locomotor.rs` and drive the real `PhysicsBehavior` (`golden_s7_locomotor_movement`: 1,200 vectors, every appearance, drives to one goal included). `validMovementTerrain` and `getGroundOrStructureHeight` sit behind `LocomotorSeams`, answered from a tape; `scripts/build_oracle.py` now records such calls (`// oracle-wrap:`).
  - Left: no caller. S8 owns the `LocomotorSet` and wires `set_locomotor_*`; S3 or S9 implements `LocomotorSeams` on the real pathfinder and partition grid. Gaps: `OPEN_DECISIONS.md`.

### S8. AI module shell, orders, state machine, idle
- C++: `AIUpdate.cpp` data, orders and `xfer` (1,540); `AIStateMachine.h`, idle, dead and temporary states (about 700). Two workers.
- Oracle: Direct on the real module: XferSave and CRC after each order, refusals included. Stubbed: path, turret and weapon calls from tape.
- Seams: `is_idle`, `is_ai_in_dead_state`, `mark_as_dead`, `ai_busy`, `ai_idle`, `set_attitude`, `has_cur_locomotor`, `ignore_obstacle`, `get_ignored_obstacle_id`, `ai_construct`, `ai_init_state_machine`, `ai_last_command_source`.
- Risks: draws move from the stand-ins into here (four at start, one per idle entry). Their order must not change, so rerun every older suite. `ai_goal_object` must hold an ID, not an arena slot.
- Seen: every unit has a real AI; its CRC contribution matches while idle.
- **Done for the base class.** `AIUpdateInterface` is a registered resident module (`modules/update/ai_update.rs`), the state machine is `ai/ai_state_machine.rs`, and idle, dead and busy are in `ai/ai_states.rs`. `golden_s8_ai_orders` compares save bytes (version 4), CRC and seed after every order and update. All other states, the pathfinder, turrets, mood targets and the action manager are `ai::seams::AiSeams`, answered from a tape.
  - Orders reach the module through `AiCall` (`BehaviorModule::ai_call_entry`). `ai_construct` and `ai_init_state_machine` remain for the module stand-ins of older suites.
  - A game CRC has to call `xfer` in CRC mode for this module: it needs the next call frame, which `BehaviorModule::crc` cannot reach.
  - Derived classes: none yet. They need hooks on `update`, `execute_command` and `xfer`, and their own states.
  - Left: squads, polygon areas, waypoint objects, command buttons; loading a save.

### S9. Path following inside the AI update
- C++: `AIUpdate.cpp` path request, `doPathfind`, `computePath`, `doLocomotor`, blocked and collision handling (1,630). One worker, tight; split collisions off if needed.
- Oracle: Trace with units placed in each other's way.
- Seams: `is_moving`, `destroy_path`, `get_path_destination`, `process_collision` (physics answers FALSE today). Risks: blocked counters, collision order, distance math.
- Seen: units follow a path and push or wait for each other.
- **Done for the base class.** Path requests, `doPathfind`, `computePath`, `computeQuickPath`, the on-path drive (`ai_update/path_follow.rs`), pushing allies aside (`allies.rs`) and blocking and collisions (`collision.rs`) run on the sim's pathfind map. `golden_s9_path_follow` traces 63 scenes of units in each other's way through the real frame; `path_follow_sim` drives a unit around a wall.
  - The movement states (S10) are what turns an order into a path request.
  - The other searches (S6) are asked through `AiSeams`. Gaps: `OPEN_DECISIONS.md`.

### S10. Movement states
- C++: `AIStates.cpp` internal move, move to, follow path, tighten, move out of the way, attack-move shell (about 1,200). One worker.
- Oracle: Trace per order.
- Seams: `ai_move_to_position`, `ai_move_to_object`, `ai_follow_path`, `ai_follow_exit_production_path` (dispatch `exit_path_orders`).
- Seen: **first real play test**: order a move, the unit gets there; produced units leave the factory.
- **Done for the base class.** The states are `ai/ai_states/movement.rs`; `golden_s10_movement_states` traces real orders on 60 scenes (state, path, position bits, save bytes, CRC, RNG seed); `path_follow_sim` takes a unit to its goal by an order alone, and `move_order_retail` does it for the starting units of the retail replay games (not compared with the reference). A harness whose reference replaces these states says so with `AiSeams::replaces_state`. Gaps: `OPEN_DECISIONS.md`.

### S11. Other non-combat states
- C++: waypoint follow, wander, panic, repulsors, dock, enter, exit, evacuate, face, wait, rappel, crate pickup (about 1,600). Two workers.
- Oracle: Trace. Stubbed: action permissions from tape.
- Seams: `ai_enter`, `ai_exit` (including `instantly`), `ai_face_object`, `ai_face_position`, `is_free_to_exit`, `get_enter_target`, `ai_get_healed`, passenger exit and idle orders.
- Risks: most state-machine PRNG draws are here (waypoint, wander, panic).
- Seen: garrison, board, leave, patrol.
- **Done: the walking half.** Follow waypoint path (individuals, team, both exact), wander, wander in place, panic and move away from repulsors are `ai/ai_states/waypoint.rs`; `golden_s11_waypoint_states` traces real orders on 70 scenes (state, path, position bits, save bytes, CRC, RNG seed, groups, team waypoint). `ai_update::closest_repulsor` now searches (S12) unless `AiSeams::closest_repulsor` answers. `golden_game_frames` did not move.
- Open in that half: the attack-follow of a waypoint path (states 31 and 32) is still the seam, so an AI unit that turns its path into an attack move stops there. No script action gives these orders yet (`TEAM_FOLLOW_WAYPOINTS`, `TEAM_WANDER`, `TEAM_PANIC` and the like are not ported). A team's waypoint is `SimWorld::team_waypoints`, not `Team::current_waypoint`, which the `TeamFactory` saves. `SimWorld::ai_enable_repulsors` starts on and is not taken from `AIData`, which the search reads. Not covered by vectors: the wall layer and bridges, the real repulsor search under these states, loading a save, repeated waypoint ids.
- **Done: boarding, leaving and facing.** Enter, exit and instant exit are `ai/ai_states/contain.rs`; face object and position, wait, move and evacuate (and exit) and move and delete are `ai/ai_states/errand.rs`; `golden_s11_container_states` traces real orders with real contain modules on 75 scenes (state, path, position bits, AI save bytes, CRC, RNG seed, holders, passengers, contain save bytes). `get_enter_target` now answers for a resident AI, so a container admits a unit that collides with it on its way in. Evacuation orders each passenger while the contain module is not running, with `instantly` honoured. `OpenContain::exitObjectViaDoor` now clears the ignored obstacle, sets the ignore-collision time and re-reserves an idle vehicle's cells. `golden_game_frames` did not move.
- **Nobody boards in a game yet:** `canEnterObject` and `getCanAttackObject` are still `AiSeams::can_act_on` (S19), which answers no without a tape.
- Open in that half: move and evacuate does not mark the team active; the contain facet's `order_all_passengers_to_exit` still ignores `instantly` (only the evacuate order passes it, and that no longer goes through the facet); `exitObjectInAHurry` still runs the door exit. Not covered by vectors: garrisons, tunnels, caves, Helix and Overlord, a container not free to let a unit out, `retail-crc` paths, loading a save.
- Not done: dock (still the state seam; needs `AIDock`, L6), rappel, crate pickup (only the attack-move sub machine enters it).

### S12. Targeting and mood
- C++: `AI.cpp` closest enemy, ally, repulsor and vision range (about 250), mood and target choice in `AIUpdate.cpp` (560). One worker.
- Oracle: Direct over random crowds. Stubbed: `getAbleToAttackSpecificObject` from `attack_abilities`.
- Seams: `wake_up_and_attempt_to_target`, `attack_priority`, `evaluate_morale_bonus`. Unblocks `PKT-325` and `PKT-311`.
- Risks: partition iteration order breaks ties; one draw offsets the mood check time.
- Seen: idle units notice enemies.
- **Done and wired** (`ai_update/mood_target.rs`). `zh_logic::ai::ai` (searches, vision range) and `zh_logic::ai::mood` (mood matrix, mood timer, `next_mood_target`). Direct over random crowds: `golden_s12_targeting`.
  - S8 keeps a `MoodState` (it saves both members), fills a `MoodUnit` and calls in; `attack_priority` is `AttackPriorityInfo::priority_of`; `evaluate_morale_bonus` already sits in `horde_update`.
  - `PartitionManager` searches with filters are `SimView::closest_object_from` and `objects_from_near_to_far`. Gaps: `OPEN_DECISIONS.md`.

### S13. Weapon firing
- C++: `Weapon.cpp` `fireWeaponTemplate`, ranges, approach target, line of fire, damage estimate (about 800). One worker. Not AI code, but nothing fights without it.
- Oracle: Direct. Stubbed: line of sight from tape until S3 is wired.
- Seams: `fire_weapon_template`, `projectile_detonations`, the weapon-set write-back gap, `onWeaponBonusChange`, barrel counts (open item 9). Fix `PKT-216` here.
- Risks: scatter and infantry inaccuracy draws, range float compares.
- Seen: scripted shots, projectiles and mines deal damage.
- **Done, without a caller.** `zh_logic::object::weapon_queries` (ranges, approach target, line of sight, pitch, estimate) and `weapon_actions` (firing from the weapon set, pre-attack, reload all, assistance); `PKT-216` reloads and orders an attack. Direct: `golden_s13_weapon_firing`.
  - S14 calls `fire_current_weapon_at_object` / `_position` and `pre_fire_current_weapon`, which report to the firing tracker.
  - Line of sight is the terrain trait; bridge points, sneaky offsets, aircraft adjustment and the assault order are `AiSeams`. Barrel counts (open item 9) are still an input. Gaps: `OPEN_DECISIONS.md`.

### S14. Attack states and turrets
- C++: `AIStates.cpp` attack, approach, pursue, aim, fire, squad, hunt, attack area (1,670); wiring of the ported `TurretAI` (about 1,000 C++ lines, already written). Two workers: states, then turrets and the weapon half of the AI update.
- Oracle: Trace of duels. Stubbed: nothing new.
- Seams: `ai_attack_object`, `ai_force_attack_object`, `ai_attack_position`, `ai_hunt`, `is_attacking`, `get_current_victim`, `get_current_victim_pos`, `is_weapon_slot_enabled`, `ai_go_prone`, `order_slaves_*`, `FiringTracker`.
- Risks: aim angle math, hunt, squad, area and turret draws.
- Seen: **units fight and die**.
- **First half done.** `ai/ai_states/attack.rs` has the attack state and its pursue, approach, aim and fire states, in the AI's machine and in the attack-move sub machine; `object/weapon_set.rs` has the weapon choice and the able-to-attack questions. `golden_s14_attack_states` traces 80 scenes of duels frame by frame (position, state, weapons, health, AI save bytes, CRC, RNG seed); `attack_sim` has an attack order alone destroy a target. Squad, hunt and attack area came in the third part.
- **Second half done.** `modules/update/ai_update/turrets.rs` wires `TurretAI`: construction (with its first-scan draw), update, save, idle scanning and mood targets, the fire state inside the turret machine, and every turret question of the attack states and weapon code. Direct: the turret scenes (`tests/cpp_harness/gen_s14_turrets.cpp`) trace turreted units frame by frame. Gaps: `OPEN_DECISIONS.md`.
- **Third part: hunt, attack area and attack squad done.** `ai/ai_states/hunt.rs` has the three states and their attack-then-idle machine; the goal squad is real, saved and set by the attack-team order. `hunt_states_match_the_reference` (in `golden_s14_attack_states`) traces 56 scenes with hunt, area and squad orders, common team targets, units-should-hunt and each computer difficulty (positions, state, weapons, health, AI save bytes, CRC, RNG seed, team targets). It found that a structure turning to rubble was not reclassified on the pathfind map; `ActiveBody` now does that (`SimApi::pathfinder_reclassify_rubble`).
- Script actions wired through `ScriptWorld::attack_order`: team, named and player hunt; team and named attack area; team and named attack team; team and named attack named. `golden_game_frames` did not move. **The wiring has no test of its own** and was read partly from the disassembly of the stock library. Gaps in it: skirmish-qualified area names are not resolved, and `doTeamHuntWithCommandButton` and the guard actions are not ported.
- Open in the states: no attack priority sets (`getAttackInfo`), crate pickup is the seam, a human player's difficulty is always normal (the script engine's global difficulty is not wired), nor is `ChooseVictimAlwaysUsesNormal`. No mutation run was made on this part.
- **Not done: the turret side and AI side of `transferAttack`.**

### S15. Supply, dock, transport and hacker AI
- C++: SupplyTruck (580), `AIDock.cpp` (460), Transport (130), HackInternet (370). About 1,500: one worker, or move HackInternet and Transport out.
- Oracle: Trace with the ported dock modules.
- Seams: all of `SupplyTruckAiFacet` and `supply_truck()`, `ai_hack_internet`. Needs `setCashValue` routes. Risks: dock queue order, boneless dock positions (known gap).
- Seen: supplies are gathered and money rises.
- **First part done: the supply truck loop.** The dock state and its machine are `ai/ai_dock.rs`, the best-warehouse and best-center queries `player/resource_gathering_manager.rs` (with `canTransferSuppliesAt` in `player/action_manager.rs`), and `SupplyTruckAIUpdate` is a resident AI module (`modules/update/supply_truck_ai_update.rs`). `golden_s15_supply_gather` traces 12 scenes of 520 frames on the unmodified reference (position, path, AI CRC and save digest, boxes, dock boxes and save digests, money, unit cells, RNG seed). `golden_game_frames` did not move; probably no supply truck exists within the recorded frames (not checked).
- Not covered by vectors: dock bones, drones, rally points after docking, a closed or crippled dock, a docker destroyed while docked, human players, the player's preferred center, loading a save, the `retail-crc` paths.
- Gaps: a human player's shrouded dock is not refused (no per-object shroud status). The supplies-depleted voice is not played.
- **Second part done: the Worker's supply half and `TransportAIUpdate`.** A worker holds the same `SupplyTruckAi` as a supply truck (preferred dock, boxes, forced wanting state), runs the same machine, gets the shoes boost and switches with its dozer half. `TransportAIUpdate` (`DerivedAi::Transport`) gives a player's or script's attack to the passengers allowed to fire; before this, such units had no AI module at all. The supply gathering harness has two more modes: `worker` (16 scenes of 600 frames, `S15_WorkerSupply.json`: also both machines, dozer task, mine clearing weapon set and a house repaired or built) and `transport` (12 scenes of 90 frames, `S15_Transport.json`).
- `golden_game_frames` did not move: GLA workers exist and move in 12 of the compared games, but no supply machine, worker's or truck's, changed state in their 300 frames (checked with a temporary probe). So the frames do not exercise the GLA economy.
- Not covered by vectors, second part: a worker's player-given preferred dock changing the choice (preferred docks are set, not asserted to matter), clearing mines while carrying boxes, a worker disabled mid-switch, loading a save, the `retail-crc` and `retail-xfer-save` paths; a transport without a contain module, a transport ordered by `CMD_FROM_DOZER` or by the other command sources.
- **Third part done: `HackInternetAIUpdate`** (`PKT-332`, `DerivedAi::HackInternet`): the three states after the AI's own, the order held back until the packing ends, cash by veterancy level, score and experience. The `hack` mode of the supply gathering harness (`S15_HackInternet.json`) traces 16 scenes of 360 frames in the open and in an internet center. It found that a veterancy change did only the body's part; `Object::onVeterancyLevelChanged` now also updates upgrade modules, grants the level's upgrade and sets the weapon set and weapon bonus flags, for every object.
- Not covered by vectors, third part: `canEnterObject` is answered by a test seam (the action manager's part is S19); the veterancy upgrade grant (no scene has a module triggered by it); a held back order with a team, waypoint or area; loading a save; `retail-crc` and `retail-xfer-save`. No mutation run was made on this part.
- Gaps, third part: a held back team order saves an empty team name; the sounds, animation durations and floating cash text are left out, as is the level gain animation.
- Open: `PrisonDockUpdate` and `RailedTransportDockUpdate` (`PKT-353`, `PKT-361`; not started, their packet documents are generated), `canDockAt` and `setCashValue` routes.

### S16. Dozer and worker AI
- C++: Dozer (1,390), Worker (860). Two workers, Dozer first.
- Seams: `is_clearing_mines`, construction percent, build and repair orders. Stubbed: build legality from tape until S19.
- Risks: task order; the worker switches between two state machines.
- Seen: **a base can be built**.
- **Done except the construct order** (the supply half is part of S15). `golden_s16_dozer_worker_frames` traces 48 scenes (machines, tasks, dock points, positions, health, construction, cells, energy, AI CRC and save digest); `dozer_build_sim` builds a structure by an order alone. Gaps: `OPEN_DECISIONS.md`.

### S17. Aircraft and missiles
- C++: Chinook (1,250), Jet (2,170), `ParkingPlaceBehavior` (840), Missile AI (670). Four workers: Chinook, Jet (two with parking), missile.
- Oracle: Trace. Seams: the parking facet. Risks: 3D float math, `std::vector` and `std::list` order, Chinook and missile draws, the preserved Chinook passenger-dumping behaviour.
- Seen: airfields, drops, guided missiles.
- **Missile part done** (`MissileAIUpdate`, `PKT-340`): `modules/update/missile_ai_update.rs` as `DerivedAi::Missile`, with its projectile interface reached through `ai_projectile_entry` because the module is resident. Weapon firing now launches it with the current barrel and the exhaust name (`DumbProjectileBehavior` gets both too). `golden_s17_missile_ai` traces 56 scenes of 120 frames (186 missiles from `createAndFireTempWeapon`: homing, coordinate shot, weapon speed, ignition delay, fuel with and without detonation, preferred height with diving, die on detonate; moving, flying and destroyed targets; jamming), identical at O0, O2 and with the sanitizer. `golden_game_frames` did not move.
- Not covered by vectors, missile: garrison clearing, countermeasure diversion, the bridge deck detonation, a missile below the world, `retail-crc`, `retail-xfer-save`, loading a save, model bone launch points and multiple barrels (the trace is headless), a launcher with veterancy (exhaust name), firing through the attack states. The trace never shows `PRELAUNCH`, `IGNITION` (same frame as the attack state it enters) or `DEAD`. No mutation run was made.
- Gaps, missile: the exhaust particle system id stays 0 (`m_exhaustID` is saved); the drawable is not hidden on detonation; `Load` of an AI module is still refused.
- **Chinook part done except the combat drop's ropes** (`ChinookAIUpdate`, `PKT-312`): `modules/update/chinook_ai_update.rs` as `DerivedAi::Chinook`, a supply truck with its own states (takeoff, landing, move and evacuate, leave the map, combat drop approach), held back orders, passengers and the supply lines boost. `golden_s15_supply_gather` (`chinooks_match_the_reference`, `S17_Chinook.json`, `chinook` mode of the supply gathering harness) traces 24 scenes of 600 frames, identical at O0, O2 and with the sanitizer. `golden_game_frames` did not move.
  - Reference quirks kept: an order to move and evacuate always unloads (passenger dumping); `ChinookHeadOffMapState` declares `onExit()` without the argument, so `OBJECT_STATUS_RIDER8` is never cleared and the unit's destinations are never adjusted again.
  - Not done: the ropes and rappellers of `ChinookCombatDropState` and so `AIRappelState`. They need the drawable's pristine bones; without them the state fails on entering, which is what the headless reference does and what the trace shows. A trace would have to wrap `Drawable::getPristineBonePositions` and the port would need a bone query.
  - Not covered by vectors: healing at an airfield (`getRepaired`; no `ParkingPlaceBehavior` facet, so the airfield is forgotten every frame), a human player's combat drop or enter check (answered by a test seam), a rider on top (portable structure), a building as the approach goal of a drop by a player, the victim shared with passengers, death in flight, loading a save, `retail-crc`, `retail-xfer-save`. The trace has flat ground and no bridges.
  - Mutation (one run, 31 of 136 candidates in `chinook_ai_update.rs`): 11 caught, 1 did not build, 19 survived. Real holes: the attack orders passed to riders and the shared victim (the trace's riders are unarmed, so treat both as **unverified**), the layer set at takeoff and landing (no bridges), the map edge of the leaving state (never reached), the enter-self and player combat drop checks, the 3.0 distance boundary. Next trace: arm the riders, add a disabled and a non-infantry rider, and a bridge.
  - Gaps: `getBuildingToNotPathAround` is left to its seam; with `retail-crc` the exit question does not see who is leaving; the rotor wash is left out (client only).
- **Jet part one done** (`JetAIUpdate`, `PKT-337`): `modules/update/jet_ai_update.rs` as `DerivedAi::Jet` with the `JetAIStateMachine` states, wired to `ParkingPlaceBehavior` through `SimApi::with_parking_place`: module data, save and CRC, parked and idle, hangar exit, taxi, takeoff, orders from a parking space, return to base (idle in the air, empty clip, idle time), landing, parking and reload. `golden_s17_jet_ai` (`gen_s17_jet_ai.cpp`, `S17_JetAI.json`) traces 16 scenes of 750 frames, identical at O0, O2 and with the sanitizer. `golden_game_frames` did not move.
  - Reference behaviour found: the library has `RETAIL_COMPATIBLE_XFER_SAVE=1`, so `JetPauseBeforeTakeoffState` runs its retail update; the rewrite for a build without either retail switch is not ported. The exit order of a leaving jet waits until the airfield module is free (`SimWorld::pending_jet_exit`).
  - **Attack runs done:** `notifyVictimIsDead`, `getSneakyTargetingOffset`, `addTargeter` and the lock-on, `isTemporarilyPreventingAimSuccess` (attack states and turrets), `isOutOfSpecialReloadAmmo` in the attack move. The `attack` mode of the harness (`S17_JetAttack.json`) traces 12 scenes of 600 frames with buildings and guns of the other side, observing jets and guns, identical at O0, O2 and with the sanitizer. In that mode the path searches and the mood target are the reference's own; the other S10-based modes still use the stand-ins.
    - One mutation run capped at 30: 25 caught, 5 survived. One is equivalent (the zero test on the aim hold-off frame). The others are gaps: `needs_runway` in `notifyVictimIsDead` (only one building dies and no jet lacks a runway), the value of the sneaky offset (two mutants; no shot at a dodging jet has an observed effect) and the dodging refusal in `shouldProjectileCollideWith` (no projectiles in the fixture).
  - **Flight done:** the `fly` mode (`S17_JetFlight.json`, 12 scenes of 750 frames, identical at O0, O2 and with the sanitizer) has jets take off, climb to 50 and 70, fly, return, land, reload and heal. Climbing needs three things, all as in the retail locomotor data: `ZAxisBehavior = SURFACE_RELATIVE_HEIGHT`; a gravity (`-64` per second squared) weaker than the lift, where the other modes use -1 per frame; and `Apply2DFrictionWhenAirborne = Yes`. Without the last, the 0.5 friction that ultra accuracy adds in the takeoff state drags on the whole velocity, and a jet keeps only twice its acceleration as speed: this is why the earlier jets never left `TAKING_OFF`. The other two vectors are unchanged and still have no climbing jet.
    - Port gap found by the trace: the reference lets an aircraft above the terrain enter or be repaired at an airfield, and the port refused every such order outside a test tape. The aircraft rules of `canEnterObject` and `canGetRepairedAt` are now in `jet_ai_update.rs` (`may_land_at`), for jets only; S19 should move them into the action manager. A human player's order on a place not wholly clear of shroud, and every other question, still goes to the seam.
    - One mutation run over those rules, capped at 30: 13 caught, 17 survived. **Only the accepting path is verified; the refusals are checked by reading only** (sold, under construction, ignored in GUI, mob nexus, subdued, disabled, not a vehicle, not above terrain, deck height, the shroud rule, the reserved space when the other space test also passes). Next trace: orders at a second airfield that is full, sold or under construction, from a human player, and to a parked jet.
  - **Remaining in part two:** (1) `RETURN_TO_DEAD_AIRFIELD` and `CIRCLING_DEAD_AIRFIELD` (they go to the AI seams), `findSuitableAirfield` in the return state's entry (now only forgets the producer and fails), out of ammo damage. (2) `HeliAIStateMachine`'s takeoff and landing states (links are ported), the move to the rally point after healing, `SET_SUPERSONIC` and other special locomotors in a trace. (3) Aircraft carriers (`OBJECT_STATUS_DECK_HEIGHT_OFFSET` branches), the countermeasures reload on taxiing in. (4) Jets attacking and being shot at while really airborne (`attack` still counts a jet at any height).
  - Not covered by vectors: `onDelete`, a destroyed jet or airfield, orders from a player (so neither the shroud rule nor an order refused for the owner), `retail-crc`, `retail-xfer-save`, loading a save. Three jets on two runways stay in the pause state for the rest of some scenes, as in the reference. No mutation run was made for part one.
- **Neutron missile done** (`NeutronMissileUpdate`, `PKT-345`, and `NeutronMissileSlowDeathBehavior`, `PKT-344`): launch, climb, turn, dive, ground and shot-down detonation, timed blasts with damage and toppling, scorch rings and the scorch mark (`SimApi::add_scorch`, recorded in `SimWorld::scorches`). `golden_s17_neutron_missile` (`gen_s17_neutron_missile.cpp`, `S17_NeutronMissile.json`, synthetic data) traces 20 scenes of 150 frames, identical at O0, O2 and with the sanitizer. `golden_game_frames`: see the slice's gate run.
  - Reference behaviour kept: a build without retail CRC measures the blast from bounding sphere to bounding sphere (`PRESERVE_RETAIL_NUKE_MISSILE_OUTER_RADIUS_*` are 0); `retail-crc` takes the 2D centre search. The special speed phase draws two logic randoms a frame for a jitter only the drawable shows. A missile without `PhysicsBehavior` ignores the ground.
  - A module cannot be dispatched while it runs, so the missile's ground collision answers `Object::onCollide` itself for the physics module; another collide module on a missile would be skipped.
  - Not covered by vectors: exhaust particle systems (the name is saved as given, not looked up), model bone launch points, `LaunchFX` and `IgnitionFX`, a launch through `MissileLauncherBuildingUpdate` or a special power, loading a save, `retail-crc`, `retail-xfer-save`.
- **Flight deck part one done** (`FlightDeckBehavior`, `PKT-270`): `modules/behavior/flight_deck_behavior.rs` as `DerivedAi::FlightDeck`: module data, spaces and payload aircraft (`buildInfo`), runway reservations, every `ParkingPlaceBehaviorInterface` answer, death, save and checksum, and the carrier passing orders on. The module is a resident AI, so parking calls go through `DeckParking` (`SimContext::dispatch_parking`). `golden_s17_flight_deck` (`deck` mode of `gen_s17_jet_ai.cpp`, `gen_s17_flight_deck.inc`, `S17_FlightDeck.json`, synthetic data) asks 16 scenes of 140 questions each, identical at O0, O2 and with the sanitizer; `update` never runs in it.
  - Reference quirk kept: the checksum has the counts of the spaces, runways and healees but none of their entries. The reference crashes on a takeoff reservation or a runway question while the carrier is under construction; the port answers no.
  - Not covered by vectors: `exitObjectViaDoor`, guard orders to aircraft (the guard states are not ported, so such a jet cannot be saved), healees' effect, loading a save, `retail-crc`, `retail-xfer-save`. No mutation run was made.
  - **Remaining:** (2) `update` after its first two lines: healing, parking cleanup (`calcBestParkingAssignment`, `OBJECT_STATUS_REASSIGN_PARKING`), replacement through `ProductionUpdate`, `NO_ATTACK`, launch waves and ramp conditions. (3) The carrier branches of `JetAIUpdate` (taxi and creation locations, best parking assignment, deck height; the facet answers exist and have no caller yet) and the catapult particle system.
- Open: the combat drop's ropes, jet part two, flight deck parts two and three.

### S18. Guard states and remaining AI classes
- C++: the three guard files (about 1,800); DeployStyle, AssaultTransport, DeliverPayload, Wander, POW truck, RailedTransport, Railroad (about 3,200). Three to five workers; one class each is independent.
- Oracle: Trace. Risks: guard, delivery, wander and rail draws; scan timing.
- Seen: guard orders, deploy, supply drops, trains.
- **Done: `AIGuard`.** `ai/ai_guard.rs` has the `AI_GUARD` state and its machine (inner, idle, outer, return, crate, attack aggressor) for guarding a position, an object or an area in all three guard modes. `guard_states_match_the_reference` (in `golden_s14_attack_states`, `tests/cpp_harness/gen_s18_guard_states.cpp`) traces 28 scenes (positions, state, weapons, health, AI save bytes, CRC, RNG seed, team targets). The script layer orders a guard with `AiCommandParms::guard_position`, `guard_object`, `guard_area` or `guard_tunnel_network`; no script action does yet. `golden_game_frames` did not move.
- Open in the guard: trigger area tracking is not ported, so `AiSeams::frame_objects_changed_trigger_areas` answers 0 and **an area guard finds nothing after the first scan period of a game**; guards that enter or hijack (`EnterGuard`, `HijackGuard`) find nothing (S19 permissions, and their enter state is the seam); crate pickup is the seam. **The attack-aggressor state and `hasAttackedMeAndICanReturnFire` are ported but not verified**: the final vectors never have it answer yes (an inverted line there survives the suite). A mutation run (30 of 166, taken before the final vectors) caught 18. Not covered by vectors: those, a jet's machine, the team's common target dying, `retail-crc`, `retail-xfer-save`, loading a save.
- **Done: `DeliverPayloadAIUpdate`** (`PKT-317`). `golden_s18_deliver_payload` matches 14 scenes of the stepped reference (`gen_s18_deliver_payload.cpp`; three synthetic drop bones) row by row. Open: a visible payload that is a projectile with a weapon is not fired (`projectileFireAtObjectOrPosition`); the delivery decal, dive sound, strafe effects and loading a save are not ported; the script action `CREATE_REINFORCEMENT_TEAM` is not started. A mutation run (30 of 167) caught 14; the 16 survivors were not rechecked, among them the heading-off-map self-kill (turning and dot test), the strafe velocity limit, `ParachuteDirectly`'s override result, the delivered payload targets call, the recover-from-off-map partition removal and zero `y`/`z` drop variance.
- Not done: `AIGuardRetaliate`, `AITNGuard`, the other S18 classes.

### S19. Action manager and groups
- C++: `ActionManager.cpp` (1,390), `AIGroup.cpp` (2,510), `Squad.cpp` (140). Three workers.
- Oracle: Direct for permissions; Trace for group orders. Replaces the `action_permissions` stand-in.
- Risks: `std::list` membership order is hashed by `AI::crc`; group centre math, two draws, retail AIGroup quirks.
- Seen: one order to many units, with formations.
- **Action manager ported** (`PKT-401`, `player/action_manager.rs`): enter (all three modes), healed, repaired, dock and supplies, attack object, capture, hijack, sabotage, car bomb, defector, the three hacks, snipe, garrison.
  - Replaced seam: `AiSeams::can_act_on` now returns `Option<Bool>`; `None` (the default) asks the action manager through `ai_may_act_on`, so units can board in a real game. `AiActionQuery::CombatDropInto` is new. The jet-only `may_land_at` is gone; its rules are in the action manager.
  - Still a stand-in: `SimWorld::action_permissions` (command button hunt: hijack, sabotage, car bomb and special power at object) and `AiSeams::can_do_special_power`. The first three have real functions now but are not wired to the hunt.
  - Not ported: the `canDoSpecialPower` family, `canOverrideSpecialPowerDestination`, `canFireWeapon` and its forms (the last needs the attack check for a named weapon slot). `canDockAt` knows no railed transport.
  - Approximation: `object_shroud_status` takes a fogged structure as seen before (`m_everSeenByPlayer` is not kept) and an object before the first partition update as clear.
  - **Verified by direct vectors:** `golden_s19_action_manager` (`gen_s19_action_manager.cpp`, `S19_ActionManager.json`, synthetic data) builds 8,124 scenes of real objects and asks 23 questions of one pair for the player, script and AI command sources, identical at O0, O2 and with the sanitizer. Every question has both answers. A branch listed below as having no vector is still unverified.
    - Port differences found and fixed: repair and resume ignored a shrouded target; the rider proxy of an attack was asked for any object without a proxy, not only for `SPAWNS_ARE_THE_WEAPONS` (found by reading; no scene tells the two apart).
    - No vector: the railed transport dock (module not ported), the snipe refusal of an empty rider change vehicle (the `RiderChangeContain` behaviour is not ported, so a port object never has that contain), an attack answered by a mob member or a rider in place of its holder, the shroud refusal of resume (the target is the player's own and sees itself), `ai_may_act_on`'s mapping of queries, and `retail-crc`.
    - The repair shroud check moved one older test: `dozer_build_sim` gave nothing a vision range, so the player's own building was shrouded and the bored dozer no longer repaired it. The building now has one. No scene asks about a player's own object that nothing sees, so that answer of `object_shroud_status` is unverified.
  - Gaps found outside the action manager, not fixed: `set_disabled_until` lacks the reference's `DISABLED_UNMANNED` handling (kills a car bomb candidate, clears veterancy and the auto heal upgrade, disables an overlord's rider); a garrisoned shooter's fire position is still the `garrison_fire_position` seam, so a garrison with armed occupants answers an invalid shot in a game. The harness avoids both.
  - One mutation run over `action_manager.rs`, 40 of 289 candidates: 34 caught, 6 survived. Four make no difference here (two unreachable `None` returns, the heal flag's initial value, the capacity flag of a neutral garrison already known to be empty). Two are gaps: the deck height refusal of an aircraft (no carrier in a scene) and the empty rider change snipe.
  - Next: wire the hunt.

### S20. Player command dispatch
- C++: `GameLogicDispatch.cpp` (1,855, partly client code). One or two workers. Also needs `CommandButton` and `CommandSet` INI (`PKT-091`, `PKT-092`).
- Oracle: feed message lists, Trace the result.
- Seen: a recorded command stream can drive the Rust sim.

### S21. Computer opponent
- C++: `AIPlayer.cpp` (2,950), `AISkirmishPlayer.cpp` (890). Three workers. Depends on teams and the script engine (`PKT-410`, `PKT-433`), which are not in this plan.
- Seen: skirmish against the computer.

## Order and parallel work

```
S0 ─┬─ S1 ── S2 ── S3 ── S4 ── S5 ── S6 ──┐
    ├─ S7 ─────────────────────────────────┤
    ├─ S8 ─────────────────────────────────┴─ S9 ── S10 ── S11
    ├─ S12 ─┐
    └─ S13 ─┴─ S14 (also needs S10) ── S18 ── S19 ── S20
S11 ── S15, S16      S14 ── S17      S19 + scripts ── S21
```

- Safe in parallel after S0: **S1, S7, S8, S12, S13**. S2 may start with S1 if S0 fixes the terrain trait.
- Later: S15 with S16; the classes inside S17 and S18.
- Not parallel: S2 to S6 share the pathfinder; S9 to S11 and S14 share the AI module.
- All slices tend to touch `sim/mod.rs` and `module.rs`. Parallel workers need separate worktrees and new files, with one coordinator doing the wiring.
- This list shows what dependencies allow. The current project habit is one worker at a time unless quota headroom is good.

## Cost and coverage

- First moving unit (S0 to S10): about 15 workers. Whole list: about 40 workers, roughly 12 to 20 million tokens, before rework.
- None of this proves replay parity. That also needs a map loader, `Object.cpp` and `Team.cpp` gaps, scripts, game start-up and the game-wide CRC, and Gate 0 is still open (`BASELINE.md`).
- The engine-swap check is not planned for these slices: the adapter cannot carry state this tightly shared (open item 10).
- Rust play-like tests are scripted scenarios compared with C++ traces. They are not games a person can play.

## Decisions for the owner

1. **Is this worth doing?** Open item 10 is unanswered: the AI port serves a headless simulator, not the playable game. S0 to S10 is a reasonable first stopping point.
2. **XferSave version** (open item 2). The AI makes it urgent: default Rust writes version 5, the reference writes and hashes 4. Recommended: match the reference build, or compare traces with `retail-xfer-save` semantics.
3. **Retail pathfinding and group quirks.** Recommended: port what the reference build runs (retail path with its fallback, retail groups) as the default. A fixed-only port would be simpler but could not match the reference.
4. **Computer opponents.** Keep S21 (and the script engine it needs) or drop it.
5. **Map files.** Should S1 include loading real maps, or stay on synthetic terrain until replay work is planned?
