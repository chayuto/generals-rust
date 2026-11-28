# Translation Packet `PKT-361`: `RailedTransportDockUpdate`

## 1. Compartmentalization & Routing Metadata
- **Packet ID:** `PKT-361`
- **Work Package:** `WP-5.4` (Phase 5)
- **Complexity & Assigned Tier:** Class `C3` -> `tier:2-engineer`
- **Environment Access:** `env:ephemeral-web`
- **FFI Seam Pattern:** Pattern 3: RustBehaviorModuleAdapter
- **Allowed Rust Output File:** `crates/zh_logic/src/modules/update/railed_transport_dock_update.rs` *(Plus removing `#[ignore]` in the corresponding `crates/zh_logic/tests/golden_*.rs` test file; do not modify other files)*
- **Mandatory V&V Gates:** `V1, V2-Golden, V2-FFI, V3, V4`
- **Local / Ephemeral-Web Verification Commands:**
  ```bash
  python3 scripts/lint_determinism.py && cargo test --workspace
  ```

## 2. AST/Source-Extracted Determinism Invariants
- **Direct Engine `#include` Dependencies (13):**
  - `Common/ThingTemplate.h` -> `vendor/GeneralsX/Core/GameEngine/Include/Common/ThingTemplate.h`
  - `Common/Xfer.h` -> `vendor/GeneralsX/Core/GameEngine/Include/Common/Xfer.h`
  - `GameClient/Drawable.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameClient/Drawable.h`
  - `GameClient/InGameUI.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameClient/InGameUI.h`
  - `GameLogic/GameLogic.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/GameLogic.h`
  - `GameLogic/Module/AIUpdate.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Module/AIUpdate.h`
  - `GameLogic/Module/ContainModule.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Module/ContainModule.h`
  - `GameLogic/Module/DockUpdate.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Module/DockUpdate.h`
  - `GameLogic/Module/OpenContain.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Module/OpenContain.h`
  - `GameLogic/Module/RailedTransportDockUpdate.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Module/RailedTransportDockUpdate.h`
  - `GameLogic/Object.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Object.h`
  - `GameLogic/PartitionManager.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/PartitionManager.h`
  - `PreRTS.h`
- **Implemented Module Facets (2):**
  - `DockUpdateInterface* getDockUpdateInterface()`
  - `RailedTransportDockUpdateInterface* getRailedTransportDockUpdateInterface()`
- **INI `FieldParse` Table Entries (3):**
  - `"PullInsideDuration" => INI::parseDurationUnsignedInt`
  - `"PushOutsideDuration" => INI::parseDurationUnsignedInt`
  - `"ToleranceDistance" => INI::parseReal`
- **`Snapshot::crc` / `Snapshot::xfer` Serialization Sequence (6 calls — preserve order identically):**
  1. `xferVersion( &version, currentVersion )`
  2. `xferObjectID( &m_dockingObjectID )`
  3. `xferReal( &m_pullInsideDistancePerFrame )`
  4. `xferObjectID( &m_unloadingObjectID )`
  5. `xferReal( &m_pushOutsideDistancePerFrame )`
  6. `xferInt( &m_unloadCount )`

