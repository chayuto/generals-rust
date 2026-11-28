# Translation Packet `PKT-328`: `FirestormDynamicGeometryInfoUpdate`

## 1. Compartmentalization & Routing Metadata
- **Packet ID:** `PKT-328`
- **Work Package:** `WP-5.4` (Phase 5)
- **Complexity & Assigned Tier:** Class `C2` -> `tier:1b-fast`
- **Environment Access:** `env:ephemeral-web`
- **FFI Seam Pattern:** Pattern 3: RustBehaviorModuleAdapter
- **Allowed Rust Output File:** `crates/zh_logic/src/modules/update/firestorm_dynamic_geometry_info_update.rs` *(Plus removing `#[ignore]` in the corresponding `crates/zh_logic/tests/golden_*.rs` test file; do not modify other files)*
- **Mandatory V&V Gates:** `V1, V2-Golden, V2-FFI, V3, V4`
- **Local / Ephemeral-Web Verification Commands:**
  ```bash
  python3 scripts/lint_determinism.py && cargo test --workspace
  ```

## 2. AST/Source-Extracted Determinism Invariants
- **Direct Engine `#include` Dependencies (15):**
  - `Common/Geometry.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/Common/Geometry.h`
  - `Common/Player.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/Common/Player.h`
  - `Common/Xfer.h` -> `vendor/GeneralsX/Core/GameEngine/Include/Common/Xfer.h`
  - `GameClient/FXList.h` -> `vendor/GeneralsX/Core/GameEngine/Include/GameClient/FXList.h`
  - `GameClient/GameClient.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameClient/GameClient.h`
  - `GameClient/InGameUI.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameClient/InGameUI.h`
  - `GameClient/ParticleSys.h` -> `vendor/GeneralsX/Core/GameEngine/Include/GameClient/ParticleSys.h`
  - `GameLogic/Damage.h` -> `vendor/GeneralsX/Core/GameEngine/Include/GameLogic/Damage.h`
  - `GameLogic/GameLogic.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/GameLogic.h`
  - `GameLogic/Module/DynamicGeometryInfoUpdate.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Module/DynamicGeometryInfoUpdate.h`
  - `GameLogic/Module/FirestormDynamicGeometryInfoUpdate.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Module/FirestormDynamicGeometryInfoUpdate.h`
  - `GameLogic/Object.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Object.h`
  - `GameLogic/PartitionManager.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/PartitionManager.h`
  - `GameLogic/TerrainLogic.h` -> `vendor/GeneralsX/Core/GameEngine/Include/GameLogic/TerrainLogic.h`
  - `PreRTS.h`
- **INI `FieldParse` Table Entries (22):**
  - `"DelayBetweenDamageFrames" => INI::parseDurationReal`
  - `"DamageAmount" => INI::parseReal`
  - `"MaxHeightForDamage" => INI::parseReal`
  - `"ParticleSystem1" => INI::parseParticleSystemTemplate`
  - `"ParticleSystem2" => INI::parseParticleSystemTemplate`
  - `"ParticleSystem3" => INI::parseParticleSystemTemplate`
  - `"ParticleSystem4" => INI::parseParticleSystemTemplate`
  - `"ParticleSystem5" => INI::parseParticleSystemTemplate`
  - `"ParticleSystem6" => INI::parseParticleSystemTemplate`
  - `"ParticleSystem7" => INI::parseParticleSystemTemplate`
  - `"ParticleSystem8" => INI::parseParticleSystemTemplate`
  - `"ParticleSystem9" => INI::parseParticleSystemTemplate`
  - `"ParticleSystem10" => INI::parseParticleSystemTemplate`
  - `"ParticleSystem11" => INI::parseParticleSystemTemplate`
  - `"ParticleSystem12" => INI::parseParticleSystemTemplate`
  - `"ParticleSystem13" => INI::parseParticleSystemTemplate`
  - `"ParticleSystem14" => INI::parseParticleSystemTemplate`
  - `"ParticleSystem15" => INI::parseParticleSystemTemplate`
  - `"ParticleSystem16" => INI::parseParticleSystemTemplate`
  - `"FXList" => INI::parseFXList`
  - `"ParticleOffsetZ" => INI::parseReal`
  - `"ScorchSize" => INI::parseReal`
