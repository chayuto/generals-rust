# Agent Constitution & Shared Workspace Protocol (`generals-rust`)

Every agent or contributor working in this repository **must** read and follow this document before running commands, claiming tasks, or writing code.

---

## 1. Golden Rule of Verification & Validation (V&V)

> **NEVER BUILD SOMETHING YOU CANNOT VERIFY.**
> Do not write or merge any port/translation code unless its automated verification oracle already exists, is runnable, and can prove the code right or wrong.

1. **The reference:** `GeneralsXZH` built from `fbraz3/GeneralsX` at pinned commit `84a7a20769aa5749f388b1f49bd542c79b3c33e8` (`vendor/GeneralsX`) is the oracle. Its headless replay corpus passed 100% before any port code was written (`Gate 0`).
2. **Before merging any translated module:** The module must have and pass:
   - **Gate V1 (`scripts/lint_determinism.py` + `cargo check`):** Zero static determinism violations (`HashMap`, `BinaryHeap`, std `f32` transcendentals, `mul_add`, pointer ordering, `usize` in `Xfer`).
   - **Gate V2 (In-Process C++ vs. Rust Differential Micro-Harness):** 1,000-seed side-by-side fuzz & boundary test comparing C++ and Rust return values, `XferSave` snapshot bytes, `XferCRC`, and `GetGameLogicRandomSeedCRC()`.
   - **Gate V3 (Whole-Game Smoke Replay):** The `shadow-verify` feature was never built, and no crate has it. Today V3 is the long-CRC test, `ZH_LONG_CRC=<replay> cargo test --release -p zh_logic --test golden_game_crc_long` (one replay such as `macos_2p_vanilla_map.rep`, or `=1` for all), which compares the Rust game's per-frame CRC with the stock engine's recorded digests, and `python3 scripts/crc_diff.py` names the first differing field.
   - **Gate V4 (Full Replay Corpus CRC Gate):** The corpus replays are compared with the stock digests: `ZH_LONG_CRC=1` runs every replay against a ratchet file and fails when agreement gets worse (all 24 games agree at every checkpoint), and the generated-game comparison (`tests/cpp_harness/gen_games.py`, `ZH_GEN_CRC=1`; 300 games, all matching) and the save test (`generated_games_save_gate`) do the same for generated games. The merge gate runs all three ([docs/MERGE_GATE.md](docs/MERGE_GATE.md)). Both need the retail data and `vendor/`, so they run locally, not in CI. Run them with `ZH_REQUIRE_RETAIL=1` so a missing install fails.
3. **Before merging any script, tool, or harness:** Every script in `scripts/` must have an automated self-test (e.g. `python3 scripts/test_lint_determinism.py`, `scripts/bootstrap_repo.sh --self-test`) executed and passing.

---

## 2. Mandatory Repository Bootstrap (Run First in Every Session)

At the start of every session, run:

```bash
./scripts/bootstrap_repo.sh
```

This verifies that:
- `git config core.hooksPath` is set to `.githooks` and hooks are executable;
- `git config user.email` is set to `5305832+chayuto@users.noreply.github.com`;
- Free disk space on `/` is above the safety threshold;
- Required local tools (`git`, `gh`, `python3`, `cargo`, `cmake`, `ninja`) are available.

---

## 3. Non-Negotiable Governance & Hygiene Rules

1. **No Attribution or Assistant Names Anywhere:**
   - Never include co-author trailers, generator notices, internal session links, or assistant/model brand names in commit messages, code comments, documentation, PRs, GitHub Issues, or GitHub Discussions.
   - When referring to agent tiers in Issues or Discussions, use the neutral project tier names: **`Tier 0 (AST Slicer)`**, **`Tier 1A (Lite Worker)`**, **`Tier 1B (Fast Worker)`**, **`Tier 2 (Engineer)`**, **`Tier 3 (Architect)`**.
2. **No Proprietary Game Assets in Git:**
   - Never stage or commit `.big`, `.bik`, `.map`, `.wak`, `.tga`, `.dds`, `.w3d`, `.csf`, `.str`, `.mp3`, `.wav`, `.exe`, `.dll`, `.crc`, or retail archives.
   - Read retail game data in place from `~/Games/generalszh` via `-assetPath ~/Games/generalszh` (`CNC_GENERALS_ZH_PATH`). Download and layout: [docs/LOCAL_ASSETS.md](docs/LOCAL_ASSETS.md).
   - Screenshots and GIFs that this repository's own code renders from the retail data may be committed under `docs/images/` to show the port (owner decision, 2026-12-04). Never commit the game's files themselves, extracted textures or models, or frames that show personal details such as a machine or player name.
3. **Complete Independence from Other User Repositories:**
   - Do not read, modify, import crates from, or link against any other repository on this machine (`cnc-gen-rig`, `cnc-gen-engine`, `rust-ra2-arena`, `ra2-arena-engine`, `civrig`, `rignarok`).
4. **No Upstream Contact:**
   - Never open PRs, issues, or comments on `fbraz3/GeneralsX` or `TheSuperHackers/GeneralsGameCode`.
