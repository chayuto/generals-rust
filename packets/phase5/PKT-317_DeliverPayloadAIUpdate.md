# Translation Packet `PKT-317`: `DeliverPayloadAIUpdate`

## 1. Compartmentalization & Routing Metadata
- **Packet ID:** `PKT-317`
- **Work Package:** `WP-5.4` (Phase 5)
- **Complexity & Assigned Tier:** Class `C3` -> `tier:2-engineer`
- **Environment Access:** `env:ephemeral-web`
- **FFI Seam Pattern:** Pattern 3: RustBehaviorModuleAdapter
- **Allowed Rust Output File:** `crates/zh_logic/src/modules/update/deliver_payload_ai_update.rs` *(Plus removing `#[ignore]` in the corresponding `crates/zh_logic/tests/golden_*.rs` test file; do not modify other files)*
- **Mandatory V&V Gates:** `V1, V2-Golden, V2-FFI, V3, V4`
- **Local / Ephemeral-Web Verification Commands:**
  ```bash
  python3 scripts/lint_determinism.py && cargo test --workspace
  ```

## 2. AST/Source-Extracted Determinism Invariants
- **Direct Engine `#include` Dependencies (24):**
  - `Common/Player.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/Common/Player.h`
  - `Common/RandomValue.h` -> `vendor/GeneralsX/Core/GameEngine/Include/Common/RandomValue.h`
  - `Common/StateMachine.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/Common/StateMachine.h`
  - `Common/ThingFactory.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/Common/ThingFactory.h`
  - `Common/ThingTemplate.h` -> `vendor/GeneralsX/Core/GameEngine/Include/Common/ThingTemplate.h`
  - `Common/Xfer.h` -> `vendor/GeneralsX/Core/GameEngine/Include/Common/Xfer.h`
  - `GameClient/Drawable.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameClient/Drawable.h`
  - `GameClient/FXList.h` -> `vendor/GeneralsX/Core/GameEngine/Include/GameClient/FXList.h`
  - `GameClient/InGameUI.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameClient/InGameUI.h`
  - `GameClient/RadiusDecal.h` -> `vendor/GeneralsX/Core/GameEngine/Include/GameClient/RadiusDecal.h`
  - `GameLogic/Locomotor.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Locomotor.h`
  - `GameLogic/Module/AIUpdate.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Module/AIUpdate.h`
  - `GameLogic/Module/BodyModule.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Module/BodyModule.h`
  - `GameLogic/Module/ContainModule.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Module/ContainModule.h`
  - `GameLogic/Module/DeliverPayloadAIUpdate.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Module/DeliverPayloadAIUpdate.h`
  - `GameLogic/Module/GenerateMinefieldBehavior.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Module/GenerateMinefieldBehavior.h`
  - `GameLogic/Module/ParachuteContain.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Module/ParachuteContain.h`
  - `GameLogic/Module/PhysicsUpdate.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Module/PhysicsUpdate.h`
  - `GameLogic/Module/SmartBombTargetHomingUpdate.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Module/SmartBombTargetHomingUpdate.h`
  - `GameLogic/Object.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Object.h`
  - `GameLogic/PartitionManager.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/PartitionManager.h`
  - `GameLogic/Weapon.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Weapon.h`
  - `GameLogic/WeaponSet.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/WeaponSet.h`
  - `PreRTS.h`
- **INI `FieldParse` Table Entries (33):**
  - `"DoorDelay" => INI::parseDurationUnsignedInt`
  - `"PutInContainer" => INI::parseAsciiString`
  - `"DeliveryDistance" => INI::parseReal`
  - `"MaxAttempts" => INI::parseInt`
  - `"DropDelay" => INI::parseDurationUnsignedInt`
  - `"DropOffset" => INI::parseCoord3D`
  - `"DropVariance" => INI::parseCoord3D`
  - `"DeliveryDecal" => RadiusDecalTemplate::parseRadiusDecalTemplate`
  - `"DeliveryDecalRadius" => INI::parseReal`
  - `"DeliveryDistance" => INI::parseReal`
  - `"PreOpenDistance" => INI::parseReal`
  - `"MaxAttempts" => INI::parseInt`
  - `"DropDelay" => INI::parseDurationUnsignedInt`
  - `"DropOffset" => INI::parseCoord3D`
  - `"DropVariance" => INI::parseCoord3D`
  - `"InheritTransportVelocity" => INI::parseBool`
  - `"ExitPitchRate" => INI::parseAngularVelocityReal`
  - `"ParachuteDirectly" => INI::parseBool`
  - `"VisibleItemsDroppedPerInterval" => INI::parseInt`
  - `"VisibleDropBoneBaseName" => INI::parseAsciiString`
  - `"VisibleSubObjectBaseName" => INI::parseAsciiString`
  - `"VisibleNumBones" => INI::parseInt`
  - `"VisiblePayloadTemplateName" => INI::parseAsciiString`
  - `"VisiblePayloadWeaponTemplate" => INI::parseWeaponTemplate`
  - `"SelfDestructObject" => INI::parseBool`
  - `"FireWeapon" => INI::parseBool`
  - `"DiveStartDistance" => INI::parseReal`
  - `"DiveEndDistance" => INI::parseReal`
  - `"StrafingWeaponSlot" => INI::parseLookupList`
  - `"StrafeWeaponFX" => INI::parseFXList`
  - `"StrafeLength" => INI::parseReal`
  - `"DeliveryDecal" => RadiusDecalTemplate::parseRadiusDecalTemplate`
  - `"DeliveryDecalRadius" => INI::parseReal`
- **`Snapshot::crc` / `Snapshot::xfer` Serialization Sequence (43 calls — preserve order identically):**
  1. `xferVersion( &v, cv )`
  2. `xferVersion( &v, cv )`
  3. `xferVersion( &v, cv )`
  4. `xferVersion( &version, currentVersion )`
  5. `xferCoord3D(&m_targetPos)`
  6. `xferCoord3D(&m_moveToPos)`
  7. `xferInt(&m_visibleItemsDelivered)`
  8. `xferUser(&m_diveState, sizeof(m_diveState))`
  9. `xferAsciiString(&data.m_visibleDropBoneName)`
  10. `xferAsciiString(&data.m_visibleSubObjectName)`
  11. `xferAsciiString(&data.m_visiblePayloadTemplateName)`
  12. `xferReal(&data.m_distToTarget)`
  13. `xferReal(&data.m_preOpenDistance)`
  14. `xferInt(&data.m_maxAttempts)`
  15. `xferCoord3D(&data.m_dropOffset)`
  16. `xferCoord3D(&data.m_dropVariance)`
  17. `xferUnsignedInt(&data.m_dropDelay)`
  18. `xferBool(&data.m_fireWeapon)`
  19. `xferBool(&data.m_selfDestructObject)`
  20. `xferInt(&data.m_visibleNumBones)`
  21. `xferReal(&data.m_diveStartDistance)`
  22. `xferReal(&data.m_diveEndDistance)`
  23. `xferUser(&data.m_strafingWeaponSlot, sizeof(data.m_strafingWeaponSlot))`
  24. `xferInt(&data.m_visibleItemsDroppedPerInterval)`
  25. `xferBool(&data.m_inheritTransportVelocity)`
  26. `xferBool(&data.m_isParachuteDirectly)`
  27. `xferReal(&data.m_exitPitchRate)`
  28. `xferReal(&data.m_strafeLength)`
  29. `xferAsciiString(&weaponTemplateName)`
  30. `xferReal(&data.m_deliveryDecalRadius)`
  31. `xferBool(&hasStateMachine)`
  32. `xferSnapshot(m_deliverPayloadStateMachine)`
  33. `xferBool(&m_freeToExit)`
  34. `xferBool(&m_acceptingCommands)`
  35. `xferReal(&m_previousDistanceSqr)`
  36. `xferVersion( &v, cv )`
  37. `xferVersion( &version, currentVersion )`
  38. `xferUnsignedInt(&m_dropDelayLeft)`
  39. `xferBool(&m_didOpen)`
  40. `xferVersion( &version, currentVersion )`
  41. `xferInt(&m_numberEntriesToState)`
  42. `xferVersion( &version, currentVersion )`
  43. `xferUnsignedInt(&m_reEntryFrame)`
- **PRNG Calls (3 — preserve call order & `lo >= hi` no-advance guard):**
  - `GameLogicRandomValueReal(-ai->getDropVariance().x, ai->getDropVariance().x)`
  - `GameLogicRandomValueReal(-ai->getDropVariance().y, ai->getDropVariance().y)`
  - `GameLogicRandomValueReal(-ai->getDropVariance().z, ai->getDropVariance().z)`
- **Compile-Time `RETAIL_COMPATIBLE_*` Guards (translate to `#[cfg(feature = "retail-crc")]`):**
  - `#if RETAIL_COMPATIBLE_CRC`