## 2.5 Existing Rust Symbol Index (Use These Exact Paths)
- `zh_logic::modules::update::ai_update`: `FAST_AS_POSSIBLE`, `MAX_WAYPOINTS`, `MAX_TURRETS`, `GUARDTARGET_LOCATION`, `GUARDTARGET_OBJECT`, `GUARDTARGET_AREA`, `GUARDTARGET_NONE`, `LocoGoalType`, `AiUpdateModuleData`, `AiCommandType`, `AiCommandParms`, `AiCall`, `AiCallEntry`, `AiCollisionEntry`, ... (+2)
- `zh_logic::modules::update::ai_update::turrets`: `Turrets`
- `zh_logic::modules::update::assisted_targeting_update`: `AssistedTargetingUpdateModuleData`, `AssistedTargetingUpdate`
- `zh_logic::modules::update::auto_deposit_update`: `AutoDepositUpdateModuleData`, `AutoDepositUpdate`
- `zh_logic::modules::update::auto_find_healing_update`: `AutoFindHealingUpdateModuleData`, `AutoFindHealingUpdate`
- `zh_logic::modules::update::base_renerate_update`: `BaseRegenerateUpdateModuleData`, `BaseRegenerateUpdate`
- `zh_logic::modules::update::battle_plan_update`: `BattlePlanStatus`, `TransitionStatus`, `BattlePlanBonuses`, `PlayerBattlePlans`, `BattlePlanUpdateModuleData`, `BattlePlanUpdate`
- `zh_logic::modules::update::bone_fx_update`: `BONE_FX_MAX_BONES`, `BoneEffect`, `BoneFxTable`, `BoneFXUpdate`
- `zh_logic::modules::update::chinook_ai_update`: `RappelSpeed`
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
- `zh_logic::modules::update::height_die_update`: `HeightDieUpdateModuleData`, `HeightDieUpdate`
- `zh_logic::modules::update::helicopter_slow_death_update`: `HelicopterSlowDeathBehaviorModuleData`, `HelicopterSlowDeathBehavior`
- `zh_logic::modules::update::horde_update`: `HordeActionType`, `TerrainDecalType`, `HordeUpdateModuleData`, `HordeUpdate`
- `zh_logic::modules::update::lifetime_update`: `LifetimeUpdateModuleData`, `LifetimeUpdate`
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
- `zh_logic::modules::update::tensile_formation_update`: `TensileFormationUpdateModuleData`, `TensileLink`, `TensileFormationUpdate`
- `zh_logic::modules::update::topple_update`: `TOPPLE_OPTIONS_NONE`, `TOPPLE_OPTIONS_NO_BOUNCE`, `TOPPLE_OPTIONS_NO_FX`, `TOPPLE_UPRIGHT`, `TOPPLE_FALLING`, `TOPPLE_DOWN`, `ToppleUpdateModuleData`, `ToppleUpdate`
- `zh_logic::modules::update::weapon_bonus_update`: `WeaponBonusUpdateModuleData`, `WeaponBonusUpdate`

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

