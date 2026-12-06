# Architectural & Execution Plan: Zero Hour Engine Port to Rust (`generals-rust`)

> **Goal (owner, 2026-11-27):** the whole game in Rust, with no C++. This document is the design of the Stage 1 simulation core: its layers, arenas, heap and FFI patterns (§3–§4). §5 records how the plan played out. Where things stand now is [docs/STATUS.md](docs/STATUS.md). The six stages are in [docs/FULL_PORT_PLAN.md](docs/FULL_PORT_PLAN.md), and the client (Stages 2–6) is in [docs/CLIENT_ARCHITECTURE_PLAN.md](docs/CLIENT_ARCHITECTURE_PLAN.md).

## 1. Objective & Milestones

Port the game engine of *Zero Hour* (~330k lines of C++ across `GameLogic` and `Common` in 871 files) to Rust as a clean, idiomatic, GPL-3.0-or-later public portfolio project, verified bit-exact against real game replays via the engine's built-in per-frame state checksums (`XferCRC`).

- **Stage 1 (Primary Milestone):** Headless Rust simulation that executes real *Zero Hour* replays at 30 logic frames/second (`LOGICFRAMES_PER_SECOND = 30`) and produces the exact same per-frame state checksums (`GameLogic::getCRC`) as the reference C++ build (`fbraz3/GeneralsX` at `84a7a20769aa5749f388b1f49bd542c79b3c33e8`).
- **Stage 2 (Subsequent Milestone):** Native client and renderer (`wgpu`/Metal on macOS Apple Silicon) replacing `GameClient` and `WW3D2`.

---

## 2. Project Identity, Naming & Governance Rules

1. **Repository & Crate Naming (EA GPLv3 Section 7 Compliance):**
   - No `"Command & Conquer"`, `"C&C"`, or `"cnc"` in the repository name, Cargo workspace/crate names, or binary names.
   - **GitHub Repository:** `chayuto/generals-rust` (public).
   - **Local Workspace Folder:** `/Users/chayut/repos/generals-rust`.
   - **Cargo Workspace Layout:**
     - `crates/zh_common` — deterministic math (`GameMath` bindings/port), PRNG (`RandomValue`), `CRC` / `XferCRC`, `BitFlags<N>`, `NameKeyTable`, `INI` parsers, `Dict`, coordinate/matrix types (`Coord3D`, `Matrix3D`, `GeometryInfo`).
     - `crates/zh_logic` — `SimContext`, `ObjectArena`, `ModuleArena` (all 222 object modules), `SleepyUpdateHeap`, `PartitionGrid`, `TerrainLogic`, `PlayerStore`, `AiSystem`, `Pathfinder`, `ScriptSystem`, `Weapon`, `Locomotor`.
     - `crates/zh_ffi` — `staticlib` C-ABI strangler bridge (`libzh_ffi.a`), linked into `z_gameengine` to test Rust modules inside the C++ engine. Frozen since 2026-12-05.
     - The client crates (`zh_assets`, `zh_client_core`, `zh_render`, `zh_audio`, `zh_video`, `zh_net`, `zh_app`) are described in `docs/CLIENT_ARCHITECTURE_PLAN.md`.
     - `crates/zh_sim` — standalone pure-Rust headless replay runner binary (`zh-sim`) for Stage 1 completion (Phase 7).
2. **License:** `GPL-3.0-or-later` with Electronic Arts Section 7 Additional Terms and an explicit Notice of Modification in `LICENSE.md`.
3. **Complete Independence:** Zero code, crates, submodules, or packages from any other repository owned by the user (`cnc-gen-rig`, `cnc-gen-engine`, `rust-ra2-arena`, `ra2-arena-engine`, `civrig`, `rignarok`).
4. **Zero Game Assets in Git:** `.gitignore` and `.githooks/pre-commit` block `.big`, `.bik`, `.map`, `.wak`, `.tga`, `.dds`, `.w3d`, `.csf`, `.str`, `.mp3`, `.wav`, `.exe`, `.dll`, and archive formats. Only self-recorded `.rep` test replays under `replays/` are permitted in git.
5. **No Upstream Contact:** Zero PRs, issues, or comments to `fbraz3/GeneralsX` or `TheSuperHackers/GeneralsGameCode`.
6. **Commit Hygiene:**
   - Git `user.email` pinned to `5305832+chayuto@users.noreply.github.com`.
   - `.githooks/pre-commit` and `.githooks/commit-msg` active via `git config core.hooksPath .githooks`.
   - Zero co-author trailers, generator notices, session links, or assistant names anywhere in commits, PRs, code, or documentation.
