# CLAUDE.md

This file gives coding agents guidance for working with the code in this repository.

@AGENTS.md

AGENTS.md (imported above) is the binding project constitution. It covers the V&V gates, governance and hygiene rules, the GitHub Issue claiming protocol, and local-vs-remote task routing. This file only adds what AGENTS.md does not cover.

## Shared working tree

Several agents use this folder at different times. Uncommitted or untracked files may be another agent's unfinished work. Don't revert, reformat, stage or commit them unless the user says so. Before you touch a file you didn't create, check `git status` and its modification time (`stat -f %Sm <file>`). Stage files by explicit path, never with `git add -A` or `git add .`.

Start from `docs/STATUS.md`: what works, how it is checked and what is left. The remaining tasks are also GitHub issues labelled `status:remaining`. All work runs locally; remote agents are not used (AGENTS.md §4.1).

## Commands

```bash
./scripts/bootstrap_repo.sh                    # session start; also runs everything CI's Linux gate runs
python3 scripts/lint_determinism.py            # Gate V1 linter (defaults to crates/; pass paths to narrow)
cargo clippy -p zh_common -p zh_logic -p zh_net -p zh_assets -p zh_sim --lib --bins -- \
  -A clippy::all -D clippy::disallowed_methods -D clippy::disallowed_types   # Gate V1 with types (clippy.toml)
python3 scripts/port_map.py --check            # verify docs/PORT_MAP.md matches repo state (use --write to update)
cargo check --workspace                        # Gate V1 typecheck
cargo test --workspace                         # Gate V2-Golden: every golden-vector suite
cargo test -p zh_common --test golden_pkt087   # one suite (suites are crates/*/tests/golden_*.rs)
cargo test -p zh_logic --test data golden_sleepy_heap::<name_filter>   # a zh_logic suite: --test <group> <suite>::
ZH_REQUIRE_RETAIL=1 cargo test --workspace     # local gate: a missing game install fails the retail tests instead of skipping them
```

`ZH_REQUIRE_RETAIL=1` turns every retail-data skip into a failure. A test that needs the installed game calls `zh_common::retail_skip!("...")` (or `zh_common::retail_gate::require_or_skip`, re-exported as `zh_app::retail::require_or_skip`) where it finds the data missing, and `python3 scripts/check_retail_skips.py` fails on a bare early return around a retail lookup. Set it in a local gate run, never in CI: CI has no retail data. A wrong `HOME` or `ZH_DIR` otherwise reports green.

`python3 scripts/crc_diff.py <replay>...` (`env:local-full`; builds `zh-sim` with `--features call-sites`) names the first differing checkpoint of a game against the stock digests, then the section, object id, template, module and field, and groups several games by that signature (at most 30 lines; the stock engine is run on demand for the one checkpoint). `zh-sim <replay> --trace-crc DIR --trace-frame N` is its port side.

Script self-tests (AGENTS.md §1.3 requires one per script in `scripts/`): `python3 scripts/test_crc_diff.py`, `python3 scripts/test_lint_determinism.py`, `scripts/test_prep_packet.py`, `scripts/test_apply_ffi_seam.py`, `scripts/test_port_map.py`, `scripts/test_gen_engine_sim.py`, `scripts/validate_manifest.py`.

Changing a `SimView` or `SimApi` method needs no regeneration step: `crates/zh_ffi/build.rs` runs `scripts/gen_engine_sim.py` on every build and `include!`s the result, so there is no generated file in the tree. The script reads the unions in `sim/mod.rs` and implements each sub-trait they list from the topic file that declares it. A new method aborts with its name in the engine until you wire it (`WIRED` in the script plus `engine_<name>` in `engine_sim.rs`); `python3 scripts/gen_engine_sim.py --check` verifies that every wired name has its function.

