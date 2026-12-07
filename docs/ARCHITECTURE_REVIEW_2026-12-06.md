# Architecture review, 2026-12-06

- **Date:** 2026-12-06
- **Commit reviewed:** `4acff8d0` (branch `integrate/load10`), 270 commits after the
  previous review's `42fab880`.
- **Scope:** a static read of the 11 workspace crates (about 318,000 lines in
  `crates/*/src`, about 152,000 in `crates/*/tests`), `scripts/`, the CI workflow, and the
  documents `AGENTS.md`, the agent guidance file, `README.md`, `docs/STATUS.md`,
  `docs/MERGE_GATE.md`, `docs/OPEN_DECISIONS.md`, `docs/CLIENT_ARCHITECTURE_PLAN.md` and
  `docs/ARCHITECTURE_REVIEW_2026-12-04.md` (removed after this review; it is in git history, and
  the status of each of its findings is below). Nothing under `vendor/` or `target*/` was read.
- **Method:** nothing was built, tested or run. Counts come from `grep`, `wc`, `git log` and
  small Python counters (trait methods, struct fields, pre-check sites, code-health markers
  per crate, stopping each file at its first `#[cfg(test)]`). Line numbers refer to
  `4acff8d0`. A count from a regular expression is an estimate; where it matters, the
  limits are stated.

## Summary

1. **The re-entrancy guard has a blind spot.** `dispatch_hook` records a refused
   re-entrant call, but 46 call sites check `is_executing` first and skip the call
   themselves, so nothing is recorded. About 20 of these are outside the test-only AI path
   (contain, body, countermeasures, stealth, rebuild hole, spawn, OCL decals). The fix is
   to delete the pre-checks: `dispatch_hook` refuses the same calls and counts them. This
   is the highest return on effort in this review.
2. **The guard runs on only one of the three whole-game checks.** The generated-game
   comparison fails on a gap. The 24 recorded games only print the gaps, and the save gate
   (games that are loaded and played on) does not look at them. One allow-list entry also
   contradicts itself (`TransportContain` under `onCapture`).
3. **The `sim/mod.rs` split moved code but not churn.** The file went from 16,637 to 5,072
   lines and `MockSimApi` is gone. But the traits grew to 244 (`SimView`) and 365
   (`SimApi`) methods, and Rust needs one block per trait `impl`, so `mod.rs` keeps 457
   one-line forwarders to inherent methods in the topic files. It is still the most edited
   file: 47 of the 237 non-merge commits since 2026-12-04.
4. **Test scaffolding still lives in production state and paths.** 30 of the 35 event logs
   that `SimWorld` drains are read only by tests. Headless runs (`zh-sim`, every gate game)
   never drain them, so they grow for the whole game. The four `ObjectRecord` AI fallback
   fields are still set only by tests. About 26 non-resident AI branches in
   `sim/ai_orders.rs` serve only the 23 test files that build AI stand-in modules.
5. **The save side channel grows fast and is written twice.** `CHUNK_ZhExtra` reached
   version 18 in four days (20 commits). Its save and load bodies are two hand-written
   functions of about 265 and 280 lines. No fixture of an older version exists, so the 17
   version gates are untested. The save gate (17 games) is what keeps save and load in step.
6. **Gate V1 is still a line regex, with no type information.** It now covers float
   `min`/`max` and more float methods, but 165 `.min(`/`.max(` calls in `zh_logic` cannot
   be typed, and nothing catches a call split over two lines. The workspace has no clippy
   configuration. Clippy's `disallowed-methods` is type-aware and would close most of this.
7. **Of the 28 findings of 2026-12-04:** 9 are fixed, 10 partly fixed and 9 still open.
   Most of the open ones are low severity.

## Findings

Ordered by return on effort.

### 1. Pre-checked skips bypass the re-entrancy counter (high)

- **Evidence.**
  - `SimContext::dispatch_hook` (`sim/mod.rs:2885-2933`) calls `note_refused_dispatch`
    when `take_payload` returns `TakeError::Reentered` (`sim/mod.rs:2891-2897`).
  - 46 sites call `self.world.modules.is_executing(slot)` and only then call
    `dispatch_hook`. None of them has an `else` branch, so the skip is silent. Examples:
    - `sim/containers.rs:350, 463, 485, 591, 614, 727, 754` (`setPassengerAllowedToFire`,
      `killAllContained`, `harmAndForceExitAllContained`,
      `recalcApparentControllingPlayer`, `exitObjectByBudding`, `exitObjectViaDoor`,
      `containReactToTransformChange`);
    - `sim/combat.rs:1723, 1872, 1910, 2009` (`setDamageState`,
      `reportMissileForCountermeasures`, `reloadCountermeasures`, `setInitialHealth`);
    - `sim/special_powers.rs:776, 803, 843` (`markAsDetected` and others);
    - `object/ocl_runtime.rs:316, 1158, 1174`;
    - `sim/object_lifecycle.rs:1251` (`startRebuildProcess`);
    - `sim/module_dispatch.rs:121`;
    - `sim/ai_orders.rs:179` (`withWeaponSlaves`) and 25 AI-order sites in the same file.
  - `scripts/script_world.rs:2167` uses the free `with_module_dispatch`, which does not
    count refusals either.
  - `sim/module_dispatch.rs:332` (`lend_module`) also checks `is_executing`, but there the
    check is part of the mechanism and is correct.