7. **Desktop Courtesy:** The stock engine runs headless (`-headless`, `SDL_VIDEODRIVER=dummy`, `SDL_AUDIODRIVER=dummy`), except for the renderer comparison's offscreen driver. Never focus, resize, or `open` GUI windows (AGENTS.md §3.5).
8. **Continuous Documentation:** Record findings, benchmark timings, and desync root causes into `docs/` and commit before advancing to the next step.

---

## 3. Target Rust Architecture & Domain Model

The original C++ codebase uses ~71 global singletons (`The*`), 352 manual `new`/`delete` calls (plus `MemoryPoolObject` intrusive free-lists), deep multiple-inheritance hierarchies across 222 `BehaviorModule` classes, and cyclic raw pointers (`Object*`, `Team*`, `Player*`, `AIGroup*`, `UpdateModule*`).

Below is the target Rust architecture designed to replace those patterns with safe, deterministic arena ownership while preserving 100% bit-exact execution and CRC order.

```mermaid
flowchart TD
    subgraph SimContext["SimContext (Top-Level Engine State)"]
        Rules["Arc&lt;RulesRegistry&gt;\n(Immutable INI Templates & Stores)"]
        subgraph SimWorld["SimWorld (Mutable Per-Match State / Snapshot)"]
            RNG["LogicRngState\n([u32; 6] + Seed)"]
            Cmd["CommandList & Recorder\n(Frame GameMessages & CRC Queue)"]
            ObjArena["ObjectArena\n(Dense Slots + Intrusive m_objList Order)"]
            ModArena["ModuleArena\n(222 BehaviorModule Variants + Facet Masks)"]
            Sleepy["SleepyUpdateHeap\n(Custom Min-Heap: (frame &lt;&lt; 2) | phase)"]
            Part["PartitionGrid\n(Spatial Cells, Shroud/Sight, Threat/Value)"]
            Terrain["TerrainLogic\n(Heightmap, Bridges, Triggers, Waypoints)"]
            Players["PlayerStore & Teams\n(Money, Energy, Score, Tech, Squads)"]
            AI["AiSystem & Pathfinder\n(A* Grid/Zones, AIGroups, Skirmish AI)"]
            Scripts["ScriptSystem\n(Conditions, Actions, SequentialScripts)"]
        end
        Sink["Box&lt;dyn ClientSink&gt;\n(Headless No-Op in Stage 1 / wgpu in Stage 2)"]
    end

    Cmd --> Scripts
    Scripts --> Terrain
    Terrain --> Sleepy
    Sleepy --> ObjArena
    Sleepy --> ModArena
    ModArena --> Part
    ModArena --> AI
    ModArena --> Players
    ObjArena --> RNG
    ModArena --> RNG
    AI --> RNG
```

### 3.1 Partitioning the ~71 `The*` Singletons into Three Clean Layers

Instead of 71 mutable globals, `SimContext` partitions all engine singletons by lifetime and mutability:

1. **Layer 1: `RulesRegistry` (Immutable After `GameEngine::init()`, Shared via `&RulesRegistry`):**
   - `GlobalData` (`TheGlobalData`)
   - `NameKeyTable` (`TheNameKeyGenerator` — sequential `NameKeyType` interning table; deterministic INI load order preserved)
   - `ScienceStore` (`TheScienceStore`)
   - `MultiplayerSettings` (`TheMultiplayerSettings`)
   - `TerrainTypeCollection` & `TerrainRoadCollection` (`TheTerrainTypes`, `TheTerrainRoads`)
   - `RankInfoStore` (`TheRankInfoStore`)
   - `PlayerTemplateStore` (`ThePlayerTemplateStore`)
   - `WeaponTemplateStore` (`TheWeaponStore` static templates)
   - `ObjectCreationListStore` (`TheObjectCreationListStore`)
   - `LocomotorTemplateStore` (`TheLocomotorStore` static templates)
   - `SpecialPowerStore` (`TheSpecialPowerStore`)
   - `ArmorStore` (`TheArmorStore`)
   - `ThingTemplateStore` (`TheThingFactory` — ~3,000 `ThingTemplate` definitions and their immutable `ModuleData` descriptors)
   - `UpgradeCenter` (`TheUpgradeCenter`)
   - `CrateSystem` (`TheCrateSystem`)
   - `StaticAiData` (`TheAI->getAiData()` static tuning parameters)

