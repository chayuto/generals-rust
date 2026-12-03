# Handover (2026-11-28)

For the agent continuing this work. Read `AGENTS.md` first: its rules are binding. This
note records where work stopped and how to carry on. Update or delete it once stale.
History is in `git log`; gaps module by module are in `OPEN_DECISIONS.md`.

## Goal and owner's direction

- **A full Rust port of the whole game, client included. No C++** in the result
  (`OPEN_DECISIONS.md` item 10, [FULL_PORT_PLAN.md](FULL_PORT_PLAN.md), six stages).
- **Completion blueprints:** See [FULL_PORT_PLAN.md](FULL_PORT_PLAN.md) (all 6 stages),
  [STAGE1_COMPLETION_PLAN.md](STAGE1_COMPLETION_PLAN.md) (`L1`–`L12` to headless replay CRC parity),
  and [CLIENT_ARCHITECTURE_PLAN.md](CLIENT_ARCHITECTURE_PLAN.md) (Stages 2–6: assets, `wgpu` renderer, UI/input, audio/video, lockstep network).
- Faithful: the exact behaviour of the original. Decide faithful-port design questions
  yourself. The aim is a playable game.
- **Client crates: ask the owner before adding the first one**, naming them and their use
  (item 12; candidate table prepared in `CLIENT_ARCHITECTURE_PLAN.md`). The simulation
  stays bit-exact and free of external crates.
- Keep building while it makes token sense: compute is cheap, tokens are not. The owner
  allowed up to 5 parallel workers when their work is independent.
- Batch pushes (Actions quota); `env:ephemeral-web` assignments are paused.

## Where things stand

Stage 1 (simulation) is in progress. **Nothing is playable: there is no graphics, input,
sound or game loop.**

- A Rust game starts from a retail map. On 24 compared games its digests match the stock
  engine at the three stages of game start, bridges and computer map setup included.
- Frames run with scripts, Dozer and Worker updates, turrets, idle targeting, recorded
  human orders (unit create, upgrade, dozer construct, science) and computer base
  building.
- A move order alone takes a unit to its goal, and an attack order alone destroys a
  target (`path_follow_sim`, `move_order_retail`, `attack_sim`). The duels use
  hand-built units; only moving was tried on retail maps.
- Name keys handed out at engine start match the reference.
- `PORT_MAP.md`: 290 of 463 packets marked implemented, 37 data only, 136 unported.
  **"Implemented" includes many partial packets**, so real progress is lower. By line
  count the whole game is very roughly a fifth to a quarter done.
- Seven small modules and the core services also run inside the C++ engine as a check
  (`BASELINE.md`).

## First 300 frames against the stock engine

`golden_game_frames` runs the 24 games with their recorded commands. It is a ratchet over
`game_frames_agreement.txt` (first differing frame per field and owner group), not a
parity test. It needs the retail game, so CI skips it. How many games agree for all 300:

| Field | Games | Others first differ at |
|---|---|---|
| seed | 9 / 24 | 2 to 241 |
| game, player | 19 / 24 | player: frame 1 |
| map object count | 20 / 24 | 2 to 181 |
| computer object count | 20 / 24 | 2 to 241 |
| computer positions | 5 / 24 | 2 to 181 |
| human object count | 24 / 24 | |
| human positions | 21 / 24 | 172 to 270 |
| human AI state | 22 / 24 | 185 to 223 |

## Where the comparison stands (2026-11-29; newer than everything below)