- **`Snapshot::crc` / `Snapshot::xfer` Serialization Sequence (5 calls — preserve order identically):**
  1. `xferVersion( &version, currentVersion )`
  2. `xferUser( m_myParticleSystemID, sizeof( ParticleSystemID ) * MAX_FIRESTORM_SYSTEMS )`
  3. `xferBool( &m_effectsFired )`
  4. `xferBool( &m_scorchPlaced )`
  5. `xferUnsignedInt( &m_lastDamageFrame )`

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
- `zh_logic::modules::update::demo_trap_update`: `DemoTrapUpdate`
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
- `zh_logic::modules::update::sticky_bomb_update`: `StickyBombUpdate`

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

### `GeneralsMD/Code/GameEngine/Include/GameLogic/Module/FirestormDynamicGeometryInfoUpdate.h`
```cpp
// FILE: FirestormDynamicGeometryInfoUpdate.h //////////////////////////////////////////////////////////////////////////
// Author: Graham Smallwood, April 2002
// Desc:   Update module adds the molestation of a particle system to Geometry changing
///////////////////////////////////////////////////////////////////////////////////////////////////

#pragma once

// INCLUDES ///////////////////////////////////////////////////////////////////////////////////////
#include "Common/Geometry.h"
#include "GameLogic/Module/DynamicGeometryInfoUpdate.h"

// ------------------------------------------------------------------------------------------------
enum { MAX_FIRESTORM_SYSTEMS = 16 };

// FORWARD REFERENCES /////////////////////////////////////////////////////////////////////////////
class ParticleSystemTemplate;

class FirestormDynamicGeometryInfoUpdateModuleData : public DynamicGeometryInfoUpdateModuleData
{
public:

	FirestormDynamicGeometryInfoUpdateModuleData();
	static void buildFieldParse(MultiIniFieldParse& p);

	const FXList *m_fxList;
	const ParticleSystemTemplate *m_particleSystem[ MAX_FIRESTORM_SYSTEMS ];
	Real m_particleOffsetZ;
	Real m_scorchSize;
	Real m_delayBetweenDamageFrames;
	Real m_damageAmount;
	Real m_maxHeightForDamage;	// things higher than this above us take no damage

};

//-------------------------------------------------------------------------------------------------
/** The default	update module */
//-------------------------------------------------------------------------------------------------
class FirestormDynamicGeometryInfoUpdate : public DynamicGeometryInfoUpdate
{

	MEMORY_POOL_GLUE_WITH_USERLOOKUP_CREATE( FirestormDynamicGeometryInfoUpdate, "FirestormDynamicGeometryInfoUpdate" )
	MAKE_STANDARD_MODULE_MACRO_WITH_MODULE_DATA( FirestormDynamicGeometryInfoUpdate, FirestormDynamicGeometryInfoUpdateModuleData );

public:

	FirestormDynamicGeometryInfoUpdate( Thing *thing, const ModuleData* moduleData );
	// virtual destructor prototype provided by memory pool declaration

	virtual UpdateSleepTime update() override;

protected:

	void doDamageScan();

	ParticleSystemID m_myParticleSystemID[ MAX_FIRESTORM_SYSTEMS ];
	Bool m_effectsFired;							///< TRUE once the effects have been fired off
	Bool m_scorchPlaced;							///< TRUE once we have placed the scorch mark
	UnsignedInt m_lastDamageFrame;		///< frame we last did damage on
};
```