2. **Layer 2: `SimWorld` (Mutable Per-Match State, Reset Between Replays, Hashed by `getCRC()`):**
   - `frame: u32`, `game_mode: GameMode`, `crc: u32`, `rank_level_limit: i32`
   - `rng: LogicRngState` (`theGameLogicSeed: [u32; 6]`, `theGameLogicBaseSeed: u32`)
   - `objects: ObjectArena` (`m_objList`, `m_objHash`, `m_objectsToDestroy`, `m_nextObjID`)
   - `modules: ModuleArena` (all live `BehaviorModule` instances owned by objects)
   - `sleepy_updates: SleepyUpdateHeap` (`m_sleepyUpdates` custom binary min-heap)
   - `partition: PartitionGrid` (`ThePartitionManager` + `TheGhostObjectManager`)
   - `terrain: TerrainLogic` (`TheTerrainLogic`, dynamic bridge states, `PolygonTrigger` states, `SidesList`)
   - `players: PlayerStore` (`ThePlayerList`, `Player` instances, `TheTeamFactory`, `Team` instances, `Squad` instances, `TheBuildAssistant`, `TheCaveSystem`, `TheActionManager`)
   - `ai: AiSystem` (`TheAI`, `Pathfinder`, `AIGroup` store + `m_groupList`, `AIPlayer` / `AISkirmishPlayer`)
   - `scripts: ScriptSystem` (`TheScriptEngine`, `TheScriptConditions`, `TheScriptActions`, `TheVictoryConditions`)
   - `recorder: ReplayRecorder` (`TheRecorder`, `TheCommandList`, `TheMessageStream`)

3. **Layer 3: `ClientSink` Trait (Visual/Audio Side-Effects — Zero Logic Mutation):**
   - Wraps `TheGameClient`, `TheDisplay`, `TheInGameUI`, `TheControlBar`, `TheEva`, `TheAudio`, `TheRadar` (visual markers), `TheTacticalView`, `TheParticleSystemManager`, `TheFXListStore`, `TheDamageFXStore`.
   - In Stage 1 headless mode, `HeadlessClientSink` implements these as fast no-ops (except where `GameLogic` queries read-only drawable/bone metadata or `TheRadar` object registration), verified by `-VerifyClientCRC` to confirm zero impact on `GameLogic::getCRC()`.

---

### 3.2 `ObjectArena` & Deterministic Intrusive Lists Without Raw Pointers

`Object` is the central entity in `GameLogic`, participating simultaneously in:
- `GameLogic::m_objList` (intrusive doubly-linked list of all world objects, newest-first)
- `GameLogic::m_objHash` (`ObjectID -> Object*` lookup table)
- `Team::m_teamMemberList` (intrusive doubly-linked list of team members)
- `GameLogic::m_objectsToDestroy` (deferred end-of-frame destruction vector)
- `PartitionCell` / `PartitionData` spatial links

In Rust (`zh_logic`), we model `Object` storage as a generational slot arena (`ObjectArena`) with explicit intrusive link indices:

```rust
#[repr(transparent)]
#[derive(Copy, Clone, Eq, PartialEq, Ord, PartialOrd, Hash, Debug)]
pub struct ObjectId(pub i32); // Matches C++ ObjectID (INVALID_ID = 0)

#[repr(transparent)]
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub struct ObjectSlot(pub u32); // Dense index into ObjectArena::slots

pub struct ObjectArena {
    pub slots: Vec<Option<ObjectRecord>>,
    pub free_slots: Vec<u32>,
    pub id_to_slot: BTreeMap<ObjectId, ObjectSlot>, // Deterministic lookup (or flat page table)
    pub world_head: Option<ObjectSlot>,             // Head of m_objList (newest object first)
    pub objects_to_destroy: Vec<ObjectSlot>,        // Deferred destroy queue (m_objectsToDestroy)
    pub next_obj_id: ObjectId,                      // Monotonic counter (m_nextObjID)
}
```

