# Architecture review, 2026-12-04

- **Date:** 2026-12-04
- **Commit reviewed:** `42fab880` (branch `main` at the time of the review)
- **Scope:** a static read of the workspace (11 crates, 308,398 lines in `crates/*/src`,
  about 143,000 lines in `crates/*/tests`), the scripts under `scripts/`, the CI workflow
  and the planning documents. Nothing was built and no game was run. The counts below
  come from `grep`, `cargo tree --offline`, `git log` and three small Python counters
  (trait methods and struct fields in `sim/mod.rs`, code-health markers per crate,
  function lengths). Line numbers refer to `42fab880`.

## Summary

1. The crate layering is clean. There are no wrong-way dependencies: the simulation
   crates never depend on a client crate, and eight of the eleven crates have no external
   crates at all.
2. The simulation spine has drifted far from `ARCHITECTURE_SPEC.md` §1.5. The spec
   gives `SimView` 7 methods and `SimApi` 10. The code has 238 and 357, implemented three
   times (`SimContext`, `MockSimApi`, the generated `zh_ffi` stub), in one file of 16,637 lines.
   That file is the busiest in the repository: 185 of the 955 commits since 2026-11-20
   touch it.
3. The highest desync risk is behaviour that goes quiet instead of failing. 143 of the 183
   `dispatch_module` calls throw away a re-entrancy refusal, so a C++ re-entrant call
   becomes a Rust no-op without any log. The production `AiSeams` is always `NoAiSeams`,
   whose defaults stand in for real engine queries. One of them answers
   `getGroundOrStructureHeight` with `0.0`.
4. Determinism safeguards are mostly sound: Gate V1 passes on 942 files, only 14
   exemptions are in non-test simulation or client-core code, and the `Xfer` API cannot
   take `usize`. The linter matches one line at a time with regular expressions, so it
   has known blind spots.
5. Verification is strong for unit behaviour (171 golden suites in `zh_logic`) and for
   whole games (24/24 corpus games and 174/200 generated games match). It is weak in
   three places: human orders (generated games are computer-only), retail-data suites
   that pass silently when the data is missing, and parts of `scripts/`, `ai_*` and the
   derived AI classes that are covered only end to end.
6. The client is isolated from the logic CRC by construction. It only ever holds a
   `&SimContext`. However, client-facing event logs live in `SimWorld` and are never
   cleared, and the effects player does not reset its read cursor after a saved game
   is loaded.
7. The Windows and Linux ports look cheap. The Rust code has no `cfg(target_os)` at all.
   The work is Cargo features (wgpu backends) and two hard-coded macOS user-data paths.
8. Several binding documents (the root agent guidance file, `AGENTS.md`, `ARCHITECTURE_SPEC.md`,
   `OPEN_DECISIONS.md`, `CLIENT_ARCHITECTURE_PLAN.md`) state things the code contradicts.
   Agents read those files first, so this is a real cost.

## 1. Crate structure and dependencies

Measured with `cargo tree -p <crate> -e normal --offline`:

| Crate | `src` lines | Workspace deps | External crates (transitive) |
|---|---:|---|---:|
| `zh_common` | 15,329 | none | 0 |
| `zh_assets` | 8,649 | common | 0 |
| `zh_logic` | 205,991 | common, assets | 0 |
| `zh_sim` (bin) | 595 | common, logic | 0 |
| `zh_ffi` | 4,165 | common, logic | 0 |
| `zh_net` | 8,828 | common, logic | 0 |
| `zh_client_core` | 33,143 | common, assets, logic | 0 |
| `zh_video` | 2,440 | none | 0 |
| `zh_audio` | 3,156 | common, assets | 32 |
| `zh_render` | 4,767 | common, assets, client_core | 60 |
| `zh_app` (bin) | 21,335 | all but sim, ffi | 97 |

Findings:

