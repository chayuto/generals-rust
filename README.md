# `generals-rust`

[![Cross-Platform Architecture & V&V Guardrails CI](https://github.com/chayuto/generals-rust/actions/workflows/ci-guardrails.yml/badge.svg)](https://github.com/chayuto/generals-rust/actions/workflows/ci-guardrails.yml)
[![License: GPL-3.0-or-later (with EA Section 7 Additional Terms)](https://img.shields.io/badge/License-GPL--3.0--or--later%20%2B%20EA%20Sec%207-blue.svg)](LICENSE.md)
[![Simulation: macOS | Linux | Windows](https://img.shields.io/badge/Simulation-macOS%20%7C%20Linux%20%7C%20Windows-informational.svg)](docs/CPP_TO_RUST_PORTING_PLAYBOOK.md)
[![Game client: macOS](https://img.shields.io/badge/Game%20client-macOS%20(Metal)-informational.svg)](docs/CLIENT_ARCHITECTURE_PLAN.md)

**`generals-rust`** is an incremental, bit-exact Rust port of the 30 Hz deterministic simulation engine (`GameLogic` and `Common`) from *Command & Conquer: Generals – Zero Hour* (SAGE engine), verified frame-for-frame against real game replays across **macOS (`aarch64`)**, **Linux (`x86_64` / `aarch64`)**, and **Windows (`x86_64`)**.

> [!IMPORTANT]
> **Non-Official Community Project & Zero Proprietary Assets Policy**
> - This project is an independent open-source engineering effort and is **not** affiliated with, endorsed by, or sponsored by Electronic Arts Inc.
> - **No proprietary game data or retail assets** (`.big`, `.map`, `.w3d`, `.tga`, `.dds`, `.bik`, `.csf`, audio, or executables) are included in or accepted by this repository. Running full game replays requires a legally acquired retail installation of *Command & Conquer: Generals – Zero Hour* (e.g., Steam App `2732960` or EA App) mounted externally via `-assetPath`.
> - Distributed under the **GNU General Public License v3.0 or later** with **Electronic Arts Section 7 Additional Terms**; see [LICENSE.md](LICENSE.md) for full terms and the Notice of Modification.

---

## Where it stands (December 2026)

![A Chinese tank column shelling an American command center in a four-player skirmish on Tournament Desert](docs/images/battle.gif)

*The Rust port playing Zero Hour: a four-player skirmish against hard computer players, simulated
by `zh_logic` and drawn by `zh_render` from the retail game data on macOS (Metal). Shown at four
times game speed.*

| | |
|---|---|
| ![Chinese tanks shelling an American command center, with the radar showing the map](docs/images/battle.jpg) | ![The command center going up in a fireball](docs/images/explosion.jpg) |

![A GLA base with its palace, barracks, supply stash and workers, from a recorded multiplayer game](docs/images/gla-base.jpg)

*Every frame above is rendered by this repository's code from your own copy of the game's data
(`~/Games/generalszh`, see [docs/LOCAL_ASSETS.md](docs/LOCAL_ASSETS.md)); the game's files themselves are
never committed.*

The game runs in Rust on macOS: menus, skirmish against the computer, the campaign, LAN play between two copies, saved games, sound and movies. Measured progress is kept in [docs/PROGRESS.md](docs/PROGRESS.md), with its history in [docs/progress_history.csv](docs/progress_history.csv).

| Area | State |
|---|---|
| **Simulation** (`zh_common`, `zh_logic`, `zh_sim`) | All 24 recorded games and all 300 generated games (random maps, 2 to 8 players, every faction and difficulty) match the original engine's checksum at every checkpoint over their whole length, as do 24 generated games where a scripted human builds, trains, garrisons, attacks and uses powers. A save taken mid-game loads and plays on matching the original on the tested games. |
| **Assets** (`zh_assets`) | Every retail archive, string table, interface layout, map, model, texture and client INI block reads with no errors; values are checked against the original's own parsers. |
| **Renderer** (`zh_render`, Metal via `wgpu`) | Terrain with its light map and cloud shadows, models with animation and player colours, turrets, water, roads, fog of war, particles and effects, tracers, scorch marks, and volume shadows. Frames are compared pixel by pixel with the original engine's own: on terrain the mean difference is under 1 on a 0 to 255 scale. |
| **Interface** (`zh_client_core`, `zh_app`) | Main menu with its 3D map, skirmish setup, options, the command bar (build, train, upgrades, generals' powers, promotions), radar, portraits, text, tooltips, load/save and replay screens, the campaign and Generals Challenge, the victory and defeat screens. A test plays a skirmish through the mouse and keyboard alone, and every campaign and challenge mission is played in the app by another. |
| **Sound and video** (`zh_audio`, `zh_video`) | Effects, unit voices, announcements and music (`cpal`, `symphonia`); the game's Bink movies with a decoder written here. |
| **Network** (`zh_net`) | Lockstep multiplayer, the LAN lobby, dropped-player votes and map transfer; the packet format matches the original byte for byte. Tested between two copies on one machine, over the machine's real network interface. |

Windows and Linux builds of the game client are a planned extension. The simulation already builds and is tested on all three platforms in CI.

### Running the game

A legally acquired retail install of *Zero Hour* is required; nothing from it is in this repository.

```bash
cargo run --release -p zh_app --bin zh-app -- --window                    # intro, then the main menu
cargo run --release -p zh_app --bin zh-app -- --window --replay NAME.rep  # watch a replay
cargo run --release -p zh_app --bin zh-app -- --window --skirmish "tournament desert"
```

`--mute`, `--volume F`, `--no-intro` and `--no-shell-map` are also accepted; `zh-app --help` lists the rest.

#### Playing across two Macs (LAN)

Both Macs need the retail install, a build of this repository and to be on the same subnet (the same Wi-Fi network or switch). On each:

```bash
cargo run --release -p zh_app --bin zh-app -- --window --lan-name YOURNAME
```

Then choose Multiplayer, then Network. The first Mac to choose Host makes a game; the other Mac's lobby lists it a moment later (select it and choose Join). Everyone ticks Accept and the host starts. The game uses UDP port 8086 for the lobby and 8088 for the game, as the original does, and finds games by broadcasting to the subnet, so a network that blocks broadcast between clients (a guest Wi-Fi, some "client isolation" settings) will show an empty games list. The address a Mac uses is that of its first active wired or Wi-Fi interface; a VPN or Docker bridge is skipped.

Expect macOS to ask "Do you want the application zh-app to accept incoming network connections?" the first time; choose Allow on both Macs, or the other Mac's packets are dropped silently (Settings, Network, Firewall, Options lets you allow it later). Both Macs must run the same build and the same game data.

To try the same path on a single Mac, start two copies as different instances; they talk over the real interface (the subnet's broadcast and the Mac's own address), with ports of their own:

```bash
cargo run --release -p zh_app --bin zh-app -- --window --lan-same-host 0 --lan-name One
cargo run --release -p zh_app --bin zh-app -- --window --lan-same-host 1 --lan-name Two
```

(`--lan-loopback N` is the variant that never leaves `127.0.0.1`, for tests.) The test `cargo test -p zh_app --test lan_real_interface` runs a host, a join, a start and 400 frames of lockstep that way, and skips with a message on a machine with no active network interface.

---

## 1. Project Goals & Two-Stage Roadmap

The SAGE engine in *Zero Hour* contains ~330,000 lines of C++ across `GameLogic` and `Common` (`833` source/header files mapped into `463` atomic translation packets). Unlike a ground-up rewrite that approximates gameplay mechanics, `generals-rust` uses the engine's built-in multiplayer lockstep checksum pipeline (`XferCRC` / `GameLogic::getCRC()`) as a **mathematical verification oracle**:

1. **Stage 1 — Bit-Exact Headless Simulation (`Phase 0` – `Phase 7`, [docs/STAGE1_COMPLETION_PLAN.md](docs/STAGE1_COMPLETION_PLAN.md)):**
   - Incrementally replace C++ subsystems in `GameLogic` and `Common` with idiomatic, deterministic Rust crates (`zh_common`, `zh_logic`, `zh_sim`, `zh_ffi`) using a **Strangler-Fig C-ABI FFI bridge** against the cross-platform reference build (`fbraz3/GeneralsX` at pinned commit `84a7a20769aa5749f388b1f49bd542c79b3c33e8`).
   - Run headless replays at 30 logic frames per second (`LOGICFRAMES_PER_SECOND = 30`) and match the C++ reference engine's per-frame `GameLogic::getCRC()` bit-for-bit across all replay frames.
2. **Stages 2–6 — Pure-Rust Assets, Native Renderer, UI, A/V & Multiplayer ([docs/FULL_PORT_PLAN.md](docs/FULL_PORT_PLAN.md), [docs/CLIENT_ARCHITECTURE_PLAN.md](docs/CLIENT_ARCHITECTURE_PLAN.md)):**
   - Expand `zh_assets` and build a zero-external-crate `zh_client_core` + `zh_net` alongside `wgpu` rendering (`zh_render`), `cpal`/`symphonia` audio (`zh_audio`), Bink `.bik` video (`zh_video`), and `winit` shell (`zh_app`) until the entire game runs cleanly in Rust with zero C++.

---

## 2. Architecture & Verification Highlights

```mermaid
flowchart LR
    subgraph SimContext["Rust SimContext (Three-Layer Split)"]
        RR["1. RulesRegistry (&RulesRegistry)\nImmutable INI Templates:\nThingTemplate, WeaponTemplate,\nLocomotorTemplate, ScienceStore"]
        SW["2. SimWorld (&mut SimWorld)\nDeterministic Frame State (XferCRC):\nObjectArena + ModuleArena (64-bit FacetMask)\n+ SleepyUpdateHeap + GameLogic RNG"]
        CS["3. ClientSink (&mut dyn ClientSink)\nWrite-Only Visual/Audio Event Sink\n(Zero-Op in Stage 1 Headless Mode)"]
    end

    subgraph VnV["4-Gate V&V Verification Funnel"]
        V1["Gate V1: Static Determinism Linter\n(DET001..DET011) + cargo check"]
        V2["Gate V2: 1,000-Seed In-Process C++/Rust\nDifferential Fuzz & Golden Vectors"]
        V3["Gate V3: Lockstep Shadow-Verify\nPer-Call Live Replay Assertion"]
        V4["Gate V4: 6-Replay Cross-Platform\nCorpus CRC Matrix + Bisection"]
        V1 --> V2 --> V3 --> V4
    end

    RR --> SW --> CS
    SW --> VnV
```

### Key Technical Pillars
- **Borrow-Split Generational Arenas (`ObjectArena` & `ModuleArena`):** Replaces C++ deep inheritance hierarchies (`Object` + 222 `BehaviorModule` subclasses with diamond virtual inheritance) with cache-friendly generational handles, a 64-bit `FacetMask` replacing dynamic `dynamic_cast` / vtable queries, and a `Take-and-Restore` dispatch protocol (`SimWorld::with_module_dispatch`) that safely supports deep re-entrant damage/death/spawn callbacks without `RefCell` or `unsafe` aliasing.
- **Bit-Exact `SleepyUpdateHeap` & Determinism Rules:** Preserves the exact `(wake_frame.min(0x3fff_ffff) << 2) | phase` priority key, strict `>` comparator with left-child tie-breaking, in-place root sifting, and reverse-heap-index destruction order from `GameLogic.cpp`.
- **Cross-Platform Determinism Enforcement (`Gate V1`):** Static linter (`scripts/lint_determinism.py`) rejects `HashMap`/`HashSet`, `std::collections::BinaryHeap`, standard library `f32` transcendentals, fused multiply-add (`mul_add`), pointer-keyed maps, platform-sized `usize`/`c_long`/`c_char` in serialized or FFI code, and locale-sensitive float parsing.
- **3-Pattern FFI Strangler Seam & Runtime Desync Bisection:** Supports leaf function replacement (`Pattern 1`), opaque Rust-owned sub-structs (`Pattern 2`), and per-class `RustBehaviorModuleAdapter` swaps (`Pattern 3`) with runtime `ZH_RUST_BYPASS_MODULES` bisection to isolate any CRC divergence in $O(\log N)$ steps without recompiling.

---

## 3. Repository Map & Documentation

| Document / Path | Description |
| :--- | :--- |
| **[PLAN.md](PLAN.md)** | Stage 1 architectural blueprint, 3-layer `SimContext` design, FFI strangler patterns, and Work Packages `WP-0.1`..`WP-7.3`. |
| **[docs/FULL_PORT_PLAN.md](docs/FULL_PORT_PLAN.md)** | Master 6-stage architecture, verified codebase census, full-game workspace map, risk register, and owner decision gates. |
| **[docs/STAGE1_COMPLETION_PLAN.md](docs/STAGE1_COMPLETION_PLAN.md)** | Slice-by-slice engineering plan (`L1`–`L12`) from current simulation state to standalone headless replay CRC parity (`zh-sim`). |
| **[docs/CLIENT_ARCHITECTURE_PLAN.md](docs/CLIENT_ARCHITECTURE_PLAN.md)** | Stages 2–6 architecture (`zh_assets`, `zh_client_core`, `zh_render`, `zh_audio`, `zh_video`, `zh_net`, `zh_app`), logic-client boundary, and proposed external crate table. |
| **[docs/MULTI_AGENT_ROADMAP.md](docs/MULTI_AGENT_ROADMAP.md)** | End-to-end multi-agent task dependency DAG (`Blocked By` $\rightarrow$ `Unblocks`), 6 master unblockers, parallel swarm fan-out windows, and Milestones `M0`–`M7`. |
| **[AGENTS.md](AGENTS.md)** | Contributors & multi-agent constitution, V&V Golden Rule (*"Never build something you cannot verify"*), 2D task classification (`tier:*` $\times$ `env:*`), and GitHub Issue claiming protocol. |
| **[docs/ARCHITECTURE_SPEC.md](docs/ARCHITECTURE_SPEC.md)** | Frozen Rust & C-ABI (`zh_ffi.h`) interface contracts for `SimWorld::with_module_dispatch`, `Pattern 1–3` FFI bridges, and the Gate V2 Golden-Vector JSON schema. |
| **[docs/RESEARCH.md](docs/RESEARCH.md)** | Technical reference for `fbraz3/GeneralsX` at `84a7a20` (48-singleton init sequence, 16-step `GameLogic::update()` loop, `m_sleepyUpdates` heap rules, and `XferCRC` pipeline). |
| **[docs/CPP_TO_RUST_PORTING_PLAYBOOK.md](docs/CPP_TO_RUST_PORTING_PLAYBOOK.md)** | Cross-platform ABI matrix (Windows LLP64 vs. Linux/macOS LP64, `aarch64` unsigned `char`, case-sensitive Linux VFS, floating-point rules) and industry C++-to-Rust porting lessons. |
| **[docs/RUST_CONVENTIONS.md](docs/RUST_CONVENTIONS.md)** | Mandatory 10-rule C++-to-Rust determinism translation guide and embedded worker cheat sheet. |
| **[docs/AGENT_WORKFLOW_AND_CI.md](docs/AGENT_WORKFLOW_AND_CI.md)** | Tier 0 AST context slicer (~88% token reduction), 4-Tier routing matrix, 4-Gate V&V funnel, and zero-cost two-tier GitHub Actions CI architecture. |
| **[docs/MODULE_MANIFEST.md](docs/MODULE_MANIFEST.md)** & **[docs/MODULE_MANIFEST.json](docs/MODULE_MANIFEST.json)** | Complete file-coverage manifest mapping all `833` C++ files (`11.46 MB`) into `463` atomic translation packets (`PKT-001`..`PKT-463`). |
| **[packets/phase1/](packets/phase1/)** | Self-contained Phase 1 translation packets (`PKT-001_crc.md`, `PKT-002_RandomValue.md`, `PKT-003_ExperienceTracker.md`). |
| **[LICENSE.md](LICENSE.md)** | GNU GPL-3.0-or-later license text, Electronic Arts Section 7 Additional Terms, and Notice of Modification. |

---

## 4. Quick Start: Bootstrap & Verification Suites

Run the idempotent bootstrap script on macOS or Linux to configure `.githooks`, verify local toolchains (`git`, `gh`, `python3`, `cargo`, `cmake`, `ninja`), and execute the automated V&V self-test suites:

```bash
./scripts/bootstrap_repo.sh
```

On Windows (or any platform with Python 3.10+), run the cross-platform manifest, Tier 0 context slicer, and Gate V1 determinism linter test suites directly:

```bash
python3 scripts/validate_manifest.py
python3 scripts/test_prep_packet.py
python3 scripts/test_lint_determinism.py
python3 scripts/lint_determinism.py
```

---

## 5. Coordination & Project Tracking

- **Execution Board & Work Packages:** Tracked via [GitHub Issues](https://github.com/chayuto/generals-rust/issues) and [Milestones (`Phase 0` – `Phase 7`)](https://github.com/chayuto/generals-rust/milestones), classified across complexity tiers (`tier:1a-lite`..`tier:3-architect`) and execution environments (`env:ephemeral-web`, `env:hybrid-ci`, `env:local-full`).
- **Architecture RFCs & Phase Handoffs:** Maintained in [GitHub Discussions](https://github.com/chayuto/generals-rust/discussions).