**Preserving Exact `Object` Lifecycle Invariants:**
1. **Prepend-on-Register (`registerObject`):** When an object is created, it is inserted at `world_head` (`new_obj.next_in_world = world_head; world_head = Some(slot)`), matching `obj->prependToList(&m_objList)`.
2. **Deferred Destruction (`destroyObject` -> `processDestroyList`):**
   - `destroy_object(slot)` checks `OBJECT_STATUS_DESTROYED`; if already set, returns immediately.
   - Otherwise, runs `DestroyModuleInterface::on_destroy()` on all matching modules, sets `OBJECT_STATUS_DESTROYED`, clears `AIUpdate` locomotor goals/paths, appends `slot` to `objects_to_destroy`, runs `obj.on_destroy()`, and removes wall pieces from `Pathfinder`.
   - At Step 15a of `GameLogic::update()`, `process_destroy_list()` iterates `objects_to_destroy` in FIFO order (allowing `onDelete` callbacks to push sub-objects to the tail of `objects_to_destroy`), removes the object's `UpdateModule`s from `SleepyUpdateHeap` using the **two-pass reverse-heap-index algorithm** (Section 3.4), unlinks `slot` from `world_head` and `id_to_slot`, and frees the slot.

---

### 3.3 `ModuleArena` & Facet Dispatch: Translating the 222 `BehaviorModule` Classes

In C++, `BehaviorModule` uses multiple inheritance across 10 lifecycle interfaces (`UpdateModuleInterface`, `DieModuleInterface`, `DamageModuleInterface`, `ContainModuleInterface`, `CollideModuleInterface`, `CreateModuleInterface`, `UpgradeModuleInterface`, `SpecialPowerModuleInterface`, `BodyModuleInterface`, `DestroyModuleInterface`) plus 25 specialized sub-interfaces (`AIUpdateInterface`, `ExitInterface`, `DockUpdateInterface`, `ParkingPlaceBehaviorInterface`, `ProjectileUpdateInterface`, `SlavedUpdateInterface`, `ProductionUpdateInterface`, `SpawnBehaviorInterface`, etc.).

In Rust, we eliminate vtable pointer webs and `dynamic_cast`-style hops with a **Two-Level Tagged Module Arena + 64-bit Facet Bitmask**:

```rust
#[repr(transparent)]
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub struct ModuleSlot(pub u32);

bitflags::bitflags! {
    #[derive(Copy, Clone, Debug)]
    pub struct FacetMask: u64 {
        // 10 Primary Lifecycle Facets
        const UPDATE        = 1 << 0;
        const DIE           = 1 << 1;
        const DAMAGE        = 1 << 2;
        const CREATE        = 1 << 3;
        const COLLIDE       = 1 << 4;
        const BODY          = 1 << 5;
        const CONTAIN       = 1 << 6;
        const UPGRADE       = 1 << 7;
        const SPECIAL_POWER = 1 << 8;
        const DESTROY       = 1 << 9;

        // 25 Specialized Query Sub-Interfaces
        const AI_UPDATE             = 1 << 10;
        const PHYSICS_BEHAVIOR      = 1 << 11;
        const STEALTH_UPDATE        = 1 << 12;
        const SPY_VISION_UPDATE     = 1 << 13;
        const PROJECTILE_UPDATE     = 1 << 14;
        const EXIT_INTERFACE        = 1 << 15;
        const DOCK_UPDATE           = 1 << 16;
        const RAILED_DOCK_UPDATE    = 1 << 17;
        const SLOW_DEATH_BEHAVIOR   = 1 << 18;
        const SPECIAL_POWER_UPDATE  = 1 << 19;
        const SLAVED_UPDATE         = 1 << 20;
        const PRODUCTION_UPDATE     = 1 << 21;
        const HORDE_UPDATE          = 1 << 22;
        const POWER_PLANT_UPDATE    = 1 << 23;
        const SPAWN_BEHAVIOR        = 1 << 24;
        const COUNTERMEASURES       = 1 << 25;
        const PARKING_PLACE         = 1 << 26;
        const REBUILD_HOLE          = 1 << 27;
        const BRIDGE_BEHAVIOR       = 1 << 28;
        const BRIDGE_TOWER          = 1 << 29;
        const BRIDGE_SCAFFOLD       = 1 << 30;
        const OVERCHARGE_BEHAVIOR   = 1 << 31;
        const TRANSPORT_PASSENGER   = 1 << 32;
        const CAVE_INTERFACE        = 1 << 33;
        const LAND_MINE_INTERFACE   = 1 << 34;
        const EJECT_PILOT_DIE       = 1 << 35;
    }
}

pub struct ModuleRecord {
    pub owner: ObjectSlot,
    pub tag_key: NameKeyType,
    pub template_data_id: ModuleDataId,
    pub facets: FacetMask,
    // SleepyUpdate scheduler fields (valid when facets.contains(FacetMask::UPDATE))
    pub next_call_frame_and_phase: u32,
    pub index_in_logic: i32,
    // Concrete module state
    pub kind: ModuleKind,
}
```