- **Sound (no severity).** There are no cycles, which Cargo rules out anyway, and no
  wrong-way edges. `zh_logic` depends only on `zh_common` and `zh_assets`. It uses
  `zh_assets` in three files: `object/model_bones.rs` (W3D bones, which the C++ logic
  reads through the drawable), `terrain/bridge_load.rs`, and
  `gamelogic/game_engine.rs:506`, which interns the name keys of client INI blocks
  because they shift `NameKeyType` values the CRC sees. Each of these mirrors a C++
  logic-to-client coupling, so none is a design error.
- **Low: the external-crate policy holds in practice, but its written form does not.**
  The direct external dependencies are `wgpu` and `fontdue` (`zh_render`), `winit`
  (`zh_app`), and `cpal` and `symphonia` (`zh_audio`), all pinned with `=`. The agent guidance file (line 42)
  says the exceptions apply "in `zh_render` and `zh_app` only", which leaves out
  `zh_audio`. The `zh_render/Cargo.toml` description still says "The only crate with
  external dependencies". `CLIENT_ARCHITECTURE_PLAN.md:50` says "No external crates are
  added today".
- **Low: `zh_render` has dev-dependencies on `zh_logic` and `zh_sim`.** These are for
  examples and tests only, so they are harmless. They do mean the renderer's tests
  compile the whole simulation.
- **Low: there are two game drivers.** `zh_sim/src/main.rs` (headless) and
  `zh_app/src/app.rs` both drive `zh_logic::gamelogic::session::GameSession`, which is
  the right shared spine. Their setup code is duplicated, though: the retail paths at
  `zh_sim/src/main.rs:50-53` and `zh_app/src/retail.rs:43-46` are the same code.

## 2. The simulation spine against its spec

### Shape and size

Counted with a script over `crates/zh_logic/src/sim/mod.rs` (16,637 lines):

| Item | Location | Size |
|---|---|---|
| `trait SimView` | `sim/mod.rs:1189` | 238 methods, none with a default body |
| `trait SimApi: SimView` | `sim/mod.rs:1705` | 357 methods, none with a default body |
| `impl SimView for SimContext` | `sim/mod.rs:5831-8173` | 2,342 lines |
| `impl SimApi for SimContext` | `sim/mod.rs:8390-13619` | 5,229 lines |
| inherent `impl SimContext` | `sim/mod.rs:3332-5779` | 76 methods |
| `MockSimApi` (wraps a `SimContext`, delegates all 595) | `sim/mod.rs:13619-16553` | 2,934 lines |
| `struct SimWorld` | `sim/mod.rs:2862` | 112 fields |
| `struct ObjectRecord` | `sim/mod.rs:753` | 98 fields, 28 of them `Option<ModuleSlot>` interface caches |
| `struct RulesRegistry` | `sim/mod.rs:575` | 24 fields |
| `crates/zh_ffi/src/engine_sim_generated.rs` | generated | 1,902 lines; 572 of 595 methods call `not_wired`, which aborts the process (`zh_ffi/src/engine_sim.rs:54-57`) |

- **High: `SimView` + `SimApi` is a god-trait, and `sim/mod.rs` is a god-file.** The spec
  (`ARCHITECTURE_SPEC.md` §1.5) planned a narrow trait: frame, rules, object access, RNG,
  spawn, destroy, damage and client. Every cross-module question was added instead as a
  trait method. Adding one costs four edits: the trait, `SimContext`, `MockSimApi` and the
  regenerated `zh_ffi` file. Since 2026-11-20, 185 non-merge commits touched
  `sim/mod.rs` and 91 touched the generated file, out of 955. Parallel workers conflict
  here first. `MockSimApi` adds nothing: it only forwards to an inner `SimContext`, and
  2,934 lines of forwarding could be a `Deref`, or tests could use `SimContext` directly.
- **Medium: `SimContext` has six fields, not the three layers of the spec**
  (`sim/mod.rs:3315-3324`): `rules`, `world`, `terrain: Box<dyn ThingTerrainAccess>`,
  `client: Box<dyn ClientSink>`, `paths: Box<dyn PathServices>` and
  `ai_seams: SharedAiSeams`. The last three are test seams that production fills with
  defaults (see section 3).
