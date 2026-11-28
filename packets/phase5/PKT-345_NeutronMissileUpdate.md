# Translation Packet `PKT-345`: `NeutronMissileUpdate`

## 1. Compartmentalization & Routing Metadata
- **Packet ID:** `PKT-345`
- **Work Package:** `WP-5.4` (Phase 5)
- **Complexity & Assigned Tier:** Class `C2` -> `tier:1b-fast`
- **Environment Access:** `env:ephemeral-web`
- **FFI Seam Pattern:** Pattern 3: RustBehaviorModuleAdapter
- **Allowed Rust Output File:** `crates/zh_logic/src/modules/update/neutron_missile_update.rs` *(Plus removing `#[ignore]` in the corresponding `crates/zh_logic/tests/golden_*.rs` test file; do not modify other files)*
- **Mandatory V&V Gates:** `V1, V2-Golden, V2-FFI, V3, V4`
- **Local / Ephemeral-Web Verification Commands:**
  ```bash
  python3 scripts/lint_determinism.py && cargo test --workspace
  ```

## 2. AST/Source-Extracted Determinism Invariants
- **Direct Engine `#include` Dependencies (25):**
  - `Common/GameState.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/Common/GameState.h`
  - `Common/GameType.h` -> `vendor/GeneralsX/Core/GameEngine/Include/Common/GameType.h`
  - `Common/GlobalData.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/Common/GlobalData.h`
  - `Common/INI.h` -> `vendor/GeneralsX/Core/GameEngine/Include/Common/INI.h`
  - `Common/RandomValue.h` -> `vendor/GeneralsX/Core/GameEngine/Include/Common/RandomValue.h`
  - `Common/Thing.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/Common/Thing.h`
  - `Common/ThingTemplate.h` -> `vendor/GeneralsX/Core/GameEngine/Include/Common/ThingTemplate.h`
  - `Common/Xfer.h` -> `vendor/GeneralsX/Core/GameEngine/Include/Common/Xfer.h`
  - `GameClient/Drawable.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameClient/Drawable.h`
  - `GameClient/FXList.h` -> `vendor/GeneralsX/Core/GameEngine/Include/GameClient/FXList.h`
  - `GameClient/InGameUI.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameClient/InGameUI.h`
  - `GameClient/ParticleSys.h` -> `vendor/GeneralsX/Core/GameEngine/Include/GameClient/ParticleSys.h`
  - `GameClient/RadiusDecal.h` -> `vendor/GeneralsX/Core/GameEngine/Include/GameClient/RadiusDecal.h`
  - `GameLogic/ExperienceTracker.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/ExperienceTracker.h`
  - `GameLogic/GameLogic.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/GameLogic.h`
  - `GameLogic/Module/AIUpdate.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Module/AIUpdate.h`
  - `GameLogic/Module/DieModule.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Module/DieModule.h`
  - `GameLogic/Module/NeutronMissileUpdate.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Module/NeutronMissileUpdate.h`
  - `GameLogic/Module/PhysicsUpdate.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Module/PhysicsUpdate.h`
  - `GameLogic/Module/UpdateModule.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Module/UpdateModule.h`
  - `GameLogic/Object.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Object.h`
  - `GameLogic/PartitionManager.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/PartitionManager.h`
  - `GameLogic/TerrainLogic.h` -> `vendor/GeneralsX/Core/GameEngine/Include/GameLogic/TerrainLogic.h`
  - `PreRTS.h`
  - `WWMath/matrix3d.h`
- **Implemented Module Facets (2):**
  - `DieModuleInterface* getDie()`
  - `ProjectileUpdateInterface* getProjectileUpdateInterface()`
- **INI `FieldParse` Table Entries (13):**
  - `"DistanceToTravelBeforeTurning" => INI::parseReal`
  - `"MaxTurnRate" => INI::parseAngularVelocityReal`
  - `"ForwardDamping" => INI::parseReal`
  - `"RelativeSpeed" => INI::parseReal`
  - `"TargetFromDirectlyAbove" => INI::parseReal`
  - `"LaunchFX" => INI::parseFXList`
  - `"SpecialSpeedTime" => INI::parseDurationUnsignedInt`
  - `"SpecialSpeedHeight" => INI::parseReal`
  - `"SpecialAccelFactor" => INI::parseReal`
  - `"SpecialJitterDistance" => INI::parseReal`
  - `"IgnitionFX" => INI::parseFXList`
  - `"DeliveryDecal" => RadiusDecalTemplate::parseRadiusDecalTemplate`
  - `"DeliveryDecalRadius" => INI::parseReal`