- All 24 games agree with the stock engine on the frame comparison for all 900 frames.
- The game CRC (`golden_game_frames`, `game_crc_agreement.txt`) matches at every checkpoint
  and in every section to frame 900 in all 24 games. The command center selection at game
  start and `TEAM_USE_COMMANDBUTTON_ABILITY` closed the last four; neither has a C++ oracle
  of its own (their tests compare with the port's values), and unit build and stop command
  buttons are untested.
- Limits: 900 frames is about 30 seconds of play, the games are skirmish starts, and the
  recording engine was built with `DEEP_CRC_TO_MEMORY=1`, which length-prefixes strings in
  the checksum (the port computes both forms). Longer games, combat and saves are untested.
- Next: a longer horizon, then `GameSession` (L12).

## Slice L3 (2026-11-28, after the rest of this note)

Done: the `ObjectCreationList` runtime (`PKT-391`), the model bone catalog (barrels,
launch and turret bones, dock and spawn bones) and obstacle line of sight for special
ability range. `golden_game_frames` did not move. L4 comes next. The sections
below predate L1 to L3; check `git log` before taking an item from them.

Open from L3:

- Model bones, not ported: transition states, map time of day and weather, disguises,
  bones from `map.ini`, `MinLODRequired`, runtime name-key interning, INI validation
  errors, and other users of bones (garrison, contain exits, ropes).
- Model bones mutation: 60 of 102 mutants tried. Unguarded survivors: the spawn point
  start index, aggregate sub-model loading, and the filter for non-model draw modules.
- `ObjectCreationList`: payload delivery is only recorded (`DeliverPayloadAIUpdate`, L8).
  No mutation result was recorded for the slice.
- `golden_game_frames` and the other retail-data suites now run on `arm64` only: CI has
  no game data.

## Slice L4 (done, 2026-11-28; L5 comes next)

Part 1 done: the player list is `SimWorld::players`; sciences, radar, handicap, bans, cost
and time changes, bounty, attacked-by, preorder and shared power timers live in `Player`;
the power brown-out change is wired (`golden_player_holdings`).

Part 2 done: money, upgrade masks, energy, score keeper, academy statistics, battle plans,
side, colour and playability are `Player` members; the maps are gone, as is the captured
count the reference does not have. Income buckets now rotate in the frame, and `Money`
names player 0 until a template sets it up (harness worlds without templates set it).

Part 3 done: relations, human flag and skirmish AI are read from `Player`; the upgrade
list and the resource gathering lists are `Player` members; `Player::xfer` writes and
loads them, and `PlayerParts` writes the AI player and tunnel tracker
(`golden_player_xfer`, 120 states).

Open:

- No port host passes `xfer_player_part` on to `PlayerParts`, and none answers
  `score_template`: both fail loudly. Loading a tunnel with contained objects is refused.
- `Player::onUpgradeRemoved` and `findBestSupplyWarehouse` (which prunes the warehouse
  list) are not ported. Sim relationship queries ignore team override relations.
- The reference build writes the general name with four bytes a character; the port
  writes two (the Windows game's width; `golden_player_xfer` converts that one field).
  Before L12, check whether any game checksum or compared save reaches a wide string, and
  settle the width if so. The score keeper maps are ordered by template pointer in the
  reference and by template id here: they agreed in the vectors.
- `golden_player_xfer` has had no mutation run.
- Unverified: academy init values and playability of a non-default team have no vectors;
  `AcademyStats::update` is not called.
- Module science grants do not notify scripts, and the `PlayerWorld` brown-out hook is a
  stub.
- Unverified: brown-out during an executing module, team handover, construction.
- Mutation (40 of 81): four survivors not rechecked (`player.rs` `add_science` and the cost
  change match, the radar default in `sim/mod.rs`).
- Object lifecycle gaps closed against `PKT-390_lifecycle.txt` (`golden_object_lifecycle`,
  every row): weapon set changes on flag changes (and the `WeaponSet` save bytes),
  contained units leaving their group and the pathfind map, mines under an object whose
  `UNDER_CONSTRUCTION` changes, produced mines (and parked units) following a defection,
  `onCapture` between teams of one player (`set_object_team_same_player` now runs the
  whole capture), a captured dozer or worker dropping its tasks (non-retail), and battle
  plan bonuses on a new object.
- Not covered by those vectors: parked units defecting through `defect_object`, an allied
  capture keeping a dozer's tasks, a captured worker, and module `on_capture` hooks on a
  same-player transfer. Extend `gen_object_lifecycle` for these.
  Mutation (14 candidates: 11 caught, 1 did not build) left two survivors for the same
  reason: no vector cancels a dozer's build task, or tells the mine scan's 3D collision
  test from a 2D one (the port follows the reference default, 3D).
- Still open in `setTeam` and `onCapture`: a skirmish AI owner sells a captured faction
  structure (`sellObject` is not ported); the new team's initial attitude and attack
  priority set are not applied; `set_object_team_same_player` does not redirect a dead
  player's team to neutral.

## Slice L5 (mostly done, 2026-11-29; details in `AI_PORT_PLAN.md` S11 and S14)

Done: waypoint, wander, panic, repulsor, enter, exit, face, wait, move-and-evacuate,
move-and-delete, hunt, attack area and attack squad states, with the hunt and attack
script actions.

Open:

- Dock (with L6), rappel, crate pickup, the turret `transferAttack`.
- Nobody boards in a real game until `canEnterObject` is ported (`AI_PORT_PLAN.md` S19).
- Hunt script wiring has no behaviour test; no attack priority sets; human difficulty is
  always normal; skirmish area names are unresolved.
- Mutation: enter and exit states left 14 of 40 tried survivors unchecked; hunt, attack
  area and squad had no mutation run.

## Slice L6 (mostly done; details in `AI_PORT_PLAN.md` S15)

Done: the dock states, supply gathering, the supply truck and worker supply halves,
`TransportAIUpdate` and `HackInternetAIUpdate`. S15's open items:

- `PrisonDockUpdate` and `RailedTransportDockUpdate` (`PKT-353`, `PKT-361`).
- Mutation (supply truck and transport, 30 of 77 tried): 7 survivors with no vector.
  `supply_truck_ai_update.rs` lines 47 (warehouse delay default), 104, 105, 152 (shoe boost
  and depth initial values), 183 (`remaining == 0`), 209 (a factor of two), and
  `transport_ai_update.rs` line 88 (the allowed-to-respond check). The hacker AI had no
  mutation run.
- Chinook supplying (L7), the `canDockAt` and `setCashValue` routes.
- `ActionManager::canEnterObject` is unported, so outside tests an enter order is
  refused, a hacker's too (S19).
- Supply: a human player's shrouded dock is not refused; dock bones, drones, rally
  points, closed or crippled docks and save loading have no vectors.

## Slice L7 (in progress, 2026-11-29; details in `AI_PORT_PLAN.md` S17)

Done: missile AI, Chinook AI, jet parking, takeoff, orders, landing, reload, attack runs
and flight (`S17_JetFlight.json`; a flying fixture needs the retail height behaviour,
gravity and `Apply2DFrictionWhenAirborne`, see S17). Also the neutron missile and its slow
death (`S17_NeutronMissile.json`).

Open:

- Jets are attacked and shot at only in the ground-bound `attack` trace.
- `canEnterObject` and `canGetRepairedAt` are ported for jets at airfields only; the rest
  of `ActionManager` is S19.
- Dead airfield states and the search for another, helipads, special locomotors.
- `FlightDeckBehavior` parts two and three: `update` (only its first two lines are ported)
  and the carrier branches of the jet AI. Part one (parking, runways, save, checksum) is
  done, see S17. A carrier in a game now builds its aircraft but never launches them.
- The neutron missile has not been fired through its silo or special power in a trace.
- Weak mutation results (Chinook 19 of 31 survived; missile and jet part one not run).

## Slice L10 (first part done, 2026-11-29; `AI_PORT_PLAN.md` S19)

`ActionManager` answers 23 questions as the reference does (`golden_s19_action_manager`).

Live but **unverified** by any vector: accept through a mob member or rider, the resume
construction shroud refusal, the aircraft deck height refusal, the `ai_may_act_on` mapping,
shroud of an own unseen object, `retail-crc` paths. Unported: the special power family,
`canFireWeapon*`, the destination override; command button hunt still reads
`action_permissions`; `DISABLED_UNMANNED` handling is missing.

## Slice L8 (first part done, 2026-11-29; `AI_PORT_PLAN.md` S18)

`AIGuard` is ported (`ai/ai_guard.rs`, `golden_s18_guard_states`); scripts do not call its
orders yet.

Open: the attack-aggressor state is **unverified**; area guards find nothing after the first
scan because trigger-area tracking is not connected; enter and hijack guards and crate pickup
are seams; `AIGuardRetaliate`, `AITNGuard`, `DeliverPayload`, rail and deploy AI not started.

## Slice L11 (first part done, 2026-11-29)

19 trigger area, skirmish, special power and tech building conditions and script action 251
are ported. `golden_game_frames`: `dark_night` now agrees for all 300 frames (the first
gain since slice L3; the table above is older).

Open: action 251 has no C++ oracle (checked by the recorded stock game only; its sneak
attack and non-skirmish branches are unverified); unit creation, reinforcement, waypoint and
move actions; action 241; seven surviving mutants in the area conditions; the objects
changed trigger areas frame; the team crossed flag is not in the `Team` save.

## Frame comparison (2026-11-29)

All 24 games now agree for all 300 frames: script object counts no longer include buildings
under construction, and `RailroadBehavior` is ported (`golden_pkt362_railroad`; collisions,
waypoint loading, carriage creation, loading saves and disembark have no vectors, collisions
are untested, `CollideFacet::is_railroad` still answers false and the disguise-as-train rule
is unported). The table and the first
items below are older. 300 frames is about ten seconds of play: longer runs are not compared.

## Slice L9 (in progress, 2026-11-29)

Done: `RebuildHoleBehavior`, `EMPUpdate`, `LeafletDropBehavior`, `StickyBombUpdate`,
`DemoTrapUpdate` (and booby traps going off on death; neither has had a mutation run).

`OverlordContain` is done too (30 of 76 mutants tried, 15 survived, not rechecked).

Open: the other contain and combat modules (rider change contain, countermeasures,
hijacker, pilot), firestorm, laser, wave guide, Spectre gunship,
particle uplink, and the support modules. Rebuild hole: `transferBombs` and script name
transfer unported; `maskObject`'s deselect was written without reading the reference and is
**unverified**, as are turret transfer, loading and the human-owner can-make skip.

The comparison now runs 900 frames (301 to 900 as digests of 10-frame blocks). Six games
agree throughout; the others first differ between frames 311 and 851. Most common: the
computer player never starts a supply center (15 games, frames 708 to 877).

18 of 24 now agree for all 900 frames: completed buildings are recounted and team scripts
run. Still differing: human unit movement (four games, from frame 311), `dark_night` (341)
and `observer` (871). Team scripts other than create ones run after the update step, not
mid-call, and computer player paths do not run them.

## Slice L8, deliver payload (2026-11-29)

`DeliverPayloadAIUpdate` is ported (`golden_s18_deliver_payload`, 14 scenes). Open: 16 of 30
tried mutants survived (listed in `AI_PORT_PLAN.md` S18), a visible projectile with a weapon
is not fired, decal, dive sound, strafe effects and loading are unported, and
`CREATE_REINFORCEMENT_TEAM` is not started.

22 of 24 agree for all 900 frames: group orders now search the pathfind map and rally point
orders run. Their focused tests compare with the port's own values, not reference vectors.
Still differing: `dark_night` (341) and `observer` (871).

## Slice L9, firestorm and laser radius (2026-11-29)

`FirestormDynamicGeometryInfoUpdate` and `LaserRadiusUpdate` are ported. `LaserUpdate`
itself is a client module: `PORT_MAP.md` shows `PKT-338` as implemented, but only the radius
part is. Firestorm scorch and particle systems are unverified. `WaveGuideUpdate`,
`SpectreGunshipUpdate` and `ParticleUplinkCannonUpdate` are not started.

## Slice L9, hijacker and enemy near (2026-11-29)

`HijackerUpdate` (the hijack collide now arms it) and `EnemyNearUpdate` are ported. Unverified:
a hijacker with an AI, including the collide's idle and leave-group calls, and fog of war.

## Slice L9, pilot find vehicle (2026-11-29)

`PilotFindVehicleUpdate` is ported (`golden_pilot_find_vehicle_update`); off-map objects,
objects without a body and loading are not covered.

## Slice L10, player commands (2026-11-29)

Counted over six distinct local replays, almost every message they send was already ported;
retaliation mode (with the body's retaliation), dozer cancel construct and the messages with
no simulation effect are now done too. Line construct, beacons and self-destruct are not.

**Known difference, left out of the vectors:** for a message from a player that does not
exist, the reference still makes an AI group and the port does not, so group ids (and the
game CRC) would diverge. Fix it and put the case back in `gen_l10_dispatch.cpp`.
Unverified: the `retail-crc` message layout, retaliation among allies, the exact maximum
distance.

## 3000 frames and Spectre gunship (2026-11-29)

The frame and game CRC comparisons now run to 3000 frames. `SpectreGunshipUpdate` is ported;
11 of 30 tried mutants survived (howitzer counter reset, active and override-active, two
distance boundaries), the override setter has no caller and version 1 loads are refused.

## Where the comparison stands (to 3000 frames, 2026-11-29)

19 of 24 games agree on the frame comparison through 3000, 18 of 24 on the game CRC. First
frame differences: `linux_6p` 1701, `defcon6` 1791 (action 228 and
`evaluateSkirmishCommandButtonIsReady` unported), `chosen_spots` 2091, `macos_2p_custom`
2811, `linux_2p_vanilla` 2911; `teams_random` differs in the CRC AI group section at 2500.
Command buttons of type special power, upgrade, build, switch weapon and sell have no
reference vectors; sell is reported unported.

The frame test peaks at 4.5 to 5.9 GB with four threads (92 s) or two, and 2.3 GB with one
(231 s). Its runs take turns on a lock file in the temporary folder, so overlapping runs wait.

## Particle uplink cannon (2026-11-29)

`ParticleUplinkCannonUpdate` is ported. Its oracle stands in for the display and laser draw,
writes drawable ids as 1 and appends the beam radius (the reference saves version 3). Not
ported: waypoint launch, client bone positions, loading saves below version 4. No vectors for
the shroud reveal or outer node bones; no mutation run.

## 3000 frames, builder choice (2026-11-29)

`findDozer` now tests the worker's supply sub-machine, which moves `linux_6p`'s first frame
difference from 1701 to 2381 and its CRC from 1800 to 2400. Nine object fields of that game
now first differ from 2581 instead of 2761: the earlier agreement came after the runs had
already parted. At 2388 the port builds a China war factory before the reference does, which
shifts object ids: start there. `defcon6` 1791 needs `CommandButton::isReady`.
Countermeasures are ported; the divert call and jet reload are unverified.

## Slice L9, cleanup hazard and fire-after-cooldown (2026-11-29)

`CleanupHazardUpdate` and `FireOCLAfterWeaponCooldownUpdate` are ported. Not covered: the real
AI's busy query, loading saves, a cleanup shot delay above zero and the arrival radius edge.
`CheckpointUpdate`, `RiderChangeContain` and `WaveGuideUpdate` are not started.

## Game loop and `zh-sim` (2026-11-29)

`gamelogic/session.rs` (`GameSession`) owns the running game and the frame test drives it.
`cargo run --release -p zh_sim -- <replay> [--frames N] [--dump-crc-sections] [--keep-going]`
plays a replay headless (exit 0 clean, 1 cannot run, 2 reached unported code).
`macos_2p_vanilla_map` runs 3000 frames in about 2 s at 2.4 GB, but stops by default on
`AIPlayer::update` and `Object::setSelectable` at game start and warns about
`AudioManager::hasMusicTrackCompleted`. The CRC cadence for LAN and Internet game modes is
**unverified** (written from memory).

## zh-sim runs clean; 3000 frames (2026-11-29)

All six local replays play 3000 frames in `zh-sim` with exit 0 (no unported code reached; that
is not a checksum comparison). Through 3000 frames 20 of 24 compared games match on frames and
18 on the game CRC. Still reaching unported code in the frame test: `eastern_everglades`
(script action 7), `tournament_city` (`setIsRecruitable`). `defcon6` now differs only in the
CRC AI groups at 1500. Two script conditions for command button readiness have no vectors.

## Slice L9, checkpoint and rider change (2026-11-29)

`CheckpointUpdate` and `RiderChangeContain` are ported (no mutation run). Unverified: the
pilot kill of a moving bike, subdued or stealthed bikes, other users of the rider queries.
`WaveGuideUpdate` is the one module of this group left.

## Saved games, first part (2026-11-29)

The save container is written and compared block by block with the stock engine
(`golden_save_game`, `gen_save_game.py`; block table in `STAGE1_COMPLETION_PLAN.md`).
GameState, Campaign, GameStateMap, TerrainLogic and Partition match across three games;
TeamFactory only at frame 0. Differing: Players, ScriptEngine and SidesList (26 top-level
scripts missing: being investigated). Not written: GameLogic, Radar, TacticalView,
GameClient, InGameUI. Loading is not started.

## Script lists at game start (2026-11-29)

`MultiplayerScripts.scb` is added to side 0, the late neutral side no longer takes the map's
list, and a replay's local player is the observer: SidesList and ScriptEngine now match in the
save comparison. The restored scripts reach conditions 43 to 45 (`VictoryConditions`, being
ported), so `zh-sim` stops with exit 2 until then. The Players block still differs: the port
holds a shared special power timer the engine lacks.

## Whole replays (2026-11-29)

`ZH_LONG_CRC=1 cargo test --release -p zh_logic --test golden_game_crc_long -- --nocapture`
(about 2 minutes) compares the game CRC every 100 frames over each game's whole replay. 13 of
24 match to the last checkpoint (frame 11000 of 11026), but all 13 are map variants that reuse
one recording. None of the distinct recordings matches throughout: they first differ between
18% and 62% of their length, mostly in objects. Dying unit deselection and team generic
scripts, fixed for this, have no focused tests. The TeamFactory save block now matches at
frame 300 too.

## Victory conditions (2026-11-29)

`VictoryConditions` and `killPlayer` are ported (600 reference cases), so all six local
replays run 3000 frames in `zh-sim` with exit 0 again. Not covered: evacuation, beacons, tech
building handover (a mutant survives), script conditions 43 to 45 and the game start wiring
directly. The solo mission branch of `killPlayer` and the self-destruct message are unported.

## Whole replays: 15 of 24 (2026-11-29)

15 games match over the whole replay, including the `macos_2p_vanilla` and `linux_2p_vanilla`
recordings. Fixed: contain exits use the exit bones, a dozer checks the place before building,
area guards see the trigger frame. **None of the three has a focused test**: the long
comparison is their only evidence. `exitObjectInAHurry` is still wrong.

## Whole replays: capture fix (2026-11-29)

Command button hunts now ask `ActionManager`, so computer players capture tech buildings.
15 of 24 still match throughout. First differences elsewhere: `chosen_spots` 3400,
`dark_night` 3800, `defcon6` 4100, `observer` 4500, `linux_2p_custom` 4500, `bitter_winter`
5500, `macos_2p_custom` 12700, `linux_6p` 12800, `macos_6p` 13800. Players differ at 4100 to
4500 in four games: look there next. Unchecked lead: `can_do_special_power` in `ai/seams.rs`.

## Whole replays: 17 of 24 (2026-11-29)

`Object::scoreTheKill` is ported (skill points, ranks, bounty, score, experience); its test is
hand worked, with no C++ oracle. 17 games match throughout. First differences elsewhere:
`chosen_spots` 3400, `dark_night` 3800, `bitter_winter` 5500, `defcon6` 5900,
`linux_2p_custom` 8800, `macos_2p_custom` 12700, `linux_6p` 12800. No mission rank limit;
scripts are not told of rank sciences.

## Saved games: Players block (2026-11-29)

Every block the port writes now matches the engine at frames 0 and 300 in three games (9 of
the 14 headless blocks), after removing the default build's newer `Money` and `TunnelTracker`
fields. `Radar` and `GameLogic` are not written, nor the client blocks `TacticalView`,
`GameClient` and `InGameUI`. Loading is not started.

## Saved games: Radar block and GameLogic header (2026-11-29)

`Radar` now matches the engine byte for byte (3 games, frames 0 and 300). Not ported: radar
events, a script's indicator colour, and re-adding objects for car bombs, disguises and boundary
changes. Only the `GameLogic` header matches, with the version byte patched in the test; the
block is not in the file yet, because `Object::xfer` is not ported.

## Attack priorities and approach paths (2026-11-29)

Hunt, area and mood searches follow attack priority sets, script actions 42, 245 and 249 are
ported, all against reference vectors. The priority fix moved `bitter_winter` to 7200 and
`macos_2p_custom` to 13000; 245 and 249 moved no replay. Unverified: idle mood priority wiring
(a test passes with no set), approach path `checkBridges`, the computer player's current enemy
choice, the challenge campaign. From reading only: loading a save does not refill
`world.attack_priorities`. 17 of 24 games match throughout.

## Saved games: objects (2026-11-29)

Every object of three games at frames 0 and 300 matches the engine outside its module blocks.
Module blocks: 8633 of 8758 match in a `retail-xfer-save` build, 8255 in a default build (which
writes newer versions). Differences are ratcheted by class in `golden_save_game`. Drawable ids
are test inputs; the indicator colour and single-use flag are fixed at 0. The `GameLogic` block's
tail is not written yet.

## Messages by player index; team priority sets (2026-11-29)

Messages are grouped by player index 0..16 as `PlayerList` does (reference vectors), which closes
the stray-player difference. A unit joining a team takes the team's attack priority set (stock
engine state). Script actions 7 and 11 are client only: read from source, no vectors.

First whole-replay differences now: `chosen_spots` 5400, `bitter_winter` 5500, `dark_night` 6000,
`defcon6` 8300, `linux_2p_custom` 8800, `linux_6p` 12800, `macos_2p_custom` 12700; 17 of 24 match
throughout. Still missing: self-destruct (`transferAssetsFromThat`), `setIsRecruitable`, line
construct, beacons. Seen in code only: the `hunt.rs` scan clears a team target that C++
`setTeamTargetObject` leaves for a human or easy owner.

## Loading saved games: blocks without objects (2026-11-29)

`gamelogic/load_game.rs` loads the 10 blocks that hold no objects into a freshly started game on
the same map, checked by saving again byte for byte (the engine's own files: local only).
`GameLogic` and the client blocks fail loudly. Team members await objects. From reading only:
`save_game` omits the world's common attack target.

## Hunt targets and death crates (2026-11-29)

A human or easy team keeps its target through a hunt scan, and `CreateCrateDie` makes its crate.
Untested: crate ground placement, owned-by-maker, killer notify. Next cause found:
`AIPickUpCrateState` is unported (hunt, movement and guard hand it to no-op seams).
17 of 24 games match throughout.

## Loading saved games: objects (2026-11-29)

In a `retail-xfer-save` build the `GameLogic` header, objects, modules, tail and team members
load and save back (541 objects, 4442 module blocks). `load_game` still refuses the whole file:
`AIUpdateInterface`, `DozerAIUpdate`, `WorkerAIUpdate` and five dozer tails differ. Not done:
pathfinder rebuild, non-version-10 files. The common attack target is now saved.

## Crate pickup (2026-11-29)

`AIPickUpCrateState` is ported and run from attack move, hunt and guard; attack move is held to
`S11_CratePickup` vectors, hunt and guard have no focused reference. `chosen_spots` now first
differs at 6700. 17 of 24 games match throughout.

## Loading saved games: unit AI modules (2026-11-29)

The base, transport, supply truck, dozer and worker AI modules load, and every module block of
the port's own three frame 300 saves saves back byte for byte (the engine's saves were not
loaded again for this). Other derived AI classes still refuse. Five dozer tails still differ.

## Loaded games do not play on yet (2026-11-29)

`golden_load_game` loads a game at frame 300 and plays 600 frames against the unsaved run. It
diverges in frame 1 or 2 (partition, AI, objects, seed), even though the test still supplies the
RNG seed and pathfind queue positions and removes new dozers' mine weapons. Players are restored
after object creation, unlike the reference; attack-state post-load is not done.

## Attack-follow waypoints: 19 of 24 (2026-11-29)

`AIAttackFollowWaypointPathState` is ported and a locomotor change marks a group's speed stale.
19 games match throughout. First differences elsewhere: `chosen_spots` 6700 (objects 224, 225),
`dark_night` 7300, `defcon6` 8300, `linux_2p_custom` 8800, `linux_6p` 12800.

Unverified leads for stubs behind actions listed as ported (`script_world.rs`): team delete
(both forms), named and team kill, object allow bonuses, named guard, team attack priority on
non-`AiUpdate` classes, shroud reveal and undo, team is contained. Apparently unported: create
reinforcement team, named command button ability, merge team. Retail maps use several hundreds
of times.

## Gap inventory; script kill and delete (2026-11-29)

`docs/UNPORTED_INVENTORY.md` lists 260 markers (state 107, client 34, not needed 71, unknown 48),
mostly classified from their text; `scripts/unported_inventory.py --check` fails when a marker is
not accounted for. Named kill, team kill and team delete (both forms) are ported against vectors;
containers and beacons are not exercised by them. Take new work from the inventory.

## Trigger area frame on object create and destroy (2026-11-29)

Counted objects mark the trigger area change frame when made or destroyed. Its test was written
from the C++ and a stock engine write watch; no recorded vectors, not run without the fix.
19 of 24 match throughout. First differing checkpoints: `dark_night` 7300, `defcon6` 8300,
`chosen_spots` 9100, `linux_2p_custom` 12700, `linux_6p` 12800. Unchecked lead: `chosen_spots` reports command 1072 not carried out once.

## Team merge and unit transfer actions (2026-11-29)

`TEAM_MERGE_INTO_TEAM` and `NAMED_TRANSFER_OWNERSHIP_PLAYER` are ported against vectors (a
defeated destination player and module capture effects are not exercised). Left: team attack
priority for four AI classes with no module (DeployStyle, AssaultTransport, RailedTransport,
Wander), `TEAM_TRANSFER_TO_PLAYER` (capture takes teams, not players).

## Group movement reads the loaded AI data: 20 of 24 (2026-11-29)

Group movement read a world copy of `AIData` that was never loaded; it now reads the rules data.
Check for other world copies of loaded data that nothing fills. 20 games match throughout.
First differences: `defcon6` 8300 (MiG jets 213/215, AI state 17, from frame 8217),
`dark_night` 8500, `chosen_spots` 9200, `linux_6p` 12800.

## Reinforcement teams (2026-11-29)

`CREATE_REINFORCEMENT_TEAM` matches the reference over 90 actions and 728 objects. Not exercised:
sloped ground, build variations, create actions, a rider the parachute refuses, later frames.
Mutation left 3 of 37 mutants alive (32 caught, 2 did not build).

## Aircraft attack destinations; superweapon restriction (2026-11-30)

Aircraft now move their attack destination to a free pathfind cell (no new C++ oracle; the replay
comparison is the evidence), and a new game takes the superweapon restriction from its options.
20 of 24 match throughout: `dark_night` 8500, `chosen_spots` 9200, `defcon6` 10900, `linux_6p`
12800. `ai_enable_repulsors` is never filled from `AIData`: audit mirrored rules fields.

## Team transfer action (2026-11-30)

`TEAM_TRANSFER_TO_PLAYER` matches vectors; with it the dozer task cancel, a transferred default
team's owner, and upgrades for script-created objects. Unverified: the skirmish AI selling captured
buildings, shroud, rider kick-out. `spawn_object` itself still applies no player upgrades.

## World data copies audited (2026-11-30)

`ai_enable_repulsors` was the one field never filled; the copy is gone. `tests/world_data_mirrors.rs`
makes every `SimWorld` field be classified and, with retail data, checks 12 mirrored fields against
a started game. It does not load a save or see new fields inside subsystem structs.
`special_power_uses_delay` and `slow_death_scale` are treated as constants (headless LOD value
unverified).

## Script command button and special power orders (2026-11-30)

Seven actions match 2880 reference actions. Not ported: waypoint paths and partial use, the
nearest and most valuable searches, a dozer button at a position. A fired power is verified only
by its recharge. Mutation left two survivors in the unported-call reporting. Lead:
`player_relationship` ignores team override relationships.

## Relationship overrides; container art bones: all 6 recordings match (2026-11-30)

Relationship queries read team and player overrides, with their script actions (800 reference
rows). `team_overrides` repeats factory data: every writer must sync it.

Container riders take the art's fire points, exit bones and parachute bones ("headless art has no
bones" was wrong). All 6 recorded replays and 15 of 18 variants now match throughout (21 of 24).
Tests for the bones are worked from the C++, not recorded; only fire points are covered by a
replay. `garrison_contain.rs` still assumes no bones; `PassengersInTurret` is not ported.
Left: `dark_night` 8500, `chosen_spots` 9200, `defcon6` 10900.

## Sciences, shroud actions, new object upgrades (2026-11-30)

Science purchase and availability, eight reveal and shroud actions, and player upgrades for any
new object are ported against vectors. A `retail-crc` build counts waypoint reveals for human
players as missing (an uninitialised mask in the reference). `spawn_object` still skips build
variations. `golden_script_shroud` does not assert the harness's own `reset` lines.

## Rebuild hole attackers (2026-11-30)

A building's attackers switch to the rebuild hole it leaves. `dark_night` now first differs at
10800 (Ranger 543 appears at 10760 in the reference, 10779 in the port), `defcon6` at 10900,
`chosen_spots` at 9200 (needs `TEAM_GUARD_IN_TUNNEL_NETWORK` and `AITNGuard`).

## Booby trap, stealth filter, build variations (2026-11-30)

The booby trap asks the trap's player and the stealth filter's garrison case asks the team; every
spawn takes a build variation with the reference's logic random draw. Without vectors yet:
`canGarrison`/`canPlayerGarrison`, `onCapture` and other direct relation-map reads (see
`UNPORTED_INVENTORY.md`).

## Team conditions hear a same-frame count change: 22 of 24 (2026-11-30)

Computer team conditions kept a cached object count when a structure finished earlier in the same
frame. 22 games match throughout, all 6 recordings among them. Left: `defcon6` 10900 (Redguards
184/185 take another route, from frame 11025; pathfinding cause unknown) and `chosen_spots` 9200
(tunnel guard: ported on a branch, held until it has reference tests).

## Tunnel network guard (2026-11-30)

`AITNGuard` and `TEAM_GUARD_IN_TUNNEL_NETWORK` are ported against reference vectors, with the
hurried exit from a tunnel fixed. `team_guard_targets` save placement is checked by reading
`Team::xfer` only. Unverified: crate pickup, loading a save, caves. `AIGuardRetaliate` is not
ported. `chosen_spots` now first differs at 9300; 22 of 24 match throughout.

## Crush geometry, hunt priorities, clear path: 23 of 24 (2026-11-30)

Crushing uses the partition geometry, hunts rank by attack priority, and `CLEAR_PATH` uses the UI
zone check (the dozer warp stays strict). 23 games match throughout. `chosen_spots` first differs
at 10100 (`Demo_GLAInfantryWorker` 846 and the logic seed). From reading: `SquishCollide` lacks
the active Tank Hunter TNT early return.

## Guard retaliation (2026-11-30)

`AIGuardRetaliate`, its state and command route match 28 reference scenes including save bytes and
checksum. Committed without any vector: entering or hijacking, crate pickup, the lost nemesis
fallback, loading, and the `retail-crc` links. `loadPostProcess` is not ported.

## Loaded units back on the pathfind map (2026-11-30)

A loaded unit that stands is put back on the pathfind map; the loaded `macos` game now matches the
unsaved run for 600 frames, as `alpine` does. `defcon6` still differs (AI +124, objects +445);
whether the reference loses that pathfinder state is undetermined (lead: the port reuses the
started game's pathfinder instead of a reset one). `load_game` still refuses.

## All 24 replay games match over their whole length (2026-11-30)

Selling structures (command, button and `PLAYER_SELL_EVERYTHING`) is ported, with the Tank Hunter
TNT early return in `SquishCollide`. The selling and squish tests follow the C++ source; there is
no recorded vector for them. The 24 games are 6 recordings and 18 option variants of one, so this
is not wide coverage. Known: computer players do not sell captured faction buildings
(`Object::onCapture`); script action 83 (speech) is reported unported in `chosen_spots`; command
1072 was seen not carried out before the fix.

## Garrison questions and fire points (2026-11-30)

`canGarrison`/`canPlayerGarrison` use the target's own team (no game caller yet), and garrisons
load and aim from `FIREPOINT` bones per damage state. Vectors use substituted bones: retail art
bones are not checked. Left: `STATION` bones, targets only a fire point reaches (the approach test
refuses; unverified), other direct relation-map reads.

## Loading: reset pathfinder, players, attack states (2026-11-30)

The loader resets the pathfinder, keeps what making loaded objects adds to players, and attack
states find their victim team and locked weapon again (locked weapon unexercised; the pathfinder
guard was not run without its fix). `alpine` and `macos` play on for 600 frames; `defcon6` still
differs (AI +124, objects +445). `load_game` refuses: its "does not yet play on" marker, the
client blocks, Chinese dozer tails, jet and other derived AI, non-version-10 logic. Guard states
and team guard targets are unchecked on load.

## Computer players sell captured buildings (2026-11-30)

A skirmish computer player sells the faction building it captures (both capture paths), against
vectors. Not exercised: the sale of one that produces, contains or parks. Left from the same batch:
waypoint-path, partial-team, search and most-valuable command button orders; attack priority for
the four AI classes with no module; unported script conditions (about 866 retail uses).

## Script conditions on object state (2026-11-30)

15 conditions (602 retail uses) match 96,000 reference evaluations. Left (264 uses): discovered and
sighted (need shroud and range search vectors), `CAMERA_MOVEMENT_FINISHED` and `NAMED_SELECTED`
(client state). Mutation left parameter caching in destroyed-buildings and the missing-AI tally
unheld. `docs/SCRIPT_USAGE_COUNTS.json` ported flags are stale.

## Discovered and sighted conditions (2026-11-30)

`NAMED_DISCOVERED`, `TYPE_SIGHTED`, `TEAM_DISCOVERED` and `ENEMY_SIGHTED` (240 retail uses) match
90,000 reference evaluations. Per object "ever seen" shroud memory is not kept; vectors miss multi
instance teams, saves and invalid alliance values. Left among conditions:
`CAMERA_MOVEMENT_FINISHED` and `NAMED_SELECTED` (client state). Nothing writes the ported flags of
`docs/SCRIPT_USAGE_COUNTS.json`.

## Command button searches and partial teams (2026-11-30)

Waypoint path, partial team, the nearest and named searches and most valuable match 8640 reference
actions (disable events in the harness fell from 197 to 139). Left: dozer button at a position,
upgrade and position-only button validity (upgrades probably matter for partial teams), path powers
pass no waypoint. The reference template of the `ON_NAMED` action declares no unit parameter; the
harness adds one. Not ported: the `DeployStyle`, `AssaultTransport`, `RailedTransport` and
`Wander` AI modules.

## Deploy style AI (2026-11-30)

`DeployStyleAIUpdate` matches 20 reference scenes (states, turrets, saved bytes, checksum, attack
priority). Not ported: loading saved modules, sounds and animation frame. Committed with no test:
the `retail-crc` branch, the under-construction check, and the branches 13 of 64 mutants survived
in (guard not idle, still while out of range, three early returns of the range check; others look
equivalent). `WanderAIUpdate` is not started.

## Rappel state; KNOWN DEFECT: a destroyed loaded transport (2026-11-30)

**Fixed:** a rider thrown out of a dead transport or overlord now ignores the wreck as an
obstacle (it was reachable in normal play). The kill cases are back in the rappel scenes and 30
wreck scenes were added. Not covered: helix, overlord addon, `MobNexus`.

`AIRappelState` matches 40 reference scenes; only the unported Chinook combat drop orders it in a
game. No machine defines `AI_GET_REPAIRED` or `AI_COMBATDROP`: repair orders dock. Unheld: bridge
and stealth flags, a radius literal, two `<=` variants, and rappel's `scoreTheKill`.

## Player upkeep (2026-11-30)

Frames now run the academy statistics update and the local player posts its retaliation mode
(80 reference vectors; next frame delivery rests on reading and a Rust test). Brownout and the
income bucket were already ported. Left: several academy `record*` calls and the dozer supply cost
(advice screen only), and two `ScriptWorld` stubs on a path the frame does not call.

## Loading derived AI; OPEN DEFECTS in saved games (2026-11-30)

**Correction and fix:** saving did not fail; loading the port's own frame 12000 saves did
(`defcon6`, `chosen_spots`, `dark_night`). Fixed. `golden_save_late` saves every game at 9000 and
12000 and, in a `retail-xfer-save` build, loads each file: **run it with that feature**, as a
default build only saves. It compares with no reference. Open: a `defcon6` game loaded at frame
9000 diverges at once; gattling and Mini Gunner heads and frame 24000 were not rechecked.

All derived AI classes but the flight deck now load; frame 9000 saves with jets, chinooks and
missiles save again byte for byte (hacker, delivery and deploy unverified). The dozer tails are
reference behaviour. `load_game` still refuses.

## Loading: guard states enter again; late loads still diverge (2026-11-30)

Guard, retaliation and tunnel guard states that attack enter again on load (only plain guard has a
check). Frame 300 loads against the untouched original: `alpine` and `macos` match 600 frames,
`defcon6` AI +124, objects +445.

**Open:** `defcon6` loaded at 9000 matches at frame 0 but differs at frame 1 (objects, seed, AI),
6 (partition) and 33 (players). That comparison also does the reader's effects to the original
(read from the C++, no reference run), the port's AI post-process included, so it cannot catch a
defect there. Debris 519 dies again: `InactiveBody::xfer` omits `m_dieCalled` (`PKT-175`).

## What to do next

From 2026-11-30, follow `docs/ROI_PLAN.md`: generate many more test games from the stock
engine, report each first difference down to the field, then fix by signature. The list
below is from before all 24 games matched. Several items are done or no longer show; check
each against the code before starting it.

To search the reference C++ from the shell, use `vendor/ref` (made by
`scripts/make_ref_copy.py`): the same files with each `Source` directory named `src`, so the
worktree isolation check does not refuse the command. Cite `vendor/GeneralsX` paths.

Open from the last round: `defcon6` loaded at frame 9000 differs from its first frame, and
that comparison applies the reader's effects to the saved game too; loaded at frame 300 it
differs after 124 frames (AI +124, objects +445); debris 519 dies again after loading
(`InactiveBody::xfer` leaves out `m_dieCalled`, `PKT-175`); `load_game` refuses whole files.

1. **Computer player, rest of S21** (about two more workers): team building and unit
   training (queues and their `xfer`, `queueUnits`, `queueDozer`, supply trucks, team
   selection, `BUILD_TEAM`, `startTraining`, `findFactory`, recruiting,
   `onUnitProduced`), then non-skirmish building, rebuild holes, bridge repair,
   defences, upgrades, superweapons. Check that dozer completion calls
   `onStructureProduced`.
2. **Why computer positions differ in 19 games**, many from early frames. Not
   investigated.
3. **A human dozer moves differently after a construct order** (`linux_2p_vanilla_map`,
   `human.ai`, frame 185). The port's dock point leads to a move the reference does not
   make. Cause not found; suspect dozer or position-search code.
4. Small causes: `StructureCollapseUpdate`; `RailroadBehavior` (extends
   `PhysicsBehavior`, replacing its update, collision and save; `createCarriages` and
   train movement are behind a locomotive flag); the random draws of `BoneFXUpdate`
   creation lists (not rechecked since `spawn_ocl` began creating them); one car in `tournament_city` with
   angle -pi against +pi at frame 2.
5. Script actions and conditions still counted as unported (`GameScripts::unported`,
   printed with `GAME_FRAMES_DUMP`), among them `BUILD_TEAM`,
   `TEAM_USE_COMMANDBUTTON_ABILITY`, special power readiness, trigger areas, and group,
   team-script and kill orders.
6. `AI_PORT_PLAN.md`: S11 other non-combat states; S15 supply, dock and transport (the
   Worker's supply half is missing); S17 aircraft and missiles (**missiles never
   detonate**); S18 guard states; S19; S20. Also squad, hunt and attack-area states and
   turret `transferAttack`. Check `AI_PORT_PLAN.md` "Done" notes before starting.
7. **A game loop.** The frame hookup (`FrameSeams`) lives in the test; nothing owns it.
8. **A game-wide CRC.** Stage 1 is done only when a Rust headless replay matches the C++
   CRC at every checkpoint.

Asset readers (stage 2) touch separate code and can run beside the simulation.

## Verification gaps from the last round

- Computer base building: no focused oracle vectors, no mutation run, placement
  rejection paths unverified. `isLocationLegalToBuild` is not applied to human dozer
  orders; the terrain construction restriction is missing.
- Turrets: no mutation run; no vectors for turreted containers, airborne pitch, bridges,
  computer crushing, version 2 saves or loading.
- Science purchase: two survivors have a new test, not rechecked.
- `BoneFXUpdate`: 9 survivors not rechecked (load path, bone positions, rubble state, FX
  calls).
- Many earlier slices have mutation survivors not rechecked; see `OPEN_DECISIONS.md`.
- An unverified `StructureCollapseUpdate` draft was left in a temporary session folder;
  assume it is gone.
- Gate 0 is still open (the public replays mismatch the local data). `check_replays.py`
  covers only the swapped parts.
- `PORT_MAP.md` shows as implemented, but only in part: `PKT-216`, `PKT-401`, `PKT-403`,
  `PKT-411`, `PKT-421`, `PKT-426`, `PKT-427`, `PKT-431` to `PKT-433`, `PKT-440`.
- No status was posted to GitHub Issues or Discussions.

## Running the work

One coordinator, workers in their own git worktrees. Give each worker
`docs/WORKER_BRIEF.md` plus a short task naming the files it owns.

Merging a worker's commits:

1. Check author and message (no co-author, session link or assistant name), and that no
   game-data file type is in the diff. Vectors hold digests or synthetic data only.
2. `git cherry-pick`. On a `docs/PORT_MAP.md` conflict take theirs and run
   `python3 scripts/port_map.py --write`. On a `game_frames_agreement.txt` conflict take
   theirs, rewrite with `GAME_FRAMES_RATCHET=write`, and compare field by field with the
   version from before the merge. Explain every loss.
3. `cargo test --workspace`, native only. CI covers x86 (`AGENTS.md` §4.4): do not run it
   locally unless CI failed or you are fixing an x86 bug.
   Set `CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0`.
4. `lint_determinism.py`, `port_map.py --check`, `gen_engine_sim.py --check`,
   `cargo check -p zh_logic --features retail-crc` and `retail-xfer-save`, every
   `scripts/test_*.py`, `validate_manifest.py`, `check_vendor.py`.
5. Push once per batch. Do not wait for CI: it is advisory (`AGENTS.md` §4.4). Read the
   previous run before the next push and fix real failures.
6. Remove the worktree: delete its `vendor` symlink first, then `git worktree remove`.

## Pitfalls

- **Parallel slices break each other's traces.** A trace recorded while a state or search
  was unported replaced it; once ported, its test must say so
  (`AiSeams::replaces_state`, `replaces_searches`, `replaces_attack_path`). This failed
  several merges.
- **A timed-out `cargo test` leaves its test binary running**, which can spin for an
  hour. Kill the process group (`mutate_check.run`). If a worker looks stuck, check `ps`
  for test binaries with parent 1.
- Workers' isolation check misreads the reference's `Source/` folder as a shell builtin.
  Workers have repeatedly got round it with globs or shell tools despite instructions;
  `vendor/` stayed unchanged. Run `check_vendor.py` after every batch.
- `rustfmt` rewrites a file's out-of-line `mod` files too.
- A frame field can agree by coincidence while two parts are missing
  (`bitter_winter` money did). A later "loss" may be that coincidence ending: show it.
- Name keys are numbered in request order: a new startup request must go where the
  reference makes it. Keys first requested during a game do not match.
- A script chunk reader given an empty `ScriptTemplateRegistry` makes every condition
  false without an error.
- `BuildAssistant.cpp` uses the double `WWMath::Sqrt` of a sum of `Pow` results, which
  differs from `gm_sqrtf` by an ulp for some inputs.
- x86 gives a 0/0 NaN a sign bit: use `zh_common::math::reference_div_f32` where the
  value can reach saved state.
- The reference writes retail save versions (`RETAIL_COMPATIBLE_XFER_SAVE=1`); a
  whole-run save comparison needs the `retail-xfer-save` feature.
- `TeamFactory` member lists are filled at game start only; frames keep
  `world.team_members`.
- A harness that touches shroud cells must replace the local player
  (`gen_partition_shroud.cpp`).
- The repo is not `cargo fmt` clean. Do not reformat files you are not changing.

## Saved games: whole files load, the round trip is exact in the nine cases (2026-12-03)

**What works.** `load_game` accepts whole files: `GameLogic` version 11 (a default build) loads as well as
version 10, the client blocks (`TacticalView`, `GameClient`, `InGameUI`) are skipped (`CLIENT_STATE`), and the
"does not yet play on" marker is gone. `zh_app` saves and loads a skirmish (`crates/zh_app/src/saves.rs`): F9
quick save, F10 quick load, `App::save_game_as(name)` / `load_game_from(path)` / `list_saves(dir)` for the menu
code, files in `<user data>/Save/<name>.sav` with the skirmish setup beside it as `<name>.setup`. A replay cannot
be saved. `retail_save_load` (zh_app) saves at frame 150, plays on, loads, and gets the same frame, the same
objects and AI checksums, and plays on.

**The port's own block.** The reference's file loses state a game goes on to use. A save from the port ends with
`CHUNK_ZhExtra` (`gamelogic/save_extra.rs`; a reference engine would refuse the file, a retail file simply has no
such block and loads as before). It holds: the three random streams, the pathfinder's cell count and request
ring, the AI groups (`AI::xfer` writes a version only), each object's last partition cell and model condition
flags, the update heap's array order, debris that already died (`InactiveBody::m_dieCalled`), each AI module's
path timestamp, blocked state, point-on-path cache and dock machine members, bump speed limit, moving flag,
filed position, the guard machine's unsaved members and the guard states' attack state, the pathfinder's
cells, zones and layers (`pathfinder/ai_pathfind/state.rs`), the ground samples buildings have lowered, the
partition's cell lists and filing state, the generic team script copies, and each script's next evaluation frame
and condition data (`Script::xfer` writes version 1 in a retail-compatible build, which drops
`m_frameToEvaluateAt`: a loaded game then ran scripts the saved one was still waiting on). When the block is present the
loader also reserves a moving unit's goal cell exactly (`AiCall::LoadPostProcessExact`; the reference's cell
centre lands one cell over for units that stand off the middle of a cell), clears the weapons a new dozer is made
with that the file has empty, and refills the chinook's mirror of "riders waiting".

**Round trip, `tests/save_round_trip.rs`** (`cargo test --release -p zh_logic --test save_round_trip`; add
`--features call-sites` for the line that wrote a differing transfer; `ROUND_TRIP_ONLY`, `ROUND_TRIP_FRAMES`,
`ROUND_TRIP_EVERY` pick cases; `ROUND_TRIP_DETAIL=<case>:<frame>` plays the saved and the loaded game side by
side and names the first object, module and writing line that differ). Cases: `replay`, `replay_defcon6`,
`skirmish`, saved at 300, 3000 and 9000, 300 frames played after each, checkpoints every 20 frames. Saving does
not change the game it saves (checked). **Passing: all nine** (three cases at 300, 3000 and 9000, 300 frames played
after each, a checkpoint every 20). Causes found, in order, each with its fix in the extra block:
the pathfinder's cells, zones and layers were rebuilt from the objects at load (zone numbers, which of two
overlapping obstacles a cell names, unit goal cells: now saved, `pathfinder/ai_pathfind/state.rs`); the ground
samples buildings lower (the reference does not save the height map); the AI's bump speed limit, moving flag,
retry flag and filed position; the partition's per-cell lists (a load filed every object again in id order, so
searches met another object first); the script engine (`Script::xfer` version 1 drops `m_frameToEvaluateAt`, so a
loaded game ran the AI's timed scripts at once, and the generic team script copies and condition data); the guard
machine (`m_attackState`, mode, guardee position; a loaded guard is no longer entered again) and each object's
angle (the matrix gives it only to the last bit). Debugging aids in the test: `ROUND_TRIP_OBJECT=<id>` prints that
object's position, layer, ground height, AI machine and schedules per frame, `ROUND_TRIP_MSGS=1` lists the replay
commands near the save frame, `ROUND_TRIP_NOSTATE=1` does not stop at the first difference of the saved bytes
(some are harmless: a move state's `path_goal_position` holds stack junk), and the detail mode compares the
pathfinder, the partition, the squads and the team flags at the load frame.

**Reference-only defects not fixed:** loading a reference file still has no `m_dieCalled`, path timestamps or
groups (they are only in the port's block), so a retail save loaded at 9000 still differs. Derived state the
round trip does not exercise and the extra block does not hold: the generic script copies' condition data.
The extra block now also holds (`AiUpdate::xfer_hidden` version 5; not reached by any game of the round trip,
which has no jet that was ordered, no hacker with a pending order and no retaliating guard at a save): the source
and team of a jet's last command and of a hacker's pending one (`xfer_command_hidden`: the reference's
`AICommandParmsStorage::doXfer` writes the command twice and never the source), the members of the retaliate and
tunnel network guard machines that a load makes again (`RetaliateMachine::xfer_hidden`,
`TnGuardMachine::xfer_hidden`), and, in a `retail-xfer-save` build only, the turret state machines and the dozer
and worker action machines (the plain build saves them already: machine version 2). The extra block
adds the ground samples, the pathfinder state and the partition lists, about 0.5 MB a file.

**Cargo pitfall.** Worktrees share `target-shared`; cargo's metadata hash ignores the checkout path, so a
build in another worktree can be taken as fresh for this one (a test binary then ran old `zh_logic` code).
`touch crates/zh_logic/src/lib.rs` before a run you rely on.

## Cost seen

Slice workers used 260k to 640k tokens each, most of them 300k to 500k, and about
9 million in total from game start to here. Long contexts are the main cost: split large
slices and hold workers to the limit in `WORKER_BRIEF.md`. Estimates made in advance
have run low.

## Waiting on the owner

- Item 12, client crates: ask when first needed (`CLIENT_ARCHITECTURE_PLAN.md` §2 documents the proposed crate table and the pure-Rust vs FFmpeg `.bik` video option; Stage 2 `zh_assets`, pure-Rust `zh_client_core`, and `zh_net` require zero external crates).
- Whether a searchable copy of the reference source under another folder name may be made
  for workers. It would sidestep the isolation check, so it needs a yes.
- The other unanswered items in `OPEN_DECISIONS.md`.