- **Why it matters.** The hidden-gap guard (`sim/hidden_gaps.rs`, `zh-sim --fail-on-gaps`)
  was built to make every refused re-entrant call visible. These sites are the same class
  of divergence: the reference re-enters and runs, and the port does nothing. They are
  invisible to the guard, so a clean gap report says less than `STATUS.md` claims.
- **Recommendation.** Delete the `if !...is_executing(..)` wrapper at each of the other 45
  sites and keep the `dispatch_hook` call. The behaviour does not change, because
  `take_payload` refuses an executing module anyway, but each refusal is then counted
  under its hook name. Route `set_warehouse_cash` in `script_world.rs` through
  `dispatch_hook` too. Then run the generated games: any new `gaps reached:` row is a real
  difference that was hidden. Add a test like the existing one that rejects an unlabelled
  `dispatch_module`, so that it also rejects `is_executing(..)` directly before a dispatch.
  **Effort:** about an hour of edits, plus one generated-game run.

### 2. The gap guard is enforced on generated games only (medium)

- **Evidence.**
  - `generated_games_are_reported` (`tests/golden_game_crc_long.rs:990-1020`) fails on any
    offender.
  - `retail_whole_replays_match_the_ratchet` (line 812) prints the gaps through `summary`
    (line 786) but never asserts on them.
  - `generated_games_save_gate` (line 1059) asserts only that saves round-trip and play on
    (line 1096). A gap reached after a load is not checked.
  - Campaign games are not compared with the reference at all (`STATUS.md` item 4, #104).
- **Why it matters.** The recorded games are the only whole-game check of real human
  orders from real players. A loaded game runs code paths (post-load rebuilds) that a
  fresh game does not.
- **Recommendation.** Assert `found.gaps.is_clean()` in the corpus test and in the save
  gate, with the same "report every game, then fail" pattern as
  `generated_games_are_reported`. **Effort:** under an hour.

### 3. A contradiction in the `onCapture` allow-list (medium)

- **Evidence.** `reentry_is_accounted` (`sim/mod.rs:2505-2585`). The `onCapture` arm lists
  `TransportContain` among the modules that override `onCapture` (line 2561). The same arm
  accepts any module in `OPEN_CONTAIN` (line 2571), and `OPEN_CONTAIN` includes
  `TransportContain` (line 2506). So a refused `onCapture` on a `TransportContain` counts as
  harmless. That is true only if the module does not override the method, which the list
  says it does.
- **Why it matters.** The allow-list decides what the gate fails on. An entry that is too
  wide hides a real difference.
- **Recommendation.** Check `TransportContain.h` and `TransportContain.cpp` at the pinned
  commit. If it overrides `onCapture`, apply the `OPEN_CONTAIN` shortcut only to modules not
  in `OVERRIDES`. Give each arm a unit test that names its C++ file and line. **Effort:**
  minutes.

### 4. The trait surface still concentrates edits in `sim/mod.rs` (medium)

- **Evidence.**
  - `trait SimView` at `sim/mod.rs:777` has 244 methods. `trait SimApi: SimView` at line
    1314 has 365. Neither has a default body. On 2026-12-04 they had 238 and 357.
  - `impl SimView for SimContext` (lines 3006-3734) and `impl SimApi for SimContext`
    (lines 3774-5072) contain 164 and 293 calls of the form `SimContext::name(self, ...)`.
    Those are forwarders to inherent methods in the 26 topic files under `sim/`.
  - The `sim/` folder holds 20,828 lines, up from the 16,637 of the old single file, even
    though the 2,934 lines of `MockSimApi` were deleted.
  - About 3,800 of the 5,072 lines of `mod.rs` are trait declarations, forwarders and the
    `SimWorld` (121 fields) and `ObjectRecord` (101 fields) structs.
  - Since 2026-12-04, 47 of 237 non-merge commits touched `sim/mod.rs`. The next most
    edited file had 14.
- **Why it matters.** Adding one cross-module question now costs three edits (the trait,
  the forwarder, the inherent method) instead of four, but all three trait-side edits still
  land in one file, which parallel workers conflict on first. `crates/zh_ffi/build.rs`
  watches only `sim/mod.rs` (line 19), so it relies on the traits staying there.
- **Recommendation.** Rust allows only one `impl` block per trait. To spread the impls,
  split the trait instead: one sub-trait per topic (`ContainApi`, `CombatApi`,
  `AiOrderApi`, ...), with `SimApi` as their union by supertraits and a blanket impl. Each
  sub-trait and its impl then live in the topic file, and the forwarders disappear.
  - Generate the first cut with a script from the existing topic files, so that it costs
    compute, not tokens.
  - Update `scripts/gen_engine_sim.py` and the `rerun-if-changed` lines of `zh_ffi/build.rs`
    at the same time.
  - Modules can later take only the sub-trait they need.

  **Effort:** one to two days, mostly mechanical.

### 5. Test taps and unbounded logs in `SimWorld` (medium)

- **Evidence.**
  - `sim/client_events.rs:17-55` drains 35 logs. Only five are read by a client crate
    (`triggered_fx_lists`, `triggered_damage_fx`, `scorches`, `floating_money_texts`,
    `radar_feedback`). The other 30 are read only by tests, as the module's own doc comment
    says (lines 3-7).
  - `drain_client_events` is called by `zh_app` (`app.rs:204-206`, `net_game.rs:399`) and
    by tests. `zh_sim`, `GameSession` and the whole-game tests never call it, so in every
    headless game every log grows for the whole game. The untried save games are 18,000 to
    27,000 frames long (`STATUS.md`).
  - Some taps allocate on every call, for example `ai_commands.push((obj_id,
    order.to_owned()))` for each AI order (`sim/ai_orders.rs:136` and 25 more pushes).
  - The guard `tests/client_events_drain.rs` checks that draining does not change the CRC
    of a synthetic state. A grep confirms that no `zh_logic` source reads any drained log;
    every reference is a push.
- **Why it matters.** It is memory and time in every gate game, and the test-only logs
  make `SimWorld` larger and harder to read. It also mixes observation with state.
- **Recommendation.**
  - Short term: drain once per frame in `GameSession::step` when no client is attached, or
    in `zh-sim` and the game tests after each frame. **Effort:** an hour.
  - Then move the 30 test-only logs behind one `ObservationSink` trait object on
    `SimContext` (like `ClientSink`), with a recording implementation for tests and a no-op
    in production. **Effort:** about a day.

### 6. Test-only paths in production AI code (medium)

- **Evidence.**
  - In `zh_logic/src`, only `AiUpdate` implements `as_ai_mut`
    (`modules/update/ai_update.rs`), and it also implements `ai_call_entry`
    (line 3055), so every production AI module is resident.
  - `resident_order` (`sim/ai_orders.rs:111-136`) handles resident modules. The
    non-resident branch after it in about 26 order functions (for example
    `sim/ai_orders.rs:157`, `1195`, `1270`, `2014`) can only be reached by a test module.
  - 23 test files define their own `as_ai_mut` stand-in.
  - The `ObjectRecord` fallback fields `ai_goal_object`, `ai_enter_target`,
    `ai_current_victim` and `ai_current_victim_pos` (`sim/mod.rs:737-747`) are still
    written only by tests (8 test files). Production only clears `ai_goal_object`
    (`sim/ai_orders.rs:1867`).
- **Why it matters.** Production code carries a second AI dispatch mode that real games
  never run, and getters fall back to test fields. A missing production answer can hide
  behind a test fallback.
- **Recommendation.** Give tests one shared resident test AI (an `AiUpdate` built from
  test data, or a small module that implements `ai_call_entry`). Migrate the 23 files, then
  delete the non-resident branches and the four fallback fields. **Effort:** one to two
  days. It can be done file by file.

### 7. `CHUNK_ZhExtra` and the hidden AI state (medium)

- **Evidence.**
  - `gamelogic/save_extra.rs:49`: `VERSION = 18`. The file has had 20 commits since
    2026-12-03 and 14 since 2026-12-04.
  - `save_extra` (lines 224-489) and `load_extra` (lines 795-1075) are separate
    hand-written bodies. The helpers between them (`xfer_weapon_store`, `xfer_energy`,
    `xfer_steering`, ..., lines 489-795) are bidirectional, which is the safer form.
  - `load_extra` has 17 `if version >= N` gates (lines 933-1062). `AiUpdate::xfer_hidden`
    (`modules/update/ai_update.rs:2869`) is at version 10 with its own gates, and its
    blocks are not in version order (the `>= 4` block comes before `>= 3` and `>= 2`). That
    is correct only while one function writes and reads them all.
  - No test fixture holds a save of an older version (no `*.sav` in the tree, and no test
    names an old version), so every gate below the current version is untested.
  - Each section of the block repeats the object list (`count` plus object id per entry):
    partition cell, model condition, debris, heights and others.
  - `with_module` (lines 53-70) reaches modules through `dispatch_hook("withModule")`, so
    a save drains deferred operations and syncs sidecars. A save is therefore not strictly
    read-only.
- **Why it matters.** The save gate (17 games) and `save_round_trip.rs` catch drift between
  the two bodies, but only for the state those games reach. Every new hidden field costs a
  version bump and two matched edits. The old-version branches are code that nothing runs.
- **Recommendation.**
  - The project has no released saves, so reset both versions to 1 at the next milestone
    and delete the gates. Or keep them, and commit one small save per version as a fixture.
  - Fold `save_extra` and `load_extra` into one function of the `Xfer` mode, as the helpers
    already are.
  - Write one per-object record instead of several per-object sections.
  - Make `with_module` read the payload through the arena directly when saving, instead
    of dispatching.

  **Effort:** about one day, checked by the save gate.

### 8. Gate V1 has no type information (medium)

- **Evidence.**
  - `scripts/lint_determinism.py` (238 lines) still matches one line at a time
    (`lint_source_text`, lines 160-185). The DET012 description says itself that it
    "cannot see the type of a variable" (lines 15-19).
  - `zh_logic` has 165 `.min(`/`.max(` calls, 11 `.clamp(` calls and 678 `as Int` casts
    that the linter cannot classify.
  - `strip_line_comment` still cuts at the first `//`, even inside a string.
  - There is no `clippy.toml`, no `[lints]` table, and no clippy step in
    `bootstrap_repo.sh` or CI.
- **Why it matters.** A float `min` between two variables, a transcendental split over two
  lines, or a `HashMap` reached through a type alias passes Gate V1. Whole games would
  probably catch the result, but only if a game reaches it.
- **Recommendation.** Add a `clippy.toml` with `disallowed-methods` (`f32::min`,
  `f32::max`, `f32::clamp`, `f32::sin` and the other transcendentals, `f32::mul_add`,
  `f32::recip`, ...) and `disallowed-types` (`std::collections::HashMap`, `HashSet`,
  `BinaryHeap`, `RefCell`).
  - Run `cargo clippy -p zh_common -p zh_logic -p zh_net -- -A clippy::all -D
    clippy::disallowed_methods -D clippy::disallowed_types` in the bootstrap.
  - These lints resolve types, so they see variables, aliases and calls over several
    lines.
  - Allow existing sites with `#[allow]` plus a reason, which is the same contract as
    `determinism-ok`.
  - Keep the regex linter for DET006 and DET007.

  **Effort:** half a day to set up. The first run will need some triage.

### 9. 226 test binaries in `zh_logic` (low to medium)

- **Evidence.** `crates/zh_logic/tests` has 226 top-level `.rs` files (171 golden suites).
  Cargo builds each one as its own binary that links all of `zh_logic` (210,000 lines).
  `game_start_support/mod.rs` is pulled in by `#[path]` 13 times, with
  `#[allow(dead_code)]`.
- **Why it matters.** Link time and disk use are paid 226 times per profile and per
  feature set (`retail-crc`, `retail-xfer-save`, `call-sites`). The memory notes already
  track the disk budget. Duplicated helpers drift: `machine_lock` has three copies, and only
  the one in `golden_game_crc_long.rs:798` honours `ZH_GAMES_NO_LOCK`
  (`golden_game_frames.rs:672`, `golden_save_late.rs:198`).
- **Recommendation.** Group the golden suites into a few test crates, one `main.rs` with a
  `mod` per suite: for example `golden_units`, `golden_ai`, `golden_scripts`. Keep
  `golden_game_crc_long` and the other files the gate names on their own. Move
  `machine_lock` and the retail helpers into one shared support module. **Effort:** one
  day, mechanical and scriptable.

### 10. `ObjectSlot` has no generation (low)

- **Evidence.** `ObjectSlot(pub u32)` (`arena/mod.rs:13`). `ObjectArena::free` bumps the
  node generation and pushes the slot on a LIFO free list (`arena/mod.rs:840-851`), so a
  slot is reused at once. Generation-checked access (`get_checked`, `get_mut_checked`,
  `is_slot_current`) has one caller outside the arena. There are 412 unchecked
  `objects.get(` calls.
- **Why it matters.** A stale slot kept in a module or record reads a different object
  after reuse. Whole games pass, so no such path is known today, but nothing prevents a new
  one. `README.md:116` says objects live in "generational arenas".
- **Recommendation.** Do not retrofit the whole codebase. Add a debug-only check: in test
  builds, store the generation with each slot kept in `ObjectRecord` or `SimWorld`
  (`contained_by`, `team_members`, ...) and assert it on use. **Effort:** half a day for the
  long-lived fields.

### 11. Client UI logic sits in `zh_app` (low)

- **Evidence.** 24 of 44 files in `zh_app/src` (10,865 of 24,126 lines) do not mention
  `winit`, `wgpu`, `zh_render`, `zh_audio` or `cpal`, for example `shell_menus.rs`
  (1,891), `host.rs` (1,081), `lan_menus.rs` (885), `bar_host.rs` (838), `script_ui.rs`,
  `observer_ui.rs`, `campaign.rs` and `save_menus.rs`. `CLIENT_ARCHITECTURE_PLAN.md` §5
  (line 142) puts about 95% of the UI code in `zh_client_core` so that it can be tested
  without a window or external crates.
- **Why it matters.** Its 26 test files (10,181 lines) compile against the crate that pulls
  in `winit` and the renderer. The simulation boundary is not affected: client crates hold
  `&SimContext`, and the only write is `drain_client_events` (`app.rs:204-206`).
- **Recommendation.** Move the window-free menu and host logic to `zh_client_core` when
  those files are next changed, or update the plan to say where it lives. **Effort:** a
  few days, so not urgent.

### 12. Smaller items (low)

- **`lend_self` can drop changes silently.** It lends a clone and swaps it back only if
  `take_payload` succeeds after the call (`modules/behavior/behavior_module.rs:101-115`,
  `sim/module_dispatch.rs:326-341`). If the module is freed during the lent call, `this`
  keeps its state from before the call, with no record. Count that case like a refusal.
- **Unsafe seed CRC.** `random_value.rs:150-160` hashes `logic_seed` with
  `from_raw_parts`, which depends on byte order. Use `to_le_bytes`. The `static mut
  GLOBAL_PRNG` (line 339) is used only by `zh_ffi`.
- **`ScriptWorld` defaults.** It still has three `unimplemented!` default bodies
  (`scripts/script_engine.rs:482, 568, 573`). There is one production implementor and
  two test ones. Remove the defaults so that the compiler checks them.
- **`DerivedAi` panics.** There are 14 `panic!` calls in AI accessors (for example
  `jet_ai_update.rs`, `chinook_ai_update.rs`). They are invariant checks, not input paths.
- **`zh_ffi/build.rs` needs Python** on every workspace build (lines 24-40). This is
  acceptable, because the other tooling needs it too, but it is a new build-time
  dependency.
- **Stale test comments.** Eight test files still say "remove the `#[ignore]` attribute
  below", but no such attribute is present: `zh_common/tests/golden_pkt004.rs`,
  `golden_pkt017.rs`, `golden_pkt038.rs`, `golden_pkt064.rs`, `golden_pkt077.rs` and
  `golden_wp7_2b_compression.rs`, and `zh_logic/tests/golden_pkt406_radar.rs` and
  `golden_pkt434_scripts.rs`. Only 2 `#[ignore]` remain in the workspace.
- **Golden vectors.** There are 552 tracked files, about 497 MB on disk. The largest is
  `S11_ContainerStates.json` at 19 MB. `.gitattributes` has no LFS or compression rule.

### Checked and found sound

- **Dependency direction.** No simulation crate depends on a client crate. `zh_common`,
  `zh_assets`, `zh_logic`, `zh_sim`, `zh_ffi`, `zh_net`, `zh_client_core` and `zh_video`
  have no external dependencies. The five external crates are exactly the approved ones,
  in the approved crates, pinned with `=`.
- **Global state.** There is no `std::time`, `Instant`, thread, `env::var`, `thread_local`,
  atomic or `OnceLock` in `zh_logic`. Its `determinism-ok` exemptions are down to 6, each
  with a reason.
- **`f64` use.** The 44 `f64` uses in `zh_logic` mirror C++ `double` promotion (for
  example `spatial/partition_grid.rs:129`, `structure_topple_update.rs:308`).
  `player/team.rs:61-120` reproduces libc++ `unordered_map` order for the relation maps, so
  saves match byte for byte.
- **Effects and scene after a load.** These are reset and rebuilt
  (`zh_app/src/saves.rs:119-132`).
- **Module metadata.** A test now checks that the registered metadata agrees with
  `BUILTIN_ZH_MODULES` (`modules/module_factory.rs:845-880`).
- **Retail skips.** They fail under `ZH_REQUIRE_RETAIL=1`, and
  `scripts/check_retail_skips.py` runs in the bootstrap (lines 72-73).
- **Script self-tests.** Every script in `scripts/` either has a `test_*.py` or runs
  `--self-test` in `bootstrap_repo.sh`.
- **Platform paths.** `zh_common::install_dirs` is the one platform-aware lookup, used by
  `zh_sim` (`main.rs:63-67`), `zh_app` (`retail.rs:45-46`) and `zh_video`.

## Fixed since the review

Pushed on 2026-12-06 in `790f86f8` and `2afbe770`, after a full gate run:
- **Finding 1.** The pre-checks are gone from 51 dispatch sites, more than the 46 counted
  above: 44 skip blocks, 6 early returns and one `else if`. (The commit message says 50.)
  The other `is_executing` checks stay, because they skip nothing: deferred operations,
  sidecar reads, `lend_module`, the dispatch itself, and one bridge-damage check that
  guards no call on that module. `set_warehouse_cash` goes through
  `dispatch_hook`. The source test `no_dispatch_is_skipped_by_an_is_executing_check`
  (`sim/hidden_gaps.rs`) rejects a new pre-check. The gate found no new gap.
- **Finding 2.** The recorded games and the save gate fail on a gap, after reporting every
  game. The save gate checks the whole game and each game played on after a load.
- **Finding 3.** `TransportContain` overrides `onCapture` (`TransportContain.h:81`), so the
  `OPEN_CONTAIN` shortcut was dropped from that arm. The test
  `on_capture_refusals_follow_the_reference_overrides` names each override.
- **Finding 12, stale test comments.** There were 17 files, not 8. All are fixed.

Pushed on 2026-12-07 in `48bfdb0a`, after a full gate run:
- **Finding 8.** `clippy.toml` forbids the float methods of DET003 and DET012 (`min`, `max`
  and `clamp` included) and the types of DET001 and DET002. `bootstrap_repo.sh`, and so CI,
  runs clippy with these lints denied on `zh_common`, `zh_logic`, `zh_net`, `zh_assets` and
  `zh_sim`. The client crates are left out: they only draw and play sound. Its first run
  found two sites, both now written as the reference compares: `div_safe_f32`
  (`BaseAlgorithm.h:59`) and the cliff flags in `zh_assets/src/map.rs`
  (`WorldHeightMap.cpp:2443-2450`). The regex linter stays for DET006, DET007 and the
  client crates.
- **Finding 12, the rest.** The logic seed CRC hashes the words' little-endian bytes. A
  module freed during a `lend_module` call is counted under `lendModule`, so a game that
  reaches it shows a gap. `ScriptWorld` has no `unimplemented!` defaults. Still open from
  finding 12: the `DerivedAi` panics, `zh_ffi/build.rs` needing Python, `static mut
  GLOBAL_PRNG`, and the size of the golden vectors. All four are settled below (2026-12-08).

Pushed on 2026-12-07 in `ecc6b1d2` and `10043ba9`, after a full gate run:
- **Finding 5, short term.** `zh-sim` and the whole-game tests drain the client event
  logs after every frame, so they no longer grow for a whole headless game. Moving the 30
  test-only logs behind an observation sink is still open.
- **Finding 6.** The tests' 23 AI stand-ins share one resident test AI
  (`tests/support/resident_ai.rs`). Deleted: the non-resident branch of 22 order and call
  functions in `sim/ai_orders.rs`, `order_ai`, 23 `AiUpdateFacet` methods only those
  branches called, and the four `ObjectRecord` fallback fields. `golden_s8_ai_orders` no
  longer checks a goal kept on an object without an AI, which only the fallback did.
  Still used only by test AIs: the record's locomotor fields and the "unported AI" path in
  `object_lifecycle.rs`.

Pushed on 2026-12-07 in `b1aa9857` to `37461770`, after a full gate run:
- **Finding 7.** By owner decision 13, `CHUNK_ZhExtra` (was 18), the hidden AI state (was
  10) and the three guard machines' hidden blocks (were 2 and 3) are at version 1, and
  every old-version branch is gone. `save_extra` and `load_extra` are one function,
  `xfer_extra`, driven by the `Xfer` mode; `save_extra.rs` went from 1,075 to 785 lines.
  One `ObjectExtra` record per object replaces the nine sections that each repeated the
  object list. A save reads module payloads from the arena (`module_in`) instead of
  dispatching, so it no longer drains deferred operations.

Pushed on 2026-12-07 in `2fa40e65` to `fc5e72e8`, after a full gate run:
- **Finding 4.** `SimView` and `SimApi` are unions, by supertraits with blanket impls, of
  30 topic sub-traits declared in 16 topic files under `sim/` (`AiOrderApi`, `CombatView`,
  `ContainApi`, ...; `core_access.rs` is new). `sim/mod.rs` went from 5,069 to 1,588 lines
  and holds no trait body or forwarder. 457 forwarders are gone; 152 remain in their topic
  files, where the inherent method has another name or other callers. Code that calls the
  methods on a concrete `SimContext` imports `sim::prelude::*`. `gen_engine_sim.py` reads
  the sub-traits, and `zh_ffi/build.rs` watches the whole `sim/` folder. Some doc comments
  still link to `SimApi::x`.

Pushed on 2026-12-07 in `eba981d3` and `ba29d999`, after a full gate run:
- **Finding 5, the rest.** 30 test-only logs left `SimWorld` for an observation sink
  (`sim/observations.rs`). The logic reports a borrowed `Observation`, which the default
  `NoopObservationSink` drops without allocating. Tests install the recording sink
  (`SimContext::new().recording()`) and read `sim.observed()`. `spawned_ocls`, never
  drained, moved too; `slaved_die_notifications`, never written, is gone. The five logs a
  client reads stay on `SimWorld`.
- **Finding 10.** In debug builds `ObjectRecord::contained_by` and `SimWorld::team_members`
  keep the generation of the slot they hold, and every use through
  `ObjectRecord::container`, `container_of` or `team_member_list` asserts that the slot was
  not reused. Release builds compile the checks away. They found no stale read. Not
  covered: slots held in module payloads, and the save path's read of `contained_by`.
  The first version checked every team member on every read; on a growing team that made
  one debug suite run for over 10 minutes, and CI's Linux job timed out. Since `79b01262`
  the members of every team are checked once per despawn (`ObjectArena::despawn_count`),
  since a kept slot goes stale only through a despawn.

Pushed on 2026-12-07 in `ce04b884` to `c893d31b`, after a full gate run:
- **Finding 9.** 219 `zh_logic` suites sit in eight grouped test binaries
  (`tests/<group>/main.rs`: `pathfind`, `ai`, `scripts`, `modules_wp5`, `modules_pkt`,
  `updates`, `data`, `world`); seven files the scripts and gate run by name stay
  top-level. Test binaries went from 227 to 16, the debug test build from 8.7 GB to 5.1 GB;
  a clean build takes as long as before. `machine_lock` exists once, in
  `tests/game_start_support/mod.rs`, and every whole-game suite honours
  `ZH_GAMES_NO_LOCK`. A larger crate needs more memory to compile: the gate's first build
  of the grouped binaries took the Mac down to 14% free.
- **Finding 11** stays as the review recommends: the window-free UI files move to
  `zh_client_core` when they are next changed. `CLIENT_ARCHITECTURE_PLAN.md` §5 says
  where they live now.

Settled on 2026-12-08, the last of finding 12 and the rule for finding 11:
- **`static mut GLOBAL_PRNG`.** The C ABI's generator and the `call-sites` draw log are
  `Mutex` statics, so `random_value.rs` has no `unsafe` left. Only `zh_ffi` calls the free
  functions; the simulation owns its own `PrngState`. The two functions marked
  `track_caller` lock directly, because a closure would end the caller chain.
- **`DerivedAi` panics: kept, by design.** Each is the downcast of an AI module to its
  derived type, where the C++ uses a `static_cast`. Reaching one means a module factory
  bug, not bad input, so failing loudly is right.
- **`zh_ffi/build.rs` needs Python: kept, by design.** Its doc comment gives the reason (a
  committed copy went stale and conflicted). The README lists `python3` as a
  prerequisite.
- **Golden vector size: kept.** The files are about 497 MB on disk but pack to about
  97 MB in git, because the JSON compresses well. Git LFS would charge bandwidth for every
  clone of a public repository and gains little. `.gitattributes` marks
  `docs/golden_vectors/` as generated, so GitHub folds them in diffs and leaves them out
  of the language statistics.
- **Finding 11.** Of the 24 window-free files in `zh_app`, 13 depend on nothing in
  `zh_app` that needs a window and can move as they are; the other 11 first need parts of
  `view`, `app`, `shell`, `text_ui`, `control_bar_ui`, `general_ui` or `render` split out.
  New window-free UI code goes into `zh_client_core` (`CLIENT_ARCHITECTURE_PLAN.md` §5).

## What each finding costs to fix (added 2026-12-06)

This Mac is shared with other agents, so only one memory-heavy task runs at a time
(AGENTS.md §4.2). Any change to the simulation also needs a full merge-gate run, about three
hours, before it reaches `main`. Batch simulation changes so that one gate run proves several
of them.

| Finding | Writing it | Proving it | Class |
|---|---|---|---|
| 12 (stale `#[ignore]` pointers in eight test files) | comment edits | none | no resources |
| 3 (`onCapture` allow-list contradiction) | one function | `cargo test -p zh_logic --lib`; changes only what the guard reports | light |
| 8 (no clippy configuration) | a `clippy.toml` with `disallowed-methods` | one `cargo clippy` run (check-level build) | light to moderate |
| 1 (pre-checked skips not counted) | about an hour: delete 45 pre-checks | a full gate run; the guard may then report gaps that need triage | gate |
| 2 (guard on recorded games and saves) | small test-harness change | a full gate run | gate |
| 4 (split `SimView`/`SimApi` into topic traits) | large refactor | large compile and a full gate run | heavy |
| 5, 6 (test-only logs, fields and AI branches in production) | medium refactor | compile and a full gate run | heavy |
| 7 (`CHUNK_ZhExtra` written twice, no old-version fixtures) | fixtures, or one field list for save and load | the save tests and a full gate run | heavy |
| 9 to 11 (test binary count, `ObjectSlot` generation, UI logic in `zh_app`) | refactors | compile and tests; 10 needs a gate run | heavy |

Suggested order when resources allow:
1. Do finding 12 at any time.
2. Batch 3, 1 and 2, with 8 if wanted, into one gate run.
3. Then take the heavy refactors one at a time, each with its own gate run.

## Status of the 2026-12-04 findings

28 findings: **9 fixed, 10 partly fixed, 9 open.**

| # | 2026-12-04 finding (severity) | Status | Evidence |
|---|---|---|---|
| 1 | Written form of the external-crate policy (low) | Partly | The agent guidance file, `OPEN_DECISIONS.md` item 12 and `CLIENT_ARCHITECTURE_PLAN.md` §2 are correct. `zh_render/Cargo.toml:7` still says "The only crate with external dependencies". |
| 2 | `zh_render` dev-dependencies on `zh_logic`/`zh_sim` (low) | Open | `zh_render/Cargo.toml` `[dev-dependencies]`. Harmless. |
| 3 | Two drivers with duplicated retail paths (low) | Fixed | `zh_common/src/install_dirs.rs`, used by `zh_sim/src/main.rs:63-67` and `zh_app/src/retail.rs:45-46`. |
| 4 | God-trait and god-file; `MockSimApi`; `zh_ffi` regeneration (high) | Partly | `mod.rs` is 5,072 lines, `MockSimApi` is gone, and `zh_ffi` is generated in `build.rs` (commit `c68abe5f`). The traits grew to 244 and 365 methods, there are 457 forwarders, and `mod.rs` has 47 of 237 commits (finding 4). |
| 5 | `SimContext` has six fields, not three layers (medium) | Fixed (documented) | The agent guidance file documents the six fields, and `ARCHITECTURE_SPEC.md:185` marks §1.5 as superseded. The shape is unchanged by choice. |
| 6 | Client logs in `SimWorld` never cleared (medium) | Partly | `sim/client_events.rs` adds a drain, which `zh_app` calls. Headless runs never drain, and 30 of the 35 logs are test taps (finding 5). |
| 7 | Guidance file names the wrong dispatch function (drift) | Partly | It now says `SimContext::dispatch_module`, but `dispatch_module` has no production caller. All 188 production calls use `dispatch_hook`. |
| 8 | Resident-module mode not documented (drift) | Fixed | The agent guidance file's "Simulation shape" paragraph covers `resident_state_mut` and `lend_module`. |
| 9 | Re-entrancy refusals dropped silently (high) | Partly | Refusals that reach `take_payload` are counted by hook (`sim/mod.rs:2891-2897`) and fail generated games. 46 pre-checked sites and `script_world.rs:2167` are not counted, and the corpus and save gate do not fail on gaps (findings 1 and 2). 152 of 188 calls still discard the `Result`. |
| 10 | Module metadata in two tables (low to medium) | Partly | Both tables remain, but an agreement test exists (`module_factory.rs:845-880`). |
| 11 | `DerivedAi` accessors panic (low) | Open | 14 `panic!` calls in the AI modules. |
| 12 | Production seams answer with constants (high) | Partly | `CountedNoAiSeams` (`ai/seams.rs:393-405`) and `is_tap` (line 532) make a reached gap fail generated games. The trait is not split. `ground_or_structure_height` still returns `0.0` (`ai/seams.rs:129-131`), called from `combat/locomotor.rs:1854`. |
| 13 | Linter blind spots (medium) | Partly | DET012 (float `min`/`max`) and `exp_m1`, `ln_1p`, `recip`, `to_degrees` and `to_radians` were added. It is still single-line and untyped, with no cast rule (finding 8). |
| 14 | Client crates exempt from DET003/DET011 (low) | Open (by design) | `RENDER_EXEMPT_RULES` (`lint_determinism.py:144`) now also exempts DET012. |
| 15 | Logic draws from the client random stream (low) | Open (by design) | 10 call sites of `rng_client_int`/`rng_client_real` in `zh_logic/src`. |
| 16 | Global mutable state in `random_value.rs` (low) | Open | `static mut GLOBAL_PRNG` (line 339) and `from_raw_parts` (line 153). |
| 17 | Human orders checked only by the corpus (medium) | Fixed | 24 scripted human-order games (`tests/cpp_harness/gen_orders.py`, `STATUS.md`). |
| 18 | Retail suites pass silently (medium) | Fixed | `ZH_REQUIRE_RETAIL`, `retail_skip!` (63 files) and `check_retail_skips.py`. |
| 19 | Some areas covered only end to end (medium) | Open | No test file names `ai_guard`, `ai_dock`, `ai_pathfind`, `missile_ai_update`, `deliver_payload_ai_update`, `supply_truck_ai_update`, `script_orders`, `script_conditions` or `client_name_keys`. Whole games still cover them. |
| 20 | Golden vectors make the repository heavy (low) | Open | 552 files, about 497 MB. |
| 21 | Gate V3 and missing script self-tests (low) | Fixed | `AGENTS.md` §1.2 redefines V3. `make_ref_copy.py` and `progress.py` run `--self-test` (`bootstrap_repo.sh:70-71`). |
| 22 | Effects lost after a load (medium) | Fixed | `zh_app/src/saves.rs:119-132`. |
| 23 | macOS-only parts (low) | Partly | Platform-aware `install_dirs`, and `winit` with `x11` for Linux. `wgpu` still enables only `metal`. |
| 24 | Unneeded `unsafe` in `upgrade_module.rs` (low) | Fixed | No `unsafe` in non-test `zh_logic` code. |
| 25 | Test-only `ObjectRecord` fields; `ObjectSlot` without a generation (medium) | Open | `sim/mod.rs:737-747`, set only by tests. `arena/mod.rs:13` (findings 6 and 10). |
| 26 | `ScriptWorld` `unimplemented!` defaults (low) | Open | `scripts/script_engine.rs:482, 568, 573`. |
| 27 | `zh_ffi` vestigial but regenerated (low) | Fixed | Frozen, and generated into `OUT_DIR` by `build.rs`. No committed file remains. |
| 28 | Documents contradict the code (medium) | Partly | 8 of the 10 listed items are fixed. `CLIENT_ARCHITECTURE_PLAN.md` §1 and the `zh_render` description remain. New ones are listed below. |

## Doc-versus-code contradictions

1. **`docs/MERGE_GATE.md:31`:** "`GATE_SKIP_GAMES=1` skips this step, for changes outside
   `zh_logic` and `zh_common`". `zh_logic` depends on `zh_assets` (`zh_logic/Cargo.toml`), and
   uses it in `object/model_bones.rs`, `terrain/bridge_load.rs` and
   `gamelogic/game_engine.rs`. A `zh_assets` change can change the simulation. Add
   `zh_assets` to the rule.
2. **`docs/MERGE_GATE.md:96`:** "all six save games passed". Step 4 of the same file,
   `GATE_SAVE_GAMES` (`golden_game_crc_long.rs:1051-1053`) and `STATUS.md` all say 17.
   Mark the last-run section as the 2026-12-05 run of an older list, or update it.
3. **`docs/STATUS.md`, "Refused calls and stand-ins":** it says the guard fails on a refused
   re-entrant dispatch. Pre-checked skips are not recorded (finding 1), and only the
   generated-game comparison fails on a gap (finding 2).
4. **The agent guidance file, line 58:** "572 of 595 methods just abort". The traits now
   have 609 methods and `gen_engine_sim.py` wires 24, so 585 abort. Prefer wording without
   a count.
5. **The agent guidance file, line 65:** "Production dispatch is
   `SimContext::dispatch_module`". Production code calls `dispatch_hook` with the C++ hook
   name (188 calls). `dispatch_module` is a wrapper with no caller in `src`.
6. **`docs/OPEN_DECISIONS.md:22-25` (item 3):** it lists `ai_construct` among the stand-in
   draws. `ai_construct` now only chooses the locomotor set (`sim/mod.rs:4993-4995`). The
   draws are in `ai_init_state_machine` (`sim/ai_orders.rs:1887-1898`, four draws) and
   `ai_idle` (`sim/ai_orders.rs:1182-1215`, one draw).
7. **`docs/CLIENT_ARCHITECTURE_PLAN.md` §1:**
   - The table (lines 16-27) and line 46 describe `ClientEvent` values sent through
     `ClientSink`. The code has a 17-method `ClientSink` (`sim/mod.rs:482-553`) plus 35
     logs in `SimWorld`, drained by the app.
   - Line 45 describes interpolation between logic frames. `zh_app/src/app.rs:22-24` says
     this is not in the loop yet.
8. **`docs/CLIENT_ARCHITECTURE_PLAN.md` §5 (line 142):** "~95% of UI code" in
   `zh_client_core`. About 10,900 lines of window-free UI and host logic are in `zh_app`
   (finding 11).
9. **`crates/zh_render/Cargo.toml:7`:** "The only crate with external dependencies".
   `zh_app` and `zh_audio` have them too.
10. **`README.md`:**
    - Line 8 says "every game is checked against the original engine's own checksum at
      every checkpoint". Campaign games are not compared yet (`STATUS.md` item 4, #104).
    - Line 116 says "generational arenas", but object handles carry no generation
      (finding 10).
11. **`scripts/lint_determinism.py:4-5`:** the docstring says it scans `zh_common`,
    `zh_logic`, `zh_ffi` and `zh_sim`. It scans all of `crates/` by default (line 207) and
    has rules for the client crates.
12. **Eight test files** say to remove an `#[ignore]` that no longer exists (see finding 12).