- **`Snapshot::crc` / `Snapshot::xfer` Serialization Sequence (17 calls — preserve order identically):**
  1. `xferVersion( &version, currentVersion )`
  2. `xferUser( &m_state, sizeof( MissileStateType ) )`
  3. `xferCoord3D( &m_targetPos )`
  4. `xferCoord3D( &m_intermedPos )`
  5. `xferObjectID( &m_launcherID )`
  6. `xferUser( &m_attach_wslot, sizeof( WeaponSlotType ) )`
  7. `xferInt( &m_attach_specificBarrelToUse )`
  8. `xferCoord3D( &m_accel )`
  9. `xferCoord3D( &m_vel )`
  10. `xferUnsignedInt( &m_stateTimestamp )`
  11. `xferBool( &m_isLaunched )`
  12. `xferBool( &m_isArmed )`
  13. `xferReal( &m_noTurnDistLeft )`
  14. `xferBool( &m_reachedIntermediatePos )`
  15. `xferUnsignedInt( &m_frameAtLaunch )`
  16. `xferReal( &m_heightAtLaunch )`
  17. `xferAsciiString( &name )`
- **PRNG Calls (2 — preserve call order & `lo >= hi` no-advance guard):**
  - `GameLogicRandomValueReal(-1.0, 1.0)`
  - `GameLogicRandomValueReal(-1.0, 1.0)`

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
- `zh_logic::modules::update::neutron_missile_slow_death_update`: `MAX_NEUTRON_BLASTS`, `BlastInfo`, `NeutronBlasts`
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
- `zh_logic::modules::update::supply_center_dock_update`: `SupplyCenterDockUpdateModuleData`, `SupplyCenterDockUpdate`
- `zh_logic::modules::update::supply_center_production_exit_update`: `SupplyCenterProductionExitUpdateModuleData`, `SupplyCenterProductionExitUpdate`
- `zh_logic::modules::update::supply_truck_ai_update`: `ST_IDLE`, `ST_BUSY`, `ST_WANTING`, `ST_REGROUPING`, `ST_DOCKING`, `SupplyTruckAi`
- `zh_logic::modules::update::supply_warehouse_dock_update`: `SupplyWarehouseDockUpdateModuleData`, `SupplyWarehouseDockUpdate`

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

