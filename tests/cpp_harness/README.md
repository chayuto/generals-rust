# C++ golden-vector harnesses

Each `gen_*.cpp` here compiles unmodified `vendor/GeneralsX` sources, with minimal engine headers from a sibling `stubs_<wave>/` directory, and writes a `docs/golden_vectors/*.json` oracle that a `crates/*/tests/golden_*.rs` suite embeds. The oracle is the specification the Rust port is held to, so a defect in the reference code or in the harness becomes a defect in the port. This file collects the rules that prevent that, and the reference-code quirks found so far.

## Rules for a new harness

1. **Record the exact build and run commands** in the harness's header comment, including every `-include`, `-D` and `-O` flag.
2. **Write the output atomically.** Write `<out.json>.tmp` and rename it only after every vector has been produced and checked. Opening the real output path first means a crash leaves an empty or truncated file over the committed oracle. This happened to the first `WP-7.2b` attempt.
3. **Make the reference prove each vector.** Where the C++ can check itself (for example, every encoder output must decode back to its input), do it for every vector, and exit non-zero on any failure. Also check at startup any build-configuration invariant the vectors depend on (see `check_byte_order()` in `gen_wave4_compression.cpp`).
4. **Run under sanitizers and at several optimisation levels.** Build once with `-fsanitize=address,undefined` and at `-O0` and `-O2`; all outputs must be byte-identical. A difference means the reference has undefined behaviour or uninitialised reads, which the vectors would otherwise bake in.
5. **Grep for platform branches before you compile.** The reference workstation is an Apple Silicon Mac, so every `#if defined(__APPLE__)` branch in the code under test is the one the harness runs, while retail data and Windows/Linux builds take the other one. Run `grep -n __APPLE__` on every vendor file the harness compiles, and on the headers those files include, and decide for each hit which side the oracle must follow (usually the non-Apple side). See the watch list below.
6. **Add a non-ignored Rust test of the oracle's structure** (counts, header bytes, payload regeneration), so a bad regeneration fails CI even before the port exists. `golden_wp7_2b_compression.rs` has two such tests.
7. **Stamp vendor source SHA-256 fingerprints** (`"source_sha256"`) in every new oracle JSON header so pin drift or unrecorded local edits to vendor sources are detected immediately.
8. **Include explicit error-path and semantic-trap seeds** (`seed 0..N`) alongside randomized fuzz vectors — e.g. `-0.0` IEEE 754 bit sign preservation, `0`/`-1`/`MIN`/`MAX` boundaries, unknown/malformed enum or INI tokens, and truncated inputs (with bounds checks tested on the Rust side when C++ lacks bounds guards).
9. **Side-by-side C/C++ shadow compilation (`-Dfn=fn__original`)** for future Phase 4/5 in-process differential Gate V2-FFI / Gate V3 harnesses: compile the reference symbol renamed via `-Dfoo=foo__original` alongside the Rust `#[no_mangle] pub extern "C" fn foo` symbol so a single shadow binary can invoke both and assert bit-exact parity per call.
10. **Zero-stub C++ oracle compilation (`scripts/build_oracle.py`):** Legacy waves left `21` `stubs*` directories (`479` files, `11,312` LOC). Never create another `stubs_pktXXX/` directory. Compile all new C++ oracle drivers directly against `vendor/GeneralsX/build/macos-vulkan` (`libz_gameengine.a`) via `python3 scripts/build_oracle.py` (`--opt O0`, `O1`, `O2`, and `--sanitize` UBSan; keep the `__APPLE__` / `Byte` signedness awareness documented below for standalone compiler invocations). Serialize explicit test inputs directly inside `docs/golden_vectors/*.json` alongside expected outputs rather than mirroring synthetic fuzzers in Rust.
11. **Self-diagnosing Seed-0 checkpoints:** Never emit only a single opaque checksum (`defaults_crc` / `state_crc`) over dozens or hundreds of fields without granular Seed-0 breakdown fields in `docs/golden_vectors/<PKT>.json`. Always include per-section or per-field Seed-0 diagnostics so `env:ephemeral-web` workers can isolate any field discrepancy on pass 1 without local debugging.

## Known reference-code quirks

### `gimex.h` byte order on Apple Silicon (EA compression codecs)

- **Where:** `Core/Libraries/Source/Compression/EAC/gimex.h`, `ggetm()` (line 377) and `gputm()` (line 423), under `#if defined(__APPLE__) || (defined(__MWERKS__) && defined(__PPCGEKKO__))`.
- **What goes wrong:** that branch does native-endian 2- and 4-byte loads and stores. It was written for big-endian PowerPC Macs. On little-endian Apple Silicon the RefPack, BTree and Huffman encoders write byte-swapped stream headers (`fb 10 05 00 00` instead of `10 fb 00 00 05`). `REF_decode` parses part of the header by hand, misreads the swapped bytes, and crashes; ASan reports a heap over-read.
- **How the oracle handles it:** compile every EAC `.cpp` with `-include tests/cpp_harness/stubs_wave4_eac/eac_portable_byteorder.h`. That prelude includes the system headers and then undefines `__APPLE__`, so `gimex.h` takes the portable big-endian path, which is the format of retail data and Windows/Linux builds. Any future harness that compiles the EAC sources needs the same flag. That includes `PKT-451` (`DataChunk`), because retail `.map` files are RefPack blobs.
- **Guards:**
  - `check_byte_order()` in `gen_wave4_compression.cpp` exits with status 3 before writing anything if the objects were built without the prelude.
  - `test_wp7_2b_oracle_streams_are_big_endian` fails CI if a byte-swapped JSON is ever committed.

### Huffman decoder reads past the end of the stream

- **Where:** `Core/Libraries/Source/Compression/EAC/huffdecode.cpp`, the `GET16BITS` / `SQgetbits` refill macros.
- **What goes wrong:** the bit buffer is refilled 16 bits at a time, so decoding a valid stream reads up to 3 bytes past its end. The engine always decodes from a larger file buffer, so this never faults in the game, but it means the decoder's result could in principle depend on bytes that are not part of the stream.
- **How the oracle handles it:** `verify_decode()` decodes every stream from a copy followed by 64 bytes of `0x00`, and again followed by `0xff`. Both decodes must reproduce the source exactly. That proves the extra bytes never reach the output.
- **Port contract:** the Rust decoder may treat up to 4 bytes past the end as `0x00`; any further read is `CodecError::Truncated` (packet §1, rule 4).

### Huffman cannot decode its own empty-input stream