- **Medium: `SimWorld` holds client-only event logs.** These are 15 append-only `Vec`
  fields such as `triggered_fx_lists`, `triggered_damage_fx`,
  `stealth_detected_events`, `bone_fx_stops` and `scorches` (`sim/mod.rs:2895-2964`).
  `trigger_fx_list` pushes to one of them (`sim/mod.rs:9491-9495`). No production code
  clears or drains any of them; the client reads them with a cursor
  (`zh_client_core/src/live_effects.rs:613-639`). They grow for as long as a game runs.
  This also breaks the spec's rule that `ClientSink` is the one way out of the logic:
  `ClientSink` has only 13 methods (`sim/mod.rs:484-528`), against the event list in
  `CLIENT_ARCHITECTURE_PLAN.md` §1.

### Take-and-restore dispatch

- **Drift.** The agent guidance file (line 62) says the dispatch is the free function
  `zh_logic::arena::with_module_dispatch`. That function has one production caller
  (`scripts/script_world.rs:2111`). Production uses `SimContext::dispatch_module`
  (`sim/mod.rs:4630`, 183 call sites), which also drains deferred self-operations and
  syncs the sidecar.
- **Drift: a second dispatch mode exists for "resident" modules.** AI modules are not
  moved out of the arena. Their state is reached on each access through
  `SimApi::resident_state_mut` and an `Any` downcast
  (`modules/update/ai_update.rs:1224-1228`, which calls `expect`). `lend_module`
  (`sim/mod.rs:8780`, 5 uses) puts a taken payload back temporarily so that a nested
  call can reach it. Both mechanisms are sound Rust, but neither is in the spec.
- **High: re-entrancy refusals are silently dropped.** `ModuleArena::take_payload`
  returns `TakeError::Reentered` when a module is already executing
  (`arena/mod.rs:517-527`). 143 of the 183 `dispatch_module` call sites discard the
  result with `let _ =`. In C++ the same call re-enters the object and runs. In Rust it
  does nothing, and nothing counts or logs it. 26 comments justify individual cases,
  such as "A body that is executing is skipped: the call changes nothing", but most sites
  carry no such note. This is a desync class that golden vectors catch only when a vector
  happens to re-enter.

### Sleepy update heap

- **Sound.** `scheduler/sleepy_heap.rs` (635 lines) is a direct port, with strict `>`
  priority comparison (`is_lower_priority`, line 200), packed frame and phase, and
  golden tests. `ObjectArena::link_into_world` prepends to the list as C++ does
  (`arena/mod.rs:786-800`), and both arenas keep a generation per node. These were items 1
  and 2 of the spec's "pre-WP-5.0 fix checklist", and both are done.

### Module registration

- **Low to medium: module metadata has two sources of truth.**
  `BUILTIN_ZH_MODULES` (`modules/module_factory.rs:62`, 198 entries) gives each
  module's facet mask, phase and AI flag. Each `register_module` call then states them
  again by hand. There are 125 such calls; `register_update_modules`
  (`modules/update/mod.rs:96`) alone is 780 lines. For example, `"BoneFXUpdate"` appears at
  `module_factory.rs:187` and again at `update/mod.rs:455`. `register_descriptor`
  overwrites one with the other without comparing them. The only test,
  `golden_pkt164_module_factory.rs`, checks a few masks, not that the two tables agree.
- **Low: AI subclass state is in an enum with panicking accessors.** `DerivedAi`
  (`ai_update.rs:487`) holds the subclass state, and each accessor panics on the wrong
  variant (13 `panic!` calls, for example `jet_ai_update.rs:321`). These are internal
  invariants, not input paths.

## 3. Determinism safeguards

- **Sound.** `python3 scripts/lint_determinism.py` passes: 942 files, 0 violations. There
  are 100 `determinism-ok` exemptions; most are in tests (harness logs, JSON readers,
  recorders). Only 14 are in non-test source of `zh_logic`, `zh_common`,
  `zh_client_core` and `zh_net`, and each has a reason. Two of them deserve attention:
  - `ai/seams.rs:398`, `SharedAiSeams = Arc<Mutex<dyn AiSeams>>`.
  - The `RefCell` adapters in `scripts/script_world.rs:403-416`.