**Why This Design Fits Zero Hour's Object Model:**
1. **Multi-Facet Modules Share State Naturally:** A module like `SlowDeathBehavior` (which implements `UpdateModuleInterface`, `DieModuleInterface`, and `SlowDeathBehaviorInterface`) is a single `ModuleKind::Behavior(BehaviorKind::SlowDeath(SlowDeathState))` record with `facets = UPDATE | DIE | SLOW_DEATH_BEHAVIOR`. Both `ModuleRecord::update(&mut self, ...)` and `ModuleRecord::on_die(&mut self, ...)` dispatch to that same `SlowDeathState` instance!
2. **Exact Helper & Behavior Ordering on `ObjectRecord`:**
   `ObjectRecord` stores `behaviors: SmallVec<[(ModuleSlot, FacetMask); 16]>`, populated in the exact C++ constructor order (up to 8 conditional sleep helpers first: `SMCHelper`, `StatusDamageHelper`, `SubdualDamageHelper`, `RepulsorHelper`, `DefectionHelper`, `WeaponStatusHelper`, `FiringTracker`, `TempWeaponBonusHelper`; followed by INI behavior modules in `ThingTemplate` order), plus cached `Option<ModuleSlot>` fields for `body`, `contain`, `stealth`, `ai`, and `physics`.
3. **Zero-Overhead Facet Iteration:** When `Object::onDie` or `Object::onDamage` iterates `obj.behaviors`, checking `(slot, mask) if mask.contains(FacetMask::DIE)` skips non-matching modules in a single register test without touching `ModuleArena` memory.
4. **No Borrow-Checker Conflicts During Update/Event Callbacks:**
   When module `M` on object `O` executes `update()`, `M` may mutate other objects (e.g. dealing damage to a target) or call methods on `O` itself. To avoid `&mut SimWorld` aliasing panics, `SimWorld` uses the standard **take-and-restore (or index-passed context)** pattern: either the active `ModuleKind` state is temporarily swapped out with a lightweight placeholder while `update(&mut self, ctx: &mut SimWorld, owner: ObjectSlot, mod_slot: ModuleSlot)` runs, or `ModuleRecord` methods take `(world: &mut SimWorld, mod_slot: ModuleSlot)` and read/write fields via indexed arena access.

---

### 3.4 `SleepyUpdateHeap`: 1:1 Port of `GameLogic::m_sleepyUpdates`

As proven in `docs/RESEARCH.md` Section 3.3, `SleepyUpdateHeap` must replicate the exact array-backed min-heap semantics of `GameLogic.cpp:3040-3350`:

```rust
pub struct SleepyUpdateHeap {
    pub heap: Vec<ModuleSlot>,
}
```