## 2.5 Existing Rust Symbol Index (Use These Exact Paths)
- `zh_logic::modules::update::ai_update`: `FAST_AS_POSSIBLE`, `MAX_WAYPOINTS`, `MAX_TURRETS`, `GUARDTARGET_LOCATION`, `GUARDTARGET_OBJECT`, `GUARDTARGET_AREA`, `GUARDTARGET_NONE`, `LocoGoalType`, `AiUpdateModuleData`, `AiCommandType`, `AiCommandParms`, `AiCall`, `AiCallEntry`, `AiCollisionEntry`, ... (+4)
- `zh_logic::modules::update::ai_update::turrets`: `Turrets`
- `zh_logic::modules::update::assisted_targeting_update`: `AssistedTargetingUpdateModuleData`, `AssistedTargetingUpdate`
- `zh_logic::modules::update::auto_deposit_update`: `AutoDepositUpdateModuleData`, `AutoDepositUpdate`
- `zh_logic::modules::update::auto_find_healing_update`: `AutoFindHealingUpdateModuleData`, `AutoFindHealingUpdate`
- `zh_logic::modules::update::base_renerate_update`: `BaseRegenerateUpdateModuleData`, `BaseRegenerateUpdate`
- `zh_logic::modules::update::battle_plan_update`: `BattlePlanStatus`, `TransitionStatus`, `BattlePlanBonuses`, `PlayerBattlePlans`, `BattlePlanUpdateModuleData`, `BattlePlanUpdate`
- `zh_logic::modules::update::bone_fx_update`: `BONE_FX_MAX_BONES`, `BoneEffect`, `BoneFxTable`, `BoneFXUpdate`
- `zh_logic::modules::update::chinook_ai_update`: `RappelSpeed`, `TAKING_OFF_STATUS`, `FLYING`, `DOING_COMBAT_DROP`, `LANDING_STATUS`, `LANDED`, `TAKING_OFF`, `LANDING`, `MOVE_TO_AND_LAND`, `MOVE_TO_AND_EVAC`, `LAND_AND_EVAC`, `EVAC_AND_TAKEOFF`, `MOVE_TO_AND_EVAC_AND_EXIT`, `LAND_AND_EVAC_AND_EXIT`, ... (+9)
- `zh_logic::modules::update::command_button_hunt_update`: `CommandButtonHuntUpdateModuleData`, `CommandButtonHuntUpdate`
- `zh_logic::modules::update::default_production_exit_update`: `Producer`, `DefaultProductionExitUpdateModuleData`, `DefaultProductionExitUpdate`
- `zh_logic::modules::update::deletion_update`: `DeletionUpdateModuleData`, `DeletionUpdate`
- `zh_logic::modules::update::dock_update`: `DockUpdateModuleData`, `FACET_MASK`, `DockUpdateState`
- `zh_logic::modules::update::dozer_ai_update`: `DOZER_NUM_TASKS`, `DOZER_NUM_DOCK_POINTS`, `DOZER_TASK_INVALID`, `DOZER_TASK_BUILD`, `DOZER_TASK_REPAIR`, `DOZER_TASK_FORTIFY`, `DozerTaskInfo`, `DozerDockPoint`, `DozerIdleState`, `DozerActionMachine`, `DozerBrain`, `DozerAi`
- `zh_logic::modules::update::dynamic_geometry_info_update`: `DIRECTION_FORWARD`, `DynamicGeometryInfoUpdateModuleData`, `DynamicGeometryInfoUpdate`
- `zh_logic::modules::update::dynamic_shroud_clearing_range_update`: `DynamicShroudClearingRangeUpdateModuleData`, `DscruState`, `DynamicShroudClearingRangeUpdate`
- `zh_logic::modules::update::emp_update`: `EMPUpdate`, `LeafletDropBehavior`
- `zh_logic::modules::update::fire_spread_update`: `FireSpreadUpdateModuleData`, `FireSpreadUpdate`
- `zh_logic::modules::update::fire_weapon_update`: `FireWeaponUpdateModuleData`, `FireWeaponUpdate`
- `zh_logic::modules::update::firestorm_dynamic_geometry_info_update`: `MAX_FIRESTORM_SYSTEMS`, `FirestormSystems`
- `zh_logic::modules::update::flammable_update`: `FlammableUpdateModuleData`, `FlammableUpdate`
- `zh_logic::modules::update::float_update`: `FloatUpdateModuleData`, `FloatUpdate`
- `zh_logic::modules::update::hack_internet_ai_update`: `HackInternetAi`
- `zh_logic::modules::update::height_die_update`: `HeightDieUpdateModuleData`, `HeightDieUpdate`
- `zh_logic::modules::update::helicopter_slow_death_update`: `HelicopterSlowDeathBehaviorModuleData`, `HelicopterSlowDeathBehavior`
- `zh_logic::modules::update::horde_update`: `HordeActionType`, `TerrainDecalType`, `HordeUpdateModuleData`, `HordeUpdate`
- `zh_logic::modules::update::jet_ai_update`: `TAXI_FROM_HANGAR`, `TAKING_OFF_AWAIT_CLEARANCE`, `TAXI_TO_TAKEOFF`, `PAUSE_BEFORE_TAKEOFF`, `TAKING_OFF`, `LANDING_AWAIT_CLEARANCE`, `LANDING`, `TAXI_FROM_LANDING`, `ORIENT_FOR_PARKING_PLACE`, `RELOAD_AMMO`, `RETURNING_FOR_LANDING`, `RETURN_TO_DEAD_AIRFIELD`, `CIRCLING_DEAD_AIRFIELD`, `STATE_COUNT`, ... (+11)
- `zh_logic::modules::update::lifetime_update`: `LifetimeUpdateModuleData`, `LifetimeUpdate`
- `zh_logic::modules::update::missile_ai_update`: `PRELAUNCH`, `LAUNCH`, `IGNITION`, `ATTACK_NOTURN`, `ATTACK`, `DEAD`, `KILL`, `KILL_SELF`, `MissileAi`
- `zh_logic::modules::update::missile_launcher_building_update`: `DoorState`, `MissileLauncherBuildingUpdateModuleData`, `MissileLauncherBuildingUpdate`
- `zh_logic::modules::update::neutron_missile_slow_death_update`: `MAX_NEUTRON_BLASTS`, `BlastInfo`, `NeutronBlasts`, `NeutronMissileSlowDeathBehavior`
- `zh_logic::modules::update::neutron_missile_update`: `PRELAUNCH`, `LAUNCH`, `ATTACK`, `DEAD`, `NeutronMissileUpdate`, `NEUTRON_MISSILE_FACETS`
- `zh_logic::modules::update::ocl_update`: `FactionOclInfo`, `OclUpdateModuleData`, `OclUpdate`
- `zh_logic::modules::update::physics_update`: `STICK_TO_GROUND`, `ALLOW_BOUNCE`, `APPLY_FRICTION2D_WHEN_AIRBORNE`, `UPDATE_EVER_RUN`, `WAS_AIRBORNE_LAST_FRAME`, `ALLOW_COLLIDE_FORCE`, `ALLOW_TO_FALL`, `HAS_PITCHROLLYAW`, `IMMUNE_TO_FALLING_DAMAGE`, `IS_IN_FREEFALL`, `IS_IN_UPDATE`, `IS_STUNNED`, `TURN_NEGATIVE`, `TURN_NONE`, ... (+4)
- `zh_logic::modules::update::point_defense_laser_update`: `PointDefenseLaserUpdateModuleData`, `PointDefenseLaserUpdate`
- `zh_logic::modules::update::power_plant_update`: `PowerPlantUpdateModuleData`, `PowerPlantUpdate`
- `zh_logic::modules::update::production_update`: `PRODUCTION_INVALID`, `PRODUCTION_UNIT`, `PRODUCTION_UPGRADE`, `PRODUCTION_ID_INVALID`, `QuantityModifier`, `ProductionUpdateModuleData`, `FACET_MASK`, `ProductionEntry`, `DoorInfo`, `ProductionUpdate`
- `zh_logic::modules::update::projectile_stream_update`: `MAX_PROJECTILE_STREAM`, `ProjectileStreamUpdateModuleData`, `ProjectileStreamUpdate`
- `zh_logic::modules::update::prone_update`: `ProneUpdateModuleData`, `ProneUpdate`
- `zh_logic::modules::update::queue_production_exit_update`: `QueueProductionExitUpdateModuleData`, `QueueProductionExitUpdate`
- `zh_logic::modules::update::radar_update`: `RadarUpdateModuleData`, `RadarUpdate`
- `zh_logic::modules::update::radius_decal_update`: `RadiusDecalUpdateModuleData`, `RadiusDecalUpdate`
- `zh_logic::modules::update::railroad_guide_ai_update`: `INVALID_WAYPOINT_ID`, `APPLY_BRAKES`, `WAIT_AT_STATION`, `ACCELERATE`, `COAST`, `DO_NOTHING`, `PullInfo`, `TrackPoint`, `TrainTrack`, `RailroadState`, `RailroadBehavior`
- `zh_logic::modules::update::railroad_train`: `ConductorEvent`
- `zh_logic::modules::update::repair_dock_update`: `RepairDockUpdateModuleData`, `RepairDockUpdate`
- `zh_logic::modules::update::slaved_update`: `REPAIRSTATE_NONE`, `REPAIRSTATE_UNPACKING`, `REPAIRSTATE_PACKING`, `REPAIRSTATE_READY`, `REPAIRSTATE_EXTENDING`, `REPAIRSTATE_RETRACTING`, `REPAIRSTATE_WELDING`, `SlavedUpdateModuleData`, `SlavedUpdate`
- `zh_logic::modules::update::smart_bomb_target_homing_update`: `SmartBombTargetHomingUpdateModuleData`, `SmartBombTargetHomingUpdate`
- `zh_logic::modules::update::spawn_point_production_exit_update`: `MAX_SPAWN_POINTS`, `SpawnPointProductionExitUpdateModuleData`, `SpawnPointProductionExitUpdate`
- `zh_logic::modules::update::special_ability_update`: `SPECIAL_ABILITY_HUGE_DISTANCE`, `STATE_NONE`, `STATE_PACKING`, `STATE_UNPACKING`, `STATE_PACKED`, `STATE_UNPACKED`, `AbilityFeedback`, `SpecialAbilityUpdateModuleData`, `SpecialAbilityUpdate`
- `zh_logic::modules::update::spectre_gunship_deployment_update`: `COMMAND_FIRED_BY_SCRIPT`, `GunshipCreateLocType`, `SpectreGunshipDeploymentUpdateModuleData`, `SpectreGunshipDeploymentUpdate`
- `zh_logic::modules::update::spy_vision_update`: `SpyVisionUpdateModuleData`, `SpyVisionUpdate`, `fn`
- `zh_logic::modules::update::stealth_detector_update`: `StealthDetectorUpdateModuleData`, `StealthDetectorUpdate`
- `zh_logic::modules::update::stealth_update`: `STEALTH_NOT_WHILE_ATTACKING`, `STEALTH_NOT_WHILE_MOVING`, `STEALTH_NOT_WHILE_USING_ABILITY`, `STEALTH_NOT_WHILE_FIRING_PRIMARY`, `STEALTH_NOT_WHILE_FIRING_SECONDARY`, `STEALTH_NOT_WHILE_FIRING_TERTIARY`, `STEALTH_ONLY_WITH_BLACK_MARKET`, `STEALTH_NOT_WHILE_TAKING_DAMAGE`, `STEALTH_NOT_WHILE_RIDERS_ATTACKING`, `STEALTH_NOT_WHILE_FIRING_WEAPON`, `STEALTH_LEVEL_NAMES`, `StealthUpdateModuleData`, `StealthUpdate`
- `zh_logic::modules::update::structure_collapse_update`: `STRUCTURE_COLLAPSE_PHASE_NAMES`, `SCPHASE_INITIAL`, `SCPHASE_DELAY`, `SCPHASE_BURST`, `SCPHASE_FINAL`, `COLLAPSESTATE_STANDING`, `COLLAPSESTATE_WAITINGFORCOLLAPSESTART`, `COLLAPSESTATE_COLLAPSING`, `COLLAPSESTATE_DONE`, `CollapseEffects`, `StructureCollapseUpdate`
- `zh_logic::modules::update::structure_topple_update`: `STPHASE_INITIAL`, `STPHASE_DELAY`, `STPHASE_FINAL`, `ST_PHASE_COUNT`, `TOPPLESTATE_STANDING`, `TOPPLESTATE_WAITINGFORTOPPLESTART`, `TOPPLESTATE_TOPPLING`, `TOPPLESTATE_WAITINGFORDONE`, `TOPPLESTATE_DONE`, `StructureToppleUpdateModuleData`, `StructureToppleUpdate`

---

## Compact Worker Cheat Sheet (Embedded in All Translation Packets)

### 1. Primitive Type Mapping
| C++ Type | Rust Type | Size | Notes |
|---|---|---:|---|
| `Int` | `i32` | 4 | Two's-complement 32-bit signed |
| `UnsignedInt` | `u32` | 4 | 32-bit unsigned |
| `Short` | `i16` | 2 | 16-bit signed |
| `UnsignedShort` | `u16` | 2 | 16-bit unsigned |
| `Byte` / `char` | `i8` | 1 | Signed 8-bit (`char` is signed on x86/macOS) |
| `UnsignedByte` | `u8` | 1 | Unsigned 8-bit |
| `Bool` | `u8` (`Bool`) | 1 | `FALSE = 0`, `TRUE = 1` (1 byte in `Xfer`!) |
| `Real` | `f32` | 4 | IEEE-754 binary32, round-to-nearest-even, no FMA |
| `ObjectID` / `TeamID` / `DrawableID` | `ObjectId(pub i32)` etc. | 4 | `INVALID_ID = 0` |
| `NameKeyType` | `NameKeyType(pub i32)` | 4 | `NAMEKEY_INVALID = 0` |
| `UpdateSleepTime` | `UpdateSleepTime(pub u32)` | 4 | `NONE = 1`, `FOREVER = 0x3fff_ffff` |

