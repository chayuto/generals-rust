# Full Port Architecture & End-to-End Completion Plan (`generals-rust`)

> **Owner Goal (2026-11-27):** A complete, playable, 100% pure-Rust port of *Zero Hour* (simulation, assets, renderer, interface, audio, video, and lockstep networking), with zero C++ in the finished game. The C++ reference (`fbraz3/GeneralsX` @ `84a7a20769aa5749f388b1f49bd542c79b3c33e8`) remains strictly read-only as the verification oracle until Stage 6 completes.

This document is the architecture across **Stages 1–6**: the census of the reference C++, the crate split, and the boundary between simulation and client. The client's design is in [CLIENT_ARCHITECTURE_PLAN.md](CLIENT_ARCHITECTURE_PLAN.md). How the simulation is checked is in [ROI_PLAN.md](ROI_PLAN.md). Where things stand, and what is left, is in [STATUS.md](STATUS.md).

---

## 1. The Six Stages, and Where Each Stands (2026-12-06)

| Stage | What it covers | State |
|---|---|---|
| **1. Simulation** | `zh_common`, `zh_logic`, `zh_sim` | 24 recorded, 300 generated and 24 scripted-order games match over their whole length. Saves match on the 61 games tried. Left: saves on the longer generated games. |
| **2. Assets and client INI** | `zh_assets` | Every retail archive, string table, layout, map, model, texture and client INI block reads with no errors. |
| **3. Renderer** | `zh_client_core`, `zh_render` | Terrain, water, roads, models, shadows, particles and fog of war are drawn, and compared pixel by pixel with the reference. Left: bridges, battle views, reflections, the LOD preset and mips. |
| **4. Interface and input** | `zh_client_core`, `zh_app` | Menus, skirmish setup, the command bar, radar, the campaign and the Generals Challenge. A skirmish can be played by mouse and keyboard alone. |
| **5. Audio and video** | `zh_audio`, `zh_video` | Effects, voices, music, and Bink movies through a decoder written here. |
| **6. Network** | `zh_net`, `zh_app` | Lockstep, the LAN lobby and map transfer, tested between two copies over the Mac's real interface. Left: a game between two real machines. |

The client runs on macOS (Metal). Windows and Linux client builds are a planned extension.

---

## 2. Reference C++ Census & Porting Fate (`vendor/GeneralsX`)

Measured across `Core/` and `GeneralsMD/Code/` at `84a7a20`:

| C++ Tree | Files | Total Lines | Non-Comment Code ~ | Porting Strategy | Target Rust Crate(s) |
|---|---:|---:|---:|---|---|
| `GameLogic` (`GeneralsMD` + `Core`) | 268 | 190,715 | 133,936 | **Bit-exact translation** (CRC & state parity) | `zh_logic` |
| `Common` (`GeneralsMD` + `Core`) | 141 | 70,578 | 50,241 | **Bit-exact** for math/PRNG/Xfer/INI/RTS/IO; **drop** C++ memory pools/stack dump/win32 registry | `zh_common`, `zh_logic` |
| `GameClient` (`GeneralsMD` + `Core`) | 150 | 125,197 | 88,620 | **Faithful behavioral port** (`.wnd` UI, `ControlBar`, `Drawable`, `MessageStream`, `ParticleSys`, `FXList`, `InGameUI`) | `zh_client_core` |
| `GameEngineDevice` (`GeneralsMD` + `Core`) | 119 | 96,189 | 68,779 | **Clean modern rewrite** replacing DX8 (`W3DDevice` 79.8k), duplicate audio backends (9.2k), SDL3/Win32 (4.2k), video (1.6k) | `zh_render`, `zh_audio`, `zh_video`, `zh_app` |
| `WWVegas` (`WW3D2` 103k, `WWLib` 40k, `WWMath` 30k, `WWAudio` 12k, other 6k) | 496 | 191,455 | 146,985 | **Replace** `WW3D2`/`WWAudio` with `wgpu`/`cpal`; keep `WWMath` helpers in `zh_assets`; **drop** `WWLib`/`WWDebug` | `zh_assets`, `zh_render`, `zh_audio` |
| `GameNetwork` (`GeneralsMD` + `Core`) | 60 | 40,528 | 32,972 | **Port** UDP lockstep + LAN (`20.7k`); **drop** defunct GameSpy/WOLBrowser (`13.5k`); defer `GeneralsOnline` (`6.3k`) | `zh_net` |
| `Include/` Headers (all engine) | 698 | 134,770 | 93,469 | Captured inside crate structs & specs | — |
| Editors / Tools (`WorldBuilder`, etc.) | — | ~289,000 | — | **Out of scope** (not needed to play) | — |

