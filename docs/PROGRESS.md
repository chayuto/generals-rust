# Progress toward the finished port

Finished means the whole game in Rust, playable on macOS first, with no C++ (`OPEN_DECISIONS.md` items 10 and 12; Windows and Linux are a planned extension, deferred),
reached in six stages (`FULL_PORT_PLAN.md`). What is left is in `STATUS.md`.

## Measured

Written by `python3 scripts/progress.py --record` from files in the repository; each run also
adds a row to [`progress_history.csv`](progress_history.csv), one per commit.

<!-- progress:begin -->
| Measure | Now | Done when |
|---|---|---|
| Stage 1 packets ported | 335 of 463 (72%) | all needed ones |
| Stage 1 C++ lines in ported packets | 298,163 of 358,029 (83%) | all needed ones |
| Corpus games matching over their whole length | 24 of 24 | all |
| Generated games matching over their whole length | 200 of 200 recorded | at least 200 recorded, all matching |
| Game-state markers still open in the inventory | 6 (and 0 not yet examined) | 0, or out of reach of every game |
| Rust lines in `crates/*/src` | 316,486 | - |
| of which client (`zh_assets`, `zh_client_core`, `zh_net`, `zh_render`, `zh_audio`, `zh_video`, `zh_app`) | 89,285 | the client's C++ (221,386 lines) rewritten |

Whole port, by C++ lines (rough: stage 1 from the manifest, stages 3 to 6 from the census in `FULL_PORT_PLAN.md` §2, stage 2 not measured): 298,163 of 600,115 lines are in ported code (**50%**). The 301,952 left would take roughly 91M to 136M tokens at the rate seen so far (300 to 450 per line); the client (stages 3 to 5) is 73% of them.
<!-- progress:end -->

## Stages