### 2. Ten Non-Negotiable Determinism Rules
1. **Wrapping Integer Arithmetic:** Never use bare `+`, `-`, `*`, `+=`, `-=`, `*=` on `i32`/`u32` where C++ can overflow or wrap. Use `.wrapping_add()`, `.wrapping_sub()`, `.wrapping_mul()`, `.wrapping_neg()`.
2. **Unfused IEEE-754 `f32` Arithmetic:** Never call `f32::mul_add` (FMA). Keep exact C++ parenthesization and left-to-right operator grouping: `(a * b) * c + d` must not be rewritten as `a * (b * c) + d`.
3. **Deterministic Transcendentals via `GameMath`:** Never call standard `f32::sin`, `cos`, `tan`, `asin`, `acos`, `atan2`, `sqrt`, `floor`, `ceil`, `powf`, `exp`, or `ln`. Always call `zh_common::gamemath::{gm_sinf, gm_cosf, gm_tanf, gm_asinf, gm_acosf, gm_atan2f, gm_sqrtf, gm_floorf, gm_ceilf, gm_powf, gm_expf, gm_logf}`.
4. **Mixed `Int * Real` Promotion & Float-to-Int Truncation:**
   - In C++, `Int a; Real s; a *= s;` evaluates `a = static_cast<Int>(static_cast<Real>(a) * s)`.
   - In Rust, always write: `a = ((a as f32) * s) as i32;` (or `zh_common::math::cpp_mul_i32_f32(a, s)`).
   - For `REAL_TO_INT_FLOOR(x)` and `REAL_TO_INT_CEIL(x)`, call `zh_common::math::{real_to_int_floor, real_to_int_ceil}` (which route to `gm_floorf(x) as i32` / `gm_ceilf(x) as i32` in default deterministic mode, and `fast_float_floor`/`ceil` under `#[cfg(feature = "retail-crc")]`).
5. **No `HashMap` or `HashSet`:** Never import `std::collections::{HashMap, HashSet}`. Always use `std::collections::{BTreeMap, BTreeSet}` keyed by a deterministic integer ID (`ObjectId`, `NameKeyType`, `TeamId`, `u32`), never by raw pointer address.
6. **No `BinaryHeap` for Sleepy Updates:** Use `zh_logic::SleepyUpdateHeap` (strict `>` comparator, left-child tie-breaking, in-place root sifting, reverse-heap-index removal).
7. **Evaluation Order of Side-Effecting Arguments:** When a C++ function call has 2+ arguments that call `GameLogicRandomValue*` or mutate state, evaluate them into explicit `let arg0 = ...; let arg1 = ...;` bindings in left-to-right order before the call.
8. **Exact PRNG Call Parity:** `GameLogicRandomValue(lo, hi)` and `GameLogicRandomValueReal(lo, hi)` return `hi` **without advancing the seed** when `lo >= hi` (under default `RETAIL_COMPATIBLE_CRC == 0`). Never reorder, hoist, or short-circuit a branch that calls `GameLogicRandomValue*`.
9. **Exact `Xfer` & `XferCRC` Field Order and Widths:**
   - Serialize fields in the **exact** C++ `crc(Xfer*)` and `xfer(Xfer*)` order.
   - Never serialize `usize` or `isize`; cast lengths to `u16`, `u32`, or `i32` matching the C++ local variable type (`UnsignedShort`, `UnsignedInt`, `Int`).
   - Remember `Bool` is `1 byte` (`u8`), and enum values serialized via `xferUser(&e, sizeof(Enum))` are `4 bytes` (`i32`).
10. **Preserve `#if !RETAIL_COMPATIBLE_CRC` Guards:** Translate `#if RETAIL_COMPATIBLE_CRC` / `#if !RETAIL_COMPATIBLE_CRC` blocks using `#[cfg(feature = "retail-crc")]` and `#[cfg(not(feature = "retail-crc"))]`.

---

## 3. Reference C++ Source (`fbraz3/GeneralsX` at `84a7a20`)