### `GeneralsMD/Code/GameEngine/Include/GameLogic/Module/RailedTransportDockUpdate.h`
```cpp
// FILE: RailedTransportDockUpdate.h //////////////////////////////////////////////////////////////
// Author: Colin Day, August 2002
// Desc:   Railed transport dock update
///////////////////////////////////////////////////////////////////////////////////////////////////

#pragma once

// INCLUDES ///////////////////////////////////////////////////////////////////////////////////////
#include "GameLogic/Module/DockUpdate.h"

// ------------------------------------------------------------------------------------------------
// ------------------------------------------------------------------------------------------------
class RailedTransportDockUpdateModuleData : public DockUpdateModuleData
{

public:

	RailedTransportDockUpdateModuleData();

	static void buildFieldParse( MultiIniFieldParse &p );

	UnsignedInt m_pullInsideDurationInFrames;		/**< how long it takes to pull object inside
																									 once they're at the dock action point */
	UnsignedInt m_pushOutsideDurationInFrames;	/**< how long it takes to push object outside
																									 when we're unloading */

	Real m_toleranceDistance;	///< The maximum distance the docking unit must be within in order to cheat and dock.
};

// ------------------------------------------------------------------------------------------------
// ------------------------------------------------------------------------------------------------
class RailedTransportDockUpdateInterface
{

public:

	virtual Bool isLoadingOrUnloading() = 0;
	virtual void unloadAll() = 0;
	virtual void unloadSingleObject( Object *obj ) = 0;

};

// ------------------------------------------------------------------------------------------------
// ------------------------------------------------------------------------------------------------
class RailedTransportDockUpdate : public DockUpdate,
																	public RailedTransportDockUpdateInterface
{

	MEMORY_POOL_GLUE_WITH_USERLOOKUP_CREATE( RailedTransportDockUpdate, "RailedTransportDockUpdate" )
	MAKE_STANDARD_MODULE_MACRO_WITH_MODULE_DATA( RailedTransportDockUpdate, RailedTransportDockUpdateModuleData )

public:

	RailedTransportDockUpdate( Thing *thing, const ModuleData *moduleData );
	// virtual destructor prototype provided by memory pool declaration

	// module interfaces
	virtual RailedTransportDockUpdateInterface *getRailedTransportDockUpdateInterface() override { return this; }

	// update module methods
	virtual UpdateSleepTime update() override;

	// dock methods
	virtual DockUpdateInterface* getDockUpdateInterface() override { return this; }
	virtual Bool action( Object* docker, Object *drone = nullptr ) override;
	virtual Bool isClearToEnter( Object const* docker ) const override;

	// our own methods
	virtual Bool isLoadingOrUnloading() override;
	virtual void unloadAll() override;
	virtual void unloadSingleObject( Object *obj ) override;

protected:

	void doPullInDocking();							///< pull docking objects into us
	void doPushOutDocking();						///< push unloading objects out of us
	void unloadNext();									///< start the "next" object we have inside us coming out

	ObjectID m_dockingObjectID;								///< object docking with us
	Real m_pullInsideDistancePerFrame;				///< when docking, pull object inside this much each frame

	ObjectID m_unloadingObjectID;							///< object that is currently unloading
	Real m_pushOutsideDistancePerFrame;				///< when unloading, push object outside this much frame

	Int m_unloadCount;												///< count used to govern unloading 1 or all objects

};
```