5. **No Window Disruption on the Host Mac:**
   - The owner works actively on this Mac. Never run GUI game windows unless explicitly asked, never bring windows to the foreground, never resize windows, and never run `open`. Always pass `-headless` with `SDL_VIDEODRIVER=dummy` and `SDL_AUDIODRIVER=dummy`.
   - **Exception, renderer comparison only (owner's decision, `2026-12-05`):** for the renderer comparison only, the stock `GeneralsXZH` may run non-headless with `SDL_VIDEODRIVER=offscreen` and `SDL_AUDIODRIVER=dummy`, with a scratch `HOME`. This is option A of [docs/RENDER_COMPARE_FEASIBILITY_2026-12-05.md](docs/RENDER_COMPARE_FEASIBILITY_2026-12-05.md). It creates no window and no Dock icon. The fallback, a hidden SDL window never shown (option B), is **not** approved: never use it, and never use any visible window. If an offscreen run shows any window, Dock icon or focus change, kill that PID at once, stop, and report it. `tests/cpp_harness/gen_render_ref.py` is the harness that does this, and it checks the foreground apps while the engine runs. Every other stock run stays `-headless` with `dummy`.

---

## 4. How the Work Is Run

### 4.1 Local only
> **Dated Decision (`2026-11-22` — still in force):** all work runs locally (`env:local-full`), on the owner's Mac with the retail data at `~/Games/generalszh` and the reference at `vendor/GeneralsX`. Remote agents (`env:ephemeral-web`) are not used, and no issue is labelled for them, until the owner says otherwise.

> **Dated Decision (`2026-11-28` — still in force): local V&V is the gate; CI is advisory.**
> - **Locally (`arm64`), run every native check that can run:** `cargo test --workspace` with `ZH_REQUIRE_RETAIL=1` (including the suites that need retail data or `vendor/`, which CI cannot run), the whole-game checks, `lint_determinism.py`, `mutate_check.py`, the `retail-crc` and `retail-xfer-save` feature checks, and every script check in `scripts/bootstrap_repo.sh`.
> - **Local results decide whether work merges.** Every push to `main` goes through the merge gate ([docs/MERGE_GATE.md](docs/MERGE_GATE.md)).
> - **CI is advisory.** It covers `x86_64` Linux, Windows and macOS on free public runners. Never wait for it, and never let it hold up a merge. Read the last run's result before the next push, report failures, and fix real defects as ordinary work.
> - Do not build or test the `x86_64` target locally, except when CI has failed or when fixing an `x86_64`-specific bug.

### 4.2 Coordinator and workers
- One coordinator session owns `main`, the merge gate and the worker count. Workers run in their own git worktrees, on disjoint files, and never push. The coordinator merges their branches and runs the gate.
- Brief a worker with [docs/WORKER_BRIEF.md](docs/WORKER_BRIEF.md) plus a short task: the goal, the files it owns, what "done" means, and its checks.
- **One memory-heavy task at a time (owner, `2026-12-05`).** Other agents record game footage on this Mac. A merge gate, a game batch, a stock-engine run and a release build each count as one heavy task. Light work (reading, docs, a small `cargo check`) may run beside it.
- The machine lock `$TMPDIR/zh_game_frames.lock` serialises every whole-game run. Never set `ZH_GAMES_NO_LOCK`, never `pkill` or `killall` by name (kill only PIDs you started), and never touch other projects' processes.
- **Find with compute, fix with tokens.** Script, compiler and engine runs cost no tokens. Spend tokens on a difference a run has shown, not on searching for one by reading C++ ([docs/ROI_PLAN.md](docs/ROI_PLAN.md)).

### 4.3 GitHub
- **Issues** on `chayuto/generals-rust` track what is left. Each open task carries the label `status:remaining` and a `stage:*` label. Close an issue in the commit or comment that finishes it, with the check that proves it. [docs/STATUS.md](docs/STATUS.md) lists the same tasks in order of value.
- Batch updates: one issue comment per finished task or milestone, not one per slice.
- Commits and comments follow §3.1: no attribution, no assistant names.

---

## 5. Repository Map

- [docs/STATUS.md](docs/STATUS.md) — Where the port stands, how it is checked, and what is left. Start here.
- [docs/MERGE_GATE.md](docs/MERGE_GATE.md) — The checks every push to `main` passes.
- [docs/ROI_PLAN.md](docs/ROI_PLAN.md) — How a simulation difference is found and fixed, and when Stage 1 is done.
- [docs/FULL_PORT_PLAN.md](docs/FULL_PORT_PLAN.md) and [docs/CLIENT_ARCHITECTURE_PLAN.md](docs/CLIENT_ARCHITECTURE_PLAN.md) — The six stages and the client's architecture.
- [PLAN.md](PLAN.md) and [docs/ARCHITECTURE_SPEC.md](docs/ARCHITECTURE_SPEC.md) — The simulation's design: `SimContext`, the arenas, the sleepy-update heap, take-and-restore dispatch.
- [docs/OPEN_DECISIONS.md](docs/OPEN_DECISIONS.md) — Owner decisions and known gaps.
- [docs/ARCHITECTURE_REVIEW_2026-12-06.md](docs/ARCHITECTURE_REVIEW_2026-12-06.md) — The latest architecture review: findings ranked by return on effort, and the status of the previous review's.
- [docs/UNPORTED_INVENTORY.md](docs/UNPORTED_INVENTORY.md) and [docs/PORT_MAP.md](docs/PORT_MAP.md) — What has no port, and packet coverage (both checked by scripts).
- [docs/RESEARCH.md](docs/RESEARCH.md) — Verified facts about the reference at `84a7a20`: the init order, the `GameLogic::update()` pipeline, the sleepy-update heap, `XferCRC`.
- [docs/RUST_CONVENTIONS.md](docs/RUST_CONVENTIONS.md) — Mandatory C++-to-Rust determinism rules.
- [docs/LOCAL_ASSETS.md](docs/LOCAL_ASSETS.md) — Where the retail data lives and how to download it.
- `tests/cpp_harness/README.md` — Reference-code quirks and the rules for C++ harnesses.
- `scripts/bootstrap_repo.sh` — Environment, git hooks and every script self-test.