With the five mandatory invariants:
1. **Priority Encoding:** `priority = (wake_frame.min(0x3fff_ffff) << 2) | (phase as u32)` where `SleepyUpdatePhase` is `Initial = 0`, `Physics = 1`, `Normal = 2`, `Final = 3`.
2. **Strict `>` Comparator (`is_lower_priority`):** `a_pri > b_pri`. Sifting down (`rebalance_child`) picks the right child `2*i + 2` **only** if `left_pri > right_pri`; when equal, it always picks the left child `2*i + 1`, and stops sifting as soon as `!(parent_pri > child_pri)`.
3. **In-Place Root Reschedule:** At Step 11 of `GameLogic::update()`, after `heap[0]` runs and returns `sleep_len`, update `heap[0]`'s priority to `((now + sleep_len) << 2) | phase` and call `rebalance_sleepy_update(0)` in place (never pop + push).
4. **Already-Awake Wakeup Guard (`awaken_update_module`):** If `now > 0 && mod.next_call_frame() == now && when_to_wake_up == now + 1`, return immediately without modifying `heap`.
5. **Two-Pass Reverse-Heap-Index Erase (`process_destroy_list`):** When destroying `obj`, first scan `heap[0..len]` linearly to collect all `ModuleSlot`s owned by `obj` into a stack buffer `suo[0..num_suo]`; second, iterate `k` from `num_suo - 1` down to `0`, reading `idx = modules[suo[k]].index_in_logic` and calling `erase_sleepy_update(idx)`.

---

## 4. Three FFI Strangler Bridge Patterns (C++ <-> Rust Coexistence)

To port ~330k lines incrementally while keeping `GeneralsXZH -headless -replay` 100% green at every commit, `crates/zh_ffi` uses three structured FFI patterns depending on subsystem granularity:

```mermaid
flowchart LR
    subgraph Pattern1["Pattern 1: Leaf / Global C-ABI"]
        CPP1["C++ Caller\n(e.g. RandomValue.cpp)"] -->|"extern C fn"| FFI1["zh_ffi\n#[no_mangle]"]
        FFI1 --> R1["zh_common / zh_logic\nRust Implementation"]
    end

    subgraph Pattern2["Pattern 2: Handle-Backed Sub-Component"]
        CPP2["C++ Class\n(e.g. ExperienceTracker)"] -->|"u32 Handle + Parent Ptr"| FFI2["zh_ffi Component API"]
        FFI2 --> R2["Rust Arena\nSlotStorage&lt;T&gt;"]
        R2 -.->|"C-ABI Parent Callback\n(until parent ported)"| CPP2
    end

    subgraph Pattern3["Pattern 3: Universal BehaviorModule Proxy"]
        MF["C++ ModuleFactory"] -->|"Instantiates for ported key"| Proxy["C++ RustBehaviorModuleAdapter\n(1 class for all 222 modules)"]
        Proxy -->|"ModuleSlot (u32)"| FFI3["zh_ffi Module Dispatch Table"]
        FFI3 --> R3["zh_logic::ModuleArena\n(222 ModuleKind variants)"]
    end
```

### 4.1 Pattern 1: Stateless & Global-Singleton C-ABI Replacement (Phases 1–2)
- **Target Subsystems:** `RandomValue`, `CRC`, `XferCRC`, `GameMath` (`gm_*f`), `BitFlags`, `NameKeyGenerator`, `INI` numeric scanners.
- **Mechanism:** The C++ `.cpp` implementation bodies are replaced with 1-line forwarding calls to `extern "C"` functions exported by `libzh_ffi.a` (`zh_random_init`, `zh_get_game_logic_random_value`, `zh_xfer_crc_add`, etc.).
- **Zero Layout Coupling:** Only primitive values (`i32`, `u32`, `f32`, `*const u8`, `usize`) cross the boundary.

### 4.2 Pattern 2: Handle-Backed Component Bridge with Parent Callbacks (Phases 1, 3, 4)
- **Target Subsystems:** Self-contained classes owned by `Object` or `Player` before `Object`/`Player` themselves are moved to Rust (`ExperienceTracker`, `FiringTracker`, `Energy`, `Money`, `ScoreKeeper`, `ArmorSet`, `WeaponSet`, `Locomotor`, `PartitionManager`).
- **Mechanism:**
  - Either the C++ class's `#[repr(C)]` data layout is passed directly by pointer to Rust `extern "C"` methods, **or** the C++ class stores a `u32` Rust arena handle allocated in its constructor and freed in its destructor.
  - Where the Rust component needs to query or notify its unported C++ parent (e.g., `ExperienceTracker::addExperiencePoints` calling `m_parent->getTemplate()->getExperienceRequired(level)` and `m_parent->onVeterancyLevelChanged(...)`), C++ exports thin `extern "C"` accessor functions (`zh_cxx_obj_get_exp_required(obj_ptr, level)`, `zh_cxx_obj_on_veterancy_changed(obj_ptr, old_lvl, new_lvl, feedback)`).
  - Once the parent (`Object` or `Player`) is ported to Rust in Phase 5/6, those `zh_cxx_*` callbacks are deleted.