### `GeneralsMD/Code/GameEngine/Include/GameLogic/Module/NeutronMissileUpdate.h`
```cpp
// FILE:		NeutronMissileUpdate.h
// Author:	Michael S. Booth, December 2001
// Desc:		Missile behavior

#pragma once

#include "GameClient/RadiusDecal.h"
#include "Common/GameType.h"
#include "Common/GlobalData.h"
#include "GameLogic/Module/UpdateModule.h"
#include "GameLogic/Module/DieModule.h"
#include "Common/INI.h"
#include "WWMath/matrix3d.h"

enum ParticleSystemID CPP_11(: Int);
class FXList;

//-------------------------------------------------------------------------------------------------
class NeutronMissileUpdateModuleData : public UpdateModuleData
{
public:
	Real					m_initialDist;
	Real					m_maxTurnRate;
	Real					m_forwardDamping;
	Real					m_relativeSpeed;
	Real					m_targetFromDirectlyAbove;	///< aim first for dest+offset, then dest
	Real					m_specialAccelFactor;
	UnsignedInt		m_specialSpeedTime;
	Real					m_specialSpeedHeight;
	Real					m_specialJitterDistance;
	const FXList*	m_launchFX;			///< FXList to do when missile 'launches'
	const FXList*	m_ignitionFX;			///< FXList to do when missile 'ignites'
	RadiusDecalTemplate	m_deliveryDecalTemplate;
	Real					m_deliveryDecalRadius;

	NeutronMissileUpdateModuleData();

	static void buildFieldParse(MultiIniFieldParse& p);

};

//-------------------------------------------------------------------------------------------------
/**
 * This module encapsulates missile behavior.
 */
class NeutronMissileUpdate : public UpdateModule,
	public DieModuleInterface,
	public ProjectileUpdateInterface
{
	MEMORY_POOL_GLUE_WITH_USERLOOKUP_CREATE( NeutronMissileUpdate, "NeutronMissileUpdate" )
	MAKE_STANDARD_MODULE_MACRO_WITH_MODULE_DATA( NeutronMissileUpdate, NeutronMissileUpdateModuleData );

public:
	NeutronMissileUpdate( Thing *thing, const ModuleData* moduleData );

	static Int getInterfaceMask() { return UpdateModule::getInterfaceMask() | (MODULEINTERFACE_DIE); }

	// BehaviorModule
	virtual DieModuleInterface* getDie() override { return this; }

	// DieModuleInterface
	virtual void onDie( const DamageInfo *damageInfo ) override;

	virtual ProjectileUpdateInterface* getProjectileUpdateInterface() override { return this; }

	enum MissileStateType
	{
		PRELAUNCH,
		LAUNCH,			///< released from plane, falling
		ATTACK,			///< fly toward victim
		DEAD
	};

	virtual void projectileLaunchAtObjectOrPosition(const Object *victim, const Coord3D* victimPos, const Object *launcher, WeaponSlotType wslot, Int specificBarrelToUse, const WeaponTemplate* detWeap, const ParticleSystemTemplate* exhaustSysOverride) override;
	virtual void projectileFireAtObjectOrPosition( const Object *victim, const Coord3D *victimPos, const WeaponTemplate *detWeap, const ParticleSystemTemplate* exhaustSysOverride ) override;
	virtual Bool projectileIsArmed() const override { return m_isArmed; }											///< return true if the missile is armed and ready to explode
	virtual ObjectID projectileGetLauncherID() const override { return m_launcherID; }				///< Return firer of missile. Returns 0 if not yet fired.
	virtual Bool projectileHandleCollision( Object *other ) override;
	virtual const Coord3D *getVelocity() const { return &m_vel; }		///< get current velocity
	virtual void setFramesTillCountermeasureDiversionOccurs( UnsignedInt frames ) override {}
	virtual void projectileNowJammed() override {}

	virtual UpdateSleepTime update() override;
	virtual void onDelete() override;

private:

	MissileStateType m_state;						///< the behavior state of the missile
	Coord3D m_targetPos;								///< the position of the target
	Coord3D m_intermedPos;

	ObjectID m_launcherID;							///< ID of object that launched us (zero if not yet launched)
	WeaponSlotType m_attach_wslot;			///< where to fire the missile from
	Int m_attach_specificBarrelToUse;							///< where to fire the missile from

	Coord3D m_accel;
	Coord3D m_vel;

	UnsignedInt m_stateTimestamp;				///< time of state change
	Bool m_isLaunched;
	Bool m_isArmed;											///< if true, missile will explode on contact
	Real m_noTurnDistLeft;				///< when zero, ok to start turning
	Bool m_reachedIntermediatePos;
	UnsignedInt m_frameAtLaunch;
	Real m_heightAtLaunch;
	RadiusDecal	m_deliveryDecal;

	const ParticleSystemTemplate* m_exhaustSysTmpl;

	void doLaunch();							///< implement LAUNCH state
	void doAttack();							///< implement ATTACK state
	void detonate();												///< blow it up. (usually only called by MissileCollide)


};
```

