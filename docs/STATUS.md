# Where the port stands

Last updated 2026-12-13. This page is the starting point for whoever picks the work up. It
covers what works on `main`, how that is checked, and what is left. Update it with each push
that changes the picture. Measured history is in [PROGRESS.md](PROGRESS.md) and
[progress_history.csv](progress_history.csv). The open tasks are also GitHub issues, labelled
`status:remaining` (#102 to #110).

## What works

**Simulation (Stage 1).**
- All 24 recorded games match the reference engine's CRC at every checkpoint, over their
  whole length.
- All 300 generated games match over their whole length:
  - seed 1, 200 games, and seed 2, 100 games;
  - random maps, 2 to 8 players, every faction and difficulty.
- All 24 scripted human-order games match (`tests/cpp_harness/gen_orders.py`). They cover
  building, training, rally points, garrisoning, attack-move, attacking an object, special
  powers, control groups and selling.
- Saves pass on all 300 generated games (seeds 1 and 2), covering all twelve factions and 2 to
  8 players. Each game is saved at three checkpoints. Every save saves again to the same
  blocks and plays on to the end matching. The merge gate runs 26 of these games, at least one
  for each kind of save defect found.
- Every game-state marker in [UNPORTED_INVENTORY.md](UNPORTED_INVENTORY.md) has a reach
  class, and none is reachable in a skirmish game: 12 are campaign-only and 23 out of reach.
  With that, the three conditions of Stage 1 in [ROI_PLAN.md](ROI_PLAN.md) are met
  (2026-12-13).
- A skirmish save holds the lobby it was started from (`SkirmishGameInfo`), byte for byte as
  the stock engine writes it, and the app loads a save by starting that lobby's game again.

**Client (Stages 2 to 6, macOS).**
- **Campaign:** every campaign and Generals Challenge mission (84 of 85) starts and plays
  3,000 frames in the app (`retail_campaign_smoke.rs`). The demo mission's map is not in the
  install. Each mission's ending works: the score screen, saved progress and the next mission.
- **Skirmish by mouse and keyboard alone** (`retail_human_skirmish.rs`):
  - building with the placement ghost, training, box-select;
  - move, attack, attack-move, control groups, rally points, waypoints;
  - upgrades, repair, sell, generals' powers, resuming construction;
  - garrison, board and unload, dock;
  - hijack, capture, sabotage and hacking.
- **Other interface:**
  - victory, defeat and observer windows;
  - the Generals Challenge win and loss page;
  - named timers, beacons and surrender;
  - radar events with their messages and announcer lines.
- **LAN:** a game plays over the Mac's real network interface, with the real subnet broadcast
  (`lan_real_interface.rs`).
- **Renderer:** frames are compared pixel by pixel with the reference engine's own. On terrain,
  the mean error is under 1 on a 0 to 255 scale. With objects in view, it is about 3.8.
  Details are in [RENDER_COMPARE_FEASIBILITY_2026-12-05.md](RENDER_COMPARE_FEASIBILITY_2026-12-05.md)
  §9.

## How it is checked

- **The merge gate** ([MERGE_GATE.md](MERGE_GATE.md)) runs:
  - every CI script check;
  - every workspace test with `ZH_REQUIRE_RETAIL=1`;
  - the 24 recorded games and the save games;
  - the 300 generated games.

  It pushes only if nothing gets worse.
- **Refused calls and stand-ins.** `zh-sim --fail-on-gaps`, the generated games, the 24
  recorded games and the save games all fail on a seam stand-in reached in a real game, and
  on a refused re-entrant dispatch that is not on the allow-list (`reentry_is_accounted` in
  `crates/zh_logic/src/sim/mod.rs`). Every module call goes through `dispatch_hook`, which
  counts each refusal under the C++ method's name. A source test rejects a call site that
  checks `is_executing` and skips the call itself, since such a skip is never counted.
- **The steps for finding and fixing a difference** are in [ROI_PLAN.md](ROI_PLAN.md).

## What the saves taught

`StateMachine::xfer`, `Energy::xfer` and several other C++ `xfer` functions don't write
everything a loaded game needs. The reference engine rebuilds some of it as it loads, and some
it never needs because it never reloads mid-game. The port keeps that state in its own save
chunks: `CHUNK_ZhExtra` and the hidden AI state, both at version 1 since the owner reset them
on 2026-12-07 (`OPEN_DECISIONS.md` item 13). One function writes and reads each, and the extra
block holds one record per object. The causes
found so far, as hints for the next save that fails:
- **AI states.** An AI state object lives as long as its unit. Entering a state again keeps
  members from its last use, such as `m_pathGoalPosition` and `m_retryCount`.
- **Leftover objects.** Objects that a new object's constructor makes have to be destroyed
  again on a load. One example is the mines an Infantry General bunker places.
- **Post-load rebuilds.** Schedules that a `loadPostProcess` rebuilds, such as
  `FiringTracker` and turrets.
- **Power.** A player's power must not pass through a brownout on its way back to its saved
  value.
- **Delayed damage.** Shots in flight belong to `WeaponStore`, which has no `xfer`.
- **Script engine.** Sequential scripts queued behind each head, the integers of script
  condition parameters, and the calling and condition team and object: a sequential script
  leaves its team as the condition team, and a later `<This Team>` action takes it.
- **Members no `xfer` writes.** `EMPUpdate`'s timers, `SpawnBehavior`'s place in its
  template list, a dozer's or worker's `m_isRebuild`, and the wake frame of modules whose
  `xfer` skips `UpdateModule::xfer` (`GenerateMinefieldBehavior`, `EMPUpdate`), each
  parking space's postponed runway reservation, and a physics object's last collidee.
- **What a load builds or enters again.** `ParkingPlaceBehavior::buildInfo` builds nothing
  for a building being sold, which drops its saved spaces; the guard machines'
  `loadPostProcess` enters the state again, which resets the weapons' shot counts. The
  port's exact load builds the spaces and leaves the state.
- **What a load reads again from the model.** `DockUpdate::loadPostProcess` reads the dock
  bones again; a building whose bones changed since it read them gets other positions
  and another approach count. The port's exact load keeps the saved ones.
- **Hash map order.** Team and player relation maps are hash maps written in iteration
  order; a load inserts into maps that already hold the start relations.
- **Copied constants.** `zh_app` had its own `GAME_SKIRMISH` of 0, which is
  `GAME_SINGLE_PLAYER`, so its saves left out the lobby a skirmish save holds. Take engine
  constants from the crate that ports them.
- **Saving must change nothing.** The reference's `StateMachine::xfer` gives a machine
  without a current state its default one, saving and loading; the port's own save and
  exact load do not (`CoreView::exact_xfer`).

## What is left, in order of value

Each item is a GitHub issue labelled `status:remaining`.

1. **A third seed of generated games,** and more scripted human-order games (#103), to find
   divergences the first 300 don't reach. Seed 2 found one bug in 100 games.
2. **Renderer gaps** (#107).
   - Bridges are not drawn. No corpus map has a bridge, so a reference recording on a bridge
     map is needed first.
   - Battle views are not compared.
   - These are not ported or not yet matched:
     - reflections;
     - the `StaticGameLOD` preset;
     - terrain atlas mips;
     - the brightness of crates and buildings;
     - the map's `map.ini` water values in `zh_app`.
3. **Campaign games against the reference** (#104). The 12 campaign-only game-state markers
   wait for a check that reaches them.
4. **The AI stand-in random draws** (#105, `OPEN_DECISIONS.md` item 3). Replace them, or prove
   them identical.
5. **LAN between two real machines** (#108). This needs a second Mac.
6. **Windows and Linux client builds** (#109). The client builds on both, and the renderer's
   pixel tests pass on Vulkan. Left: a check against the installed game on Windows, and the
   LAN lobby's network interfaces there (`lan_net::interfaces` is empty on Windows). The
   simulation already builds and tests on all three platforms in CI.
7. **Owner decision: the default `XferSave` version** (#106, `OPEN_DECISIONS.md` item 2).
8. **The 2026-12-06 architecture review's findings** (#110,
   [ARCHITECTURE_REVIEW_2026-12-06.md](ARCHITECTURE_REVIEW_2026-12-06.md)). Findings 1 to
   10 and 12 are settled. Left: moving window-free UI code to `zh_client_core` as its
   files are next changed (11).

## Rules learned the hard way

These are also in AGENTS.md, CLAUDE.md and [MERGE_GATE.md](MERGE_GATE.md).
- **One heavy task at a time.** Other agents record game footage on this Mac, so run only one
  memory-heavy task at a time: a gate, a game batch, a stock-engine run or a release build.
- **The machine lock.** `$TMPDIR/zh_game_frames.lock` serialises every whole-game run.
  - Never set `ZH_GAMES_NO_LOCK`.
  - Never `pkill` by name.
  - Never run long game batches while the gate runs.
  - A `not run` row in a game table means the run died. It is not a port difference.
- **Before the gate.** Run `world_data_mirrors`, because every new `SimWorld` field must be
  classified. Also run `unported_inventory.py --check`, because removing a "not ported"
  comment leaves a stale inventory row.
- **Build folders.** The disk cleanup never trims a build folder while cargo or a gate runs.
- **Extracted game files.** Workers that extract from the archives delete what they extracted
  before they report.