---

## 3. Full-Game Target Rust Architecture

### 3.1 Strict Architectural Split: Pure Core vs. Thin Hardware Shell

A core design rule keeps **all game logic, asset parsing, UI layout/state, input translation, and lockstep networking in zero-dependency pure-Rust crates**, isolating OS/GPU/audio dependencies in small edge crates gated on Owner Decision #12 ([OPEN_DECISIONS.md](OPEN_DECISIONS.md)):

```mermaid
flowchart TD
    APP["zh_app (generals-zh binary)\nEvent Loop + Fixed 30 Hz Step + Interpolation\n[winit]"]
    RENDER["zh_render\nModern Renderer + WGSL Shaders\n[wgpu + fontdue]"]
    AUDIO["zh_audio\n3D Mixer, Streaming, Music, EVA\n[cpal + symphonia]"]
    VIDEO["zh_video\nBink 1 (.bik) Decoder\n[pure Rust]"]
    CLIENT["zh_client_core (0 external crates)\nDrawableArena, Particles, FX, WND UI,\nControlBar, TacticalView, Input Translators"]
    NET["zh_net (0 external crates)\nUDP Transport, Lockstep FrameData, LAN"]
    SIMBIN["zh_sim (zh-sim binary)\nHeadless Replay & CRC Oracle"]
    LOGIC["zh_logic (0 external crates)\nBit-Exact 30 Hz Simulation + GameSession"]
    ASSETS["zh_assets (0 external crates)\nW3D, Model/Bones, DDS, TGA, CSF, STR, WND, WAK"]
    COMMON["zh_common (0 external crates)\nGameMath, PRNG, Xfer/CRC, INI, BIG/Map/Rep IO"]
    FFI["zh_ffi (test tool, frozen)\nRuns Rust modules inside the C++ engine"]

    APP --> RENDER
    APP --> AUDIO
    APP --> VIDEO
    APP --> CLIENT
    APP --> NET
    APP --> LOGIC

    RENDER --> CLIENT
    RENDER --> ASSETS
    AUDIO --> ASSETS
    VIDEO --> COMMON

    CLIENT --> ASSETS
    CLIENT --> LOGIC
    CLIENT --> COMMON

    NET --> COMMON
    SIMBIN --> LOGIC
    SIMBIN --> ASSETS
    SIMBIN --> COMMON

    LOGIC --> ASSETS
    LOGIC --> COMMON
    FFI --> LOGIC
```

### 3.2 Workspace Crate Boundaries & Rules

| Crate | External Crates | Rules & Responsibilities |
|---|---|---|
| `zh_common` | **None** | `gm_*` math, PRNG, `Xfer`/`XferCRC`/`XferSave`/`XferLoad`, `BitFlags`, `NameKeyTable`, `INI` lexer, `BIGFileSystem`, `RefPack`, `DataChunk`, `MapObject`, `Recorder`, `GameLogicDispatch` core. |
| `zh_assets` | **None** | Pure parsers & geometry helpers: `.w3d`, `Model`/`Skeleton`/`PristineBones`/`Barrel`, `.dds`, `.tga`, `.csf`, `.str`, `.wnd`, `.wak`, `.ani`, visual `.map` chunks. |
| `zh_logic` | **None** | Bit-exact 30 Hz simulation: `SimContext`, `ObjectArena`, `ModuleArena`, `SleepyUpdateHeap`, `Pathfinder`, `AI`, `Scripts`, `Player`/`Team`, `GameSession`. **Never** touches GPU, audio, windowing, `HashMap`, or `std` float transcendentals. |
| `zh_sim` | **None** | Standalone CLI runner (`zh-sim -headless -replay ...`) for Stage 1 verification, CRC section bisection, and CI corpus sweeps. |
| `zh_client_core` | **None** | Pure-Rust, headlessly testable client brain: `DrawableArena`, `W3DModelDraw` state machine, `ParticleSystem` & `FXList` simulation, client INI stores, `GameWindowManager` + 11 gadgets, `ControlBar`, `InGameUI`, `TacticalView` camera/picking math, `MessageStream` input translators, `Radar` state. |
| `zh_net` | **None** (`std::net`) | Deterministic lockstep protocol (`Transport`, `NetPacket`, `ConnectionManager`, `FrameDataManager`, `DisconnectManager`, `LANAPI`, `FileTransfer`). |
| `zh_render` *(Stage 3)* | `wgpu`, `fontdue` | 6-pass modern GPU renderer (Shadow, Terrain/Water, World Opaque/Skinned, Effects/Overlays, Shroud/Fog, 2D UI/Radar) with offscreen PNG render oracle. |
| `zh_audio` *(Stage 5)* | `cpal`, `symphonia` | CoreAudio/WASAPI/ALSA output, `.wav`/`.mp3` decoding from `.big`, 3D spatial voices, priority/stealing, `MusicManager`, `EVA`. |
| `zh_video` *(Stage 5)* | **None** (Bink decoder written here) | `.bik` Bink 1 video/audio playback for briefings, shell background, and cutscenes. |
| `zh_app` *(Stage 4)* | `winit` | Window creation, OS keyboard/mouse capture, fixed 30 Hz simulation accumulator + frame interpolation (`alpha`), connecting all crates into `generals-zh`. |
| `zh_ffi` *(test tool, frozen)* | **None** | Linked into C++ `GeneralsXZH` to test a Rust module inside the C++ engine. Frozen since 2026-12-05; not part of the game. |

