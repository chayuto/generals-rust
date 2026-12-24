# `generals-rust`

[![Cross-Platform Architecture & V&V Guardrails CI](https://github.com/chayuto/generals-rust/actions/workflows/ci-guardrails.yml/badge.svg)](https://github.com/chayuto/generals-rust/actions/workflows/ci-guardrails.yml)
[![License: GPL-3.0-or-later (with EA Section 7 Additional Terms)](https://img.shields.io/badge/License-GPL--3.0--or--later%20%2B%20EA%20Sec%207-blue.svg)](LICENSE.md)
[![Simulation: macOS | Linux | Windows](https://img.shields.io/badge/Simulation-macOS%20%7C%20Linux%20%7C%20Windows-informational.svg)](docs/CPP_TO_RUST_PORTING_PLAYBOOK.md)
[![Game client: macOS](https://img.shields.io/badge/Game%20client-macOS%20(Metal)-informational.svg)](docs/CLIENT_ARCHITECTURE_PLAN.md)

**`generals-rust`** is a Rust port of *Command & Conquer: Generals – Zero Hour* (SAGE engine). The 30 Hz simulation (`GameLogic` and `Common`) is bit-exact: recorded, generated and scripted games, and saves, are checked against the original engine's own checksum at every checkpoint. Around it, the assets, renderer, interface, sound, video and network are being ported, so that the whole game runs in Rust with no C++. The game client runs on macOS today. The simulation builds and is tested on macOS, Linux and Windows.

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
| **Simulation** (`zh_common`, `zh_logic`, `zh_sim`) | All 24 recorded games and all 300 generated games (random maps, 2 to 8 players, every faction and difficulty) match the original engine's checksum at every checkpoint over their whole length, as do 24 generated games where a scripted human builds, trains, garrisons, attacks and uses powers. Saves taken at a quarter, half and three quarters of every generated game load and play on to the end matching. |
| **Assets** (`zh_assets`) | Every retail archive, string table, interface layout, map, model, texture and client INI block reads with no errors; values are checked against the original's own parsers. |
| **Renderer** (`zh_render`, Metal via `wgpu`) | Terrain with its light map and cloud shadows, models with animation and player colours, turrets, water, roads, fog of war, particles and effects, tracers, scorch marks, and volume shadows. Frames are compared pixel by pixel with the original engine's own: on terrain the mean difference is under 1 on a 0 to 255 scale. |
| **Interface** (`zh_client_core`, `zh_app`) | Main menu with its 3D map, skirmish setup, options, the command bar (build, train, upgrades, generals' powers, promotions), radar, portraits, text, tooltips, load/save and replay screens, the campaign and Generals Challenge, the victory and defeat screens. A test plays a skirmish through the mouse and keyboard alone, and every campaign and challenge mission is played in the app by another. |
| **Sound and video** (`zh_audio`, `zh_video`) | Effects, unit voices, announcements and music (`cpal`, `symphonia`); the game's Bink movies with a decoder written here. |
| **Network** (`zh_net`) | Lockstep multiplayer, the LAN lobby, dropped-player votes and map transfer; the packet format matches the original byte for byte. Tested between two copies on one machine, over the machine's real network interface. |

The game client also builds for Windows (Direct3D 12, or Vulkan with `WGPU_BACKEND=vulkan`) and
Linux (Vulkan); it has not been checked there against the installed game yet, and the LAN lobby
finds no network interface on Windows. The simulation already builds and is tested on all three platforms in CI.

### Running the game

A legally acquired retail install of *Zero Hour* is required; nothing from it is in this repository.

```bash
cargo run --release -p zh_app --bin zh-app -- --window                    # intro, then the main menu
cargo run --release -p zh_app --bin zh-app -- --window --replay NAME.rep  # watch a replay
cargo run --release -p zh_app --bin zh-app -- --window --skirmish "tournament desert"
```

`--mute`, `--volume F`, `--no-intro` and `--no-shell-map` are also accepted; `zh-app --help` lists the rest.

#### Checking a build

`--script` has the program play itself through the same mouse and keyboard path as a player, and
fails if a step does not come true or a picture is blank. The pictures and `log.txt` go to `--out`
(`target/script` by default); they show retail content, so keep them out of the repository.

```bash
cargo run --release -p zh_app --bin zh-app -- --window --script smoke      # menus, a game, back out
cargo run --release -p zh_app --bin zh-app -- --window --script skirmish   # build, train, save, fight, load
```

`--offscreen` instead of `--window` runs it without a window, and a file name runs your own script
(the commands are listed in `crates/zh_app/src/script.rs`).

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

## How it is built and checked

The original engine has a built-in check: in multiplayer, every machine computes a checksum
of the whole game state (`XferCRC`, `GameLogic::getCRC()`) and compares it. The port computes
the same checksum, so a game played by the port can be compared with the original, frame by
frame, down to the field that first differs.

- **The reference.** The cross-platform build of the original source, `fbraz3/GeneralsX` at
  pinned commit `84a7a20`, runs headless and records each game's checksums.
- **The games.** The checks run on:
  - 24 recorded multiplayer games;
  - 300 generated games, with random maps, 2 to 8 players, and every faction and difficulty;
  - 24 games with scripted human orders;
  - saves taken mid-game.

  Every one must match over its whole length.
- **Determinism rules.** A linter (`scripts/lint_determinism.py`) rejects anything that could
  differ between machines:
  - hash maps;
  - the standard library's float functions; the port ships its own, exact to the original;
  - fused multiply-add;
  - pointer ordering;
  - platform-sized integers in saved data.
- **Unit checks.** Golden vectors recorded from the original code check single modules:
  returns, save bytes and checksums.
- **The merge gate.** Every push to `main` runs every test, the recorded games, the saves and
  the generated games, and goes in only if nothing gets worse ([docs/MERGE_GATE.md](docs/MERGE_GATE.md)).
- **CI.** It runs the script checks and the workspace tests on Linux, macOS and Windows. It has
  no game data, so the whole-game checks run on the reference Mac.

The simulation keeps the original's structure where the checksum depends on it, such as
evaluation order, field order and the sleepy-update heap's tie-breaking. Objects and their
222 kinds of behaviour module live in slot-indexed arenas. A module's state is moved out of
the arena while it runs, so it can change the whole world without shared mutable borrows.

## Documentation

| Document | What it covers |
| :--- | :--- |
| [docs/STATUS.md](docs/STATUS.md) | What works, how it is checked, and what is left. Start here. |
| [docs/PROGRESS.md](docs/PROGRESS.md) | Measured progress, with its history. |
| [docs/MERGE_GATE.md](docs/MERGE_GATE.md) | The checks every push to `main` passes. |
| [docs/ROI_PLAN.md](docs/ROI_PLAN.md) | How a simulation difference is found and fixed, and when Stage 1 is done. |
| [docs/FULL_PORT_PLAN.md](docs/FULL_PORT_PLAN.md) | The six stages, from simulation to network. |
| [docs/CLIENT_ARCHITECTURE_PLAN.md](docs/CLIENT_ARCHITECTURE_PLAN.md) | The client: assets, renderer, interface, audio, video and network. |
| [PLAN.md](PLAN.md), [docs/ARCHITECTURE_SPEC.md](docs/ARCHITECTURE_SPEC.md) | The simulation's design. |
| [docs/ARCHITECTURE_REVIEW_2026-12-06.md](docs/ARCHITECTURE_REVIEW_2026-12-06.md) | The latest architecture review and its recommendations. |
| [docs/RESEARCH.md](docs/RESEARCH.md) | Verified facts about the original engine. |
| [docs/RUST_CONVENTIONS.md](docs/RUST_CONVENTIONS.md) | The C++-to-Rust determinism rules. |
| [docs/CPP_TO_RUST_PORTING_PLAYBOOK.md](docs/CPP_TO_RUST_PORTING_PLAYBOOK.md) | Lessons from other C++-to-Rust ports, and cross-platform pitfalls. |
| [docs/UNPORTED_INVENTORY.md](docs/UNPORTED_INVENTORY.md), [docs/PORT_MAP.md](docs/PORT_MAP.md) | What has no port yet, and coverage by packet. |
| [AGENTS.md](AGENTS.md) | The rules for anyone, human or agent, working in this repository. |
| [LICENSE.md](LICENSE.md) | GPL-3.0-or-later, Electronic Arts' Section 7 additional terms, and the notice of modification. |

## Building and testing

Needs a stable Rust toolchain and `python3`: the `zh_ffi` build script and the
repository's checks run Python. The crates have no dependencies outside the workspace,
apart from the client's window, GPU, font and audio crates (`winit`, `wgpu`,
`fontdue`, `cpal`, `symphonia`), each pinned exactly.

```bash
./scripts/bootstrap_repo.sh                  # git hooks, tools, every script self-test, the linter and the tests
cargo test --workspace                       # every test; the retail-data tests skip without the game
ZH_REQUIRE_RETAIL=1 cargo test --workspace   # with the game installed: a missing install fails instead
```

Open tasks are tracked as [GitHub issues](https://github.com/chayuto/generals-rust/issues)
labelled `status:remaining`.