These need `vendor/GeneralsX` (`env:local-full` only):
- `python3 scripts/prep_packet.py PKT-077` (or a module name) runs the Tier 0 slicer. It writes `packets/phase<N>/<PKT>_<Module>.md` from `docs/MODULE_MANIFEST.json`, the vendor C++ and the worker cheat sheet in `docs/RUST_CONVENTIONS.md`.
- `cargo build --release -p zh_ffi` produces `target/release/libzh_ffi.a`. `python3 scripts/apply_ffi_seam.py` then links it into `vendor/GeneralsX/GeneralsMD/Code/GameEngine/CMakeLists.txt`, and running it again is safe.
- `cargo run --release -p zh_common --example exhaustive_gamemath -- sinf` prints a digest over all 2^32 inputs. Compare it with `tests/cpp_harness/exhaustive_gamemath.c` linked against vendor `libgm.a` (the build line is in that file's header). The reference build tree is `vendor/GeneralsX/build/macos-vulkan`.

## Architecture

This is a bit-exact port of the Zero Hour `GameLogic`/`Common` simulation from `vendor/GeneralsX`, a gitignored local clone at the commit pinned in AGENTS.md. The port is correct only if it matches the C++ `XferCRC` / `GameLogic::getCRC()` bit-for-bit. That's why the code is deliberately shaped like the C++: it uses the `Int`/`Real`/`Bool` aliases from `zh_common::types` and keeps the C++ field order and evaluation order.

**Crates.** `zh_common`, `zh_logic`, `zh_assets`, `zh_client_core`, `zh_net`, `zh_ffi` and `zh_sim` have no external dependencies; keep it that way. The only approved exceptions are `wgpu` and `fontdue` in `zh_render`, `winit` in `zh_app`, and `cpal` and `symphonia` in `zh_audio` (owner, 2026-12-02 and 2026-12-03, `docs/OPEN_DECISIONS.md` item 12); ask before adding any other. `zh_common::golden_json` is a hand-rolled JSON reader for this reason.
- `zh_common` is the foundation:
  - `types`, `crc`
  - `random_value`: the logic, client and audio PRNG streams
  - `xfer`: the `Xfer` trait with Save/Load/Crc modes, `Snapshot` (`crc`/`xfer`/`load_post_process`), and `BitFlags`
  - `math`: fdlibm-exact `gm_*f` functions, coordinates, geometry
  - `core`: `Dict`, `NameKeyGenerator`, `StateMachine`
  - `ini`
- `zh_logic` is the simulation spine:
  - `arena`: `ObjectArena`/`ModuleArena` and the 64-bit `FacetMask`
  - `scheduler`: `SleepyUpdateHeap`
  - `economy`, `object`
  - `rules`: the enum/BitFlags registry
- `zh_ffi` is an `rlib` + `staticlib` C ABI that the C++ engine links. `include/zh_ffi.h` is written by hand, so change it in the same commit as `src/lib.rs`. **Decision 2026-12-05: it stays a workspace and default member** (nothing else depends on it, but it has 22 real tests and `build_oracle.py`/`build_rust_engine.py` build it), **and it is frozen:** its `SimView`/`SimApi` impl (all but a few dozen methods just abort) is generated by `build.rs` into `OUT_DIR`, never committed, so a new trait method costs no edit and no regeneration commit there. Wire a method only when a swap test needs it.

**Strangler-fig FFI** (PLAN.md §4, docs/ARCHITECTURE_SPEC.md §2) is now only a test tool, for running a Rust module inside the C++ engine. The finished game has no C++ (`docs/OPEN_DECISIONS.md` item 10), and `zh_ffi` is frozen (see its crate entry). It has three patterns:
- Pattern 1 replaces stateless or global functions (CRC, RNG).
- Pattern 2 is a Rust-owned component that calls back into a C++ parent that hasn't been ported yet. In Rust, that parent is a callback trait (`MoneyCallbacks`, `EnergyOwnerCallbacks`, `ExperienceParentAccess`), with `Noop*` implementations for tests.
- Pattern 3 (Phase 5) is a single C++ `RustBehaviorModuleAdapter` that fronts all 222 behavior modules.

**Simulation shape** (`zh_logic/src/sim/mod.rs`; PLAN.md §3 and ARCHITECTURE_SPEC.md §1 describe the original plan, and §1.5 is superseded). `SimContext` has six fields: `rules` (`RulesRegistry`, immutable during a match), `world` (`SimWorld`, which holds everything `getCRC()` hashes and also some client-only event logs), `terrain`, `client` (`ClientSink`), `paths` and `ai_seams`. `SimWorld` exists. The module-facing traits `SimView` and `SimApi` have hundreds of methods each, with no default bodies. In `sim/mod.rs` they are only unions: each method is declared in a per-topic sub-trait (`CombatView`/`CombatApi`, `ContainView`/`ContainApi`, `CoreView`/`CoreApi`, ...) in the topic file under `sim/` that also implements it for `SimContext`, and blanket impls make every type that implements all the sub-traits a `SimView`/`SimApi`. Add a method to its topic's sub-trait, not to `mod.rs`. A `&dyn SimView`/`&mut dyn SimApi` reaches every method, but a concrete `SimContext` reaches one only with its sub-trait in scope, so such callers `use crate::sim::prelude::*;` (`zh_logic::sim::prelude::*` outside the crate), and a path call names the sub-trait (`CombatApi::attempt_damage(sim, ..)`, not `SimApi::..`). Tests use `SimContext` directly (the old `MockSimApi` wrapper is gone), and `zh_ffi` builds a generated copy (see the `zh_ffi` crate entry). Module callbacks go through take-and-restore dispatch: the module's payload is moved out of the arena for the duration of the call, so the handler gets `&mut` access to the whole world without borrow conflicts. Use this instead of `RefCell` or `unsafe` aliasing. Production code dispatches through `SimContext::dispatch_hook`, named after the C++ hook (`dispatch_hook(Some("onDamage"))`); it also drains deferred self-operations and syncs the sidecar, and `dispatch_module` is a thin wrapper over it. The generic free function `zh_logic::arena::with_module_dispatch(world, slot, arena_accessor, f)` is used only by the script world. AI modules are resident: their state stays in the arena and is reached through `SimApi::resident_state_mut`, and `lend_module` puts a taken payload back for a nested call. A module that is already executing is refused with `TakeError::Reentered`, and many call sites drop that result, so check it when a call seems to do nothing.

**How a module gets verified:**
1. `docs/MODULE_MANIFEST.json` maps 833 C++ files to 463 packets (`PKT-001`..`PKT-463`), grouped into work packages (`WP-x.y`).
2. A C++ harness in `tests/cpp_harness/gen_*.cpp` `#include`s the unmodified vendor `.cpp` sources directly. A sibling `stubs_<wave>/` directory supplies minimal versions of the engine headers they pull in. The harness writes `docs/golden_vectors/<PKT|WP>.json`, usually to the path given as `argv[1]`. Most `.cpp` harnesses don't record their compile command; check the commit that added the harness.
3. Each golden suite (`crates/*/tests/golden_*.rs`; in `zh_logic`, `crates/zh_logic/tests/<group>/golden_*.rs`) embeds its JSON with `include_str!`, parses it with the `zh_common::golden_json` helpers, and checks return values, `XferSave` bytes and `XferCRC`.
4. A few suites still carry an `#[ignore]`d test for a packet or case not yet implemented. Implementing it includes removing that `#[ignore]`.
5. Whole-game checks now carry most of the weight: the recorded and generated games and the save test, run by the merge gate (`docs/MERGE_GATE.md`).

Each module's doc comment names its packet ID, packet doc and golden test (see `crates/zh_common/src/ini/mod.rs`). Do the same in new modules.

## Gotchas

- Do not run `cargo fmt --all`: the tree is not rustfmt-clean, so it rewrites about 190 files. Format only your new files with `rustfmt --edition 2021 <file>`, and not `lib.rs` or `mod.rs`, which pulls in child modules.
- The golden vectors were recorded with `USE_DETERMINISTIC_MATH=1, RETAIL_COMPATIBLE_CRC=0`, so they pass only with default features. Under the `retail-crc` / `retail-xfer-save` features the crates compile, but golden suites such as `golden_pkt001_002` fail, and that is expected. Still port `#if RETAIL_COMPATIBLE_CRC` branches behind these features (conventions rule 10).
- `docs/RUST_CONVENTIONS.md` says `zh_common::gamemath::gm_*`, but the real path is `zh_common::math::gm_*`. Most functions are re-exported from `math::gamemath`; `gm_floorf` and `gm_ceilf` are defined in `math/mod.rs`. `gm_powf`, `gm_expf` and `gm_logf` don't exist yet: port them with golden vectors first. Never fall back to std.
- The dev profile sets `overflow-checks = true`, so a missing `wrapping_*` shows up as a panic in tests. Fix the arithmetic, not the test.
- To exempt a single line from Gate V1, end it with `// determinism-ok: <reason>`. Use this sparingly.
- Read `tests/cpp_harness/README.md` before writing or regenerating a C++ harness. It lists the reference-code quirks found so far and the rules that guard against them. The reference workstation is an Apple Silicon Mac, so the harness runs every `__APPLE__` branch, and some of those change data. For example, `gimex.h` writes byte-swapped EAC codec headers unless the EAC sources are built with `-include tests/cpp_harness/stubs_wave4_eac/eac_portable_byteorder.h`.
- `.githooks/commit-msg` rejects any commit message that contains an assistant or tool brand name, case-insensitively (see its regex). That includes this file's own name, so a commit touching this file should say "agent guidance" instead.
- `zh_logic`'s suites are grouped into a few test binaries, so the crate is linked once per group rather than once per suite: each group is `crates/zh_logic/tests/<group>/main.rs` (`pathfind`, `ai`, `scripts`, `modules_wp5`, `modules_pkt`, `updates`, `data`, `world`) with one `mod <suite>;` per suite file beside it. Add a new suite to the group of its topic, not as a new top-level file. `main.rs` declares the shared helpers once (`game_start_support`, `resident_ai`, `script_host`, ...) and a suite reaches them with `use crate::<helper>;`, never its own `#[path]` copy. A suite one folder down needs one more `../` in its `include_str!` paths. Only the files that scripts and the merge gate run by name stay top-level: `golden_game_crc_long`, `golden_game_frames`, `golden_save_late`, `save_round_trip`, `world_data_mirrors`, `client_events_drain` and `seam_stand_ins`. Test names now carry the suite (`golden_sleepy_heap::test_x`); `scripts/mutate_check.py` takes either a binary or a suite name.
- **3-attempt stall escalation rule:** If 3 consecutive fix attempts on failing golden vectors fail to shrink the failure count, stop guessing — isolate the minimal failing seed, re-read the C++ source directly, and escalate (`tier:2-engineer` / `tier:3-architect`) with exact diff telemetry if the issue crosses module boundaries.
- CI (`.github/workflows/ci-guardrails.yml`) runs a Linux gate for pushes to `main`, `packet/**` and `wp/**` and for PRs to `main`: `./scripts/bootstrap_repo.sh` (script self-tests, Gate V1 and `cargo test --workspace`) plus golden-vector and packet checks. It has no retail data, so every retail test skips there; do not set `ZH_REQUIRE_RETAIL` in CI. The macOS and Windows parity jobs run for `main`, PRs and manual dispatch.