### `GeneralsMD/Code/GameEngine/Source/GameLogic/Object/Update/NeutronMissileUpdate.cpp`
```cpp
// FILE: NeutronMissileUpdate.cpp
// Author: Michael S. Booth, December 2001
// Desc:   Implementation of missile behavior

#include "PreRTS.h"	// This must go first in EVERY cpp file in the GameEngine

#include "Common/GameState.h"
#include "Common/Thing.h"
#include "Common/ThingTemplate.h"
#include "Common/RandomValue.h"
#include "Common/Xfer.h"

#include "GameLogic/ExperienceTracker.h"
#include "GameLogic/GameLogic.h"
#include "GameLogic/TerrainLogic.h"
#include "GameLogic/Object.h"
#include "GameLogic/PartitionManager.h"
#include "GameLogic/Module/NeutronMissileUpdate.h"
#include "GameLogic/Module/AIUpdate.h"
#include "GameLogic/Module/PhysicsUpdate.h"

#include "GameClient/Drawable.h"
#include "GameClient/FXList.h"
#include "GameClient/InGameUI.h"
#include "GameClient/ParticleSys.h"

static const Real STRAIGHT_DOWN_SLOW_FACTOR = 0.5f;

//-----------------------------------------------------------------------------
//-----------------------------------------------------------------------------
//-----------------------------------------------------------------------------

//-----------------------------------------------------------------------------
NeutronMissileUpdateModuleData::NeutronMissileUpdateModuleData()
{
	m_initialDist = 0.0f;
	m_maxTurnRate = 999.0f;
	m_forwardDamping = 0;
	m_relativeSpeed = 1.0f;
	m_targetFromDirectlyAbove = 0.0f;
	m_ignitionFX = nullptr;
	m_launchFX = nullptr;
	m_specialAccelFactor = 1.0f;
	m_specialSpeedTime = 0;
	m_specialSpeedHeight = 0.0f;
	m_specialJitterDistance = 0.0f;
	m_deliveryDecalRadius = 0;
}

//-----------------------------------------------------------------------------
void NeutronMissileUpdateModuleData::buildFieldParse(MultiIniFieldParse& p)
{
  UpdateModuleData::buildFieldParse(p);

	static const FieldParse dataFieldParse[] =
	{
		{ "DistanceToTravelBeforeTurning",	INI::parseReal,		nullptr, offsetof( NeutronMissileUpdateModuleData, m_initialDist ) },
		{ "MaxTurnRate",			INI::parseAngularVelocityReal,		nullptr, offsetof( NeutronMissileUpdateModuleData, m_maxTurnRate ) },
		{ "ForwardDamping",		INI::parseReal,		nullptr, offsetof( NeutronMissileUpdateModuleData, m_forwardDamping ) },
		{ "RelativeSpeed",		INI::parseReal,		nullptr, offsetof( NeutronMissileUpdateModuleData, m_relativeSpeed ) },
		{ "TargetFromDirectlyAbove",		INI::parseReal,		nullptr, offsetof( NeutronMissileUpdateModuleData, m_targetFromDirectlyAbove ) },
		{ "LaunchFX",					INI::parseFXList,		nullptr, offsetof( NeutronMissileUpdateModuleData, m_launchFX ) },
		{ "SpecialSpeedTime",	INI::parseDurationUnsignedInt,		nullptr, offsetof( NeutronMissileUpdateModuleData, m_specialSpeedTime ) },
		{ "SpecialSpeedHeight",	INI::parseReal,		nullptr, offsetof( NeutronMissileUpdateModuleData, m_specialSpeedHeight ) },
		{ "SpecialAccelFactor",	INI::parseReal,		nullptr, offsetof( NeutronMissileUpdateModuleData, m_specialAccelFactor ) },
		{ "SpecialJitterDistance",	INI::parseReal,		nullptr, offsetof( NeutronMissileUpdateModuleData, m_specialJitterDistance ) },
		{ "IgnitionFX",				INI::parseFXList,		nullptr, offsetof( NeutronMissileUpdateModuleData, m_ignitionFX ) },
		{ "DeliveryDecal",						RadiusDecalTemplate::parseRadiusDecalTemplate,	nullptr, offsetof( NeutronMissileUpdateModuleData, m_deliveryDecalTemplate ) },
		{ "DeliveryDecalRadius",			INI::parseReal,									nullptr,	offsetof( NeutronMissileUpdateModuleData, m_deliveryDecalRadius ) },
		{ nullptr, nullptr, nullptr, 0 }
	};

  p.add(dataFieldParse);
}

//-------------------------------------------------------------------------------------------------
//-------------------------------------------------------------------------------------------------
//-------------------------------------------------------------------------------------------------

//-------------------------------------------------------------------------------------------------
NeutronMissileUpdate::NeutronMissileUpdate( Thing *thing, const ModuleData* moduleData ) : UpdateModule( thing, moduleData )
{
	const NeutronMissileUpdateModuleData* d = getNeutronMissileUpdateModuleData();

	m_noTurnDistLeft = d->m_initialDist;
	m_reachedIntermediatePos = true;

	m_targetPos.zero();
	m_intermedPos.zero();
	m_accel.zero();
	m_vel.zero();

	m_state = PRELAUNCH;
	m_stateTimestamp = TheGameLogic->getFrame();
	m_isArmed = false;
	m_isLaunched = false;
	m_launcherID = INVALID_ID;
	m_attach_wslot = PRIMARY_WEAPON;
	m_attach_specificBarrelToUse = 0;
	m_heightAtLaunch = 0;
	m_frameAtLaunch = 0;

	m_exhaustSysTmpl = nullptr;

}

//-------------------------------------------------------------------------------------------------
NeutronMissileUpdate::~NeutronMissileUpdate()
{
	m_deliveryDecal.clear();
}

//-------------------------------------------------------------------------------------------------
void NeutronMissileUpdate::onDelete()
{
}

//-------------------------------------------------------------------------------------------------
// Prepares the missile for launch via proper weapon-system channels.
//-------------------------------------------------------------------------------------------------
void NeutronMissileUpdate::projectileLaunchAtObjectOrPosition(const Object *victim, const Coord3D* victimPos, const Object *launcher, WeaponSlotType wslot, Int specificBarrelToUse, const WeaponTemplate* detWeap, const ParticleSystemTemplate* exhaustSysOverride)
{
	DEBUG_ASSERTCRASH(specificBarrelToUse>=0, ("specificBarrelToUse must now be explicit"));

	m_launcherID = launcher ? launcher->getID() : INVALID_ID;
	m_attach_wslot = wslot;
	m_attach_specificBarrelToUse = specificBarrelToUse;

	m_vel.zero();
	if (launcher)
	{
		const PhysicsBehavior *phys = launcher->getPhysics();
		if (phys)
			m_vel = *phys->getVelocity();
	}

	projectileFireAtObjectOrPosition( victim, victimPos, detWeap, exhaustSysOverride );
}

//-------------------------------------------------------------------------------------------------
// The actual firing of the missile once setup.
//-------------------------------------------------------------------------------------------------
void NeutronMissileUpdate::projectileFireAtObjectOrPosition( const Object *victim, const Coord3D *victimPos, const WeaponTemplate *detWeap, const ParticleSystemTemplate* exhaustSysOverride )
{
	m_exhaustSysTmpl = exhaustSysOverride;

	m_state = LAUNCH;
	m_stateTimestamp = TheGameLogic->getFrame();

	if( victim )
	{
		// CalcTarget will add half the target's height.  But in this case, we are aiming at the ground
		// and need to stay aiming at the ground.
		m_targetPos = *victim->getPosition();
		m_intermedPos = m_targetPos;
		m_intermedPos.z += getNeutronMissileUpdateModuleData()->m_targetFromDirectlyAbove;
	}
	else
	{
		// Otherwise, we are just a Coord shot.
		m_targetPos = *victimPos;
		m_intermedPos = m_targetPos;
		m_intermedPos.z += getNeutronMissileUpdateModuleData()->m_targetFromDirectlyAbove;
	}

	m_deliveryDecal.clear();
	getNeutronMissileUpdateModuleData()->m_deliveryDecalTemplate.createRadiusDecal(m_targetPos,
		getNeutronMissileUpdateModuleData()->m_deliveryDecalRadius, getObject()->getControllingPlayer(), m_deliveryDecal);

}

//-------------------------------------------------------------------------------------------------
/**
 * Implement LAUNCH state
 */
void NeutronMissileUpdate::doLaunch()
{
	if (!m_isLaunched)
	{
		Object *launcher = TheGameLogic->findObjectByID( m_launcherID );

		// if our launch vehicle is gone, destroy ourselves
		if (launcher == nullptr)
		{
			m_launcherID = INVALID_ID;
			TheGameLogic->destroyObject( getObject() );
			return;
		}

		Matrix3D attachTransform;
		if (!launcher->getDrawable() ||
			!launcher->getDrawable()->getProjectileLaunchOffset(m_attach_wslot, m_attach_specificBarrelToUse, &attachTransform, TURRET_INVALID, nullptr))
		{
			DEBUG_CRASH(("ProjectileLaunchPos %d %d not found!",m_attach_wslot, m_attach_specificBarrelToUse));
			attachTransform.Make_Identity();
		}

		Matrix3D worldTransform;
		launcher->convertBonePosToWorldPos(nullptr, &attachTransform, nullptr, &worldTransform);

		Vector3 tmp = worldTransform.Get_Translation();
		Coord3D worldPos;
		worldPos.x = tmp.X;
		worldPos.y = tmp.Y;
		worldPos.z = tmp.Z;

		//
		// the missile on the raising up launch platform is actually 45 degrees from the missile
		// that is flying around the world ... we want to rotate it "on end and in place" so
		// that we don't see any decals on the side of the missile 'pop' to the new angle
		/// @todo, this should not be a hard coded value ... I love demos!!!
		//
		worldTransform.Rotate_X( (PI / 2.0f) );

		getObject()->getDrawable()->setDrawableHidden(false);
		getObject()->setTransformMatrix(&worldTransform);
		getObject()->setPosition(&worldPos);

		getObject()->getExperienceTracker()->setExperienceSink( m_launcherID );

		m_isLaunched = true;

		if (getNeutronMissileUpdateModuleData()->m_targetFromDirectlyAbove)
			m_reachedIntermediatePos = false;

		FXList::doFXObj(getNeutronMissileUpdateModuleData()->m_launchFX, getObject());
		m_heightAtLaunch = getObject()->getPosition()->z;
		m_frameAtLaunch = TheGameLogic->getFrame();

	}

	// fall
	Coord3D pos = *getObject()->getPosition();

	pos.x += m_vel.x;
	pos.y += m_vel.y;
	pos.z += m_vel.z;

	getObject()->setPosition( &pos );

	FXList::doFXObj(getNeutronMissileUpdateModuleData()->m_ignitionFX, getObject());

	if (m_exhaustSysTmpl != nullptr)
		TheParticleSystemManager->createAttachedParticleSystemID(m_exhaustSysTmpl, getObject());

	m_state = ATTACK;
	m_stateTimestamp = TheGameLogic->getFrame();

	// arm the missile's "warhead"
	m_isArmed = true;
}

//-----------------------------------------------------------------------------
// return the angle (in 3-space) we actually turned.
static Real calcTransform(const Object* obj, const Coord3D *pos, Real maxTurnRate, Matrix3D* newTransform )
{
	// convert to Vector3, to use all its handy stuff
	Vector3 objPos(obj->getPosition()->x, obj->getPosition()->y, obj->getPosition()->z);
	Vector3 otherPos(pos->x, pos->y, pos->z);

	Vector3 objDir = obj->getTransformMatrix()->Rotate_Vector(Vector3(1.0f, 0.0f, 0.0f));
	Vector3 otherDir = otherPos - objPos;
	otherDir.Normalize();

	// dot of two unit vectors is cos of angle between them
	Real c = Vector3::Dot_Product(objDir, otherDir);
	// bound it in case of numerical error
	if (c < -1.0)
		c = -1.0;
	else if (c > 1.0)
		c = 1.0;

	Real angle = (Real)ACos( c );

	Vector3 newDir;
	if (WWMath::Fabs(angle) < maxTurnRate)
	{
		// close enough -- point exactly in the right dir
		newDir = otherDir;
	}
	else
	{
		// nah, turn as much as we can... this is icky, 'cuz
		// we need to rotate around the axis perpendicular to these two vecs
		angle = maxTurnRate;

		// cross of two vectors is the perpendicular axis
#ifdef ALLOW_TEMPORARIES
		Vector3 objCrossOther = Vector3::Cross_Product(objDir, otherDir);
		objCrossOther.Normalize();
#else
		Vector3 objCrossOther;
		Vector3::Normalized_Cross_Product(objDir, otherDir, &objCrossOther);
#endif

		Matrix3D rotMtx(objCrossOther, angle);
		newDir = rotMtx.Rotate_Vector(objDir);

	}

	newTransform->buildTransformMatrix( objPos, newDir );

	return angle;
}

//-------------------------------------------------------------------------------------------------
/**
 * Implement ATTACK state
 */
void NeutronMissileUpdate::doAttack()
{
	Matrix3D mx;
	Real speed = getNeutronMissileUpdateModuleData()->m_relativeSpeed;

	if (getNeutronMissileUpdateModuleData()->m_targetFromDirectlyAbove && m_reachedIntermediatePos)
		speed *= STRAIGHT_DOWN_SLOW_FACTOR;

	// if we're still in the no-turning-time, OR if we're out of fuel
	if (m_noTurnDistLeft > 0.0f)
	{
		mx = *getObject()->getTransformMatrix();
	}
	else
	{
		{
			//
			// Orient toward destination
			//
			Real relAngle = calcTransform(getObject(), m_reachedIntermediatePos ? &m_targetPos : &m_intermedPos, getNeutronMissileUpdateModuleData()->m_maxTurnRate, &mx);

			//
			// Modulate speed according to turning. The more we have to turn, the slower we go
			//
			Real angleCoeff = (Real)WWMath::Fabs( relAngle ) / (PI / 2.0f);
			if (angleCoeff > 1.0f)
				angleCoeff = 1.0;
		}
	}

	// get true forward direction of missile
	Vector3 trueDir = mx.Get_X_Vector();
	trueDir.Normalize();

	//
	// Move forward along forward direction
	//
	Real damping = getNeutronMissileUpdateModuleData()->m_forwardDamping;
	m_accel.x = speed * trueDir.X - damping * m_vel.x;
	m_accel.y = speed * trueDir.Y - damping * m_vel.y;
	m_accel.z = speed * trueDir.Z - damping * m_vel.z;

	m_vel.x += m_accel.x;
	m_vel.y += m_accel.y;
	m_vel.z += m_accel.z;

	Coord3D pos = *getObject()->getPosition();

	const NeutronMissileUpdateModuleData* d = getNeutronMissileUpdateModuleData();
	UnsignedInt now = TheGameLogic->getFrame();
	if (d->m_specialSpeedTime > 0 && now <= m_frameAtLaunch + d->m_specialSpeedTime)
	{
		getObject()->getDrawable()->setInstanceMatrix(nullptr);
		UnsignedInt elapsed = now - m_frameAtLaunch;
		if (elapsed < d->m_specialSpeedTime)
		{
			Real timeFrac = (Real)elapsed / (Real)d->m_specialSpeedTime;
			Real accelFactor = d->m_specialAccelFactor;
			if (accelFactor < 0.01f) accelFactor = 0.01f;
			Coord3D newPos = pos;
			newPos.z = m_heightAtLaunch + (sqr(accelFactor * timeFrac) / accelFactor) * d->m_specialSpeedHeight;

			m_vel.x = newPos.x - pos.x;
			m_vel.y = newPos.y - pos.y;
			m_vel.z = newPos.z - pos.z;

			if (d->m_specialJitterDistance > 0.0f)
			{
				Real amplitude = (1.0f - timeFrac) * d->m_specialJitterDistance;
				Vector3 vectmp;
				vectmp.X = 0;
				// MDC: moving to GameLogicRandomValue.  This does not need to be synced, but having it so makes searches *so* much nicer.
				vectmp.Y = GameLogicRandomValueReal(-1.0, 1.0) * amplitude;
				vectmp.Z = GameLogicRandomValueReal(-1.0, 1.0) * amplitude;
				vectmp = mx.Rotate_Vector(vectmp);
				Matrix3D mtxtmp(1);
				mtxtmp.Translate(vectmp);
				getObject()->getDrawable()->setInstanceMatrix( &mtxtmp );
			}
		}
	}

	pos.x += m_vel.x;
	pos.y += m_vel.y;
	pos.z += m_vel.z;

//DEBUG_LOG(("vel %f accel %f z %f",m_vel.length(),m_accel.length(), pos.z));
//Real vm = WWMath::Sqrt(m_vel.x*m_vel.x+m_vel.y*m_vel.y+m_vel.z*m_vel.z);
//DEBUG_LOG(("vel is %f %f %f (%f)",m_vel.x,m_vel.y,m_vel.z,vm));
	getObject()->setTransformMatrix( &mx );
	getObject()->setPosition( &pos );

}

//-------------------------------------------------------------------------------------------------
//-------------------------------------------------------------------------------------------------
Bool NeutronMissileUpdate::projectileHandleCollision( Object *other )
{
	Object* obj = getObject();

	// check if our warhead is "armed" - if not, we are inert
	if (projectileIsArmed() == false)
		return true;

	// Don't hit your own launcher, ever.
	if (other != nullptr && projectileGetLauncherID() == other->getID())
		return true;

	// collided with something... blow'd up!
	detonate();

	// mark ourself as "no collisions" (since we might still exist in slow death mode)
	obj->setStatus( MAKE_OBJECT_STATUS_MASK( OBJECT_STATUS_NO_COLLISIONS ) );
	return true;
}

//-------------------------------------------------------------------------------------------------
void NeutronMissileUpdate::onDie( const DamageInfo *damageInfo )
{
	m_deliveryDecal.clear();
}

//-------------------------------------------------------------------------------------------------
void NeutronMissileUpdate::detonate()
{
	m_deliveryDecal.clear();
	Object* obj = getObject();
	// kill it (vs destroying it) so that its Die modules are called
	obj->kill();
	m_state = DEAD;
	if (obj->getDrawable())
		obj->getDrawable()->setDrawableHidden(true);
}

//-------------------------------------------------------------------------------------------------
/**
 * Simulate one frame of a missile's behavior
 */
UpdateSleepTime NeutronMissileUpdate::update()
{
	m_deliveryDecal.update();

	if (!m_reachedIntermediatePos)
	{
		Real distSqr = ThePartitionManager->getDistanceSquared(getObject(), &m_intermedPos, FROM_CENTER_3D);
		Real boundSqr = sqr(getObject()->getGeometryInfo().getBoundingSphereRadius());
		if (distSqr <= boundSqr)
		{
			m_reachedIntermediatePos = true;
			getObject()->setPosition(&m_intermedPos);
			Real vel = m_vel.length();
			m_vel.x = 0;
			m_vel.y = 0;
			m_vel.z = -vel * STRAIGHT_DOWN_SLOW_FACTOR;

		}
	}

	Coord3D oldPos = *getObject()->getPosition();
	Bool oldPosValid = (m_state == ATTACK);	// not valid till *after* we've launched
	switch( m_state )
	{
		case PRELAUNCH:
			// nothing... just ignore it.
			break;

		case LAUNCH:
			doLaunch();
			break;

		case ATTACK:
			doAttack();
			break;

		case DEAD:
			// do nothing
			break;
	}
	if (m_noTurnDistLeft > 0.0f && oldPosValid)
	{
		Coord3D newPos = *getObject()->getPosition();
		Real distThisTurn = WWMath::Sqrt(sqr(newPos.x-oldPos.x) + sqr(newPos.y-oldPos.y) + sqr(newPos.z-oldPos.z));
		//DEBUG_LOG(("noTurnDist goes from %f to %f",m_noTurnDistLeft,m_noTurnDistLeft-distThisTurn));
		m_noTurnDistLeft -= distThisTurn;
	}

	if (m_state != PRELAUNCH && m_state != DEAD && !getObject()->isAboveTerrain())
	{
		// the normal always points straight down, though we could
		// get the alignWithTerrain() normal if it proves interesting
		Coord3D normal;
		normal.x = normal.y = 0.0f;
		normal.z = -1.0f;
		getObject()->onCollide(nullptr, getObject()->getPosition(), &normal);
	}
	return UPDATE_SLEEP_NONE;
}

// ------------------------------------------------------------------------------------------------
/** CRC */
// ------------------------------------------------------------------------------------------------
void NeutronMissileUpdate::crc( Xfer *xfer )
{

	// extend base class
	UpdateModule::crc( xfer );

}

// ------------------------------------------------------------------------------------------------
/** Xfer method
	* Version Info:
	* 1: Initial version */
// ------------------------------------------------------------------------------------------------
void NeutronMissileUpdate::xfer( Xfer *xfer )
{

	// version
	XferVersion currentVersion = 1;
	XferVersion version = currentVersion;
	xfer->xferVersion( &version, currentVersion );

	// extend base class
	UpdateModule::xfer( xfer );

	// state
	xfer->xferUser( &m_state, sizeof( MissileStateType ) );

	// target pos
	xfer->xferCoord3D( &m_targetPos );

	// intermed pos
	xfer->xferCoord3D( &m_intermedPos );

	// launcher ID
	xfer->xferObjectID( &m_launcherID );

	// attach weapon slot
	xfer->xferUser( &m_attach_wslot, sizeof( WeaponSlotType ) );

	// attach specific barrel
	xfer->xferInt( &m_attach_specificBarrelToUse );

	// accel
	xfer->xferCoord3D( &m_accel );

	// vel
	xfer->xferCoord3D( &m_vel );

	// state timestamp
	xfer->xferUnsignedInt( &m_stateTimestamp );

	// is launched
	xfer->xferBool( &m_isLaunched );

	// is armed
	xfer->xferBool( &m_isArmed );

	// no turn dist left
	xfer->xferReal( &m_noTurnDistLeft );

	// raeched intermediate pos
	xfer->xferBool( &m_reachedIntermediatePos );

	// farme at launch
	xfer->xferUnsignedInt( &m_frameAtLaunch );

	// height at launch
	xfer->xferReal( &m_heightAtLaunch );

	// decal, if any
	m_deliveryDecal.xferRadiusDecal(xfer);

	// particle system template
	AsciiString name = m_exhaustSysTmpl ? m_exhaustSysTmpl->getName() : AsciiString::TheEmptyString;
	xfer->xferAsciiString( &name );
	if( xfer->getXferMode() == XFER_LOAD )
	{

		// make system template nullptr to be safe
		m_exhaustSysTmpl = nullptr;
		if( name.isEmpty() == FALSE )
		{

			m_exhaustSysTmpl = TheParticleSystemManager->findTemplate( name );
			if( m_exhaustSysTmpl == nullptr )
			{

				DEBUG_CRASH(( "NeutronMissileUpdate::xfer - Unable to find particle system '%s'", name.str() ));
				throw SC_INVALID_DATA;

			}

		}

	}

}

// ------------------------------------------------------------------------------------------------
/** Load post process */
// ------------------------------------------------------------------------------------------------
void NeutronMissileUpdate::loadPostProcess()
{

	// extend base class
	UpdateModule::loadPostProcess();

}
```