### `GeneralsMD/Code/GameEngine/Include/GameLogic/Module/DeliverPayloadAIUpdate.h`
```cpp
// DeliverPayloadAIUpdate.h ////////////
// Author: Graham Smallwood, March 2002
// Desc:   State machine that controls the approach and deployment of airborne cargo

#pragma once

#include "Common/StateMachine.h"
#include "GameLogic/Module/AIUpdate.h"
#include "GameClient/RadiusDecal.h"

class DeliverPayloadData;

//-------------------------------------------------------------------------------------------------
class DeliverPayloadStateMachine : public StateMachine
{
	MEMORY_POOL_GLUE_WITH_USERLOOKUP_CREATE( DeliverPayloadStateMachine, "DeliverPayloadStateMachine" );
public:
	DeliverPayloadStateMachine( Object *owner );

	static Bool isOffMap( State *thisState, void* userData );

protected:
	// snapshot interface
	virtual void crc( Xfer *xfer ) override;
	virtual void xfer( Xfer *xfer ) override;
	virtual void loadPostProcess() override;
};

//-------------------------------------------------------------------------------------------------
class ApproachState :  public State
{
	MEMORY_POOL_GLUE_WITH_USERLOOKUP_CREATE(ApproachState, "ApproachState")
	//Approaching the drop zone
public:
	ApproachState( StateMachine *machine ) :State( machine, "ApproachState" ) {}
	virtual StateReturnType update() override;
	virtual StateReturnType onEnter() override;
protected:
	// snapshot interface	STUBBED - no member vars to save. jba.
	virtual void crc( Xfer *xfer ) override {};
	virtual void xfer( Xfer *xfer ) override {XferVersion cv = 1;	XferVersion v = cv; xfer->xferVersion( &v, cv );}
	virtual void loadPostProcess() override {};
};
EMPTY_DTOR(ApproachState)

//-------------------------------------------------------------------------------------------------
class DeliveringState :  public State
{
	MEMORY_POOL_GLUE_WITH_USERLOOKUP_CREATE(DeliveringState, "DeliveringState")
	// Kickin' stuff out the door
public:
	DeliveringState( StateMachine *machine ) :State( machine, "DeliveringState" )
	{
		m_dropDelayLeft = 0;
		m_didOpen = false;
	}
	virtual StateReturnType update() override;
	virtual StateReturnType onEnter() override;
	virtual void onExit( StateExitType status ) override;
protected:
	// snapshot interface
	virtual void crc( Xfer *xfer ) override;
	virtual void xfer( Xfer *xfer ) override;
	virtual void loadPostProcess() override;

private:
	UnsignedInt m_dropDelayLeft;
	Bool m_didOpen;
};
EMPTY_DTOR(DeliveringState)

//-------------------------------------------------------------------------------------------------
class ConsiderNewApproachState :  public State
{
	MEMORY_POOL_GLUE_WITH_USERLOOKUP_CREATE(ConsiderNewApproachState, "ConsiderNewApproachState")
	//Should I try again?  Has own data to keep track.
public:
	ConsiderNewApproachState( StateMachine *machine ) : State( machine, "ConsiderNewApproachState" ), m_numberEntriesToState(0) { }
	virtual StateReturnType update() override;
	virtual StateReturnType onEnter() override;
	virtual void onExit( StateExitType status ) override;
protected:
	// snapshot interface
	virtual void crc( Xfer *xfer ) override;
	virtual void xfer( Xfer *xfer ) override;
	virtual void loadPostProcess() override;

private:
	Int m_numberEntriesToState;
};
EMPTY_DTOR(ConsiderNewApproachState)

//-------------------------------------------------------------------------------------------------
class RecoverFromOffMapState :  public State
{
	MEMORY_POOL_GLUE_WITH_USERLOOKUP_CREATE(RecoverFromOffMapState, "RecoverFromOffMapState")
public:
	RecoverFromOffMapState( StateMachine *machine ) : State( machine, "RecoverFromOffMapState" ), m_reEntryFrame(0) { }
	virtual StateReturnType update() override;
	virtual StateReturnType onEnter() override;
protected:
	// snapshot interface
	virtual void crc( Xfer *xfer ) override;
	virtual void xfer( Xfer *xfer ) override;
	virtual void loadPostProcess() override;

private:
	UnsignedInt m_reEntryFrame;
};
EMPTY_DTOR(RecoverFromOffMapState)

//-------------------------------------------------------------------------------------------------
class HeadOffMapState :  public State
{
	MEMORY_POOL_GLUE_WITH_USERLOOKUP_CREATE(HeadOffMapState, "HeadOffMapState")
	//I'm outta here
public:
  HeadOffMapState( StateMachine *machine ) :State( machine, "HeadOffMapState" ) { facingDirectionUponDelivery.zero(); }
	virtual StateReturnType update() override;
	virtual StateReturnType onEnter() override;
protected:
	// snapshot interface	STUBBED - no member vars to save. jba.
	virtual void crc( Xfer *xfer ) override {};
	virtual void xfer( Xfer *xfer ) override {XferVersion cv = 1;	XferVersion v = cv; xfer->xferVersion( &v, cv );}
	virtual void loadPostProcess() override {};

  Coord3D facingDirectionUponDelivery;
};
EMPTY_DTOR(HeadOffMapState)

//-------------------------------------------------------------------------------------------------
class CleanUpState :  public State
{
	MEMORY_POOL_GLUE_WITH_USERLOOKUP_CREATE(CleanUpState, "CleanUpState")
	//Made it off map, delete ourselves
public:
	CleanUpState( StateMachine *machine ) :State( machine, "CleanUpState" ) {}
	virtual StateReturnType update() override {return STATE_CONTINUE;}
	virtual StateReturnType onEnter() override;
protected:
	// snapshot interface	STUBBED - no member vars to save. jba.
	virtual void crc( Xfer *xfer ) override {};
	virtual void xfer( Xfer *xfer ) override {XferVersion cv = 1;	XferVersion v = cv; xfer->xferVersion( &v, cv );}
	virtual void loadPostProcess() override {};
};
EMPTY_DTOR(CleanUpState)


//-------------------------------------------------------------------------------------------------
enum
{
	APPROACH,								///< Flying towards target
	DELIVERING,							///< Delivering the payload to the target
	CONSIDER_NEW_APPROACH,	///< Deciding if I should reapproach to deliver more payload or go home
	RECOVER_FROM_OFF_MAP,		///< oops, went off the map, special recovery needed
	HEAD_OFF_MAP,						///< We're all done here, take off into the sunset
	CLEAN_UP,								///< Made it to the sunset. Delete peacefully, don't kill
};

//-------------------------------------------------------------------------------------------------
class DeliverPayloadAIUpdateModuleData : public AIUpdateModuleData
{
public:
	UnsignedInt		m_doorDelay;
	Real					m_maxDistanceToTarget;				///< How far away from target I can unload, plus how far after target I need to turn around at
	Int						m_maxNumberAttempts;					///< How many times I can re-approach
	UnsignedInt		m_dropDelay;									///< How long to wait after entering Deliver state (to allow for doors opening)
	Coord3D				m_dropOffset;									///< where to disgorge the guys, relative to me
	Coord3D				m_dropVariance;								///< variance in dropping position among guys that I am dropping
	AsciiString		m_putInContainerName;
	RadiusDecalTemplate	m_deliveryDecalTemplate;
	Real					m_deliveryDecalRadius;

	DeliverPayloadAIUpdateModuleData()
	{
		m_doorDelay = 0;
		m_maxDistanceToTarget = 0.0f;
		m_maxNumberAttempts = 0;
		m_dropDelay = 0;
		m_dropOffset.zero();
		m_dropVariance.zero();
		m_deliveryDecalRadius = 0;
		m_putInContainerName.clear();
	}

	static void buildFieldParse(MultiIniFieldParse& p)
	{
    AIUpdateModuleData::buildFieldParse(p);

		static const FieldParse dataFieldParse[] =
		{
			//These values represent script only reinforcements using deliverPayloadViaModuleData()!
			//***********************************************************************************
			//DO NOT ADD DATA HERE UNLESS YOU ARE SUPPORTING SCRIPTED TEAM REINFORCEMENT DELIVERY
			//THESE DATA VALUES ARE SPECIFIED ONLY BY FACTIONUNIT.INI
			//***********************************************************************************
			{ "DoorDelay",								INI::parseDurationUnsignedInt,	nullptr, offsetof( DeliverPayloadAIUpdateModuleData, m_doorDelay ) },
			{ "PutInContainer",						INI::parseAsciiString,					nullptr, offsetof( DeliverPayloadAIUpdateModuleData, m_putInContainerName ) },
			{ "DeliveryDistance",					INI::parseReal,									nullptr, offsetof( DeliverPayloadAIUpdateModuleData, m_maxDistanceToTarget ) },
			{ "MaxAttempts",							INI::parseInt,									nullptr, offsetof( DeliverPayloadAIUpdateModuleData, m_maxNumberAttempts ) },
			{ "DropDelay",								INI::parseDurationUnsignedInt,	nullptr, offsetof( DeliverPayloadAIUpdateModuleData, m_dropDelay ) },
			{ "DropOffset",								INI::parseCoord3D,							nullptr, offsetof( DeliverPayloadAIUpdateModuleData, m_dropOffset ) },
			{ "DropVariance",							INI::parseCoord3D,							nullptr, offsetof( DeliverPayloadAIUpdateModuleData, m_dropVariance ) },
			{ "DeliveryDecal",						RadiusDecalTemplate::parseRadiusDecalTemplate,	nullptr, offsetof( DeliverPayloadAIUpdateModuleData, m_deliveryDecalTemplate ) },
			{ "DeliveryDecalRadius",			INI::parseReal,									nullptr,	offsetof( DeliverPayloadAIUpdateModuleData, m_deliveryDecalRadius ) },
			{ nullptr, nullptr, nullptr, 0 }
		};
    p.add(dataFieldParse);

	}
};

//This data is set by DeliverPayloadNugget in ObjectCreationList. This struct contains
//all the necessary information for DeliverPayloadAIUpdate to perform it's necessary
//functions. If you add something here, make sure you add the parsing function inside
//DeliverPayloadNugget.
//***********************************************************************************
//THESE DATA VALUES ARE SPECIFIED ONLY BY OBJECTCREATIONLIST.INI
//***********************************************************************************
class DeliverPayloadData
{
public:
	AsciiString						m_visibleDropBoneName;				///< Where the payload is created (offset by current bone number 01-xx)
	AsciiString						m_visibleSubObjectName;				///< Visible subobject to show or hide (offset by current drop number 01-xx)
	AsciiString						m_visiblePayloadTemplateName;
  Real                  m_distToTarget;
	Real									m_preOpenDistance;
	Int										m_maxAttempts;
	Coord3D								m_dropOffset;
	Coord3D								m_dropVariance;
	UnsignedInt						m_dropDelay;
	Bool									m_fireWeapon;
	Bool									m_selfDestructObject;
	Int										m_visibleNumBones;						///< The number of visible bones to process.
	Real									m_diveStartDistance;
	Real									m_diveEndDistance;
	WeaponSlotType				m_strafingWeaponSlot;
	Int										m_visibleItemsDroppedPerInterval;
	Bool									m_inheritTransportVelocity;
	Bool									m_isParachuteDirectly;		///< Instead of parachuting to below the point of exit, go ahead and bunch up on the target
	Real									m_exitPitchRate;
	const FXList					*m_strafeFX;
	Real									m_strafeLength;
	const WeaponTemplate	*m_visiblePayloadWeaponTemplate;
	RadiusDecalTemplate		m_deliveryDecalTemplate;
	Real									m_deliveryDecalRadius;

	DeliverPayloadData()
	{
		m_distToTarget = 0.0f;
		m_preOpenDistance = 0.0f;
		m_maxAttempts = 1;
		m_dropOffset.zero();
		m_dropVariance.zero();
		m_dropDelay = 0;
		m_fireWeapon = false;
		m_visibleNumBones = 0;
		m_diveStartDistance = 0.0f;
		m_diveEndDistance = 0.0f;
		m_strafingWeaponSlot = (WeaponSlotType)-1;
		m_visibleItemsDroppedPerInterval = 0;
		m_inheritTransportVelocity = false;
		m_isParachuteDirectly = FALSE;
		m_exitPitchRate = 0.0f;
		m_strafeFX = nullptr;
		m_strafeLength = 0.0f;
		m_visiblePayloadWeaponTemplate = nullptr;
		m_selfDestructObject = FALSE;
		m_deliveryDecalRadius = 0;
		m_visibleDropBoneName.clear();
		m_visiblePayloadTemplateName.clear();
		m_visibleSubObjectName.clear();
	}

	static const FieldParse* getFieldParse();
};

//-------------------------------------------------------------------------------------------------
class DeliverPayloadAIUpdate : public AIUpdateInterface
{
	MEMORY_POOL_GLUE_WITH_USERLOOKUP_CREATE( DeliverPayloadAIUpdate, "DeliverPayloadAIUpdate"  )
	MAKE_STANDARD_MODULE_MACRO_WITH_MODULE_DATA( DeliverPayloadAIUpdate, DeliverPayloadAIUpdateModuleData )

private:

public:
	DeliverPayloadAIUpdate( Thing *thing, const ModuleData* moduleData );
	// virtual destructor prototype provided by memory pool declaration

	virtual AIFreeToExitType getAiFreeToExit(const Object* exiter) const override;

	const Coord3D* getTargetPos() const { return &m_targetPos; }
	const Coord3D* getMoveToPos() const { return &m_moveToPos; }
	UnsignedInt getDoorDelay() const { return getDeliverPayloadAIUpdateModuleData()->m_doorDelay; }
	Bool isDeliveringPayload() const { return m_deliverPayloadStateMachine != nullptr; }
	const ThingTemplate* getPutInContainerTemplateViaModuleData() const;

	Real getAllowedDistanceToTarget() const { return m_data.m_distToTarget; }
	Real getPreOpenDistance() const { return m_data.m_preOpenDistance; }
	Int getMaxNumberAttempts() const { return m_data.m_maxAttempts; }
	UnsignedInt getDropDelay() const { return m_data.m_dropDelay; }
	const Coord3D& getDropOffset() const { return m_data.m_dropOffset; }
	const Coord3D& getDropVariance() const { return m_data.m_dropVariance; }
	Bool isFireWeapon() const { return m_data.m_fireWeapon; }
	Int getVisibleItemsDelivered() const { return m_visibleItemsDelivered; }
	void setVisibleItemsDelivered( Int num ) { m_visibleItemsDelivered = num; }

	Bool isCloseEnoughToTarget();
	Bool isOffMap() const;
	Real calcMinTurnRadius(Real* timeToTravelThatDist) const;

	void deliverPayload( const Coord3D *moveToPos, const Coord3D *targetPos, const DeliverPayloadData *data );
	void deliverPayloadViaModuleData( const Coord3D *moveToPos );

	const DeliverPayloadData* getData() { return &m_data; }

	virtual UpdateSleepTime update() override;

	void killDeliveryDecal();

	void friend_setFreeToExit(Bool f) { m_freeToExit = f; }
	void friend_setAcceptingCommands(Bool f) { m_acceptingCommands = f; }

protected:

	virtual AIStateMachine* makeStateMachine() override;
	virtual Bool isAllowedToRespondToAiCommands(const AICommandParms* parms) const override;

	DeliverPayloadStateMachine*		m_deliverPayloadStateMachine;	///< Controls my special logic
	Coord3D												m_targetPos;									///< Where I plan to deliver my little friends, if obj is null
	Coord3D												m_moveToPos;									///< Where I am moving to.
	DeliverPayloadData						m_data;
	Int														m_visibleItemsDelivered;
	RadiusDecal										m_deliveryDecal;
	Real													m_previousDistanceSqr;
	Bool													m_freeToExit;
	Bool													m_acceptingCommands;

	enum DiveState	// Stored in save file as int, don't renumber!  jba.
	{
		DIVESTATE_PREDIVE=0,
		DIVESTATE_DIVING=1,
		DIVESTATE_POSTDIVE=2,
	};
	DiveState											m_diveState;



};
```