### `GeneralsMD/Code/GameEngine/Source/GameLogic/Object/Update/FirestormDynamicGeometryInfoUpdate.cpp`
```cpp
// FILE: FirestormDynamicGeometryInfoUpdate.cpp //////////////////////////////////////////////////////////////////////////
// Author: Graham Smallwood, April 2002
// Desc:   Update module adds the molestation of a particle system to Geometry changing
///////////////////////////////////////////////////////////////////////////////////////////////////

// INCLUDES ///////////////////////////////////////////////////////////////////////////////////////
#include "PreRTS.h"	// This must go first in EVERY cpp file in the GameEngine

#include "Common/Player.h"
#include "Common/Xfer.h"

#include "GameClient/GameClient.h"
#include "GameClient/InGameUI.h"
#include "GameClient/FXList.h"
#include "GameClient/ParticleSys.h"

#include "GameLogic/Damage.h"
#include "GameLogic/GameLogic.h"
#include "GameLogic/Object.h"
#include "GameLogic/PartitionManager.h"
#include "GameLogic/TerrainLogic.h"
#include "GameLogic/Module/FirestormDynamicGeometryInfoUpdate.h"

//-------------------------------------------------------------------------------------------------
//-------------------------------------------------------------------------------------------------
FirestormDynamicGeometryInfoUpdateModuleData::FirestormDynamicGeometryInfoUpdateModuleData() : DynamicGeometryInfoUpdateModuleData()
{

	for( Int i = 0; i < MAX_FIRESTORM_SYSTEMS; i++ )
		m_particleSystem[ i ] = nullptr;
	m_fxList = nullptr;
	m_particleOffsetZ = 0.0f;
	m_scorchSize = 0.0f;
	m_delayBetweenDamageFrames = 0.0f;
	m_damageAmount = 0.0f;
	m_maxHeightForDamage = 20.0f;

}

//-------------------------------------------------------------------------------------------------
/*static*/ void FirestormDynamicGeometryInfoUpdateModuleData::buildFieldParse(MultiIniFieldParse& p)
{
	DynamicGeometryInfoUpdateModuleData::buildFieldParse(p);

	static const FieldParse dataFieldParse[] =
	{
		{ "DelayBetweenDamageFrames", INI::parseDurationReal, nullptr, offsetof( FirestormDynamicGeometryInfoUpdateModuleData, m_delayBetweenDamageFrames ) },
		{ "DamageAmount", INI::parseReal, nullptr, offsetof( FirestormDynamicGeometryInfoUpdateModuleData, m_damageAmount ) },
		{ "MaxHeightForDamage", INI::parseReal, nullptr, offsetof( FirestormDynamicGeometryInfoUpdateModuleData, m_maxHeightForDamage ) },
		{ "ParticleSystem1", INI::parseParticleSystemTemplate, nullptr, offsetof( FirestormDynamicGeometryInfoUpdateModuleData, m_particleSystem[ 0 ] ) },
		{ "ParticleSystem2", INI::parseParticleSystemTemplate, nullptr, offsetof( FirestormDynamicGeometryInfoUpdateModuleData, m_particleSystem[ 1 ] ) },
		{ "ParticleSystem3", INI::parseParticleSystemTemplate, nullptr, offsetof( FirestormDynamicGeometryInfoUpdateModuleData, m_particleSystem[ 2 ] ) },
		{ "ParticleSystem4", INI::parseParticleSystemTemplate, nullptr, offsetof( FirestormDynamicGeometryInfoUpdateModuleData, m_particleSystem[ 3 ] ) },
		{ "ParticleSystem5", INI::parseParticleSystemTemplate, nullptr, offsetof( FirestormDynamicGeometryInfoUpdateModuleData, m_particleSystem[ 4 ] ) },
		{ "ParticleSystem6", INI::parseParticleSystemTemplate, nullptr, offsetof( FirestormDynamicGeometryInfoUpdateModuleData, m_particleSystem[ 5 ] ) },
		{ "ParticleSystem7", INI::parseParticleSystemTemplate, nullptr, offsetof( FirestormDynamicGeometryInfoUpdateModuleData, m_particleSystem[ 6 ] ) },
		{ "ParticleSystem8", INI::parseParticleSystemTemplate, nullptr, offsetof( FirestormDynamicGeometryInfoUpdateModuleData, m_particleSystem[ 7 ] ) },
		{ "ParticleSystem9", INI::parseParticleSystemTemplate, nullptr, offsetof( FirestormDynamicGeometryInfoUpdateModuleData, m_particleSystem[ 8 ] ) },
		{ "ParticleSystem10", INI::parseParticleSystemTemplate, nullptr, offsetof( FirestormDynamicGeometryInfoUpdateModuleData, m_particleSystem[ 9 ] ) },
		{ "ParticleSystem11", INI::parseParticleSystemTemplate, nullptr, offsetof( FirestormDynamicGeometryInfoUpdateModuleData, m_particleSystem[ 10 ] ) },
		{ "ParticleSystem12", INI::parseParticleSystemTemplate, nullptr, offsetof( FirestormDynamicGeometryInfoUpdateModuleData, m_particleSystem[ 11 ] ) },
		{ "ParticleSystem13", INI::parseParticleSystemTemplate, nullptr, offsetof( FirestormDynamicGeometryInfoUpdateModuleData, m_particleSystem[ 12 ] ) },
		{ "ParticleSystem14", INI::parseParticleSystemTemplate, nullptr, offsetof( FirestormDynamicGeometryInfoUpdateModuleData, m_particleSystem[ 13 ] ) },
		{ "ParticleSystem15", INI::parseParticleSystemTemplate, nullptr, offsetof( FirestormDynamicGeometryInfoUpdateModuleData, m_particleSystem[ 14 ] ) },
		{ "ParticleSystem16", INI::parseParticleSystemTemplate, nullptr, offsetof( FirestormDynamicGeometryInfoUpdateModuleData, m_particleSystem[ 15 ] ) },
		{ "FXList",		INI::parseFXList, nullptr, offsetof( FirestormDynamicGeometryInfoUpdateModuleData, m_fxList ) },
		{ "ParticleOffsetZ", INI::parseReal, nullptr, offsetof( FirestormDynamicGeometryInfoUpdateModuleData, m_particleOffsetZ ) },
		{ "ScorchSize", INI::parseReal, nullptr, offsetof( FirestormDynamicGeometryInfoUpdateModuleData, m_scorchSize ) },
		{ nullptr, nullptr, nullptr, 0 }
	};
	p.add(dataFieldParse);
}

//-------------------------------------------------------------------------------------------------
FirestormDynamicGeometryInfoUpdate::FirestormDynamicGeometryInfoUpdate( Thing *thing, const ModuleData* moduleData ) : DynamicGeometryInfoUpdate( thing, moduleData )
{

	for( Int i = 0; i < MAX_FIRESTORM_SYSTEMS; i++ )
		m_myParticleSystemID[ i ] = INVALID_PARTICLE_SYSTEM_ID;
	m_effectsFired = FALSE;
	m_scorchPlaced = FALSE;
	m_lastDamageFrame = 0;

}

//-------------------------------------------------------------------------------------------------
//-------------------------------------------------------------------------------------------------
FirestormDynamicGeometryInfoUpdate::~FirestormDynamicGeometryInfoUpdate()
{
}

//-------------------------------------------------------------------------------------------------
/** The update callback. */
//-------------------------------------------------------------------------------------------------
UpdateSleepTime FirestormDynamicGeometryInfoUpdate::update()
{

	// extend functionality
	DynamicGeometryInfoUpdate::update();

	// get out of here if we haven't fired yet
	if( m_startingDelayCountdown > 0 )
		return UPDATE_SLEEP_NONE;

	// get the module data
	const FirestormDynamicGeometryInfoUpdateModuleData *modData = getFirestormDynamicGeometryInfoUpdateModuleData();

	// start effects for the first time
	if( m_effectsFired == FALSE )
	{
		ParticleSystem *sys;

		//
		// construct a position to play the particle effects ... that is on the ground, but
		// note that we add a small amount to it to avoid particles from the system (especially
		// flat XY particles) from popping up through the terrain
		//
		Coord3D pos;
		pos.x = getObject()->getPosition()->x;
		pos.y = getObject()->getPosition()->y;
		pos.z = modData->m_particleOffsetZ + TheTerrainLogic->getGroundHeight( pos.x, pos.y );

		// do the particle systems
		for( Int i = 0; i < MAX_FIRESTORM_SYSTEMS; i++ )
		{

			sys = TheParticleSystemManager->createParticleSystem( modData->m_particleSystem[ i ] );
			if( sys )
			{

				sys->setPosition( &pos );
				m_myParticleSystemID[ i ] = sys->getSystemID();

			}

		}

		// do the FX list
		FXList::doFXObj( modData->m_fxList, getObject() );

		// effects have been fired
		m_effectsFired = TRUE;

		getObject()->getControllingPlayer()->getAcademyStats()->recordFirestormCreated();

	}

	//
	// Parent goes first, and we use part of what he did to alter our bound particle system
	// get and update our running particle system if we have one
	//
	for( Int i = 0; i < MAX_FIRESTORM_SYSTEMS; i++ )
	{

		if( m_myParticleSystemID[ i ] )
		{
			ParticleSystem *sys = TheParticleSystemManager->findParticleSystem( m_myParticleSystemID[ i ] );

			if( sys )
			{
				ParticleSystemInfo::EmissionVolumeType type = sys->getEmisionVolumeType();

				if( type == ParticleSystemInfo::EmissionVolumeType::SPHERE )
					sys->setEmissionVolumeSphereRadius( getObject()->getGeometryInfo().getMajorRadius() );
				else if( type == ParticleSystemInfo::EmissionVolumeType::CYLINDER )
					sys->setEmissionVolumeCylinderRadius( getObject()->getGeometryInfo().getMajorRadius() );

			}
			else
			{

				// this system not found (it probably died)... stop trying to find it in the future
				m_myParticleSystemID[ i ] = INVALID_PARTICLE_SYSTEM_ID;

			}

		}

	}

	// when we first start running backward ... make a scorch mark
	if( m_switchedDirections == TRUE && m_scorchPlaced == FALSE )
	{

		TheGameClient->addScorch( getObject()->getPosition(), modData->m_scorchSize, SCORCH_1 );
		m_scorchPlaced = TRUE;

	}

	// scan and do some damage every once in a while
	if( TheGameLogic->getFrame() - m_lastDamageFrame >= modData->m_delayBetweenDamageFrames )
	{

		doDamageScan();
		m_lastDamageFrame = TheGameLogic->getFrame();

	}

	return UPDATE_SLEEP_NONE;
}

// ------------------------------------------------------------------------------------------------
// ------------------------------------------------------------------------------------------------
void FirestormDynamicGeometryInfoUpdate::doDamageScan()
{

	// get the module data
	const FirestormDynamicGeometryInfoUpdateModuleData *modData = getFirestormDynamicGeometryInfoUpdateModuleData();

	// get the object and position
	Object *firestorm = getObject();
	const Coord3D *firestormPos = firestorm->getPosition();

	// setup a damage info structure to do some damage
	DamageInfo damageInfo;
	damageInfo.in.m_damageType = DAMAGE_FLAME;
	damageInfo.in.m_deathType = DEATH_BURNED;
	damageInfo.in.m_sourceID = firestorm->getID();
	damageInfo.in.m_amount = modData->m_damageAmount;

	// get the current bounding circle size for the firestorm
	Real boundingCircle = firestorm->getGeometryInfo().getBoundingCircleRadius();

	// scan objects around us and do damage to objects we have "passed over"
	if( boundingCircle )
	{
		ObjectIterator *iter = ThePartitionManager->iterateObjectsInRange( firestormPos,
																																			 boundingCircle,
																																			 FROM_BOUNDINGSPHERE_2D,
																																			 nullptr );
		MemoryPoolObjectHolder hold( iter );
		Object *other;
		for( other = iter->first(); other; other = iter->next() )
		{
			// it's too high above us. skip it.
			if (other->getPosition()->z > firestorm->getPosition()->z + modData->m_maxHeightForDamage)
				continue;

			// do damage
			other->attemptDamage( &damageInfo );

		}

	}

}

// ------------------------------------------------------------------------------------------------
/** CRC */
// ------------------------------------------------------------------------------------------------
void FirestormDynamicGeometryInfoUpdate::crc( Xfer *xfer )
{

	// extend base class
	DynamicGeometryInfoUpdate::crc( xfer );

}

// ------------------------------------------------------------------------------------------------
/** Xfer method
	* Version Info:
	* 1: Initial version */
// ------------------------------------------------------------------------------------------------
void FirestormDynamicGeometryInfoUpdate::xfer( Xfer *xfer )
{

	// version
	XferVersion currentVersion = 1;
	XferVersion version = currentVersion;
	xfer->xferVersion( &version, currentVersion );

	// extend base class
	DynamicGeometryInfoUpdate::xfer( xfer );

	// particle system ids
	xfer->xferUser( m_myParticleSystemID, sizeof( ParticleSystemID ) * MAX_FIRESTORM_SYSTEMS );

	// effects fired
	xfer->xferBool( &m_effectsFired );

	// scorch placed
	xfer->xferBool( &m_scorchPlaced );

	// last damage frame
	xfer->xferUnsignedInt( &m_lastDamageFrame );

}

// ------------------------------------------------------------------------------------------------
/** Load post process */
// ------------------------------------------------------------------------------------------------
void FirestormDynamicGeometryInfoUpdate::loadPostProcess()
{

	// extend base class
	DynamicGeometryInfoUpdate::loadPostProcess();

}
```