- **What goes wrong:** `HUFF_decode` never terminates on the stream `HUFF_encode` produces for a zero-length input. It keeps reading past the buffer; unsanitized builds die with `SIGBUS`.
- **How the oracle handles it:** the encoder output is recorded, but that one decode has no reference result and is skipped (see `compress_like_manager()`).
- **Port contract:** the Rust decoder only has to return, with `Ok` or `Err` (packet §1, rule 7). `test_wp7_2b_compression_1000_small_golden_vectors` decodes that stream, and the CI job timeouts (`timeout-minutes` of 3 on Linux and 5 cross-OS in `ci-guardrails.yml`) stop a hang from running for long.

### `min` is a macro, so NaN takes the second argument

- **Where:** `HighlanderBody::attemptDamage`, `min(m_amount, getHealth() - 1)`.
- **What happens:** a NaN damage amount becomes `health - 1` and is dealt. `if cap < amount` in Rust (`std::min` order) keeps the NaN.
- **Guard:** `golden_pkt330_327_fire` feeds NaN damage to every body type it uses.

### A module's own damage callback runs at its place in the list

- **Where:** `FlammableUpdate::doAflameDamage` damages its owner from inside `update()`. With two `FlammableUpdate` modules and the AFLAME status cleared from outside, the second ignites after the first one's `onDamage` has already run.
- **Port contract:** a callback replayed after the damage returns must see the object status of its turn (`attempt_damage_watching`), not the status afterwards.
- **Guard:** `golden_pkt330_327_fire` (one vector of 1,000 shows the difference).

### `oracle-wrap` does not reach virtual calls

- **Where:** `scripts/build_oracle.py` wraps a symbol by hiding it from other objects. The wrapped member keeps its own references, vtables and `non-virtual thunk`s included.
- **What happens:** wrapping `AIUpdateInterface::aiDoCommand` records nothing, because every order goes through the `AICommandInterface` vtable. Defining the member in the driver instead gives a duplicate thunk symbol.
- **How the oracle handles it:** `gen_pkt423_ai_group.cpp` points each unit's `AICommandInterface` vtable (one slot) at its recorder (`hook_orders`).
- **Guard:** `golden_pkt423_ai_group` asserts the number of recorded orders.

### `Snapshot` is often not the first base

- **Where:** `AIGroup` and `Squad` derive from `MemoryPoolObject` first. `reinterpret_cast<Snapshot*>` to call `oracle_wp51::World::snapshot_crc` skips the pointer adjustment, calls through the wrong vtable and corrupts the object; the crash shows up later, elsewhere.
- **Rule:** cast with `(Snapshot*)obj`.

### `snapshot_save_hex`'s CRC is not the module's CRC

- **Where:** `oracle_wp51::World::snapshot_save_hex(s, &crc)` returns a CRC of the saved bytes. `snapshot_crc(s)` runs the module's own `crc()`.
- **What happens:** most update modules add nothing in `crc()`, so the two differ.
- **Guard:** `golden_pkt358_351_radar_power` compares the Rust `crc()` with `snapshot_crc`.

### A generated NaN has a different sign on x86