| Stage | State (2026-12-06) | What finishes it |
|---|---|---|
| 1. Simulation | Done 2026-12-13: 24 recorded, 300 generated and 24 scripted-order games match over their whole length; saves match on all 300 generated games; no game-state marker is reachable in skirmish. Campaign games against the reference are next (#104). | - |
| 2. Assets and client INI | Done: every retail archive, string table, layout, map, model, texture and client INI block reads, checked against the C++ parsers. | - |
| 3. Renderer | Working on macOS (Metal): terrain, water, roads, models, shadows, particles, effects and fog of war, compared pixel by pixel with the reference. Missing: bridges, reflections, the LOD preset, mips; battle views not compared. | the missing pieces, and battle views compared |
| 4. Interface and input | Working: menus, skirmish setup, command bar, radar, campaign and Generals Challenge, load/save/replay screens, victory and defeat; a skirmish plays by mouse and keyboard alone. | - |
| 5. Audio and video | Working: effects, voices, announcements and music; all 70 retail movies decode and play with sound. | - |
| 6. Network | Working: lockstep, LAN lobby, map transfer and dropped-player votes, tested between two copies over the real interface. | a game between two real machines |

## Rounds

| Date | Work | Tokens (workers) | Generated games matching |
|---|---|---|---|
| 2026-11-30 | Game generator, first-difference tool, triage | about 550k | 3 of 40 |
| 2026-11-30 | Round 1: assault transport, steering, wander, three script actions | about 600k | 8 of 40 |
| 2026-11-30 | Round 2: scripts told of special powers and upgrades; destroyed teams' scripts dropped at once; rebuild hole mask; no spark draws without particles | about 870k | 13 of 40 |
| 2026-12-01 | Round 3: per-frame object, random-draw and update-order tracers; `MobMemberSlavedUpdate`, `TEAM_WANDER`; pilots and crates check the controlling player; attackers return to the rebuild hole when its building dies; base regeneration runs while underpowered | about 1.4M | 21 of 40 |
| 2026-12-01 | Round 4: computer dozers build without judging the place; countermeasures need the upgrade; team queue loops skip the first team after a restart; height above terrain from the object's layer; garrison station bones; special powers start deliveries at the map edge; dropped missiles are fired | about 860k | 26 of 40 |
| 2026-12-01 | Round 5: a garrisoned unit's target range check uses the unshrunk goal range; pathfinder position and goal marks reach the ground at a bridge end | about 500k | 30 of 40 |
| 2026-12-01 | Generated games grown from 40 to 200 (stock engine, no tokens) | 0 | 126 of 200 |
| 2026-12-01 | Round 6: slaved drones scout to their master's path end; find-position counts destroyed objects; garrisoned range check; dead state notifies the script engine | about 900k | 142 of 200 |
| 2026-12-02 | Client, zero crates: A2 client INI (30 block kinds, 0 skipped; particle systems, FX lists and images match C++), A1 asset readers (`.str`, `.wnd`, visual `.map`, `.wak`, animated pointers; map chunks match C++), A3 bone catalogue checked on 1772 templates, R1 first part (`zh_client_core`: model state, pose and clock match C++) | about 1.3M | - |
| 2026-12-02 | Client, zero crates: R1 rest (animation choice, derived draw states, camera; animation matches C++ on every retail module), N1 and N2 (`zh_net`: packet codec, lockstep connection layer; match the C++ code byte for byte and in a lossy-network simulator), U1 (window tree and layouts match C++ on every retail `.wnd`). Fixes: hijack takes the vehicle by team change; object count notices only from the C++ call sites, heard in the same script update | about 2.2M | 143 of 200 |
| 2026-12-02 | U2 interface controls (all ten gadgets and input routing; 10,500 scripted events match C++ on every retail layout). Fix: a dead or observing player's team takes no unit. A build-placement fix that broke six games was reverted, and the gate now runs the 200 games before pushing | about 1.1M | 144 of 200 |
| 2026-12-03 | U3 first part (keyboard, mouse, key bindings, camera keys; 12,900 messages match C++). Renderer on Metal (`wgpu`, owner-approved): terrain mesh matches C++ on all 171 maps; W3D models match C++ on every model in use; a replay frame renders offscreen with textured models, player colours and the reference camera | about 1.0M | 144 of 200 |
| 2026-12-03 | Fixes: `buildBySupplies` uses the AI enemy for the supply choice and the script engine's skirmish enemy for the offset; a transport's riders are marked destroyed before they leave it | about 155k | 147 of 200 |
| 2026-12-03 | Input orders (selection matches C++ on 9,426 messages; placement and click orders unit-tested); renderer: live animation, turrets, attached models, water. Fixes: `guardSupplyCenter` enemy; `canDoSpecialPowerAtLocation` ported | about 1.0M | 148 of 200 |
| 2026-12-04 | Final stretch: text, menus and skirmish setup, sound (`zh_audio`), Bink movies (`zh_video`), LAN play in the app, campaign and Generals Challenge with their script actions, exact save and load, the generals' promotions and the rest of the command bar, load/save/replay screens, volume shadows, road junctions, tracers, smooth movement, frame rate 24 to 200 fps | about 7M | 148 of 200 |
| 2026-12-04 | Generated-game differences: night and snow maps, terrain height cache, shared partition search flag, Spectre gunship science, selection AI groups, jet dead-airfield states, reinforcement team activation, guard scan timing, jammed missiles, team targets, capture script action, CreateObjectDie handover, sniped pilots | about 4M | 174 of 200 |
| 2026-12-05 | All 200 generated games match: garrison fire-point range, KILL_GARRISONED, subdued passengers, rider disables, partial-clear shroud, worker construct order, defect goal, generic-script counts, live next-shot frame, snowy containers, parachute riders, last attacker handover; plus the Chinook combat drop, object-name transfer, group special powers, map preview markers, real-game README images | about 6M | 200 of 200 |
| 2026-12-05 | All 300 generated games match (seed 1: 200, seed 2: 100); human-order games 24 of 24; six saves load and play on matching; sim/mod.rs split 14,100 to 5,000 lines; MockSimApi retired; every campaign and challenge mission plays in the app; LAN over the real interface; the interface played by mouse and keyboard (build, train, select, attack, garrison, capture, hack, sell, repair, rally, waypoints, powers); victory and defeat windows; W3D emitters; radar events and the announcer | about 8M | 200 of 200, 100 of 100 |
| 2026-12-06 | Saves: 61 of 61 seed-1 games save at three checkpoints, load and play on matching (AI state objects, power, shots in flight, jet waypoints, mines, trains); the merge gate saves 17. Documents brought up to date | about 1.0M | 200 of 200 (and 100 of 100 seed 2) |
| 2026-12-10 | Saves: all 300 generated games save at three checkpoints, load and play on matching (script condition team, relation map order, EMP timers, a save that changed the game, rebuild flag, spawn order, wake frames, dock positions and approach count, runway reservations, an airfield being sold, guard re-entry); the merge gate saves 26 | - | 200 of 200 (and 100 of 100 seed 2) |

## Keeping this current

After each merged round the coordinator runs `python3 scripts/progress.py --record`, adds a
line to "Rounds", and commits this file with `progress_history.csv`.