### 4.3 Pattern 3: Universal `RustBehaviorModuleAdapter` Proxy for the 222 `BehaviorModule` Classes (Phase 5)
- **Architectural Problem:** Writing 222 bespoke C++ wrapper classes for the 222 `BehaviorModule` subclasses would create massive FFI boilerplate and fragile vtable glue.
- **Architectural Solution:** We introduce **one** C++ adapter class in `z_gameengine`, `RustBehaviorModuleAdapter`, which inherits from `UpdateModule` and implements the sibling facet interfaces (`DieModuleInterface`, `DamageModuleInterface`, `CollideModuleInterface`, `ContainModuleInterface`, `CreateModuleInterface`, `UpgradeModuleInterface`, `SpecialPowerModuleInterface`, `BodyModuleInterface`, `DestroyModuleInterface`, and the specialized sub-interfaces).
  - `RustBehaviorModuleAdapter` holds a single `uint32_t m_rustModuleSlot` and a `uint64_t m_facetMask` queried from Rust at construction time.
  - Its facet query methods (`getDie()`, `getDamage()`, `getContain()`, `getCollide()`, `getUpdate()`, etc.) simply test `m_facetMask`:
    ```cpp
    DieModuleInterface* getDie() override {
        return (m_facetMask & FACET_DIE) ? this : nullptr;
    }
    ```
  - Each virtual method (`update()`, `onDie()`, `onDamage()`, `onCollide()`, `crc()`, `xfer()`, `loadPostProcess()`) forwards `(m_rustModuleSlot, args...)` through a single C-ABI entry point in `zh_ffi` (`zh_module_update(slot)`, `zh_module_on_die(slot, damage_info)`, etc.).
  - When `ModuleFactory::newModule` is called for a module name whose Rust port is complete, it calls `zh_module_create(module_kind_id, thing_ptr, module_data_ptr)` and returns a `RustBehaviorModuleAdapter(slot, mask)`.
  - **Result:** Any of the 222 modules can be translated to pure Rust inside `crates/zh_logic` and enabled in `ModuleFactory` with **zero new C++ glue code**! And at the end of Phase 5 when `Object` itself moves into Rust's `ObjectArena`, `RustBehaviorModuleAdapter` is deleted entirely.

---

## 5. How the Plan Played Out

- **Phases 0 to 4** went as planned. The reference build and its replay corpus came first
  (`Gate 0`). Then came the math, serialization and leaf modules, each against golden vectors
  recorded from the C++, and some of them swapped into the C++ engine through `zh_ffi`
  (Patterns 1 and 2).
- **The goal changed on 2026-11-27.** The owner decided the whole game is to be Rust, with no
  C++ (`docs/OPEN_DECISIONS.md` item 10). From then on the port grew its own frame driver
  (`zh_logic::gamelogic`) and a standalone runner (`zh-sim`), instead of swapping more modules
  into the C++ engine. Pattern 3, the universal behaviour-module adapter, was never needed, and
  `zh_ffi` is now frozen as a test tool.
- **Shadow verification (`shadow-verify`) was never built.** Whole-game comparison replaced
  it: the port plays a game, its checksum is compared with the stock engine's recorded digests
  at every checkpoint, and `scripts/crc_diff.py` names the first field that differs. That is
  how Stage 1 is checked today ([docs/ROI_PLAN.md](docs/ROI_PLAN.md)).
- **Where it stands:** [docs/STATUS.md](docs/STATUS.md). The client stages (2 to 6) are in
  [docs/FULL_PORT_PLAN.md](docs/FULL_PORT_PLAN.md) and
  [docs/CLIENT_ARCHITECTURE_PLAN.md](docs/CLIENT_ARCHITECTURE_PLAN.md).

The original phase-by-phase roadmap, the shadow-verification design and the token and CI
notes are in the git history of this file.