- **Sound.** The `Xfer` trait (`zh_common/src/xfer/mod.rs`) has no `usize` parameter, so
  architecture-sized values cannot be serialized; the type system rules it out.
  `wrapping_*` is used 781 times in `zh_logic`. The dev profile keeps overflow checks on
  (`Cargo.toml`, `[profile.dev]`), so a missing `wrapping_*` panics in tests.
- **High: production seams answer with constants.** `SimContext::new` installs `NoAiSeams`
  (`sim/mod.rs:3340`). `AiSeams` is documented as "What `AIUpdateInterface` and its
  states ask of code that is not ported yet" (`ai/seams.rs:112-117`). The code reaches it
  from 82 call sites through `ai_seams(sim)`. Most of those calls are test taps placed
  beside the real Rust call; for example, `object/weapon_fire.rs:189-191` calls both the
  seam and `sim.ai_begin_assault`. Some are the only implementation. For example, the
  `RelativeToGroundAndBuildings` locomotor branch takes its surface height from
  `w.seams.ground_or_structure_height` (`combat/locomotor.rs:1853`), and the default is
  `0.0` (`ai/seams.rs:128-130`). That is absolute zero, not the terrain.
  `OPEN_DECISIONS.md` admits this gap ("hover and wings drive over buildings as over flat
  ground"), but the code is worse than that description: the answer ignores the terrain
  too. Nothing tells a production seam default (a gap) apart from a test tap (harmless).
- **Medium: the linter has blind spots.** It matches each line with a regular expression
  (`scripts/lint_determinism.py:37-100`), so it misses:
  - calls split across lines;
  - float-to-int `as` casts. Rust saturates, while C++ behaves differently on x86 and ARM.
    335 lines in `zh_logic` match `) as <integer type>`; that is an upper bound, because
    the pattern also catches integer-to-integer casts;
  - `f32::min`/`max` and signed zero;
  - `exp_m1`, `ln_1p`, `recip` and `to_degrees`.

  `strip_line_comment` cuts the line at the first `//`, even inside a string.
- **Low: four client crates are exempt from DET003/DET011, and one of them makes
  commands.** The exempt crates are `zh_render`, `zh_app`, `zh_audio` and `zh_video`
  (`lint_determinism.py:117-118`). `zh_app` turns input into commands, so its float maths
  can reach the logic as message arguments, for example a picked world position. This is
  safe in lockstep and replays, because the message carries the value. Keep it in mind
  before adding any client-side maths whose result is not sent in a message.
- **Low: the logic draws from the client random stream.** There are 23 sites, for
  example `bone_fx_update.rs:215` (delay), `stealth_update.rs:745` (pulse phase) and
  `auto_deposit_update.rs:169`. The stream lives in `SimWorld::rng`, and the Rust client
  uses its own stream (`zh_client_core/src/live_client.rs:92`). The logic's draws
  therefore match a headless C++ run, where nothing else draws from that stream. They
  would not match a windowed C++ client. This is deterministic across Rust machines,
  which is what matters once no C++ remains.
- **Low: global mutable state in `zh_common/src/random_value.rs`.**
  `static mut GLOBAL_PRNG` (line 339) is used by the FFI path, and `static mut LOG`
  (line 318) records draws. Reading the seed CRC uses `from_raw_parts` on host memory
  (lines 150-157), which is correct only on little-endian targets. All current targets
  are little-endian.
- **Sound: the client cannot change the logic CRC.**
  - Client crates hold only `&SimContext` (`zh_app/src/app.rs:72`). The one write is
    installing the event sink (`zh_app/src/retail.rs:199`). No client crate has a
    `&mut SimContext`, `sim_mut` or a `world.* =` assignment.
  - Two channels feed into the logic: commands, and the script engine's audio lengths.
    The audio lengths are answered only in single-player games and never in a replay
    (`app.rs:217-229`).

## 4. Verification architecture

- **Strong.**
  - 171 golden suites in `zh_logic` (214 test files, 119,955 lines), 17 in `zh_common`,
    13 in `zh_client_core` and 3 in `zh_net`.
  - 225 golden JSON files plus subfolders: 426 tracked files.
  - The whole-game tools: `gen_games.py`, `crc_diff.py` (which names the first differing
    field through the `call-sites` feature), and `obj_trace.py`, `rng_trace.py` and
    `heap_trace.py`.
  - Save tests: `save_round_trip.rs`, `golden_save_game.rs`, `golden_load_game.rs` and
    `golden_save_late.rs`.
  - Only 2 tests are `#[ignore]`d in the whole workspace
    (`zh_client_core/tests/golden_terrain_mesh.rs:81` and
    `zh_net/tests/disconnect_sim.rs:207`), and there is no `todo!()` anywhere in `src`.
  - `port_map.py --check`, `unported_inventory.py --check` and
    `gen_engine_sim.py --check` all pass.
- **Medium: human orders are verified only by the 24 corpus replays.** `gen_games.py`
  makes computer-only games once the recorded human orders run out (see its docstring).
  `ROI_PLAN.md` step 5, games with scripted human orders, is not done according to
  `PROGRESS.md`. Building placement, player-chosen special powers, selection groups and
  hand-ordered garrisons therefore get no whole-game check beyond the corpus.
- **Medium: retail-data suites pass silently without the data.** 40 test files read
  `ZH_DIR` or `~/Games/generalszh` (for example
  `zh_logic/tests/game_start_support/mod.rs:23`, `retail_dirs() -> Option<…>`). They return
  early when it is missing. No variable makes a missing directory fail the run. CI on Linux
  runs them all vacuously, and a local run with a wrong `HOME` or `ZH_DIR` reports green
  (`bootstrap_repo.sh:76-77`).
- **Medium: some areas are covered only end to end.** A name-match heuristic over
  `zh_logic/tests` finds no test or inline `#[cfg(test)]` for 33 of 397 `zh_logic`
  source files, about 11,500 lines. The largest are:
  - `ai/ai_guard.rs` (1,006 lines), `ai/ai_pathfind.rs` (989), `ai/ai_dock.rs` (635);
  - `modules/update/missile_ai_update.rs` (869), `deliver_payload_ai_update.rs` (843),
    `supply_truck_ai_update.rs` (467);
  - 8 of the 15 `scripts/` files, among them `script_orders.rs` (788) and
    `script_conditions.rs` (549);
  - `gamelogic/client_name_keys.rs` (529).

  These files may still be exercised by suites under other names. The heuristic shows
  where to look first, not where nothing is tested.
- **Low: golden vectors make the repository heavy.** The tracked JSON is 491 MB, and the
  pack is 85 MiB. `include_str!` embeds files of up to 18 MB
  (`S11_ContainerStates.json`) in a test binary.
- **Low: missing gates from `AGENTS.md` §1.**
  - Gate V3 (`shadow-verify`) does not exist: no crate has that feature. The corpus and
    generated games replaced it in practice, but `AGENTS.md:16` still lists it as a
    merge gate.
  - Two scripts have no self-test (`AGENTS.md` §1.3): `scripts/make_ref_copy.py` and
    `scripts/progress.py`.

## 5. The client architecture

- **The frame loop.** `zh_app/src/app.rs:1-30` describes it and `App::tick` (`app.rs:658`)
  implements it: the pacer, then input into the translators, then a logic step when one
  is due (`GameSession::step`), then the client follows. A network game replaces the
  step with `NetLogic`, which uses the lockstep gate and the CRC exchange
  (`net_game.rs:10-14`, `zh_net/src/crc_check.rs`). The plan's interpolation between
  logic frames is computed but not applied (`app.rs:22-24`).
- **Input to commands.** The message dispatcher checks the player index against
  `MAX_PLAYER_COUNT` before doing anything (`gamelogic/command_target.rs:219-222`). The
  load paths (`gamelogic/load_*.rs`, `session.rs`) contain no `unwrap` or `expect`.
- **Medium (likely bug, found by reading, not by running): effects are lost after a
  saved game is loaded.**
  - `LiveEffects` remembers how far it has read `triggered_fx_lists` and
    `triggered_damage_fx` (`fx_cursor` and `damage_cursor`,
    `zh_client_core/src/live_effects.rs:252-253, 614, 639`).
  - The game's `load_game` (`zh_app/src/app.rs:259-280`) swaps in a fresh session, whose
    logs start empty.
  - `App::load_game_from` (`zh_app/src/saves.rs:108-119`) resets only `ui` and
    `local_player`, not `effects`.
  - So `skip(fx_cursor)` drops new effects until the new log is longer than the old one.
    The terrain `scene` is not rebuilt either, which matters if the saved game is on
    another map.
- **Renderer and assets.** `zh_render` (4,767 lines) uses `wgpu` with only the `metal`
  feature, and inline WGSL. `render_inner` is 438 lines (`renderer.rs:1007`). Assets are
  read in place, and archive lookups ignore case
  (`zh_common/src/io/archive_file_system.rs:138,176`).
- **Low: macOS-only parts, and the effort for Windows and Linux.** No Rust source has a
  `cfg(target_os)`. The macOS dependencies are:
  1. the `wgpu` features: add `vulkan` and `dx12`;
  2. `HOME` and `~/Library/Application Support/GeneralsX/GeneralsZH`, hard-coded twice
     (`zh_app/src/retail.rs:43-46`, `zh_sim/src/main.rs:50-53`);
  3. `cpal` needs ALSA on Linux, which CI already installs;
  4. `winit` needs `x11` on Linux, which is already in `zh_app/Cargo.toml`.

  The extension looks like days, not weeks. The renderer's GPU tests skip without an
  adapter, so they have never run anywhere but macOS.

## 6. Code health

Per-crate counts from a script (non-test code, stopping at the first `#[cfg(test)]` in a
file):

| Crate | `unsafe` | `panic!` | `.unwrap()` | `.expect(` | "not ported" remarks |
|---|---:|---:|---:|---:|---:|
| `zh_logic` | 1 | 13 | 27 | 212 | 205 |
| `zh_client_core` | 0 | 4 | 49 | 6 | 21 |
| `zh_common` | 21 | 0 | 0 | 0 | 2 |
| `zh_ffi` | 110 | 0 | 0 | 7 | 0 |
| `zh_app` | 0 | 0 | 13 | 3 | 5 |
| `zh_sim` | 0 | 0 | 0 | 0 | 20 |
| others | 0 | 0 | ≤5 each | ≤4 each | ≤1 each |

- **Largest files:**
  - `sim/mod.rs` (16,637 lines);
  - `ai_update.rs` (3,326);
  - `script_world.rs` (2,960, touched by 70 commits since 2026-11-20);
  - `script_engine.rs` (2,932);
  - `global_data.rs` (2,731);
  - `modules/module.rs` (2,610).
- **Largest functions** (17,101 measured; 14 are over 300 lines, 68 over 150). Most
  mirror a C++ switch:
  - `GlobalData::parse_ini_block` (1,096 lines, `global_data.rs:1406`);
  - `register_update_modules` (780);
  - `execute_world_action` (704, `script_actions.rs:418`);
  - `start_new_game_observed` (387, `game_logic.rs:1795`).
- **Low: an `unsafe` block that is not needed.** `modules/upgrade/upgrade_module.rs:659-664`
  turns `sim.rules()` into a raw pointer to borrow it beside `base_mut(self)`. `self` and
  `sim` are different borrows, and `would_upgrade` (line 650) does the same thing
  without `unsafe`.
- **Medium: test-only fallback fields in `ObjectRecord`.** `ai_goal_object`,
  `ai_enter_target`, `ai_current_victim` and `ai_current_victim_pos`
  (`sim/mod.rs:836-846`) are set only by tests (more than 10 test files); no production
  code writes them. Getters fall back to them when the real AI answers nothing
  (`sim/mod.rs:6607`, `7179`, `7514`). Test scaffolding in the production record makes
  the record bigger and can hide a missing production answer. The same pattern appears in
  `AiSeams`. Separately, `ObjectSlot` carries no generation. Long-lived slot fields such
  as `contained_by`, `team_members` and `objects_to_destroy` rely on every destroy path
  clearing them. Only `objects_to_destroy` stores a generation with the slot.
- **Low: trait defaults that panic.** The `ScriptWorld` trait has
  `unimplemented!("no special powers in this world")` and two more as default method
  bodies (`scripts/script_engine.rs:470, 556, 561`). A new world type that forgets one
  of them crashes at run time.
- **Low: `zh_ffi` is vestigial on the shipping path.** The goal is all-Rust
  (`PROGRESS.md`). 572 of the 595 generated methods abort, and only a handful of
  modules are wired (the `zh_ffi/src/*.rs` files). It still costs a regeneration and a
  commit on every `SimApi` change: 91 commits since 2026-11-20.
- **Medium: documents that contradict the code.**
  - The agent guidance file (line 62): "`SimWorld` doesn't exist yet". It exists, at `sim/mod.rs:2862`.
  - The agent guidance file (line 62): production dispatch is "a generic free function". It is mostly
    `SimContext::dispatch_module` (section 2).
  - The agent guidance file (line 42): the external crates are allowed in "`zh_render` and `zh_app` only".
    `zh_audio` also has `cpal` and `symphonia`.
  - The agent guidance file, Gotchas: "the macOS and Windows parity jobs run only on manual
    dispatch". `ci-guardrails.yml:65` also runs them on every push to `main` and on every
    pull request.
  - `AGENTS.md:16`: Gate V3 `shadow-verify`. No such feature exists.
  - `ARCHITECTURE_SPEC.md` §1.5: the trait sizes and the three-layer `SimContext` (see
    section 2). The file was last changed on 2026-11-24.
  - `OPEN_DECISIONS.md:99`: "Locomotor movement … has no caller". `ai_update.rs:1585`
    builds a `LocomotorWorld`.
  - `OPEN_DECISIONS.md:86-87`: "`BoneFXUpdate` is unported" and "`SpectreGunshipUpdate`
    is unported". Both are ported and registered (`modules/update/mod.rs:139, 455`).
  - `CLIENT_ARCHITECTURE_PLAN.md` §1: a `ClientEvent` enum carrying audio, particles,
    EVA, camera and UI. The code has a 13-method `ClientSink` plus logs in `SimWorld`.
  - `zh_render/Cargo.toml`: "The only crate with external dependencies".

## 7. Risks and recommendations, ranked

1. **Make silent re-entrancy skips visible (desync, high).** Count `TakeError::Reentered`
   per call site in `SimContext::dispatch_module`, for example with `#[track_caller]` and
   the `call-sites` feature. Have `zh-sim --trace-crc` report the counts, and fail the
   generated-game run on any site not on an allow-list that cites the C++ reason. This
   turns the largest class of hidden divergence into data. It is cheap compute and
   needs no tokens to run.

   *Status:* done. `zh_logic::sim::hidden_gaps::HiddenGaps` classifies a run's refusals
   (`reentry_is_accounted`) and seam calls (`ai::seams::is_tap`). `zh-sim --fail-on-gaps`
   exits 3 on an offender and prints it with its site and count. The generated-game
   comparison (`golden_game_crc_long.rs`, `generated_games_are_reported`) adds
   `; gaps: N <offenders>` to a game's line and fails after reporting every game;
   `gen_games.py compare` shows `gaps reached: ...` in the row instead of `match` and
   exits 1. Every `dispatch_module` in `zh_logic/src` is now a `dispatch_hook` with the
   C++ method name, so the allow-list key does not move when a file is edited; a test
   rejects a new unlabelled one.
2. **Separate production seams from test taps (desync, high).**
   - Split `AiSeams` into two traits. A tap trait (`begin_assault`,
     `offer_team_target`, …) is a recorder with no return value. A gap trait has methods
     that return answers.
   - Give each gap method a counter in `NoAiSeams` and print the counts at the end of a
     `zh-sim` run.
   - Port `PartitionManager::getGroundOrStructureHeight` first. Its current answer, `0.0`,
     is wrong even for flat ground.
3. **Make whole-game coverage harder to fake.** Add `ZH_REQUIRE_RETAIL=1`, which turns
   every retail-data skip into a failure, and set it in the local gate. Then do
   `ROI_PLAN.md` step 5 (scripted human orders): it is the only planned whole-game check
   of human-command paths.
4. **Stop the `sim/mod.rs` growth (speed of future work, high).**
   - Delete `MockSimApi`, or make it a `Deref` to `SimContext`: about 2,900 lines and one
     edit per new method.
   - Move the `SimApi` implementation into the `sim/` submodules by topic. The trait can
     stay where it is while its `impl` blocks are spread over files.
   - Then split the trait by facet, so a module takes only the part it needs.
   - Freeze `zh_ffi`: take it out of the default members, or stop regenerating it unless
     a swap test needs it.
5. **Fix the client event logs (crash risk on long games and a visible bug, medium).**
   Give `SimWorld` a per-frame "drain to client" step: clear the logs after the client
   has read them, or send them through `ClientSink`. Reset or rebuild `LiveEffects` (and
   the `scene`) in `App::load_game_from`.
6. **Remove test scaffolding from `ObjectRecord`.** The `ai_*` fallback fields should be
   set through a test AI module, not read as a production fallback.
7. **Bring the binding documents in line.** Update lines 42 and 62 of the agent guidance file at the repository root and the CI
   remark, `AGENTS.md` Gate V3, `ARCHITECTURE_SPEC.md` §1.5 (mark it as superseded and
   record the real trait shape and the resident-module mode), and the stale
   `OPEN_DECISIONS.md` lines. Add a check to `scripts/unported_inventory.py` that flags a
   remark saying "X is unported" when the registry has X.
8. **Tighten Gate V1.** Add rules for float `min`/`max`, `exp_m1`, `ln_1p`, `recip` and
   `to_degrees`. Use a token-aware scan, or require a `// determinism-ok` note on float to
   int casts in `zh_logic` behind a ratchet that fails only on new ones.
9. **One table for module metadata.** Have `register_module` take its facet mask, phase
   and AI flag from `module_data::builtin(name)` instead of stating them again, or add a
   test that both tables agree for every registered module.
10. **Small clean-ups.**
    - Remove the `unsafe` in `upgrade_module.rs:663`.
    - Add self-tests for `make_ref_copy.py` and `progress.py`.
    - Share the retail and user-directory lookup between `zh_sim` and `zh_app`, and
      make it platform-aware before the Windows and Linux work.
    - Consider Git LFS, or compressing the largest golden JSON files.

## Checked and found sound

- **Crates.**
  - There are no dependency cycles and no simulation-to-client dependency.
  - `zh_common`, `zh_assets`, `zh_logic`, `zh_sim`, `zh_ffi`, `zh_net`,
    `zh_client_core` and `zh_video` have zero external crates, transitively.
  - All external crates are pinned with `=`.
- **Linting and serialization.**
  - Gate V1 passes (942 files, 0 violations), and its exemptions in simulation source
    are few and give reasons.
  - The `Xfer` API cannot take `usize`.
- **Arenas.**
  - `ObjectArena::link_into_world` prepends to the list.
  - `ModuleArena` checks the generation on restore (`arena/mod.rs:532-541`) and refuses
    to take a payload twice (`arena/mod.rs:517-527`).
- **Scheduler.** The sleepy heap is a 1:1 port with strict priority comparison.
- **Client isolation.**
  - Client crates hold only `&SimContext`.
  - Audio-length answers go into the logic only in single-player games and never in
    replays.
- **Input.**
  - Network and replay commands are checked against the player bound before dispatch.
  - The saved-game load path has no `unwrap` or `expect`.
- **Network play.** It exchanges and compares logic CRCs (`zh_net/src/crc_check.rs`).
- **Tests.**
  - No `todo!()` in any `src`.
  - Only 2 `#[ignore]` tests, each with a reason.
  - 1,236 `#[test]` functions across the workspace.
- **Repository checks.** `port_map.py --check`, `unported_inventory.py --check` (287
  markers: 64 state, 75 client, 104 not needed, 44 unknown) and
  `gen_engine_sim.py --check` all pass.
- **Platform code.** No Rust source is gated on the target OS, and archive lookups ignore
  case.