### `GeneralsMD/Code/GameEngine/Source/GameLogic/Object/Update/DockUpdate/RailedTransportDockUpdate.cpp`
```cpp
// FILE: RailedTransportDockUpdate.cpp ////////////////////////////////////////////////////////////
// Author: Colin Day, August 2002
// Desc:   Railed Transport Dock Update
///////////////////////////////////////////////////////////////////////////////////////////////////

// INCLUDES ///////////////////////////////////////////////////////////////////////////////////////
#include "PreRTS.h"	// This must go first in EVERY cpp file in the GameEngine

#include "Common/ThingTemplate.h"
#include "Common/Xfer.h"
#include "GameClient/Drawable.h"
#include "GameClient/InGameUI.h"
#include "GameLogic/GameLogic.h"
#include "GameLogic/Object.h"
#include "GameLogic/PartitionManager.h"
#include "GameLogic/Module/AIUpdate.h"
#include "GameLogic/Module/ContainModule.h"
#include "GameLogic/Module/OpenContain.h"
#include "GameLogic/Module/RailedTransportDockUpdate.h"

// TYPES //////////////////////////////////////////////////////////////////////////////////////////
enum { UNLOAD_ALL = -1 };

// ------------------------------------------------------------------------------------------------
// ------------------------------------------------------------------------------------------------
RailedTransportDockUpdateModuleData::RailedTransportDockUpdateModuleData()
{

	m_pullInsideDurationInFrames = 0;
	m_pushOutsideDurationInFrames = 0;
	m_toleranceDistance = 50.0f;
}

// ------------------------------------------------------------------------------------------------
// ------------------------------------------------------------------------------------------------
/*static*/ void RailedTransportDockUpdateModuleData::buildFieldParse( MultiIniFieldParse &p )
{
  DockUpdateModuleData::buildFieldParse( p );

	static const FieldParse dataFieldParse[] =
	{

		{ "PullInsideDuration", INI::parseDurationUnsignedInt, nullptr, offsetof( RailedTransportDockUpdateModuleData, m_pullInsideDurationInFrames ) },
		{ "PushOutsideDuration",INI::parseDurationUnsignedInt, nullptr, offsetof( RailedTransportDockUpdateModuleData, m_pushOutsideDurationInFrames ) },
		{ "ToleranceDistance",  INI::parseReal,								 nullptr, offsetof( RailedTransportDockUpdateModuleData, m_toleranceDistance ) },
		{ nullptr, nullptr, nullptr, 0 }

	};

  p.add( dataFieldParse );

}

///////////////////////////////////////////////////////////////////////////////////////////////////
///////////////////////////////////////////////////////////////////////////////////////////////////
///////////////////////////////////////////////////////////////////////////////////////////////////

// ------------------------------------------------------------------------------------------------
// ------------------------------------------------------------------------------------------------
RailedTransportDockUpdate::RailedTransportDockUpdate( Thing *thing, const ModuleData *moduleData )
												 : DockUpdate( thing, moduleData )
{

	m_dockingObjectID = INVALID_ID;
	m_pullInsideDistancePerFrame = 0.0f;
	m_unloadingObjectID = INVALID_ID;
	m_pushOutsideDistancePerFrame = 0.0f;
	m_unloadCount = UNLOAD_ALL;

}

// ------------------------------------------------------------------------------------------------
// ------------------------------------------------------------------------------------------------
RailedTransportDockUpdate::~RailedTransportDockUpdate()
{

}

// ------------------------------------------------------------------------------------------------
// ------------------------------------------------------------------------------------------------
UpdateSleepTime RailedTransportDockUpdate::update()
{

	// extend functionality
	UpdateSleepTime result;

	result = DockUpdate::update();

	// do any pull in docking we need to
	doPullInDocking();

	// do any push out docking
	doPushOutDocking();

	return UPDATE_SLEEP_NONE;
}

// ------------------------------------------------------------------------------------------------
/** The dock action callback, return FALSE when done docking */
// ------------------------------------------------------------------------------------------------
Bool RailedTransportDockUpdate::action( Object *docker, Object *drone )
{
	Object *us = getObject();

	// sanity
	if( docker == nullptr )
		return FALSE;

	// set this object as docking with us if not already done so
	if( m_dockingObjectID != docker->getID() )
	{
		//
		// given the amount of time we want it to take to "pull" the object inside, figure out
		// how much distance it should traverse towards our center every frame
		//
		const Coord3D *dockerPos = docker->getPosition();
		const Coord3D *dockPos = us->getPosition();
		Coord3D v;
		v.x = dockPos->x - dockerPos->x;
		v.y = dockPos->y - dockerPos->y;
		v.z = dockPos->z - dockerPos->z;

		// how far do we have to go
		Real mag = v.length();
		const RailedTransportDockUpdateModuleData *modData = getRailedTransportDockUpdateModuleData();

		//Are we close enough to even be able to get sucked in?
		if( mag <= modData->m_toleranceDistance )
		{
			m_dockingObjectID = docker->getID();

			// don't let the user interact with this object anymore
			TheGameLogic->deselectObject(docker, PLAYERMASK_ALL, TRUE);
			docker->setStatus( MAKE_OBJECT_STATUS_MASK( OBJECT_STATUS_UNSELECTABLE ) );

			// hold the object so physics doesn't mess with it anymore
			docker->setDisabled( DISABLED_HELD );


			// now that we know how far we must go, now much distance should we travel every frame
			m_pullInsideDistancePerFrame = mag / modData->m_pullInsideDurationInFrames;

			// orient docker so its facing toward the transport
			Coord2D angleVector;
			angleVector.x = dockPos->x - dockerPos->x;
			angleVector.y = dockPos->y - dockerPos->y;
			docker->setOrientation( angleVector.toAngle() );
		}

	}

	return TRUE;

}

// ------------------------------------------------------------------------------------------------
/** Is clear to enter the railed transport */
// ------------------------------------------------------------------------------------------------
Bool RailedTransportDockUpdate::isClearToEnter( Object const *docker ) const
{
	const Object *us = getObject();

	// first do base class restrictions
	Bool clear = DockUpdate::isClearToEnter( docker );
	if( clear == FALSE )
		return FALSE;

	// we have additional requirements, we are a transporting dock so we can't be full
	ContainModuleInterface *contain = us->getContain();
	if( contain && contain->isValidContainerFor( docker, TRUE ) == FALSE )
		return FALSE;

	return TRUE;

}

// ------------------------------------------------------------------------------------------------
/** Is anything currently loading or unloading */
// ------------------------------------------------------------------------------------------------
Bool RailedTransportDockUpdate::isLoadingOrUnloading()
{

	if( m_unloadingObjectID != INVALID_ID || m_dockingObjectID != INVALID_ID )
		return TRUE;

	return FALSE;

}

// ------------------------------------------------------------------------------------------------
/** Start the unload process */
// ------------------------------------------------------------------------------------------------
void RailedTransportDockUpdate::unloadAll()
{

	// sanity, if we're already unloading, ignore this command and just allow us to finish
	if( m_unloadingObjectID != INVALID_ID )
		return;

	// start our first object unloading and continue through them all
	m_unloadCount = UNLOAD_ALL;
	unloadNext();

}

// ------------------------------------------------------------------------------------------------
/** Unload a single individual only */
// ------------------------------------------------------------------------------------------------
void RailedTransportDockUpdate::unloadSingleObject( Object *obj )
{

	// start the unload process of a single object
	m_unloadCount = 1;
	unloadNext();

}

///////////////////////////////////////////////////////////////////////////////////////////////////
///////////////////////////////////////////////////////////////////////////////////////////////////
///////////////////////////////////////////////////////////////////////////////////////////////////

// ------------------------------------------------------------------------------------------------
/** If we have an object recorded as currently docking with us, pull that object inside
	* and when it is inside, contain it */
// ------------------------------------------------------------------------------------------------
void RailedTransportDockUpdate::doPullInDocking()
{

	//
	// if we're pulling an object inside of us, do that pull now.  we need this so that the
	// railed transport can "pull" objects inside it because typically those objects can only drive
	// on land and have a hard time driving "inside" the railed transport ... so we fake it!
	//
	if( m_dockingObjectID != INVALID_ID )
	{
		Object *us = getObject();
		Object *docker = TheGameLogic->findObjectByID( m_dockingObjectID );

		// check for docker gone
		if( docker == nullptr )
			m_dockingObjectID = INVALID_ID;

		// pull it
		if( docker )
		{
			const Coord3D *dockerPos = docker->getPosition();
			const Coord3D *dockPos = us->getPosition();

			// get the vector from the docker to the dock pos
			Coord3D v;
			v.x = dockPos->x - dockerPos->x;
			v.y = dockPos->y - dockerPos->y;
			v.z = dockPos->z - dockerPos->z;
			v.normalize();

			// apply "movement" to the vector
			v.x *= m_pullInsideDistancePerFrame;
			v.y *= m_pullInsideDistancePerFrame;

			// apply current position of the docker to the vector
			v.x += dockerPos->x;
			v.y += dockerPos->y;
			v.z  = dockerPos->z;  // keep Z height the same and just scoot along the ground

			// set the new position
			docker->setPosition( &v );

			//
			// set the model condition for the object as "moving" even though it really
			// isn't in the traditional sense, but we don't want them to scoot slide into
			// the transport and look weird
			//
			docker->setModelConditionState( MODELCONDITION_MOVING );

			// if we're at the destination then stop and put is inside the dock object
			Real distSq = ThePartitionManager->getDistanceSquared( docker, us, FROM_CENTER_2D );
			Real closeEnoughDistance = 6.0f;
			if( distSq <= (closeEnoughDistance * closeEnoughDistance) )
			{

				// the object is now no longer "moving"
				docker->clearModelConditionState( MODELCONDITION_MOVING );

				// stop the dock action
				cancelDock( docker );

				// stop the docker from doing anything by going idle
				AIUpdateInterface *dockerAI = docker->getAIUpdateInterface();
				if( dockerAI )
					dockerAI->aiIdle( CMD_FROM_AI );

				// put object inside us
				ContainModuleInterface *contain = us->getContain();
				if( contain )
				{
					contain->addToContain( docker );
				}

				// no object is docking now
				m_dockingObjectID = INVALID_ID;

			}

		}

	}

}

// ------------------------------------------------------------------------------------------------
/** If we have an object recorded as being pushed out of us then do that here */
// ------------------------------------------------------------------------------------------------
void RailedTransportDockUpdate::doPushOutDocking()
{

	if( m_unloadingObjectID )
	{
		Object *unloader = TheGameLogic->findObjectByID( m_unloadingObjectID );

		// if unloader is not found (like they got destroyed) unload the next object inside
		if( unloader == nullptr )
		{

			unloadNext();
			return;

		}

		// pull it
		if( unloader )
		{
			const Coord3D *unloaderPos = unloader->getPosition();

			// get the destination point as the DOCKEND
			Coord3D destPos;
			getExitPosition( unloader, &destPos );
			destPos.z = TheTerrainLogic->getGroundHeight( destPos.x, destPos.y );

			// get the vector from the unloader to the destination point
			Coord3D v;
			v.x = destPos.x - unloaderPos->x;
			v.y = destPos.y - unloaderPos->y;
			v.z = destPos.z - unloaderPos->z;
			v.normalize();

			// apply "movement" to that vector
			v.x *= m_pushOutsideDistancePerFrame;
			v.y *= m_pushOutsideDistancePerFrame;

			// apply current position of the unloader to the vector
			v.x += unloaderPos->x;
			v.y += unloaderPos->y;
			v.z  = destPos.z;  // keep Z height the same and just scoot along the ground

			// set the new position
			unloader->setPosition( &v );

			//
			// set the model condition for the object as "moving" even though it really
			// isn't in the traditional sense, but we don't want them to scoot slide into
			// the transport and look weird
			//
			unloader->setModelConditionState( MODELCONDITION_MOVING );

			// if we're at the destination then stop and unload the next object if present
			Real distSq = sqr( destPos.x - v.x ) + sqr( destPos.y - v.y ) + sqr( destPos.z - v.z );
			Real closeEnoughDistance = 3.0f;
			if( distSq <= sqr( closeEnoughDistance ) )
			{
				Object *us = getObject();

				// the object is now no longer "moving"
				unloader->clearModelConditionState( MODELCONDITION_MOVING );

				// set the unloaded object as idle
				AIUpdateInterface *unloaderAI = unloader->getAIUpdateInterface();
				if( unloaderAI )
					unloaderAI->aiIdle( CMD_FROM_AI );

				// clear the held status from this unloading object
				unloader->clearDisabled( DISABLED_HELD );

				// we can now be selected by the player again
				unloader->clearStatus( MAKE_OBJECT_STATUS_MASK( OBJECT_STATUS_UNSELECTABLE ) );

				// tell the unloader to move to one of the dock positions and out of the way
				Drawable *draw = us->getDrawable();
				if( unloaderAI && draw )
				{
					Coord3D finalPos;

					draw->getPristineBonePositions( "DOCKWAITING07", 0, &finalPos, nullptr, 1 );
					us->convertBonePosToWorldPos( &finalPos, nullptr, &finalPos, nullptr );
					unloaderAI->aiMoveToPosition( &finalPos, CMD_FROM_AI );

				}

				// unload the next object
				unloadNext();

			}

		}

	}

}

// ------------------------------------------------------------------------------------------------
/** Iterate callback for the finding the first contained object */
// ------------------------------------------------------------------------------------------------
static void getFirstContain( Object *obj, void *userData )
{
	Object **firstContain = (Object **)userData;

	// if object has been found get out of here
	if( *firstContain != nullptr )
		return;

	// assign this as the first object found
	*firstContain = obj;

}

// ------------------------------------------------------------------------------------------------
/** Start the next object contained by us as "unloading and coming out" */
// ------------------------------------------------------------------------------------------------
void RailedTransportDockUpdate::unloadNext()
{
	Object *us = getObject();

	// by default, setup our unloading process to be done with no objects being considered
	m_unloadingObjectID = INVALID_ID;

	//
	// if our unload count is zero we can't unload any more until we receive a command to
	// unload another one or everything we've got
	//
	if( m_unloadCount == 0 )
		return;

	// better be an open container
	ContainModuleInterface *contain = us->getContain();
	OpenContain *openContain = contain ? contain->asOpenContain() : nullptr;
	DEBUG_ASSERTCRASH( openContain, ("Unloading next from railed transport, but '%s' has no open container",
										 us->getTemplate()->getName().str()) );

	// get the first contained object
	Object *unloader = nullptr;
	openContain->iterateContained( getFirstContain, &unloader, FALSE );
	if( unloader )
	{

		// remove us from the container
		openContain->removeFromContain( unloader );

		// set position of the loader to our position
		unloader->setPosition( us->getPosition() );

		// orient unloader to the same angle as us so we can drive out the front
		unloader->setOrientation( us->getOrientation() );

		// mark us as HELD so physics or anything else can't mess with our position
		unloader->setDisabled( DISABLED_HELD );

		//
		// get the dock point that we're going to go to ... that is where we came in
		// at the DOCKEND point
		//
		Coord3D dockPosition;
		getExitPosition( unloader, &dockPosition );

		// get unloader position
		const Coord3D *unloaderPos = unloader->getPosition();

		// how far is it from our current position to the dock position
		Coord3D v;
		v.x = dockPosition.x - unloaderPos->x;
		v.y = dockPosition.y - unloaderPos->y;
		v.z = dockPosition.z - unloaderPos->z;
		Real mag = v.length();

		// now that we know how far we must go, now much distance should we travel every frame
		const RailedTransportDockUpdateModuleData *modData = getRailedTransportDockUpdateModuleData();
		m_pushOutsideDistancePerFrame = mag / modData->m_pushOutsideDurationInFrames;

		// set this as our current unloader
		m_unloadingObjectID = unloader->getID();

		// we've now used an unload (if we're keeping count for single exits)
		if( m_unloadCount != UNLOAD_ALL )
			--m_unloadCount;

	}

}

// ------------------------------------------------------------------------------------------------
/** CRC */
// ------------------------------------------------------------------------------------------------
void RailedTransportDockUpdate::crc( Xfer *xfer )
{

	// extend base class
	DockUpdate::crc( xfer );

}

// ------------------------------------------------------------------------------------------------
/** Xfer method
	* Version Info:
	* 1: Initial version */
// ------------------------------------------------------------------------------------------------
void RailedTransportDockUpdate::xfer( Xfer *xfer )
{

	// version
	XferVersion currentVersion = 1;
	XferVersion version = currentVersion;
	xfer->xferVersion( &version, currentVersion );

	// extend base class
	DockUpdate::xfer( xfer );

	// docking object id
	xfer->xferObjectID( &m_dockingObjectID );

	// pull inside distance per frame
	xfer->xferReal( &m_pullInsideDistancePerFrame );

	// unloading object id
	xfer->xferObjectID( &m_unloadingObjectID );

	// push outside distance per frame
	xfer->xferReal( &m_pushOutsideDistancePerFrame );

	// unload count
	xfer->xferInt( &m_unloadCount );

}

// ------------------------------------------------------------------------------------------------
/** Load post process */
// ------------------------------------------------------------------------------------------------
void RailedTransportDockUpdate::loadPostProcess()
{

	// extend base class
	DockUpdate::loadPostProcess();

}
```