- **Where:** `RepairDockUpdate` with `TimeForFullHeal = 0` saves `0/0`.
- **What happens:** the ARM reference stores `0x7FC00000`; x86 (CI's Linux runner) produces `0xFFC00000`. The suite passed on the Mac and failed in CI.
- **Port contract:** where `0/0`, `inf - inf` or `0 * inf` can reach saved state, give it the reference bits (`zh_common::math::reference_div_f32`).
- **Guard:** CI runs on x86. When it fails there, or while fixing an x86 bug, reproduce locally with `cargo test --workspace --target x86_64-apple-darwin` (Rosetta; `rustup target add x86_64-apple-darwin`).

### Oversized integer INI tokens differ by platform

`scanType` takes the `__APPLE__` branch for integers too: `MinSpreadDelay = 100000000000` saturates with a warning on the reference Mac and is rejected elsewhere. Keep fixture tokens in range.

### `__APPLE__` watch list (not yet handled by an oracle)

These are the other `__APPLE__` branches in the vendor sources at the pinned commit that can change data, not just file paths. Check them before writing a harness that compiles these files.

| Location | Apple behaviour | Other platforms | Status |
| :--- | :--- | :--- | :--- |
| `Core/Libraries/Source/Lib/Include/Precompiled/BaseTypes.h:35` | `Byte` is `unsigned char` | `Byte` is `char` (signed on x86 Windows/Linux) | `stubs_wave3_ini/PreRTS.h` defines `Byte` as `int8_t`, matching Windows. Any harness that includes the real `BaseTypes.h` gets the unsigned type, which changes sign extension (for example `INI::parseBitString8` reads `*(Byte*)store` into an `UnsignedInt`). |
| `Core/GameEngine/Source/Common/INI/INI.cpp:1686` (`scanType`, when `USE_STD_FROM_CHARS_PARSING` is 1, i.e. C++17 or later) | floats are parsed with `std::strtod`, and out-of-range values saturate to `±max` | floats are parsed with `std::from_chars` | Not yet compared. `gen_wave3_ini.cpp` compiles `INI.cpp` on macOS but does not record its `-std` flag; if it was C++17 or later, the `PKT-087` oracle follows the Apple side for float tokens. The two agree on correctly rounded in-range decimals, but may differ on out-of-range or unusual tokens. |
| `Core/Libraries/Source/WWVegas/WWLib/bittype.h:71` | `DWORD`/`ULONG` are `uint32_t` | same on Linux; Win32 `unsigned long` is 32-bit | Benign: chosen to match Win32. |

The other hits only choose include files, find the executable or user-data directory, or load platform libraries: `PlatformPaths.h`, `BIGFileSystem.cpp`, `GlobalData.cpp`, `ReplaySimulation.cpp`, `UnicodeString.cpp`, `GameMemoryNull.cpp`, `WWLib` (`FastAllocator.h`, `ini.cpp`, `registryini.cpp`, `TARGA.cpp`), `WW3D2`, and the GameSpy and GeneralsOnline networking code.

### `PartitionData::doSmallFill` writes cells without a capacity check

A small object normally spans at most two cells per axis, and its cell array has at least four slots. Float rounding of `(x - r)` and `(x + r)` can make the span three cells wide; with a four-slot array the C++ then writes past the end. `gen_partition_grid.cpp` tests each pending small fill before `update()` (`small_fill_overflows()`), discards a script that would overrun, and records the count as `small_overflow_dropped`. Any harness that places small objects on cell boundaries needs the same check.

### The sleepy-update loop rebalances slot 0, not the module that ran

- **Where:** `GameLogic.cpp`, the sleepy loop in `GameLogic::update()`: `u->friend_setNextCallFrame(now + sleepLen); rebalanceSleepyUpdate(0);`.
- **What goes wrong:** `update()` can put another module in slot 0, by creating an object whose module runs in an earlier phase, or by waking one for the current frame. C++ still rebalances slot 0, so the module that ran keeps its old slot with a new, later priority and the heap order stays broken until something moves it. Later modules run in a different order than a repaired heap would give.
- **How it was missed:** `gen_sleepy_heap_vectors.cpp` only woke other modules for `now + 1`, and the Rust port repaired the heap by rebalancing the module's own slot. 1,000 vectors passed.
- **Guard:** `WP5_0_SleepyHeap_displaced.json` (the harness's second output) and `test_sleepy_heap_displaced_root_golden_vectors`. The six local replays never displace slot 0 (about 40 million updates, measured 2026-11-27), so a replay check cannot see this.
- **Lesson for new harnesses:** inputs chosen to be "safe" for the reference are inputs the port is never held to.

### Tunnel passenger lists can keep pointers to destroyed objects

- **Where:** `TunnelContain.cpp` and `TunnelTracker.cpp`.
- **What goes wrong:** the reference reads freed memory when the destroy list is flushed (a) while a passenger list still holds a destroyed object, which happens after a unit is exited through another player's tunnel and then destroyed, or (b) while an object's container has been destroyed, which happens after a unit enters a sold or killed tunnel that is later destroyed.
- **How the oracle handles it:** `gen_pkt300_tunnel.cpp` skips the flush in those states only; the operations themselves still run. The port stores object ids, so it has no matching undefined behaviour, and no vector says what it should do there.

### A cave never leaves its network when it is deleted

- **Where:** `CaveContain.cpp`. It overrides `onDie` but not `onDelete`, unlike `TunnelContain`.
- **What goes wrong:** a cave destroyed without dying stays on its tracker's list of entrances. If it becomes the front entrance after a flush, `TunnelTracker::onTunnelDestroyed` calls `onContainedBy(nullptr)`: the riders stay listed but are contained by nothing, and can be listed a second time. A cave whose index is switched before `onBuildComplete` is listed twice.
- **How the oracle handles it:** `gen_pkt264_cave.cpp` runs all of this.

### Handing a team to another player moves no energy

- **Where:** `Team::setControllingPlayer`. It moves the team's prototype, so every instance changes player, but only runs `onCapture` on this instance's members, and never `becomingTeamMember`.
- **What happens:** base production and consumption stay with the old player. When such an object later leaves, it is subtracted from the new player, so a player's totals can go negative. Only power plant bonuses move.
- **Guard:** `golden_player_state` keeps these states, negative totals included.

### A cave can end up without a team

- **Where:** `CaveContain::onRemoving` and `recalcApparentControllingPlayer`.
- **What goes wrong:** a cave built while its network is occupied has no `m_originalTeam`. If the network empties through it, every cave of the index is defected to `nullptr`. `ActiveBody::attemptDamage` then dereferences the null player when a hit on or from such a cave names a source.
- **How the oracle handles it:** `gen_pkt264_cave.cpp` keeps the teamless caves and sends those hits without a source.

### `CaveSystem` crashes or spins on indices it was not built for

- Contain calls, queries and `onDie` on a cave whose index no cave has registered dereference a null tracker.
- `registerNewCave` with a negative index appends slots until memory runs out.
- Saving a system with an unused index below a used one throws.

### Shared passenger lists ignore "expose stealthed units"

`TunnelTracker::removeFromContain` takes `exposeStealthUnits` and never reads it, so leaving a tunnel or cave detects nobody. Mutating that argument in the port changes nothing, which is correct. `golden_pkt264_cave` forces stealthed passengers out and records that none is detected.

### Loading a live update module drops it from the sleepy heap

- **Where:** `UpdateModule::xfer` in load mode (`snapshot_load_bytes`).
- **What happens:** the module forgets its heap index. A later `processDestroyList` erases index -1 and segfaults.
- **How the oracle handles it:** `gen_pkt348_physics.cpp` saves `friend_getIndexInLogic()` before a load and restores it afterwards.

### `PhysicsBehavior` reads members it never assigns

- **Where:** `m_originalAllowBounce` (never written) and `m_turning` (not set by the constructor).
- **What happens:** both rely on the memory pool zeroing the block. So once a bounce dies out, `ALLOW_BOUNCE` is cleared for good, whatever the INI says.
- **Port contract:** both start at zero. `golden_pkt348_physics` covers it.

### A weapon's `FireSound` is not played by the logic

- **What happens:** firing a weapon does not reach `TheAudio`, so an audio spy sees nothing. `gen_pkt348_physics.cpp` counts fires through `WeaponTemplate::m_historicDamage` (`HistoricBonusCount` set far out of reach).
- **Related:** above frame 2^24, `frame + reloadTime` is computed in `float` and can round up, so a freshly loaded temporary weapon refuses to fire. The port refuses too (`create_and_fire_temp_weapon`); that harness keeps its frames below 2^24.

### Host `std::cos` in a harness differs between optimisation levels

- **What happens:** constant folding gives other bits than the run-time call, so `-O0` and `-O2` outputs differ although the module is fine.
- **Rule:** build harness inputs with `WWMath::Cosf` / `Sinf`.
### A rider without `StealthUpdate` leaves locals uninitialised

`StealthUpdate::update` and `markAsDetected` declare `stealthDelay` (and `orderIdlesToAttack`) without a value and assign them only if the stealth owner is the object itself or has a `StealthUpdate`. With `UseRiderStealth` and a plain first passenger the result is whatever was in the register. The port uses the container's own data; no vector covers it.

### Disguise change dereferences physics and needs transition frames

- `changeVisualDisguise` calls `getPhysics()->resetDynamicPhysics()` unchecked, and `disguiseAsObject` does not require `DisguisesAsTeam`, so a harness must never disguise an object without `PhysicsBehavior`.
- With `DisguiseTransitionTime = 0` the disguise template is recorded but never applied; with `DisguiseRevealTransitionTime = 0` a disguised unit never loses `DISGUISED`. The port keeps both.

### The black market is only checked now and then

`allowedToStealth` looks for a black market only when `m_nextBlackMarketCheckFrame < now`; every other frame passes without one. The frame is not saved, and it advances from its old value rather than from `now`, so a module first checked late draws once per frame until it catches up.

### Loading into a live update module loses its scheduler index

`UpdateModule::xfer` sets `m_indexInLogic = -1` on load, expecting `GameLogic` to rebuild the heap. A harness that round-trips a registered module must restore the index, or the next `setWakeFrame` or destroy release-crashes with "sleepy update module illegal index".

### Going under construction destroys mines

`Object::setStatus` with `OBJECT_STATUS_UNDER_CONSTRUCTION` also detonates mines it finds. The port does not do this, so vectors with mines must not toggle it.

### `StructureToppleUpdate` reads the client PRNG into the simulation

- **What happens:** the burst delay is `GameClientRandomValue`, and the burst makes logic-PRNG draws and OCLs. Anything client-side that draws from the same stream (for example the jitter of `AutoDepositUpdate`'s floating text) moves later bursts.
- **Port contract:** the Rust module draws through `rng_client_int`. `golden_pkt383_377_305_topple` probes the client seed after every vector.

### `AutoDepositUpdate` caches one upgrade template for the whole process

- **What happens:** `getUpgradedSupplyBoost` holds a function-local `static`, so every `UpgradedBoost` entry of every instance tests the upgrade named by the first lookup.
- **Port contract:** `SimWorld::auto_deposit_boost_upgrade` caches the first result. A harness cannot reset it, so the Rust test carries it from vector to vector.

### `StructureToppleUpdate` never plays `TopplingFX`

- **What happens:** the field is parsed and never used. The crushing damage line also swaps sine and cosine for its sideways offset, so it is not perpendicular to the fall.

### A missing blade bone sends the helicopter's own position through its transform

- **Where:** `HelicopterSlowDeathBehavior::update`, the blade fly-off.
- **What happens:** `bladePos` starts as the world position and is transformed by the drawable even when `getPristineBonePositions` found nothing, so the effects are made far from the helicopter.
- **Guard:** `golden_pkt334_267_382_346_misc` runs with and without the bone.

### `DumbProjectileBehavior` and `TensileFormationUpdate` dereference null

- **Where:** `projectileHandleCollision` with no detonation weapon (unless the other object is the intended victim); `TensileFormationUpdate::update` when `getClosestObject` finds nothing within the major radius.
- **What happens:** both crash. The port accepts the collision and skips the topple.
- **Guard:** `gen_pkt334_267_382_346_misc.cpp` avoids both inputs; keep formation members on the map.

### Object upgrades are queued without a money check

- **Where:** `ProductionUpdate::queueUpgrade` calls `canAffordUpgrade` for `UPGRADE_TYPE_PLAYER` only.
- **What happens:** `Money::withdraw` takes what there is, but a cancel refunds the full cost. An object upgrade also sets the player's in-production bit, which neither completion nor cancel clears.
- **Guard:** `golden_pkt354_production`.

### An upgrade entry saves exit door 0

- **Where:** `ProductionEntry::ProductionEntry` does not assign `m_exitDoor`; the zeroed pool block makes it `DOOR_1`.
- **Related:** `cancelUnitCreate(PRODUCTIONID_INVALID)` with an upgrade first in the queue reads the upgrade pointer as a thing template.
- **Port contract:** upgrade entries start at door 0, and the cancel by id 0 returns `FALSE`. `golden_pkt354_production` covers both.

### A quantity modifier can be zero or negative

- **Where:** `ProductionUpdate::update`.
- **What happens:** with `QuantityModifier = X 0` the entry is dropped at completion without a unit. A negative count keeps it at the head of the queue for good.
- **Guard:** `golden_pkt354_production`, variant 5.

### The last matching command button decides what can be built

- **Where:** `BuildAssistant::isPossibleToMakeUnit`.
- **What happens:** `canBuild` is asked about the last button whose template is equivalent to the request, not about the requested template.
- **Guard:** `golden_pkt354_production` (`U9` follows `UE` in the command set).

### `setDamageState(BODY_RUBBLE)` puts a structure on the pathfind map twice

- **Where:** `ActiveBody::setDamageState`.
- **What happens:** `setCorrectDamageState` removes and re-adds the structure, and is reached twice (from `internalChangeHealth` and directly). A harness that replays one remove and add gets different cells.
- **Guard:** `golden_s2_pathfind_map` (the rubble operation emits both pairs).

### A pathfind layer's margin is zero

- **Where:** `PathfindLayer::allocateCells`, `allocateCellsForWallLayer`.
- **What happens:** `PATHFIND_CELL_SIZE/100` is unsigned integer division, so the intended 0.1 margin is 0.
- **Guard:** `golden_s2_pathfind_map` (`lmeta`).

### `PKT-418`'s `frames[1]` is not the frame its answer was taken at

- **Where:** `gen_pkt418_zone_manager.cpp`: it prints `m_frame` after moving it on to `frame0 + 5`.
- **What happens:** a replay using `frames[1]` for `need_calc[1]` fits a wrong frame-0 rule. Record an input when it is used, not at print time.
- **Guard:** `golden_pkt418_zone_manager` derives the frame; `golden_s2_pathfind_map` marks zones dirty at frame 0.

## Shared world fixture (`oracle_wp51_world.h`)

These are headless-setup gaps, not reference-code quirks. Each one surfaced as a segfault or a silent wrong answer.

- **Layer heights.** The base `TerrainLogic::getLayerHeight` returns 0, and `Object::getHeightAboveTerrain` uses it. A harness with non-flat ground must override it as well as `getGroundHeight`.
- **Effects need filed objects.** `FXList` drops an effect whose object or position is shrouded, which includes an object not yet filed by `ThePartitionManager->update()` and any position off the map.

- **Neutral player without a default team.** `Player::init` leaves `m_defaultTeam` null, and `GarrisonContain::onObjectCreated` spawns its `InitialRoster` into `getControllingPlayer()->getDefaultTeam()`. `init_with_neutral_player()` now creates `TeamNeutral` and aborts if the player still has no default team.
- **Money without a player template.** `Player::init(nullptr)` never calls `Money::setPlayerIndex`, so a deposit records its income on player 0. `gen_pkt354_production.cpp` sets the index itself.
- **`InactiveBody` objects are effectively dead.** `Player::canBuildMoreOfType` and other counts skip them, so a limit never trips. Give the objects an `ActiveBody` when a vector should reach it.
- **Prerequisites.** `Prerequisites` name no templates until `TheThingFactory->postProcessLoad()` runs.
- **UI messages.** Damaging a structure reaches `Radar::tryUnderAttackEvent`, then `InGameUI::message`, which needs `TheGlobalLanguageData`. `NullInGameUI` overrides the message calls as no-ops.

- **Shroud edges.** An object whose looking changes a cell for the local player reaches `TheDisplay`, which is null. A harness that moves looking objects between teams must first reveal the map to those players, each while another player is local (`gen_pkt264_cave.cpp`).

After changing the fixture, rebuild every oracle that uses the changed function and `cmp` its output with the committed JSON.

## Registering a module changes what existing templates do

A `Behavior = X` line in a test template is inert until `X` is registered. Once a wave registers it, the object gets a real module that can claim `contain_slot` and similar slots ahead of a test's stand-in. `WP-5.3-A` broke `golden_wp52_special_power` this way, and a targeted test run missed it. Run `cargo test --workspace --no-fail-fast` before committing any wave that registers modules.

### The warehouse jostle is a whole-number draw

- **Where:** `SupplyWarehouseDockUpdate::action`, `newPos.x += GameLogicRandomValue(-range, range)` with a `Real` range of 4.
- **What happens:** `GameLogicRandomValue` is the integer draw, so the docker moves by a whole number in -4..4. A real draw would give a different position and a different stream.
- **Guard:** `golden_pkt320_381_378_363_docks` compares the docker position and the seed CRC after every action.

### Dock queries that look at the wrong member

- **Where:** `DockUpdate::getDockPosition` and `getExitPosition`.
- **What happens:** both test `m_enterPosition` against zero, not the position they return.
- **Guard:** `golden_pkt320_381_378_363_docks` writes bone positions with a zero enter position and non-zero dock and exit positions.

### A repair keeps the rate of whoever started it

- **Where:** `RepairDockUpdate::action`.
- **What happens:** the healing per frame is fixed while `m_lastRepair` is zero, which is only restored when a docker is found at full health. A docker that leaves early passes its rate to the next one. `TimeForFullHeal = 0` gives a NaN or infinite rate that is saved.
- **Guard:** `golden_pkt320_381_378_363_docks`, scripted vectors.

### `SupplyCenterDockUpdate` needs the floating text switched off

- **What happens:** `action` ends in `InGameUI::addFloatingText`, which needs fonts and a display and crashes headless.
- **How the oracle handles it:** `TheGameLogic->setDrawIconUI(FALSE)` in `gen_pkt320_381_378_363_docks.cpp`.

### A queue exit throws units it has already put on the ground

- **Where:** `QueueProductionExitUpdate::exitObjectViaDoor`.
- **What happens:** `creationInAir` stays set after the create point is dropped to the ground, so without `AllowAirborneCreation` a unit placed on the ground still gets the producer's velocity as a motive force and a pitch rate. A point below the ground also counts as "in the air".
- **Guard:** `golden_pkt315_379_357_367_exits` compares the unit's whole physics state after each exit.

### A stealthed supply center assumes the new unit can stealth

- **Where:** `SupplyCenterProductionExitUpdate::exitObjectViaDoor` with `GrantTemporaryStealth`.
- **What happens:** `newObj->getStealth()` is dereferenced without a null test. The constructor also leaves `m_rallyPoint` unset; it is zero only because pool memory is.
- **How the oracle handles it:** only units with a `StealthUpdate` leave a stealthed center. The port grants nothing to a unit without one.

### Observing orders and model bones without an AI or models

- **How the oracle handles it:** `gen_pkt315_379_357_367_exits.cpp` registers `AIUpdateInterface` subclasses that override `aiDoCommand` to record the order, which also avoids the AI refusing it (a disabled unit is not `isMobile`). Bones come from a `DrawModule` swapped into the drawable's module array, so `getPristineBonePositions` and `convertBonePosToWorldPos` run unmodified.
### Revealing the map for the local player needs a display

`revealMapForPlayerPermanently` calls `TheDisplay->setShroudLevel` for the local player, and there is none. Reveal first, then `setLocalPlayer`. Without the reveal, `FXList` drops effects at shrouded positions (`gen_pkt383_377_305_topple.cpp`).


### The Spectre orbit radius is never initialised
- **Where:** `SpectreGunshipDeploymentUpdateModuleData::m_gunshipOrbitRadius`, read by `initiateIntentToDoSpecialPower`.
- **What happens:** neither the constructor nor `buildFieldParse` sets it; it is zero only because pool memory is. The same code dereferences a null special power module, gunship template, target position or current locomotor without a test.
- **Related:** the module's `xfer` calls `UpdateModule::xfer`, skipping the `SpecialPowerUpdateModule` version byte, and does not save the target position.
- **Guard:** `golden_pkt336_370_306_304_leaves` places every gunship with a zero radius and compares the save bytes.

### The auto heal threshold for busy units is unreachable
- **Where:** `AutoFindHealingUpdate::update`.
- **What happens:** the `AlwaysHeal` test follows a `return`, so a busy unit never looks for a heal pad.
- **Guard:** `golden_pkt336_370_306_304_leaves` has variants with `AlwaysHeal` above the health of busy units.

### A horde member forgets what it does not save
- **Where:** `HordeUpdate::xfer`.
- **What happens:** `m_trueHordeMember` and `m_lastHordeRefreshFrame` are not saved. `joinOrLeaveHorde` has no caller.

### A feedback laser starts at its parent, not at `from`
- **Where:** `AssistedTargetingUpdate::makeFeedbackLaser`, `LaserUpdate::initLaser`.
- **What happens:** the laser object is put at `from`, but the client update takes its start from the parent's drawable (always the assistant). Only the object position is logic state.
- **Related:** `TransportContain::isPassengerAllowedToFire(getID())`, as `isAbleToAttack` asks it about the object's own hold, tests the holder itself, so only an infantry holder can attack through its passengers.
- **Guard:** `golden_pkt336_370_306_304_leaves` compares the laser object, its parent and its end.
### Historic damage lists are trimmed by every shot in the first minutes

- **Where:** `WeaponTemplate::trimOldHistoricDamage` (`RETAIL_COMPATIBLE_CRC=0` branch), `currentFrame - m_historicBonusTime`.
- **What happens:** the subtraction is unsigned. While the frame is below `HistoricBonusTime`, it wraps and every older entry is erased, so a harness that counts shots through `m_historicDamage` sees only the last one.
- **Guard:** `gen_pkt272_279_minefield.cpp` sets `HistoricBonusTime` to one frame and collects after every operation and every stepped frame.

### Device-library code can be called from an oracle

- **What is needed:** `build_oracle.py` has no include path for the device headers. Set `CPATH=vendor/GeneralsX/GeneralsMD/Code/GameEngineDevice/Include:vendor/GeneralsX/Core/GameEngineDevice/Include`; the libraries already link.
- **Use:** `gen_pkt272_279_minefield.cpp` runs `BaseHeightMapRenderObjClass::isCliffCell` over a `WorldHeightMap` built in zeroed memory. `TerrainLogic::getHighestLayerForDestination` is not virtual; a real bridge (`addBridgeToLogic` with an unknown template name) gives a second layer.

### Recording the calls reference code makes to a library function

- **What:** a line `// oracle-wrap: <archive under the build dir> <member> <mangled symbol>` in a driver makes `build_oracle.py` relink a copy of that member with the symbol hidden from other objects. The driver then defines the function itself; the reference one is `_oracle_real<symbol>`. The vendor archive is only read.
- **Limits:** calls from inside the same member still reach the reference function. The function must not be inline.
- **Use:** `gen_s7_locomotor_movement.cpp` tapes `Pathfinder::validMovementTerrain` and `PartitionManager::getGroundOrStructureHeight`.

### Locomotor movement quirks

- **A walker or climber with a positive `MinSpeed` crashes.** `moveTowardsPositionLegs` and `moveTowardsPositionClimb` call `locoUpdate_moveTowardsAngle`, which for a positive minimum speed moves towards a position again, until the stack overflows. The port recurses the same way.
- **`moveTowardsPositionTreads` can read an uninitialised `relAngle`:** with a turn pivot offset and a goal within 0.1 of the pivot. The port reads 0.
- **`Object::calculateHeightAboveTerrain` measures from the object's layer,** not the ground as `Thing`'s does. `golden_s7_locomotor_movement` found `PhysicsBehavior` treating an object on a raised layer as airborne.
- **Positioning an AI unit reads its height.** `setTriggerAreaFlagsForChangeInPosition` calls `Pathfinder::updatePos`, which asks `isDoingGroundMovement`, which calls `isAboveTerrain` first. The cached height survives a following `setLayer`. `set_object_layer` imitates this; `golden_pkt315_379_357_367_exits` depends on it.
- **`frame + 2.5f * 30` is a float sum,** so the donut timer rounds above frame 2^24.

### Minefield quirks

- `MinefieldBehavior::setScootParms` never assigns `m_scootVel.z`, so a second scoot starts with the fall speed of the first.
- `MinefieldBehavior` does not save its detonator list; after a load, a unit standing on a mine sets it off again. With all three immunity slots taken, a fourth mine clearer neither gets immunity nor sets the mine off.
- `GenerateMinefieldBehavior::xfer` calls `BehaviorModule::xfer`, not `UpdateModule::xfer`, so its wake frame is not saved. The mine count is saved as a byte but every ID is written, so a save with more than 255 upgradable mines cannot be read back.
- `placeMinesAroundRect` takes its corners from the object's transform and ignores the target set by `setMinefieldTarget`; circles and footprints use the target.
- `UpgradedTriggeredBy` is parsed and never read; `update()` always waits for `Upgrade_ChinaEMPMines`.
- A footprint with no room between mines (a box with a zero radius) never finishes placing them.
- **Guard:** `golden_pkt272_279_minefield`.
### A position target is never within ability range

- **Where:** `SpecialAbilityUpdate::isWithinStartAbilityRange` with `ApproachRequiresLOS` (the default).
- **What happens:** the line of sight search looks for the target object, which is null for a position, so the unit never arrives.
- **Guard:** `golden_pkt368_314_ability`, ability orders at a location.

### The Black Lotus cash hack ignores `EffectValue`

- **Where:** `SpecialAbilityUpdate::triggerAbilityEffect`; `PRESERVE_HARDCODED_BLACK_LOTUS_CASH_HACK` is 1 in `GameDefines.h`.
- **What happens:** it steals at most 1000 in every build configuration.
- **Guard:** `golden_pkt368_314_ability`, vectors with another `EffectValue`.

### The disable effect draws from the logic stream

- **Where:** `SPECIAL_HACKER_DISABLE_BUILDING` / `SPECIAL_BLACKLOTUS_DISABLE_VEHICLE_HACK` in `triggerAbilityEffect`.
- **What happens:** the particle offset is `makeRandomOffsetWithinFootprint` (logic PRNG), drawn only when the particle system is created. Under `RETAIL_COMPATIBLE_CRC` the headless `ParticleSystemManagerDummy` creates none, so a headless retail-compatible run draws less than a rendered one.
- **Guard:** `golden_pkt368_314_ability` compares the seed CRC after every frame.

### The hunt never checks for mines on a target

- **Where:** `CommandButtonHuntUpdate::scanClosestTarget`.
- **What happens:** the timed charge and TNT tests sit inside `if (isCaptureBuilding)`, so they are never true and a hunt does not skip mined targets.
- **Guard:** none needed; the branch is unreachable and the port omits it.

### `SpecialAbilityUpdate` saves less than its base classes

- **Where:** `SpecialAbilityUpdate::xfer` and `crc`.
- **What happens:** `xfer` calls `UpdateModule::xfer`, skipping the version byte of `SpecialPowerUpdateModule`; `crc` adds nothing, so its state is not in the logic CRC.
- **Guard:** `golden_pkt368_314_ability` compares the save bytes after every step.

### Headless traps met by `gen_pkt368_314_ability.cpp`

- A change of the local player's shroud calls `TheDisplay` (null): set `ShroudClearingRange = 0` or make nobody local.
- Crate collide modules run on contact in `ThePartitionManager->update()` and destroy their object.
- `TheParticleSystemManager->reset()` does not empty the list of the dummy manager; count from its size.
- `InGameUI::addFloatingText` needs fonts; override it (it is virtual).
### Orphaned spawns are never reclaimed

- **Where:** `SpawnBehavior::reclaimOrphanSpawn`.
- **What happens:** the loop `continue`s when `prevName.compare(*tempName)` is non-zero, that is when the names differ. `prevName` starts empty, so every name is skipped and `CanReclaimOrphans` does nothing. `InitialBurst` has a similar slip: it queues `runtimeProduced` (0 or 1) as the replacement frame instead of the staggered `birthFrame` it computes.
- **How the oracle handles it:** nothing to do; the port returns no orphan and queues the same values (`gen_pkt296_365_spawn_slaved.cpp`).

### A slave's random direction is a whole number of radians

- **Where:** `SlavedUpdate`, every `GameLogicRandomValue( 0, 2*PI )`.
- **What happens:** the integer overload is chosen, so the direction is one of 0..6. `doGuardLogic` wanders by `GuardMaxRange` (`GuardWanderRange` only switches it on), and `moveToNewRepairSpot` stores an absolute position in `m_guardPointOffset`, which the guard code later adds to the master's position. `m_repairRange` is not set by the data constructor.

### A model condition set in `onObjectCreated` is lost

- **Where:** `SlavedUpdate::onObjectCreated` (`MODELCONDITION_PACKING`).
- **What happens:** `Object::setModelConditionState` writes to the drawable, which `ThingFactory::newObject` creates only after the `Object` constructor has run `onObjectCreated`.

### Spawn and slave references that are not checked

- **Where:** `SlavedUpdate::update` (`masterAI->getPath()`), `SpawnBehavior::computeAggregateStates` (`getDrawable()`).
- **What happens:** a slave with a `ScoutRange` whose slaver has no AI crashes. With no spawn left, the aggregate health box offset becomes NaN (`0 * inf`).
- **How the oracle handles it:** scouting slaves are only enslaved to objects with an AI. `PartitionManager` shroud updates for the local player need a display, so the local player is set to an unused index before objects change teams.

### `setDisabledUntil` reports an edge without disabling

- **Where:** `Object::setDisabledUntil` (`edgeCase = !isDisabled()` taken before the change).
- **What happens:** every call on an object that is not disabled runs `onDisabledEdge(true)`, also when the end frame has already come, so the object stays enabled. Modules (and the energy total) are told it became disabled and are never told it ended.
- **What guards it:** `golden_s0_frame_driver` (disable for 0 frames with a `SpyVisionUpdate` listening).

### Driving the real `GameLogic::update`

- `oracle_wp51_world.h` is not enough on its own: also create `TheFramePacer`, `TheRecorder` (`init()`ed) and `TheCommandList`, or the frame crashes. Real `AIUpdateInterface` units path and drive in that world.
- Every `GameLogic::update` subsystem can be replaced by a subclass to observe its turn. Replace `TheWeaponStore` and `ThePartitionManager` before loading INI or spawning objects. `AIPlayer::update` is the only virtual hook inside `PlayerList::update`.
- `AIUpdateInterface`'s constructor asks for the next frame, so a unit does not update in the frame it is created in; `doPathfind` ends in `wakeUpNow`.

### Device terrain code links but needs a render object

- `libz_gameenginedevice.a` links into a headless harness (headers under both `Core/GameEngineDevice/Include` and `GeneralsMD/Code/GameEngineDevice/Include`; pass them with `--extra-flag=-I...`). `W3DTerrainLogic::getGroundHeight` runs without map data; `isCliffCell` dereferences the null `TheTerrainRenderObject`.
- `gen_s1_terrain.cpp` loads whole maps: real `W3DTerrainLogic` and `W3DTerrainVisual` objects, `TheFileSystem`, `TheLocalFileSystem`, an empty `TheTerrainTypes`, a non-null `TheMapCache`, and a zeroed render object whose virtual calls do nothing.
- Objects spawned after `ThePartitionManager->init()` are in no cell until `ThePartitionManager->update()`; range queries find nothing and the harness silently records no damage.
- `Pathfinder::classifyMap` keeps `CELL_OBSTACLE` cells, so plant another type to see whether it ran.
- A `BridgeInfo` needs `fromLeft`, `fromRight`, `toLeft` and `toRight`; with only `from` and `to` nothing is ever on the bridge.

### Terrain and map quirks

- `getHeightMapHeight` takes the fourth x difference of the normal from `d6-d0`, the same pair as the second.
- `loadMap` reads waypoint heights before the new height map is installed; `newMap` corrects them.
- The water area added to a version 1 trigger chunk reuses the highest trigger id, so a save with moving water on it cannot be loaded.
- `MapObject` angles go through the looping `normalizeAngle` of `GameCommon.cpp`, not `WWMath::Normalize_Angle`.
- **Guard:** `golden_s1_terrain`.

### The point defense velocity prediction does nothing

- **Where:** `PointDefenseLaserUpdate::scanClosestTarget`.
- **What happens:** it builds the predicted position, then measures the distance to the target itself again, so `PredictTargetVelocityFactor` has no effect. `fireWhenReady` also leaves `target` and `m_inRange` alone when it draws a delayed rescan, so it can still fire at the target it just gave up.
- **Guard:** `golden_pkt341_350_309_support` has layouts with a non-zero factor and targets that leave the firing range.

### A runway query for no aircraft names an empty space

- **Where:** `ParkingPlaceBehavior::getRunwayIndex`.
- **What happens:** unlike `getSpaceIndex`, it does not reject `INVALID_ID`, which matches the first empty space and returns that space's runway.
- **Guard:** `golden_pkt286_parking_place` queries with `INVALID_ID`.

### Observing FX lists and captures without a display

- **Where:** `FXList::doFXPos`, `PartitionCell::addLooker`.
- **What happens:** an FX list plays only where the observed player sees, so a recording nugget stays silent by default. When the observed player starts looking at a cell (a capture does this), `TheDisplay` is dereferenced and the headless oracle crashes.
- **Rule:** `revealMapForPlayerPermanently` for an unused player, then make it the local player.

### The AI draws after the other module constructors

- **Where:** `AIUpdateInterface::onObjectCreated`.
- **What happens:** the state machine, and its four idle draws, are made in `onObjectCreated`, after every constructor of the object. A `StealthDetectorUpdate` listed after the AI draws first.
- **Rule:** a Rust AI stand-in draws in `on_object_created`, not `on_construct`.

### A weapon set flag during creation builds the weapons

- **Where:** `BattlePlanUpdate::onObjectCreated`, `Object::setWeaponSetFlag`.
- **What happens:** the flag runs `updateWeaponSet`, so the weapons exist before `initObject` ends and the `setWeaponLock` that follows succeeds.
- **Guard:** `golden_pkt341_350_309_support` compares the veteran flag and the lock.

### An expired disable still pauses special powers

- **Where:** `Object::setDisabledUntil`.
- **What happens:** `pauseAllSpecialPowers(TRUE)` runs for every newly set type, even when the frame is not in the future and the object is not disabled. The port pauses on the disabled edge only, which differs for a zero duration or a second disable type.
- **Guard:** none; `gen_pkt341_350_309_support.cpp` keeps zero paralyze times away from objects with special powers.
### A stand-in AI must still behave like `AIUpdateInterface` towards the engine

- **Where:** `AIUpdateInterface`'s constructor and `processCollision`; used by `gen_joins_modules.cpp`.
- **What happens:** the constructor ends with `setWakeFrame(UPDATE_SLEEP_NONE)`, so the AI first runs a frame after the object appears. A stand-in that wakes at the creation frame sits at the sleepy heap's root and hides modules created during an update (see the rebalance quirk above). `processCollision` is not routed through `aiDoCommand`: overlapping units send themselves `aiMoveToPosition`.
- **How the oracle handles it:** the C++ stand-in overrides `processCollision`; the Rust stand-in calls `set_wake_frame` in `on_construct`.

### `getVelocityMagnitude` writes saved state

- **Where:** `PhysicsBehavior::getVelocityMagnitude` (mutable `m_velMag`), called by `StealthUpdate` for `MOVING`.
- **What happens:** the const getter fills a cache that `PhysicsBehavior::xfer` saves, so asking changes the save. A harness that writes `m_vel` directly must set `m_velMag = -1`, and so must the Rust test.
- **What happens:** `pauseAllSpecialPowers(TRUE)` runs for every newly set type except `HELD`, even when the frame is not in the future and the object is not disabled. Each cleared type resumes once.
- **Guard:** `golden_fixes_object_weapon` (zero and past end frames, several types at once). `gen_pkt341_350_309_support.cpp` still keeps zero paralyze times away from objects with special powers.


### The base `TerrainLogic::getLayerHeight` is not the ground height

It returns 0 and zeroes the normal, whatever `getGroundHeight` says. The shipped terrain answers the ground height on the ground layer. `oracle_wp51_world.h` now forwards it; a harness with its own terrain base must do the same, or heights on sloped ground are recorded against 0. When this was fixed, every harness on the shared world regenerated byte-identical vectors (`gen_pkt272_279_minefield.cpp` has its own override and was not rebuilt).

### `setDisabled` stores `FOREVER`, not the largest value

- **Where:** `Object::setDisabled`.
- **What happens:** it passes `FOREVER` (`0x3fffffff`), so a later `setDisabledUntil(type, FOREVER)` changes nothing.
- **Guard:** `golden_fixes_object_weapon` compares the stored end frames.

### `DelayBetweenShots = Min:x` needs a second label

`parseShotDelay` reads the next token unconditionally, so a lone `Min:x` throws. A second label other than `Max` leaves the maximum equal to the minimum.

## Harness traps found by the second joined-module oracle (`gen_joins2_modules.cpp`)

- **Unknown INI fields pass silently.** The release build ignores a misspelt field in an object
  block (`KillWhenStartToppled` for `KillWhenStartToppling`), so the oracle runs with the default.
  The Rust parser rejects it; keep a Rust suite reading the same fixture text.
- **`Weapon`'s historic damage list is not a log of shots.** Each shot first trims it with
  `m_historicDamageLimit` against the current frame, so only the last shot survives. Set the limit
  to 1 and empty the list after every frame.
- **The base `TerrainLogic` blocks lines of sight.** `SpecialAbilityUpdate` then walks toward a
  target already in range; override `isClearLineOfSight`.
- **`HelicopterSlowDeathBehavior` without `FinalRubbleObject` throws** at the final blow-up.
- **Loading into a live module** needs the lists it requires empty to be emptied first
  (`ProductionUpdate`'s queue, `SpawnBehavior::m_spawnIDs`,
  `SpecialAbilityUpdate::m_specialObjectIDList`). Keep each update's heap index across the load.
- **A load is not a round trip.** `ParkingPlaceBehavior::xfer` builds its spaces and runways while
  loading, so a module saved before they exist saves more afterwards. Compare with what the
  reference saves after the load, not with the bytes loaded.

## Found by the AI orders oracle (`gen_s8_ai_orders.cpp`)

### `AIUpdateInterface::loadPostProcess` passes an unset `z`

- **Where:** the moving branch of `AIUpdateInterface::loadPostProcess`.
- **What happens:** it sets `goalPos.x` and `goalPos.y` from the goal cell and passes the point to
  `updateGoal` with `z` never written. A tape that records it differs between `-O0` and `-O2`.
- **Guard:** the harness records that `z` as zero; `golden_s8_ai_orders` expects zero.

### The AI's CRC leaves out its sub-objects

- **What happens:** `AIUpdateInterface::crc` runs its `xfer`, but the state machine, path,
  locomotor set and turrets go through `xferSnapshot`, which in CRC mode calls their empty `crc`.
- **Guard:** `golden_s8_ai_orders` compares the CRC of every unit after every step.

### Wrapped `Pathfinder::updatePos` also fires on every move

- `Object::reactToTransformChange` calls it for any object with an AI, so a tape of one caller has
  to gate the recording.

## Players and teams (`gen_players_teams.cpp`)

- **The reference library writes the retail save format.** `RETAIL_COMPATIBLE_XFER_SAVE` is 1,
  so `Money::xfer` is version 1, while the port without `retail-xfer-save` writes version 2.
  Guard: `golden_players_teams` removes the extra fields only without that feature, and also
  passes with it.
- **`BitFlags::xfer` in CRC mode hashes the whole `std::bitset`** (`sizeof(*this)`, 64-bit
  words), not 32 bits. `zh_common`'s `BitFlags::xfer_named` does the same. Guard:
  `golden_players_teams` hashes battle plan masks through it.
- **`AIPlayer`'s constructor changes its player** (`setCanBuildUnits(false)`;
  `AISkirmishPlayer` sets it back).
- **`oracle_wp51::World` leaves state behind** on players (relations, which `init` never
  clears) and in the team id counters. Replace the maps and call `TheTeamFactory->reset()`
  before comparing with a fresh game.
- **A `MemoryPoolObject` that is also a `Snapshot` needs `static_cast`**, not
  `reinterpret_cast`: the second base is at an offset.
- **Relation maps are `std::unordered_map`**: their save order follows libc++ bucketing,
  which survives `clear()`.
- **Map waypoints need `W3DTerrainLogic::loadMap`**: the base loader alone sees no map objects.

## Game start, recorded from the running engine (`gen_game_start.py`)

- **No headless harness is needed for a game start.** The stock binary plays a replay under
  `lldb`; `process load` of a dylib built with the engine's flags runs a constructor inside
  the stopped process, with engine symbols resolving against the executable.
- **`tryStartNewGame` runs twice** for one game: the first call only asks to be run again.
- **`AIPlayer::newMap` is part of the start** (`ThePlayerList->newMap`): it destroys the
  computer player's command center and what stands under it (they stay in the object list
  with the destroyed bit until the first frame ends) and builds a new one.
- **Skirmish scripts are loose files** (`Data/Scripts/*.scb` in the game directory), not
  archive members; without them the skirmish players get no teams.
- **A script with an evaluation delay draws from the logic stream** in
  `ScriptEngine::newMap`, before any map object is made.
- **Any game can be started this way**: swapping a replay's options string (another map,
  seed or slot list) and running it from a scratch `HOME` records a start that no replay
  on disk plays.
- **`populateRandomStartPosition` keeps its old placement loop under `#if 0`.** A reading
  with the preprocessor lines filtered out runs both.
- **A looping port hangs the test binary, not only cargo.** A mutation script that times
  out must kill the whole process group, or the binary outlives it.

## The game CRC, recorded from the running engine (`gen_game_crc.py`)

### The reference build's `getCRC` is the "deep" form

The local engine is built with `DEEP_CRC_TO_MEMORY=1`, so `GameLogic::getCRC` always
goes through `XferDeepCRC`, still in `XFER_CRC` mode. Its `xferAsciiString` puts a
16-bit length before every string (the section markers and the weapon names), which
plain `XferCRC`, and so a retail build, does not. The two totals never agree. The
recorder keeps both, and fails unless its deep total equals what the engine's own
`getCRC` returns for the same state; `CrcStrings` in `gamelogic/game_crc.rs` is the
port's choice between them.

### `Object::crc` hashes no behavior module

A module's state, an update's next call frame included, is in no section of the CRC.