### 3.3 The Two Porting Laws

1. **Simulation (`zh_common` + `zh_logic`):** Bit-exact determinism. Preserve exact evaluation order, `f32` grouping (no FMA), `gm_*` math, PRNG call sequence, `SleepyUpdateHeap` tie order, `BTreeMap`/`BTreeSet` iteration order, and `Xfer`/`XferCRC` layouts.
2. **Client (`zh_client_core` + `zh_render`/`zh_audio`/`zh_video`/`zh_app`):** Behavioral fidelity on modern APIs. Do not port DirectX 8 fixed-function state managers (`WW3D2`) or Win32/SDL3 device boilerplate line-by-line; rewrite the GPU/OS backends cleanly against `wgpu`, `winit`, and `cpal`, while faithfully preserving `.wnd` screens, `ControlBar` behavior, input-to-`GameMessage` translation, animation conditions, particles, lighting, and shroud appearance.

### 3.4 Simulation <-> Client Boundary Contract

From a direct census of `GeneralsMD` `GameLogic/*.cpp`, logic touches the client in three strictly bounded ways:
1. **Startup Read-Only Metadata (`zh_assets` -> `zh_logic`):** Weapon barrel counts (`getBarrelCount`: 1 site) and pristine bone transforms (`getPristineBonePositions`: 27 sites across 15 files — docks, turrets, spawn points, launch offsets) are precomputed at INI load into a deterministic `ModelBoneCatalog` inside `RulesRegistry`.
2. **Post-Frame Event Queue (`SimContext` -> `ClientSink` -> `Vec<ClientEvent>`):** Logic calls into `TheAudio` (253 sites), `getDrawable` (249), `TheInGameUI` (117), `TheParticleSystemManager` (96), `TheTacticalView` (80), `TheRadar` (59), `TheControlBar` (49), `TheGameClient` (47), `TheEva` (38), `TheDisplay` (17), `TheTerrainVisual` (11), and `TheFXListStore` (5) become typed `ClientEvent` entries buffered during `step_frame()` and drained by `zh_client_core` afterwards. No client mutation ever re-enters `SimContext`.
3. **Client Random Isolation:** The 18 `GameClientRandomValue` calls inside logic-triggered visual branches (such as `StructureToppleUpdate` bursts and `RadarUpdate` pulse phases) stay on `zh_client_core`'s separate client PRNG stream and never touch `LogicRngState`.

---

## 4. Remaining Risks

| Risk | Mitigation |
|---|---|
| A save of a longer or rarer game misses state that no C++ `xfer` writes | Run `gen_games.py saves` over the rest of the generated games; the port keeps such state in `CHUNK_ZhExtra` and the hidden AI state ([STATUS.md](STATUS.md), "What the saves taught"). |
| Generated games don't reach some behaviour (bridges, rare generals' powers, campaign-only scripts) | More seeds, more scripted-order games, and campaign games; [UNPORTED_INVENTORY.md](UNPORTED_INVENTORY.md) names what no game reaches. |
| Lockstep desync between machines or platforms | Gate V1 linter rules, CI on `x86_64` Linux and Windows, and the game CRC exchanged in lockstep; a two-machine LAN game is still untried. |
| Renderer differences hidden by views not compared | Extend `gen_render_ref.py` to battle views and a bridge map. |

The original roadmap, slice schedule and decision gates are in the git history of this file. The owner's decisions are in [ROI_PLAN.md](ROI_PLAN.md) and [OPEN_DECISIONS.md](OPEN_DECISIONS.md).