### `GeneralsMD/Code/GameEngine/Source/GameLogic/Object/Update/AIUpdate/DeliverPayloadAIUpdate.cpp`
```cpp
// DeliverPayloadAIUpdate.cpp ////////////
// Author: Graham Smallwood, March 2002
// Desc:   State machine that controls the approach and deployment of airborne cargo
#include "PreRTS.h"	// This must go first in EVERY cpp file in the GameEngine

#define DEFINE_WEAPONSLOTTYPE_NAMES

#include "Common/Player.h"
#include "Common/RandomValue.h"
#include "Common/ThingFactory.h"
#include "Common/ThingTemplate.h"
#include "Common/Xfer.h"
#include "GameClient/Drawable.h"
#include "GameClient/FXList.h"
#include "GameClient/InGameUI.h"
#include "GameLogic/Locomotor.h"
#include "GameLogic/Module/SmartBombTargetHomingUpdate.h"
#include "GameLogic/Module/GenerateMinefieldBehavior.h"
#include "GameLogic/Module/DeliverPayloadAIUpdate.h"
#include "GameLogic/Module/ParachuteContain.h"
#include "GameLogic/Module/ContainModule.h"
#include "GameLogic/Module/PhysicsUpdate.h"
#include "GameLogic/Module/BodyModule.h"
#include "GameLogic/Object.h"
#include "GameLogic/PartitionManager.h"
#include "GameLogic/Weapon.h"
#include "GameLogic/WeaponSet.h"


//-------------------------------------------------------------------------------------------------
const FieldParse* DeliverPayloadData::getFieldParse()
{
	static const FieldParse dataFieldParse[] =
	{

		{ "DeliveryDistance",								INI::parseReal,								nullptr, offsetof( DeliverPayloadData, m_distToTarget) },
		{ "PreOpenDistance",								INI::parseReal,								nullptr, offsetof( DeliverPayloadData, m_preOpenDistance) },
		{ "MaxAttempts",										INI::parseInt,								nullptr, offsetof( DeliverPayloadData, m_maxAttempts) },

		//Drop information
		{ "DropDelay",											INI::parseDurationUnsignedInt,nullptr, offsetof( DeliverPayloadData, m_dropDelay ) },
		{ "DropOffset",											INI::parseCoord3D,						nullptr, offsetof( DeliverPayloadData, m_dropOffset ) },
		{ "DropVariance",										INI::parseCoord3D,						nullptr, offsetof( DeliverPayloadData, m_dropVariance ) },
		{ "InheritTransportVelocity",				INI::parseBool,								nullptr, offsetof( DeliverPayloadData, m_inheritTransportVelocity ) },
		{ "ExitPitchRate",									INI::parseAngularVelocityReal,nullptr, offsetof( DeliverPayloadData, m_exitPitchRate ) },
		{ "ParachuteDirectly",							INI::parseBool,								nullptr, offsetof( DeliverPayloadData, m_isParachuteDirectly) },

		//Visible payload information (payload assumed to be show visibly and it's created only when dropped)
		{ "VisibleItemsDroppedPerInterval",	INI::parseInt,								nullptr, offsetof( DeliverPayloadData, m_visibleItemsDroppedPerInterval ) },
		{ "VisibleDropBoneBaseName",				INI::parseAsciiString,				nullptr, offsetof( DeliverPayloadData, m_visibleDropBoneName ) },
		{ "VisibleSubObjectBaseName",				INI::parseAsciiString,				nullptr, offsetof( DeliverPayloadData, m_visibleSubObjectName ) },
		{ "VisibleNumBones",								INI::parseInt,								nullptr, offsetof( DeliverPayloadData, m_visibleNumBones ) },
		{ "VisiblePayloadTemplateName",			INI::parseAsciiString,				nullptr, offsetof( DeliverPayloadData, m_visiblePayloadTemplateName ) },
		{ "VisiblePayloadWeaponTemplate",		INI::parseWeaponTemplate,			nullptr, offsetof( DeliverPayloadData, m_visiblePayloadWeaponTemplate ) },
		{ "SelfDestructObject",		          INI::parseBool,		           	nullptr, offsetof( DeliverPayloadData, m_selfDestructObject ) },

		//Weapon based payload
		{ "FireWeapon",											INI::parseBool,								nullptr, offsetof( DeliverPayloadData, m_fireWeapon ) },

		//Specify an additional weaponslot to be fired while strafing
		{ "DiveStartDistance",							INI::parseReal,								nullptr, offsetof( DeliverPayloadData, m_diveStartDistance ) },
		{ "DiveEndDistance",								INI::parseReal,								nullptr, offsetof( DeliverPayloadData, m_diveEndDistance ) },
		{ "StrafingWeaponSlot",							INI::parseLookupList,					TheWeaponSlotTypeNamesLookupList, offsetof( DeliverPayloadData, m_strafingWeaponSlot ) },
		{ "StrafeWeaponFX",									INI::parseFXList,							nullptr, offsetof( DeliverPayloadData, m_strafeFX ) },
		{ "StrafeLength",										INI::parseReal,								nullptr, offsetof( DeliverPayloadData, m_strafeLength ) },

		{ "DeliveryDecal",									RadiusDecalTemplate::parseRadiusDecalTemplate,	nullptr, offsetof( DeliverPayloadData, m_deliveryDecalTemplate ) },
		{ "DeliveryDecalRadius",						INI::parseReal, nullptr, offsetof(DeliverPayloadData, m_deliveryDecalRadius) },

		{ nullptr, nullptr, nullptr, 0 }
	};
	return dataFieldParse;
}


//-------------------------------------------------------------------------------------------------
//-------------------------------------------------------------------------------------------------
//-------------------------------------------------------------------------------------------------

//-------------------------------------------------------------------------------------------------
AIStateMachine* DeliverPayloadAIUpdate::makeStateMachine()
{
	return newInstance(AIStateMachine)( getObject(), "DeliverPayloadBasicAI");
}

//-------------------------------------------------------------------------------------------------
DeliverPayloadAIUpdate::DeliverPayloadAIUpdate( Thing *thing, const ModuleData* moduleData ) : AIUpdateInterface( thing, moduleData )
{
	m_deliverPayloadStateMachine = nullptr;
	m_targetPos.zero();
	m_moveToPos.zero();
	m_visibleItemsDelivered = 0;
	m_deliveryDecal.clear();
	m_previousDistanceSqr = 0;
	m_freeToExit = FALSE;
	m_acceptingCommands = TRUE;
	m_diveState = DIVESTATE_PREDIVE;
}

//-------------------------------------------------------------------------------------------------
DeliverPayloadAIUpdate::~DeliverPayloadAIUpdate()
{
	m_deliveryDecal.clear();
	deleteInstance(m_deliverPayloadStateMachine);
}

//-------------------------------------------------------------------------------------------------
AIFreeToExitType DeliverPayloadAIUpdate::getAiFreeToExit(const Object* exiter) const
{
	if( getObject()->isEffectivelyDead() )
		return NOT_FREE_TO_EXIT;

	return m_freeToExit ? FREE_TO_EXIT : NOT_FREE_TO_EXIT;
}

//-------------------------------------------------------------------------------------------------
void DeliverPayloadAIUpdate::killDeliveryDecal()
{
	m_deliveryDecal.clear();
}

//-------------------------------------------------------------------------------------------------
Bool DeliverPayloadAIUpdate::isAllowedToRespondToAiCommands(const AICommandParms* parms) const
{
	if (!m_acceptingCommands)
	{
		return false;
	}

	return AIUpdateInterface::isAllowedToRespondToAiCommands(parms);
}

//-------------------------------------------------------------------------------------------------
UpdateSleepTime DeliverPayloadAIUpdate::update()
{
	m_deliveryDecal.update();

	if(!(isAiInDeadState()) && m_deliverPayloadStateMachine)
		m_deliverPayloadStateMachine->updateStateMachine();

	//Handling diving logic (regardless of state)
	if( m_diveState != DIVESTATE_POSTDIVE )
	{
		if( m_diveState == DIVESTATE_PREDIVE )
		{
			//Check to see if we are close enough to start diving.
			Real startDiveDistanceSquared = sqr( getData()->m_diveStartDistance );
			Real currentDistanceSquared  = ThePartitionManager->getDistanceSquared( getObject(), getTargetPos(), FROM_CENTER_2D );
			if( currentDistanceSquared <= startDiveDistanceSquared )
			{
				m_diveState = DIVESTATE_DIVING;
				getObject()->getAIUpdateInterface()->getCurLocomotor()->setUsePreciseZPos( true );

				AudioEventRTS soundDive = *(getObject()->getTemplate()->getPerUnitSound("StartDive"));
				if( soundDive.getEventName().isNotEmpty() )
				{
					soundDive.setPosition( getObject()->getPosition() );
					TheAudio->addAudioEvent( &soundDive );
				}
			}
		}
		else
		{
			//Check to see when we shall end diving
			Real endDiveDistanceSquared = sqr( getData()->m_diveEndDistance );
			Real currentDistanceSquared  = ThePartitionManager->getDistanceSquared( getObject(), getTargetPos(), FROM_CENTER_3D );
			if( currentDistanceSquared <= endDiveDistanceSquared )
			{
				m_diveState = DIVESTATE_POSTDIVE;
				getObject()->getAIUpdateInterface()->getCurLocomotor()->setUsePreciseZPos( false );
			}

			if( m_data.m_strafingWeaponSlot != -1 )
			{
				//SHOOT!!
				const Coord3D *velocity = getObject()->getPhysics()->getVelocity();
				if( velocity->z < 5.0f )
				{
					//Calc strafe ratio
					Real startDiveDistance = getData()->m_diveStartDistance;
					Real endDiveDistance = WWMath::Sqrt( endDiveDistanceSquared );
					Real currentDistance = WWMath::Sqrt( currentDistanceSquared );

					Real diveRatio = (startDiveDistance - currentDistance) / (startDiveDistance - endDiveDistance);

					Coord3D velocity = *getObject()->getPhysics()->getVelocity();
					velocity.z = 0.0f;
					velocity.normalize();
					velocity.scale( diveRatio * 100.0f );

					Coord3D backwards = velocity;
					backwards.scale( 0.33f );

					Coord3D strafePoint = *getTargetPos();
					strafePoint.sub( backwards );

					strafePoint.add( velocity );
					strafePoint.z = TheTerrainLogic->getGroundHeight( strafePoint.x, strafePoint.y );

					// lock it just till the weapon is empty or the attack is "done"
					getObject()->setWeaponLock( m_data.m_strafingWeaponSlot, LOCKED_TEMPORARILY );
					getObject()->fireCurrentWeapon( &strafePoint );
					FXList::doFXPos( m_data.m_strafeFX, &strafePoint );
				}
			}
		}
	}

	AIUpdateInterface::update();

	return UPDATE_SLEEP_NONE;	// ignore our parent, and never sleep
}

//-------------------------------------------------------------------------------------------------
void DeliverPayloadAIUpdate::deliverPayload(
	const Coord3D *moveToPos,
	const Coord3D *targetPos,
	const DeliverPayloadData *data
)
{

	//****************************************************
	//THIS GETS CALLED VIA OBJECT CREATION LISTS ONLY!!!
	//****************************************************

	deleteInstance(m_deliverPayloadStateMachine);
	m_deliverPayloadStateMachine = nullptr;

	m_moveToPos = *moveToPos;
	m_targetPos = *targetPos;
	m_data			= *data;

	m_deliveryDecal.clear();
	m_data.m_deliveryDecalTemplate.createRadiusDecal(*targetPos,
		m_data.m_deliveryDecalRadius, getObject()->getControllingPlayer(), m_deliveryDecal);

	if( m_data.m_diveStartDistance <= 0.0f )
	{
		//We can't dive, so setting it to post-dive will prevent
		//dive logic from being processed.
		m_diveState = DIVESTATE_POSTDIVE;
	}
	else
	{
		m_diveState = DIVESTATE_PREDIVE;
	}

	m_visibleItemsDelivered = 0;

	//If we have visible bones, then show each of those subobjects.
	Drawable *draw = getObject()->getDrawable();
	if( draw )
	{
		for( int i = 1; i <= m_data.m_visibleNumBones; i++ )
		{
			if( m_data.m_visibleSubObjectName.isNotEmpty() )
			{
				AsciiString name;
				name.format( "%s%02d", m_data.m_visibleSubObjectName.str(), i );
				draw->showSubObject( name, true );
			}
		}
	}


	// must make the state machine AFTER initing the other stuff, since it may inquire of its values...
	m_deliverPayloadStateMachine = newInstance(DeliverPayloadStateMachine)( getObject() );
	m_deliverPayloadStateMachine->initDefaultState();
#ifdef RTS_DEBUG
	m_deliverPayloadStateMachine->setName("DeliverPayloadSpecificAI");
#endif
}

//-------------------------------------------------------------------------------------------------
void DeliverPayloadAIUpdate::deliverPayloadViaModuleData( const Coord3D *moveToPos )
{
	const DeliverPayloadAIUpdateModuleData *data = getDeliverPayloadAIUpdateModuleData();

	//****************************************************
	//THIS GETS CALLED FOR SCRIPTED REINFORCEMENTS ONLY!!!
	//These don't and can't use object creation lists.
	//****************************************************

	DeliverPayloadData dpData;
	dpData.m_dropOffset.set( data->m_dropOffset );
	dpData.m_dropVariance.set( data->m_dropVariance );
	dpData.m_distToTarget						= data->m_maxDistanceToTarget;
	dpData.m_maxAttempts						= data->m_maxNumberAttempts;
	dpData.m_dropDelay							= data->m_dropDelay;
	dpData.m_deliveryDecalTemplate	= data->m_deliveryDecalTemplate;
	dpData.m_deliveryDecalRadius		= data->m_deliveryDecalRadius;

	deliverPayload( moveToPos, moveToPos, &dpData );
}

//-------------------------------------------------------------------------------------------------
const ThingTemplate* DeliverPayloadAIUpdate::getPutInContainerTemplateViaModuleData() const
{
	AsciiString name = getDeliverPayloadAIUpdateModuleData()->m_putInContainerName;
	return name.isEmpty() ? nullptr : TheThingFactory->findTemplate( name );
}

//-------------------------------------------------------------------------------------------------
Real DeliverPayloadAIUpdate::calcMinTurnRadius(Real* timeToTravelThatDist) const
{
	const Locomotor* loco = getCurLocomotor();
	BodyDamageType bdt = getObject()->getBodyModule()->getDamageState();
	/// @todo srj -- this should probably use min-speed, not max-speed... fix after E3
	Real maxSpeed = loco->getMaxSpeedForCondition(bdt);				// in dist/frame
	Real maxTurnRate = loco->getMaxTurnRate(bdt);	// in rads/frame

	/*
		our minimum circumference will be like so:

		Real minTurnCircum = maxSpeed * (2*PI / maxTurnRate);

		so therefore our minimum turn radius is:

		Real minTurnRadius = minTurnCircum / 2*PI;

		so we just eliminate the middleman:
	*/
	// determine required turn radius based on our current speed and max turn rate
#if RETAIL_COMPATIBLE_CRC
	Real minTurnRadius = (maxTurnRate > 0.0f) ? (maxSpeed / maxTurnRate) : 999999.0f;
#else
	Real minTurnRadius = WWMath::Div_Safe(maxSpeed, maxTurnRate);
#endif

	if (timeToTravelThatDist)
		*timeToTravelThatDist = WWMath::Div_Safe(minTurnRadius, maxSpeed);

	return minTurnRadius;
}


//-------------------------------------------------------------------------------------------------
Bool DeliverPayloadAIUpdate::isCloseEnoughToTarget()
{
	// In addition to testing distance, it is also sensitive to being in/outward bound
////The new getPreOpenDistance() allows the deliver state to fire early, but only if inbound,
////so the doors can open and payload can get ready...

	Real allowedDistanceSqr = sqr( getAllowedDistanceToTarget() );
	Real currentDistanceSqr = ThePartitionManager->getDistanceSquared( getObject(), getTargetPos(), FROM_CENTER_2D );
	Bool inBound = m_previousDistanceSqr > currentDistanceSqr;
	m_previousDistanceSqr = currentDistanceSqr;// for the next test

	if ( inBound )
		allowedDistanceSqr = sqr(getAllowedDistanceToTarget() + getPreOpenDistance());

	//DEBUG_LOG(("Dist to target is %f (allowed %f)",WWMath::Sqrt(currentDistanceSqr),WWMath::Sqrt(allowedDistanceSqr)));


	if ( allowedDistanceSqr > currentDistanceSqr )
		return TRUE;

	return FALSE;

}

//-------------------------------------------------------------------------------------------------
Bool DeliverPayloadAIUpdate::isOffMap() const
{
	Region3D mapRegion;
	TheTerrainLogic->getExtentIncludingBorder( &mapRegion );

	if (!mapRegion.containsWithin( getObject()->getPosition()->asCoord2D() ))
		return true;

	return false;
}

// ------------------------------------------------------------------------------------------------
/** CRC */
// ------------------------------------------------------------------------------------------------
void DeliverPayloadAIUpdate::crc( Xfer *xfer )
{
 // extend base class
	AIUpdateInterface::crc(xfer);
}

// ------------------------------------------------------------------------------------------------
/** Xfer method
	* Version Info:
	* 1: Initial version
	* 5: Whoops version.  preOpenDistance just wasn't saved.
*/
// ------------------------------------------------------------------------------------------------
void DeliverPayloadAIUpdate::xfer( Xfer *xfer )
{
  // version
  const XferVersion currentVersion = 5;
  XferVersion version = currentVersion;
  xfer->xferVersion( &version, currentVersion );

 // extend base class
	AIUpdateInterface::xfer(xfer);

	xfer->xferCoord3D(&m_targetPos);
	xfer->xferCoord3D(&m_moveToPos);
	xfer->xferInt(&m_visibleItemsDelivered);
	xfer->xferUser(&m_diveState, sizeof(m_diveState));

	DeliverPayloadData data = m_data;

	xfer->xferAsciiString(&data.m_visibleDropBoneName);
	xfer->xferAsciiString(&data.m_visibleSubObjectName);
	xfer->xferAsciiString(&data.m_visiblePayloadTemplateName);
  xfer->xferReal(&data.m_distToTarget);
	if( version >= 5 )
		xfer->xferReal(&data.m_preOpenDistance);
	xfer->xferInt(&data.m_maxAttempts);
	xfer->xferCoord3D(&data.m_dropOffset);
	xfer->xferCoord3D(&data.m_dropVariance);
	xfer->xferUnsignedInt(&data.m_dropDelay);
	xfer->xferBool(&data.m_fireWeapon);
	xfer->xferBool(&data.m_selfDestructObject);
	xfer->xferInt(&data.m_visibleNumBones);
	xfer->xferReal(&data.m_diveStartDistance);
	xfer->xferReal(&data.m_diveEndDistance);
	xfer->xferUser(&data.m_strafingWeaponSlot, sizeof(data.m_strafingWeaponSlot));
	xfer->xferInt(&data.m_visibleItemsDroppedPerInterval);
	xfer->xferBool(&data.m_inheritTransportVelocity);
	xfer->xferBool(&data.m_isParachuteDirectly);
	xfer->xferReal(&data.m_exitPitchRate);
	// const FXList					*m_strafeFX;
	xfer->xferReal(&data.m_strafeLength);
	AsciiString weaponTemplateName;
	if (data.m_visiblePayloadWeaponTemplate)
	{
		weaponTemplateName = data.m_visiblePayloadWeaponTemplate->getName();
	}
	xfer->xferAsciiString(&weaponTemplateName);
	if( xfer->getXferMode() == XFER_LOAD && weaponTemplateName.isNotEmpty())
	{
		data.m_visiblePayloadWeaponTemplate = TheWeaponStore->findWeaponTemplate(weaponTemplateName);
	}
	data.m_deliveryDecalTemplate.xferRadiusDecalTemplate(xfer);
	xfer->xferReal(&data.m_deliveryDecalRadius);
	 *((DeliverPayloadData*)&m_data) = data;

	Bool hasStateMachine = m_deliverPayloadStateMachine!=nullptr;
	xfer->xferBool(&hasStateMachine);
	if (hasStateMachine && m_deliverPayloadStateMachine==nullptr)
	{
		m_deliverPayloadStateMachine = newInstance(DeliverPayloadStateMachine)( getObject() );
	}
	if (m_deliverPayloadStateMachine && version >= 2)
	{
		xfer->xferSnapshot(m_deliverPayloadStateMachine);
	}

	m_deliveryDecal.xferRadiusDecal(xfer);

	if (version >= 2)
	{
		xfer->xferBool(&m_freeToExit);
	}
	if (version >= 3)
	{
		xfer->xferBool(&m_acceptingCommands);
	}
	if (version >= 4)
	{
		xfer->xferReal(&m_previousDistanceSqr);
	}


}

// ------------------------------------------------------------------------------------------------
/** Load post process */
// ------------------------------------------------------------------------------------------------
void DeliverPayloadAIUpdate::loadPostProcess()
{
 // extend base class
	AIUpdateInterface::loadPostProcess();
}

//-------------------------------------------------------------------------------------------------
//-------------------------------------------------------------------------------------------------
//-------------------------------------------------------------------------------------------------

//-------------------------------------------------------------------------------------------------
DeliverPayloadStateMachine::DeliverPayloadStateMachine( Object *owner ) : StateMachine( owner, "DeliverPayloadStateMachine" )
{
//	DeliverPayloadAIUpdate *ai = (DeliverPayloadAIUpdate*)owner->getAIUpdateInterface();

	static const StateConditionInfo considerConditions[] =
	{
		StateConditionInfo(DeliverPayloadStateMachine::isOffMap, RECOVER_FROM_OFF_MAP, nullptr),
		StateConditionInfo(nullptr, INVALID_STATE_ID, nullptr)
	};

	// order matters: first state is the default state.
	defineState( APPROACH,								newInstance(ApproachState)( this ), DELIVERING, CONSIDER_NEW_APPROACH );
	defineState( DELIVERING,							newInstance(DeliveringState)( this ), HEAD_OFF_MAP, CONSIDER_NEW_APPROACH );
	defineState( CONSIDER_NEW_APPROACH,		newInstance(ConsiderNewApproachState)( this ), APPROACH, HEAD_OFF_MAP, considerConditions );
	defineState( RECOVER_FROM_OFF_MAP,		newInstance(RecoverFromOffMapState)( this ), APPROACH, APPROACH );
	defineState( HEAD_OFF_MAP,						newInstance(HeadOffMapState)( this ), CLEAN_UP, CLEAN_UP );
	defineState( CLEAN_UP,								newInstance(CleanUpState)( this ), INVALID_STATE_ID, INVALID_STATE_ID );
}

//-------------------------------------------------------------------------------------------------
DeliverPayloadStateMachine::~DeliverPayloadStateMachine()
{
}

// ------------------------------------------------------------------------------------------------
/** CRC */
// ------------------------------------------------------------------------------------------------
void DeliverPayloadStateMachine::crc( Xfer *xfer )
{
	StateMachine::crc(xfer);
}

// ------------------------------------------------------------------------------------------------
/** Xfer Method */
// ------------------------------------------------------------------------------------------------
void DeliverPayloadStateMachine::xfer( Xfer *xfer )
{
	XferVersion cv = 1;
	XferVersion v = cv;
	xfer->xferVersion( &v, cv );

	StateMachine::xfer(xfer);
}

// ------------------------------------------------------------------------------------------------
/** Load post process */
// ------------------------------------------------------------------------------------------------
void DeliverPayloadStateMachine::loadPostProcess()
{
	StateMachine::loadPostProcess();
}

//-------------------------------------------------------------------------------------------------
/*static*/ Bool DeliverPayloadStateMachine::isOffMap( State *thisState, void* userData )
{
	Object *owner = thisState->getMachineOwner();
	DeliverPayloadAIUpdate *ai = (DeliverPayloadAIUpdate*)owner->getAIUpdateInterface();
	if( !ai )
	{
		return TRUE;
	}
	return ai->isOffMap();
}

//-------------------------------------------------------------------------------------------------
//-------------------------------------------------------------------------------------------------
//-------------------------------------------------------------------------------------------------

//-------------------------------------------------------------------------------------------------
StateReturnType ApproachState::onEnter() // Give the move command
{
	Object *owner = getMachineOwner();
	DeliverPayloadAIUpdate *ai = (DeliverPayloadAIUpdate*)owner->getAIUpdateInterface();
	if( !ai )
	{
		return STATE_FAILURE;
	}
	if (ai->isAiInDeadState())
	{
		return STATE_FAILURE;
	}
 	ai->aiMoveToPosition( ai->getMoveToPos(), CMD_FROM_AI );

	return STATE_CONTINUE;
}

//-------------------------------------------------------------------------------------------------
StateReturnType ApproachState::update()
{
	Object *owner = getMachineOwner();
	DeliverPayloadAIUpdate *ai = (DeliverPayloadAIUpdate*)owner->getAIUpdateInterface();
	if( !ai )
	{
		return STATE_FAILURE;
	}

	if (ai->isAiInDeadState())
	{
		return STATE_FAILURE;
	}

	if (ai->isCloseEnoughToTarget())
		return STATE_SUCCESS;

	if (ai->getAIStateType() != AI_MOVE_TO)
	{
    if ( ai->getAIStateType() == AI_IDLE )
    // Because something outside us has told us to IDLE, so geez, ignore it and try our approach again
      return STATE_FAILURE;
    else
    {
		  DEBUG_CRASH(("hmm, bailed from moveto state early... should this be possible?"));
		  ai->aiMoveToPosition( ai->getMoveToPos(), CMD_FROM_AI );
    }

	}

	return STATE_CONTINUE;
}

//-------------------------------------------------------------------------------------------------
//-------------------------------------------------------------------------------------------------
//-------------------------------------------------------------------------------------------------

// ------------------------------------------------------------------------------------------------
/** CRC */
// ------------------------------------------------------------------------------------------------
void DeliveringState::crc( Xfer *xfer )
{
}

// ------------------------------------------------------------------------------------------------
/** Xfer Method */
// ------------------------------------------------------------------------------------------------
void DeliveringState::xfer( Xfer *xfer )
{
  // version
  XferVersion currentVersion = 1;
  XferVersion version = currentVersion;
  xfer->xferVersion( &version, currentVersion );

	xfer->xferUnsignedInt(&m_dropDelayLeft);
	xfer->xferBool(&m_didOpen);
}

// ------------------------------------------------------------------------------------------------
/** Load post process */
// ------------------------------------------------------------------------------------------------
void DeliveringState::loadPostProcess()
{
}


//-------------------------------------------------------------------------------------------------
StateReturnType DeliveringState::onEnter() // Open the pod bay doors, Hal
{
	Object *owner = getMachineOwner();
	DeliverPayloadAIUpdate *ai = (DeliverPayloadAIUpdate*)owner->getAIUpdateInterface();
	if( !ai )
	{
		return STATE_FAILURE;
	}

				/// @todo srj -- for now, this assumes at most one door
	owner->clearAndSetModelConditionState( MODELCONDITION_DOOR_1_CLOSING, MODELCONDITION_DOOR_1_OPENING );
	m_dropDelayLeft = ai->getDoorDelay();
	m_didOpen = false;
	return STATE_CONTINUE;
}

//-------------------------------------------------------------------------------------------------
StateReturnType DeliveringState::update() // Kick a dude out every so often
{
	if (m_dropDelayLeft > 0)
	{
		--m_dropDelayLeft;
		return STATE_CONTINUE;
	}

	Object *owner = getMachineOwner();
	DeliverPayloadAIUpdate *ai = (DeliverPayloadAIUpdate*)owner->getAIUpdateInterface();
	if( !ai )
	{
		return STATE_FAILURE;
	}

	ai->friend_setFreeToExit(true);

	m_didOpen = true;
	m_dropDelayLeft = ai->getDropDelay();

	if (!ai->isCloseEnoughToTarget())
		return STATE_FAILURE;

	const ContainedItemsList* items = owner->getContain() ? owner->getContain()->getContainedItemsList() : nullptr;
	if( (!items || !items->size()) && ai->getVisibleItemsDelivered() == ai->getData()->m_visibleNumBones )
	{
		//We are out of payload to drop AND our visible payload is empty. It's possible for deliverers to
		//have one or the other or even both.
		return STATE_SUCCESS;
	}

	//Handle contained payload delivery.
	if( items )
	{
		Object* item = items->front();

		if( ai->isFireWeapon() )
		{
			Coord3D pos = *ai->getTargetPos();
			pos.x += ai->getDropOffset().x;
			pos.y += ai->getDropOffset().y;
			pos.z += ai->getDropOffset().z;
			owner->fireCurrentWeapon( &pos );
			TheGameLogic->destroyObject( item );
		}
		else
		{
			AIUpdateInterface* itemAI = item->getAIUpdateInterface();
			if (itemAI)
			{
				itemAI->aiExit(nullptr, CMD_FROM_AI);
			}
			Coord3D pos = *item->getPosition();

			if (ai->getDropVariance().x > 0)
				pos.x += GameLogicRandomValueReal(-ai->getDropVariance().x, ai->getDropVariance().x);
			if (ai->getDropVariance().y > 0)
				pos.y += GameLogicRandomValueReal(-ai->getDropVariance().y, ai->getDropVariance().y);
			if (ai->getDropVariance().z > 0)
				pos.z += GameLogicRandomValueReal(-ai->getDropVariance().z, ai->getDropVariance().z);

			pos.x += ai->getDropOffset().x;
			pos.y += ai->getDropOffset().y;
			pos.z += ai->getDropOffset().z;
			item->setPosition(&pos);

			ContainModuleInterface *contain = item->getContain();
			if( ai->getData()->m_isParachuteDirectly  &&  contain )
			{
				contain->setOverrideDestination( ai->getTargetPos() );// go for the direct hit
			}
			else if (itemAI)
			{
				// This will most likely be ignored, as the item is still in the transport, and therefore Held.
				itemAI->aiMoveToPosition( ai->getMoveToPos(), CMD_FROM_AI );
			}

			/// @todo srj -- urg. icky.
			static NameKeyType key_GenerateMinefieldBehavior = NAMEKEY("GenerateMinefieldBehavior");
			GenerateMinefieldBehavior* mfb = (GenerateMinefieldBehavior *)item->findUpdateModule(key_GenerateMinefieldBehavior);
			if (mfb)
			{
				mfb->setMinefieldTarget(ai->getMoveToPos());
			}


			static NameKeyType key_SmartBombTargetHomingUpdate = NAMEKEY("SmartBombTargetHomingUpdate");
			SmartBombTargetHomingUpdate* smthu = (SmartBombTargetHomingUpdate *)item->findUpdateModule(key_SmartBombTargetHomingUpdate);
			if (smthu)
			{
				smthu->SetTargetPosition( *ai->getMoveToPos() );
			}



			if( ai->getData()->m_inheritTransportVelocity )
			{
				Coord3D velocity = *owner->getPhysics()->getVelocity();
				item->getPhysics()->applyForce( &velocity );
			}
		}
	}

	//Handle visible payload delivery.
	if( ai->getVisibleItemsDelivered() < ai->getData()->m_visibleNumBones )
	{
		Int attemptDrops = ai->getData()->m_visibleItemsDroppedPerInterval;
		Drawable *draw = owner->getDrawable();
		Bool updateSubObjects = false;
		while( attemptDrops && ai->getVisibleItemsDelivered() < ai->getData()->m_visibleNumBones )
		{
			//Drop an item!
			if( draw )
			{
				//First hide the subobject as it becomes the delivered payload.
				if( ai->getData()->m_visibleSubObjectName.isNotEmpty() )
				{
					AsciiString name;
					name.format( "%s%02d", ai->getData()->m_visibleSubObjectName.str(), ai->getVisibleItemsDelivered() + 1 );
					draw->showSubObject( name, false );
					updateSubObjects = true;
				}

				//Second, create the subobject for real
				if( ai->getData()->m_visiblePayloadTemplateName.isNotEmpty() )
				{
					const ThingTemplate* thing = TheThingFactory->findTemplate( ai->getData()->m_visiblePayloadTemplateName.str() );
					Object *payload = TheThingFactory->newObject( thing, owner->getControllingPlayer()->getDefaultTeam() );

					if( payload )
					{
						payload->setProducer( owner );

						if( ai->getData()->m_visibleDropBoneName.isNotEmpty() )
						{
							Coord3D pos;
							AsciiString bone;
							bone.format( "%s%02d", ai->getData()->m_visibleDropBoneName.str(), ai->getVisibleItemsDelivered() + 1 );
							if( draw->getPristineBonePositions( ai->getData()->m_visibleDropBoneName.str(), ai->getVisibleItemsDelivered() + 1, &pos, nullptr, 1 ) > 0 )
							{
								draw->convertBonePosToWorldPos( &pos, nullptr, &pos, nullptr );
								payload->setPosition( &pos );
							}
							else
							{
								payload->setPosition( owner->getPosition() );
							}
						}
						else
						{
							payload->setPosition( owner->getPosition() );
						}
						payload->setOrientation( owner->getOrientation() );

						//If we want the payload to inherit the transport's velocity, do so now.
						if( ai->getData()->m_inheritTransportVelocity )
						{
							Coord3D startingForce = *owner->getPhysics()->getVelocity();
							startingForce.scale( payload->getPhysics()->getMass() );
							payload->getPhysics()->applyMotiveForce( &startingForce );

							Coord3D backPosition = *owner->getPhysics()->getVelocity();
							backPosition.scale( -1.0f );
							backPosition.add( *payload->getPosition() );
							payload->setPosition( &backPosition );
						}

						//Are we firing a missile?
						Bool projectileFired = false;
						for( BehaviorModule** u = payload->getBehaviorModules(); *u; ++u )
						{
							ProjectileUpdateInterface* pui = (*u)->getProjectileUpdateInterface();
							if( pui  )
							{
								//Missile!
								const WeaponTemplate *weaponTemplate = ai->getData()->m_visiblePayloadWeaponTemplate;
								if( !weaponTemplate )
								{
									DEBUG_CRASH( ("%s tried to fire missile %s via DeliverPayload, and is missing required weapon template in ObjectCreationList.ini entry.",
																				owner->getTemplate()->getName().str(), payload->getTemplate()->getName().str() ) );
									break;
								}
								VeterancyLevel v = owner->getVeterancyLevel();
								pui->projectileFireAtObjectOrPosition( nullptr, ai->getTargetPos(), weaponTemplate, weaponTemplate->getProjectileExhaust(v) );
								projectileFired = true;
								//damageInfo.in.m_sourceID = pui->projectileGetLauncherID();
								break;
							}
						}

						//If not, are we dropping a bomb?
						if( !projectileFired )
						{
							//Bomb!
							if( ai->getData()->m_exitPitchRate != 0 )
							{
								//If the payload needs to pitch, do so now.
								Real pitchRate = payload->getPhysics()->getCenterOfMassOffset() * ai->getData()->m_exitPitchRate;
								payload->getPhysics()->setPitchRate( pitchRate );
							}

							//If payload can move independently, order the move. A lot of bombs don't have locomotors,
							//in which case the "start move sound" is played, but nothing else actually happens.
							if( payload->getAIUpdateInterface() )
							{
								payload->getAIUpdateInterface()->aiMoveToPosition( ai->getMoveToPos(), CMD_FROM_AI );
							}

						}
					}
				}
			}

			//Update the counters
			attemptDrops--;
			ai->setVisibleItemsDelivered( ai->getVisibleItemsDelivered() + 1 );
		}
		if( updateSubObjects )
		{
			draw->updateSubObjects();
		}
	}

	return STATE_CONTINUE;
}

//-------------------------------------------------------------------------------------------------
void DeliveringState::onExit( StateExitType ) // Close the doors
{
	Object *owner = getMachineOwner();
	DeliverPayloadAIUpdate *ai = (DeliverPayloadAIUpdate*)owner->getAIUpdateInterface();
	if (ai)
		ai->friend_setFreeToExit(false);

	DEBUG_ASSERTCRASH(m_didOpen, ("Not enough time for the doors to open to drop anything!"));
				/// @todo srj -- for now, this assumes at most one door
	owner->clearAndSetModelConditionState( MODELCONDITION_DOOR_1_OPENING, MODELCONDITION_DOOR_1_CLOSING );
}

//-------------------------------------------------------------------------------------------------
//-------------------------------------------------------------------------------------------------
//-------------------------------------------------------------------------------------------------

// ------------------------------------------------------------------------------------------------
/** CRC */
// ------------------------------------------------------------------------------------------------
void ConsiderNewApproachState::crc( Xfer *xfer )
{
}

// ------------------------------------------------------------------------------------------------
/** Xfer Method */
// ------------------------------------------------------------------------------------------------
void ConsiderNewApproachState::xfer( Xfer *xfer )
{
  // version
  XferVersion currentVersion = 1;
  XferVersion version = currentVersion;
  xfer->xferVersion( &version, currentVersion );

	xfer->xferInt(&m_numberEntriesToState);
}

// ------------------------------------------------------------------------------------------------
/** Load post process */
// ------------------------------------------------------------------------------------------------
void ConsiderNewApproachState::loadPostProcess()
{
}


//-------------------------------------------------------------------------------------------------
StateReturnType ConsiderNewApproachState::onEnter() // Increment local counter o' futility
{
	Object *owner = getMachineOwner();
	DeliverPayloadAIUpdate *ai = (DeliverPayloadAIUpdate*)owner->getAIUpdateInterface();
	if( !ai )
	{
		return STATE_FAILURE;
	}

	++m_numberEntriesToState;

	DEBUG_LOG(("Considering approach #%d...",m_numberEntriesToState));
	if( m_numberEntriesToState > ai->getMaxNumberAttempts() )
	{
		DEBUG_LOG(("Too many approaches! Time to give up."));
		return STATE_FAILURE;
	}

	// ok, play some games here... the pathfinder is pretty dumb about things with big turning radii,
	// so we have to force the issue here... basically, estimate our necessary turning radius
	// based on loco values, move off far enough so we can turn, then head back. (if we just say
	// "head back directly", the code will just keep turning in circles, not realizing that our
	// turning radius is too large for that ever to work.)
	Real minTurnRadius = ai->calcMinTurnRadius(nullptr);

	// how far is "far enough"? we must be at least 2*radius dist away from our target.
	// (we add a little fudge since we may not be able to travel our max speed while
	// turning.)
	const Real DIST_FUDGE = 2.2f;
	Real minReApproachDist = minTurnRadius * DIST_FUDGE;

	const Coord3D* dir = owner->getUnitDirectionVector2D();

	Coord3D reApproachPoint;
	reApproachPoint.x = owner->getPosition()->x + dir->x * minReApproachDist;
	reApproachPoint.y = owner->getPosition()->y + dir->y * minReApproachDist;
	reApproachPoint.z = 0.0f;	// yeah, yeah, should be terrainpos, but doesn't really matter here...

	ai->aiMoveToPosition( &reApproachPoint, CMD_FROM_AI );

	// we allow these guys to go to invalid (ie, off-map) positions
	ai->getCurLocomotor()->setAllowInvalidPosition(true);

	return STATE_CONTINUE;
}

//-------------------------------------------------------------------------------------------------
StateReturnType ConsiderNewApproachState::update() // Success if we should try again, failure if we should give up
{
	Object *owner = getMachineOwner();
	DeliverPayloadAIUpdate *ai = (DeliverPayloadAIUpdate*)owner->getAIUpdateInterface();
	if( !ai )
	{
		return STATE_FAILURE;
	}

	// stay in this state 'till we reach our goal.
	if (ai->getAIStateType() != AI_MOVE_TO)
	{
		return STATE_SUCCESS;
	}

	return STATE_CONTINUE;
}

//-------------------------------------------------------------------------------------------------
void ConsiderNewApproachState::onExit( StateExitType status )
{
	Object *owner = getMachineOwner();
	DeliverPayloadAIUpdate *ai = (DeliverPayloadAIUpdate*)owner->getAIUpdateInterface();
	if( !ai )
	{
		return;
	}

	// go back to normal.
	ai->getCurLocomotor()->setAllowInvalidPosition(true);
}

//-------------------------------------------------------------------------------------------------
//-------------------------------------------------------------------------------------------------
//-------------------------------------------------------------------------------------------------

// ------------------------------------------------------------------------------------------------
/** CRC */
// ------------------------------------------------------------------------------------------------
void RecoverFromOffMapState::crc( Xfer *xfer )
{
}

// ------------------------------------------------------------------------------------------------
/** Xfer Method */
// ------------------------------------------------------------------------------------------------
void RecoverFromOffMapState::xfer( Xfer *xfer )
{
  // version
  XferVersion currentVersion = 1;
  XferVersion version = currentVersion;
  xfer->xferVersion( &version, currentVersion );

	xfer->xferUnsignedInt(&m_reEntryFrame);
}

// ------------------------------------------------------------------------------------------------
/** Load post process */
// ------------------------------------------------------------------------------------------------
void RecoverFromOffMapState::loadPostProcess()
{
}


//-------------------------------------------------------------------------------------------------
StateReturnType RecoverFromOffMapState::onEnter() // Increment local counter o' futility
{
	Object *owner = getMachineOwner();
	DeliverPayloadAIUpdate *ai = (DeliverPayloadAIUpdate*)owner->getAIUpdateInterface();
	if( !ai )
	{
		return STATE_FAILURE;
	}

  // have him hold in place, if possible.
	ai->aiMoveToPosition( owner->getPosition(), CMD_FROM_AI );

  // a little cheesy... make a delay based on turn-radius time to simulate offscreen
  // maneuvering.
  Real timeToTravelThatDist;
	/*Real minTurnRadius =*/ ai->calcMinTurnRadius(&timeToTravelThatDist);
  m_reEntryFrame = TheGameLogic->getFrame() + REAL_TO_INT_CEIL(timeToTravelThatDist);

	// kill its momentum
	PhysicsBehavior* physics = owner->getPhysics();
	physics->resetDynamicPhysics();

	ThePartitionManager->unRegisterObject( owner );
	if( owner->getDrawable() )
		owner->getDrawable()->setDrawableHidden( true );

	return STATE_CONTINUE;
}

//-------------------------------------------------------------------------------------------------
StateReturnType RecoverFromOffMapState::update() // Success if we should try again, failure if we should give up
{
	if (TheGameLogic->getFrame() < m_reEntryFrame)
		return STATE_CONTINUE;

	Object *owner = getMachineOwner();
	DeliverPayloadAIUpdate *ai = (DeliverPayloadAIUpdate*)owner->getAIUpdateInterface();
	if( !ai )
	{
		return STATE_FAILURE;
	}

	ThePartitionManager->registerObject( owner );
	if( owner->getDrawable() )
		owner->getDrawable()->setDrawableHidden( false );

	Coord3D enterCoord = TheTerrainLogic->findClosestEdgePoint( owner->getPosition() );
	if (owner->isAboveTerrain())
		enterCoord.z = owner->getPosition()->z;
	owner->setPosition(&enterCoord);

	Real enterAngle = WWMath::Atan2(ai->getMoveToPos()->y - enterCoord.y, ai->getMoveToPos()->x - enterCoord.x);
	owner->setOrientation(enterAngle);

	PhysicsBehavior* physics = owner->getPhysics();
	physics->resetDynamicPhysics();

	return STATE_SUCCESS;
}

//-------------------------------------------------------------------------------------------------
//-------------------------------------------------------------------------------------------------
//-------------------------------------------------------------------------------------------------

//-------------------------------------------------------------------------------------------------
StateReturnType HeadOffMapState::onEnter() // Give move order out of town
{
	Object *owner = getMachineOwner();
	DeliverPayloadAIUpdate *ai = (DeliverPayloadAIUpdate*)owner->getAIUpdateInterface();
	if( !ai )
	{
		return STATE_FAILURE;
	}

	ai->killDeliveryDecal();

	if ( ai->getData()->m_selfDestructObject ) //Lorenzen... this makes delivery unit pop away like a bubble...
	{
		TheGameLogic->destroyObject( owner );
		return STATE_CONTINUE;
	}

	//Coord3D exitCoord = TheTerrainLogic->findClosestEdgePoint( owner->getPosition() );

	// just keep moving straight ahead till we exit the map.
	Coord3D exitCoord = *owner->getPosition();
	const Coord3D* dir = owner->getUnitDirectionVector2D();

	Region3D terrainExtent;
	TheTerrainLogic->getExtent( &terrainExtent );
	const Real FUDGE = 1.2f;
	Real HUGE_DIST = FUDGE * WWMath::Sqrt(sqr(terrainExtent.hi.x - terrainExtent.lo.x) + sqr(terrainExtent.hi.y - terrainExtent.lo.y));

	exitCoord.x += dir->x * HUGE_DIST;
	exitCoord.y += dir->y * HUGE_DIST;

	ai->getCurLocomotor()->setAllowInvalidPosition(true);
	ai->getCurLocomotor()->setUltraAccurate(true);	// set ultra-accurate just so AI won't try to adjust our dest
	ai->aiMoveToPosition( &exitCoord, CMD_FROM_AI );

		// once we get into head-off-map state, we're done... don't respond to anything else.
		// this addresses the bug where a plane delivering team "foo" hasn't made it off the map
		// before all of team "foo" lands, whereupon team "foo" is given a script command to
		// (say) move to a given point... and since the cargo plane might be a member of "foo"
		// it would respond to said command, which sucks and is confusing. might be better
		// to have these guys generally ignore most commands, but this is pretty safe, in that
		// AFAIK nothing with deliverpayload should ever respond to anything, not even IDLE,
		// once they start heading off the map. (srj)
	ai->friend_setAcceptingCommands(false);


  owner->getUnitDirectionVector3D( facingDirectionUponDelivery );

	return STATE_CONTINUE;
}

//-------------------------------------------------------------------------------------------------
StateReturnType HeadOffMapState::update()
{
	Object *owner = getMachineOwner();
	DeliverPayloadAIUpdate *ai = (DeliverPayloadAIUpdate*)owner->getAIUpdateInterface();
	if( !ai )
	{
		return STATE_FAILURE;
	}

	if (ai->isOffMap())
		return STATE_SUCCESS;

  // greasy as this hack seems... if terrain or objects or whatever have turned me away from the map-edge that I had first headed for,...
  //I blow up, rather than face eternally spinning on the point of a mineret or derrick or something awful.
  if ( owner->getPhysics()->getTurning() != 0 )
  {
    Coord3D currentDirection;
    owner->getUnitDirectionVector3D( currentDirection );
  	Real dot = facingDirectionUponDelivery.x * currentDirection.x
             + facingDirectionUponDelivery.y * currentDirection.y
             + facingDirectionUponDelivery.z * currentDirection.z;

    if ( dot < 0.3f )
      owner->kill();
  }



//  Coord3D pos = *owner->getPosition();
//
//  if( TheTerrainLogic->getGroundHeight( pos->x, pos,y ) )


	return STATE_CONTINUE;
}


//-------------------------------------------------------------------------------------------------
//-------------------------------------------------------------------------------------------------
//-------------------------------------------------------------------------------------------------

//-------------------------------------------------------------------------------------------------
StateReturnType CleanUpState::onEnter() // Delete my successful butt
{
	if( getMachineOwner()->getContain() )
	{
		DEBUG_ASSERTCRASH(getMachineOwner()->getContain()->getContainCount() == 0, ("did not drop all items!"));
	}

	Object *owner = getMachineOwner();
	TheGameLogic->destroyObject( owner );

	return STATE_CONTINUE;
}
```
