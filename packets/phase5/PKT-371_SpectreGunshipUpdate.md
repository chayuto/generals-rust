# Translation Packet `PKT-371`: `SpectreGunshipUpdate`

## 1. Compartmentalization & Routing Metadata
- **Packet ID:** `PKT-371`
- **Work Package:** `WP-5.4` (Phase 5)
- **Complexity & Assigned Tier:** Class `C3` -> `tier:2-engineer`
- **Environment Access:** `env:ephemeral-web`
- **FFI Seam Pattern:** Pattern 3: RustBehaviorModuleAdapter
- **Allowed Rust Output File:** `crates/zh_logic/src/modules/update/spectre_gunship_update.rs` *(Plus removing `#[ignore]` in the corresponding `crates/zh_logic/tests/golden_*.rs` test file; do not modify other files)*
- **Mandatory V&V Gates:** `V1, V2-Golden, V2-FFI, V3, V4`
- **Local / Ephemeral-Web Verification Commands:**
  ```bash
  python3 scripts/lint_determinism.py && cargo test --workspace
  ```

## 2. AST/Source-Extracted Determinism Invariants
- **Direct Engine `#include` Dependencies (31):**
  - `Common/ClientUpdateModule.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/Common/ClientUpdateModule.h`
  - `Common/GameAudio.h` -> `vendor/GeneralsX/Core/GameEngine/Include/Common/GameAudio.h`
  - `Common/GameUtility.h` -> `vendor/GeneralsX/Core/GameEngine/Include/Common/GameUtility.h`
  - `Common/KindOf.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/Common/KindOf.h`
  - `Common/Player.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/Common/Player.h`
  - `Common/PlayerList.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/Common/PlayerList.h`
  - `Common/ThingFactory.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/Common/ThingFactory.h`
  - `Common/ThingTemplate.h` -> `vendor/GeneralsX/Core/GameEngine/Include/Common/ThingTemplate.h`
  - `Common/Xfer.h` -> `vendor/GeneralsX/Core/GameEngine/Include/Common/Xfer.h`
  - `GameClient/ControlBar.h` -> `vendor/GeneralsX/Core/GameEngine/Include/GameClient/ControlBar.h`
  - `GameClient/Drawable.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameClient/Drawable.h`
  - `GameClient/FXList.h` -> `vendor/GeneralsX/Core/GameEngine/Include/GameClient/FXList.h`
  - `GameClient/GameClient.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameClient/GameClient.h`
  - `GameClient/ParticleSys.h` -> `vendor/GeneralsX/Core/GameEngine/Include/GameClient/ParticleSys.h`
  - `GameLogic/GameLogic.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/GameLogic.h`
  - `GameLogic/Locomotor.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Locomotor.h`
  - `GameLogic/Module/AIUpdate.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Module/AIUpdate.h`
  - `GameLogic/Module/ActiveBody.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Module/ActiveBody.h`
  - `GameLogic/Module/ContainModule.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Module/ContainModule.h`
  - `GameLogic/Module/LaserUpdate.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Module/LaserUpdate.h`
  - `GameLogic/Module/PhysicsUpdate.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Module/PhysicsUpdate.h`
  - `GameLogic/Module/SpecialPowerModule.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Module/SpecialPowerModule.h`
  - `GameLogic/Module/SpecialPowerUpdateModule.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Module/SpecialPowerUpdateModule.h`
  - `GameLogic/Module/SpectreGunshipUpdate.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Module/SpectreGunshipUpdate.h`
  - `GameLogic/Object.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Object.h`
  - `GameLogic/ObjectIter.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/ObjectIter.h`
  - `GameLogic/PartitionManager.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/PartitionManager.h`
  - `GameLogic/TerrainLogic.h` -> `vendor/GeneralsX/Core/GameEngine/Include/GameLogic/TerrainLogic.h`
  - `GameLogic/Weapon.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Weapon.h`
  - `GameLogic/WeaponSet.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/WeaponSet.h`
  - `PreRTS.h`
- **Implemented Module Facets (1):**
  - `SpecialPowerUpdateInterface* getSpecialPowerUpdateInterface()`
- **INI `FieldParse` Table Entries (15):**
  - `"SpecialPowerTemplate" => INI::parseSpecialPowerTemplate`
  - `"GattlingTemplateName" => INI::parseAsciiString`
  - `"HowitzerFiringRate" => INI::parseDurationUnsignedInt`
  - `"OrbitTime" => INI::parseDurationUnsignedInt`
  - `"HowitzerFollowLag" => INI::parseDurationUnsignedInt`
  - `"AttackAreaRadius" => INI::parseReal`
  - `"StrafingIncrement" => INI::parseReal`
  - `"OrbitInsertionSlope" => INI::parseReal`
  - `"RandomOffsetForHowitzer" => INI::parseReal`
  - `"TargetingReticleRadius" => INI::parseReal`
  - `"GunshipOrbitRadius" => INI::parseReal`
  - `"HowitzerWeaponTemplate" => INI::parseWeaponTemplate`
  - `"GattlingStrafeFXParticleSystem" => INI::parseParticleSystemTemplate`
  - `"AttackAreaDecal" => RadiusDecalTemplate::parseRadiusDecalTemplate`
  - `"TargetingReticleDecal" => RadiusDecalTemplate::parseRadiusDecalTemplate`
- **`Snapshot::crc` / `Snapshot::xfer` Serialization Sequence (13 calls — preserve order identically):**
  1. `xferVersion( &version, currentVersion )`
  2. `xferCoord3D( &m_initialTargetPosition )`
  3. `xferCoord3D( &m_overrideTargetDestination )`
  4. `xferCoord3D( &m_satellitePosition )`
  5. `xferUser( &m_status, sizeof( GunshipStatus ) )`
  6. `xferUnsignedInt( &m_orbitEscapeFrame )`
  7. `xferUser( &m_attackAreaDecal, sizeof( RadiusDecal ) )`
  8. `xferUser( &m_targetingReticleDecal, sizeof( RadiusDecal ) )`
  9. `xferUser( &m_howitzerTrackerDecal, sizeof( RadiusDecal ) )`
  10. `xferCoord3D( &m_gattlingTargetPosition )`
  11. `xferCoord3D( &m_positionToShootAt )`
  12. `xferUnsignedInt( &m_okToFireHowitzerCounter )`
  13. `xferObjectID( &m_gattlingID )`
- **PRNG Calls (4 — preserve call order & `lo >= hi` no-advance guard):**
  - `GameLogicRandomValue( -offs, offs )`
  - `GameLogicRandomValue( -offs, offs )`
  - `GameClientRandomValueReal( -5.0f, 5.0f )`
  - `GameClientRandomValueReal( -5.0f, 5.0f )`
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
- `zh_logic::modules::update::deliver_payload_ai_update`: `DeliverMachine`, `DeliverPayloadAi`
- `zh_logic::modules::update::demo_trap_update`: `DemoTrapUpdate`
- `zh_logic::modules::update::dock_update`: `DockUpdateModuleData`, `FACET_MASK`, `DockUpdateState`
- `zh_logic::modules::update::dozer_ai_update`: `DOZER_NUM_TASKS`, `DOZER_NUM_DOCK_POINTS`, `DOZER_TASK_INVALID`, `DOZER_TASK_BUILD`, `DOZER_TASK_REPAIR`, `DOZER_TASK_FORTIFY`, `DozerTaskInfo`, `DozerDockPoint`, `DozerIdleState`, `DozerActionMachine`, `DozerBrain`, `DozerAi`
- `zh_logic::modules::update::dynamic_geometry_info_update`: `DIRECTION_FORWARD`, `DynamicGeometryInfoUpdateModuleData`, `DynamicGeometryInfoUpdate`
- `zh_logic::modules::update::dynamic_shroud_clearing_range_update`: `DynamicShroudClearingRangeUpdateModuleData`, `DscruState`, `DynamicShroudClearingRangeUpdate`
- `zh_logic::modules::update::emp_update`: `EMPUpdate`, `LeafletDropBehavior`
- `zh_logic::modules::update::enemy_near_update`: `EnemyNearUpdate`
- `zh_logic::modules::update::fire_spread_update`: `FireSpreadUpdateModuleData`, `FireSpreadUpdate`
- `zh_logic::modules::update::fire_weapon_update`: `FireWeaponUpdateModuleData`, `FireWeaponUpdate`
- `zh_logic::modules::update::firestorm_dynamic_geometry_info_update`: `MAX_FIRESTORM_SYSTEMS`, `FirestormSystems`
- `zh_logic::modules::update::flammable_update`: `FlammableUpdateModuleData`, `FlammableUpdate`
- `zh_logic::modules::update::float_update`: `FloatUpdateModuleData`, `FloatUpdate`
- `zh_logic::modules::update::hack_internet_ai_update`: `HackInternetAi`
- `zh_logic::modules::update::height_die_update`: `HeightDieUpdateModuleData`, `HeightDieUpdate`
- `zh_logic::modules::update::helicopter_slow_death_update`: `HelicopterSlowDeathBehaviorModuleData`, `HelicopterSlowDeathBehavior`
- `zh_logic::modules::update::hijacker_update`: `HijackerUpdate`
- `zh_logic::modules::update::horde_update`: `HordeActionType`, `TerrainDecalType`, `HordeUpdateModuleData`, `HordeUpdate`
- `zh_logic::modules::update::jet_ai_update`: `TAXI_FROM_HANGAR`, `TAKING_OFF_AWAIT_CLEARANCE`, `TAXI_TO_TAKEOFF`, `PAUSE_BEFORE_TAKEOFF`, `TAKING_OFF`, `LANDING_AWAIT_CLEARANCE`, `LANDING`, `TAXI_FROM_LANDING`, `ORIENT_FOR_PARKING_PLACE`, `RELOAD_AMMO`, `RETURNING_FOR_LANDING`, `RETURN_TO_DEAD_AIRFIELD`, `CIRCLING_DEAD_AIRFIELD`, `STATE_COUNT`, ... (+11)
- `zh_logic::modules::update::lifetime_update`: `LifetimeUpdateModuleData`, `LifetimeUpdate`
- `zh_logic::modules::update::missile_ai_update`: `PRELAUNCH`, `LAUNCH`, `IGNITION`, `ATTACK_NOTURN`, `ATTACK`, `DEAD`, `KILL`, `KILL_SELF`, `MissileAi`
- `zh_logic::modules::update::missile_launcher_building_update`: `DoorState`, `MissileLauncherBuildingUpdateModuleData`, `MissileLauncherBuildingUpdate`
- `zh_logic::modules::update::neutron_missile_slow_death_update`: `MAX_NEUTRON_BLASTS`, `BlastInfo`, `NeutronBlasts`, `NeutronMissileSlowDeathBehavior`
- `zh_logic::modules::update::neutron_missile_update`: `PRELAUNCH`, `LAUNCH`, `ATTACK`, `DEAD`, `NeutronMissileUpdate`, `NEUTRON_MISSILE_FACETS`
- `zh_logic::modules::update::ocl_update`: `FactionOclInfo`, `OclUpdateModuleData`, `OclUpdate`
- `zh_logic::modules::update::physics_update`: `STICK_TO_GROUND`, `ALLOW_BOUNCE`, `APPLY_FRICTION2D_WHEN_AIRBORNE`, `UPDATE_EVER_RUN`, `WAS_AIRBORNE_LAST_FRAME`, `ALLOW_COLLIDE_FORCE`, `ALLOW_TO_FALL`, `HAS_PITCHROLLYAW`, `IMMUNE_TO_FALLING_DAMAGE`, `IS_IN_FREEFALL`, `IS_IN_UPDATE`, `IS_STUNNED`, `TURN_NEGATIVE`, `TURN_NONE`, ... (+4)
- `zh_logic::modules::update::pilot_find_vehicle_update`: `PilotFindVehicleUpdate`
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

### `GeneralsMD/Code/GameEngine/Include/GameLogic/Module/SpectreGunshipUpdate.h`
```cpp
// FILE: SpectreGunshipUpdate.h //////////////////////////////////////////////////////////////////////////
// Author: Mark Lorenzen, April 2003
// Desc:   Update module to handle weapon firing of the SpectreGunship Generals special power.
///////////////////////////////////////////////////////////////////////////////////////////////////

#pragma once

// INCLUDES ///////////////////////////////////////////////////////////////////////////////////////
#include "Common/KindOf.h"
#include "GameLogic/Module/SpecialPowerUpdateModule.h"

// FORWARD REFERENCES /////////////////////////////////////////////////////////////////////////////
class SpecialPowerModule;
class ParticleSystem;
class FXList;
class AudioEventRTS;
enum ParticleSystemID CPP_11(: Int);

//#define MAX_OUTER_NODES 16
//#define TRACKERS

//#define PUCK

//-------------------------------------------------------------------------------------------------
//-------------------------------------------------------------------------------------------------
class SpectreGunshipUpdateModuleData : public ModuleData
{
public:
	SpecialPowerTemplate *m_specialPowerTemplate;
	WeaponTemplate	      *m_howitzerWeaponTemplate;
//  AsciiString           m_gunshipTemplateName;
  AsciiString           m_gattlingTemplateName;
//  AsciiString           m_howitzerTemplateName;
  RadiusDecalTemplate   m_attackAreaDecalTemplate;
  RadiusDecalTemplate   m_targetingReticleDecalTemplate;
  UnsignedInt           m_orbitFrames;
  UnsignedInt           m_howitzerFiringRate;
  UnsignedInt           m_howitzerFollowLag;
  Real                  m_attackAreaRadius;
  Real                  m_targetingReticleRadius;
  Real                  m_gunshipOrbitRadius;
  Real                  m_strafingIncrement;
  Real                  m_orbitInsertionSlope;
  Real                  m_randomOffsetForHowitzer;

	const ParticleSystemTemplate * m_gattlingStrafeFXParticleSystem;

	SpectreGunshipUpdateModuleData();
	static void buildFieldParse(MultiIniFieldParse& p);

private:

};

enum GunshipStatus CPP_11(: Int)
{
   GUNSHIP_STATUS_INSERTING,
   GUNSHIP_STATUS_ORBITING,
   GUNSHIP_STATUS_DEPARTING,
   GUNSHIP_STATUS_IDLE,
};


//-------------------------------------------------------------------------------------------------
/** The default	update module */
//-------------------------------------------------------------------------------------------------
class SpectreGunshipUpdate : public SpecialPowerUpdateModule
{
	MEMORY_POOL_GLUE_WITH_USERLOOKUP_CREATE( SpectreGunshipUpdate, "SpectreGunshipUpdate" )
	MAKE_STANDARD_MODULE_MACRO_WITH_MODULE_DATA( SpectreGunshipUpdate, SpectreGunshipUpdateModuleData );

public:

	SpectreGunshipUpdate( Thing *thing, const ModuleData* moduleData );
	// virtual destructor prototype provided by memory pool declaration

	// SpecialPowerUpdateInterface
	virtual Bool initiateIntentToDoSpecialPower(const SpecialPowerTemplate *specialPowerTemplate, const Object *targetObj, const Coord3D *targetPos, const Waypoint *way, UnsignedInt commandOptions ) override;
	virtual Bool isSpecialAbility() const override { return false; }
	virtual Bool isSpecialPower() const override { return true; }
	virtual Bool isActive() const override {return m_status < GUNSHIP_STATUS_DEPARTING;}
	virtual SpecialPowerUpdateInterface* getSpecialPowerUpdateInterface() override { return this; }
	virtual CommandOption getCommandOption() const override { return (CommandOption)0; }
	virtual Bool isPowerCurrentlyInUse( const CommandButton *command = nullptr ) const override;

	virtual void onObjectCreated() override;
	virtual UpdateSleepTime update() override;

	void cleanUp();



	virtual Bool doesSpecialPowerHaveOverridableDestinationActive() const override;
	virtual Bool doesSpecialPowerHaveOverridableDestination() const override { return true; }	//Does it have it, even if it's not active?
	virtual void setSpecialPowerOverridableDestination( const Coord3D *loc ) override;

	// Disabled conditions to process (termination conditions!)
	virtual DisabledMaskType getDisabledTypesToProcess() const override { return MAKE_DISABLED_MASK4( DISABLED_SUBDUED, DISABLED_UNDERPOWERED, DISABLED_EMP, DISABLED_HACKED ); }

protected:

  void setLogicalStatus( GunshipStatus newStatus ) { m_status = newStatus; }
  void disengageAndDepartAO( Object *gunship );

  Bool isPointOffMap( const Coord3D& testPos ) const;
  Bool isFairDistanceFromShip( Object *target );

	SpecialPowerModuleInterface* m_specialPowerModule;

  void friend_enableAfterburners(Bool v);




  Coord3D				m_initialTargetPosition;
	Coord3D				m_overrideTargetDestination;
  Coord3D       m_satellitePosition;
  Coord3D       m_gattlingTargetPosition;
  Coord3D       m_positionToShootAt;


	GunshipStatus		m_status;

  UnsignedInt     m_okToFireHowitzerCounter;
  UnsignedInt     m_orbitEscapeFrame;


//  ObjectID        m_howitzerID;
  ObjectID        m_gattlingID;


	RadiusDecal			m_attackAreaDecal;
	RadiusDecal			m_targetingReticleDecal;




#if defined TRACKERS
  RadiusDecal			m_howitzerTrackerDecal;
#endif

  AudioEventRTS m_afterburnerSound;
  AudioEventRTS m_howitzerFireSound;

};
```

### `GeneralsMD/Code/GameEngine/Source/GameLogic/Object/Update/SpectreGunshipUpdate.cpp`
```cpp
// FILE: SpectreGunshipUpdate.cpp //////////////////////////////////////////////////////////////////////////
// Author: Mark Lorenzen, April 2003
// Desc:   Update module to handle weapon firing of the SpectreGunship Generals special power.
///////////////////////////////////////////////////////////////////////////////////////////////////

#include "PreRTS.h"	// This must go first in EVERY cpp file in the GameEngine

#define DEFINE_DEATH_NAMES

// INCLUDES ///////////////////////////////////////////////////////////////////////////////////////
#include "Common/GameAudio.h"
#include "Common/GameUtility.h"
#include "Common/ThingTemplate.h"
#include "Common/ThingFactory.h"
#include "Common/Player.h"
#include "Common/PlayerList.h"
#include "Common/Xfer.h"
#include "Common/ClientUpdateModule.h"

#include "GameClient/ControlBar.h"
#include "GameClient/GameClient.h"
#include "GameClient/Drawable.h"
#include "GameClient/ParticleSys.h"
#include "GameClient/FXList.h"

#include "GameLogic/Locomotor.h"
#include "GameLogic/GameLogic.h"
#include "GameLogic/PartitionManager.h"
#include "GameLogic/Object.h"
#include "GameLogic/ObjectIter.h"
#include "GameLogic/WeaponSet.h"
#include "GameLogic/Weapon.h"
#include "GameLogic/TerrainLogic.h"
#include "GameLogic/Module/SpecialPowerModule.h"
#include "GameLogic/Module/SpectreGunshipUpdate.h"
#include "GameLogic/Module/PhysicsUpdate.h"
#include "GameLogic/Module/LaserUpdate.h"
#include "GameLogic/Module/ActiveBody.h"
#include "GameLogic/Module/AIUpdate.h"
#include "GameLogic/Module/ContainModule.h"





#define ORBIT_INSERTION_SLOPE_MAX (0.8f)
#define ORBIT_INSERTION_SLOPE_MIN (0.5f)
#define ONE (1.0f)
#define ZERO (0.0f)
#define LOTS_OF_SHOTS (9999)




//-------------------------------------------------------------------------------------------------
//-------------------------------------------------------------------------------------------------
SpectreGunshipUpdateModuleData::SpectreGunshipUpdateModuleData()
{
	m_specialPowerTemplate			   = nullptr;
/******BOTH*******//*BOTH*//******BOTH*******//******BOTH*******/  m_attackAreaRadius             = 200.0f;
/*************/  m_gattlingStrafeFXParticleSystem = nullptr;
/*************/  m_howitzerWeaponTemplate = nullptr;
/*************/  m_orbitFrames                  = 0;
/*************/  m_targetingReticleRadius       = 25.0f;
/*************/  m_gunshipOrbitRadius           = 250.0f;
  m_strafingIncrement = 20.0f;
  m_orbitInsertionSlope = 0.7f;
  m_howitzerFiringRate = 10;
  m_howitzerFollowLag = 0;
  m_randomOffsetForHowitzer = 20.0f;
}

static Real zero = 0.0f;
//-------------------------------------------------------------------------------------------------
/*static*/ void SpectreGunshipUpdateModuleData::buildFieldParse(MultiIniFieldParse& p)
{
	ModuleData::buildFieldParse(p);

	static const FieldParse dataFieldParse[] =
	{
    { "SpecialPowerTemplate",           INI::parseSpecialPowerTemplate,   nullptr, offsetof( SpectreGunshipUpdateModuleData, m_specialPowerTemplate ) },
    { "GattlingTemplateName",           INI::parseAsciiString,				    nullptr, offsetof( SpectreGunshipUpdateModuleData, m_gattlingTemplateName ) },
		{ "HowitzerFiringRate",	            INI::parseDurationUnsignedInt,    nullptr, offsetof( SpectreGunshipUpdateModuleData, m_howitzerFiringRate ) },
		{ "OrbitTime",	                    INI::parseDurationUnsignedInt,		nullptr, offsetof( SpectreGunshipUpdateModuleData, m_orbitFrames ) },
		{ "HowitzerFollowLag",	            INI::parseDurationUnsignedInt,		nullptr, offsetof( SpectreGunshipUpdateModuleData, m_howitzerFollowLag ) },
    { "AttackAreaRadius",	              INI::parseReal,				            nullptr, offsetof( SpectreGunshipUpdateModuleData, m_attackAreaRadius ) },
		{ "StrafingIncrement",	            INI::parseReal,				            nullptr, offsetof( SpectreGunshipUpdateModuleData, m_strafingIncrement ) },
		{ "OrbitInsertionSlope",	          INI::parseReal,	  			          nullptr, offsetof( SpectreGunshipUpdateModuleData, m_orbitInsertionSlope ) },
		{ "RandomOffsetForHowitzer",        INI::parseReal,	                  nullptr, offsetof( SpectreGunshipUpdateModuleData, m_randomOffsetForHowitzer ) },
		{ "TargetingReticleRadius",	        INI::parseReal,				            nullptr, offsetof( SpectreGunshipUpdateModuleData, m_targetingReticleRadius ) },
		{ "GunshipOrbitRadius",	            INI::parseReal,				            nullptr, offsetof( SpectreGunshipUpdateModuleData, m_gunshipOrbitRadius ) },
		{ "HowitzerWeaponTemplate",				  INI::parseWeaponTemplate,				  nullptr, offsetof( SpectreGunshipUpdateModuleData, m_howitzerWeaponTemplate ) },
		{ "GattlingStrafeFXParticleSystem",	INI::parseParticleSystemTemplate, nullptr, offsetof( SpectreGunshipUpdateModuleData, m_gattlingStrafeFXParticleSystem ) },
		{ "AttackAreaDecal",		            RadiusDecalTemplate::parseRadiusDecalTemplate,	nullptr, offsetof( SpectreGunshipUpdateModuleData, m_attackAreaDecalTemplate ) },
		{ "TargetingReticleDecal",		      RadiusDecalTemplate::parseRadiusDecalTemplate,	nullptr, offsetof( SpectreGunshipUpdateModuleData, m_targetingReticleDecalTemplate ) },




    { nullptr, nullptr, nullptr, 0 }
	};
	p.add(dataFieldParse);
}

//-------------------------------------------------------------------------------------------------
SpectreGunshipUpdate::SpectreGunshipUpdate( Thing *thing, const ModuleData* moduleData ) : SpecialPowerUpdateModule( thing, moduleData )
{
	m_specialPowerModule = nullptr;
  m_gattlingID = INVALID_ID;
	m_status = GUNSHIP_STATUS_IDLE;
	m_initialTargetPosition.zero();
	m_overrideTargetDestination.zero();
  m_gattlingTargetPosition.zero();
  m_positionToShootAt.zero();
	m_attackAreaDecal.clear();
	m_targetingReticleDecal.clear();
  m_orbitEscapeFrame = 0;
	m_afterburnerSound = *(getObject()->getTemplate()->getPerUnitSound("Afterburner"));
	m_howitzerFireSound = *(getObject()->getTemplate()->getPerUnitSound("HowitzerFire"));

  m_okToFireHowitzerCounter = 0;

#if defined TRACKERS
m_howitzerTrackerDecal.clear();
#endif

}

//-------------------------------------------------------------------------------------------------
SpectreGunshipUpdate::~SpectreGunshipUpdate()
{
	m_attackAreaDecal.clear();
	m_targetingReticleDecal.clear();

#if defined TRACKERS
m_howitzerTrackerDecal.clear();
#endif

}

//-------------------------------------------------------------------------------------------------
// Validate that we have the necessary data from the ini file.
//-------------------------------------------------------------------------------------------------
void SpectreGunshipUpdate::onObjectCreated()
{
	const SpectreGunshipUpdateModuleData *data = getSpectreGunshipUpdateModuleData();
	Object *obj = getObject();

	if( !data->m_specialPowerTemplate )
	{
		DEBUG_CRASH( ("%s object's SpectreGunshipUpdate lacks access to the SpecialPowerTemplate. Needs to be specified in ini.", obj->getTemplate()->getName().str() ) );
		return;
	}

	m_specialPowerModule = obj->getSpecialPowerModule( data->m_specialPowerTemplate );
  m_satellitePosition.set( *obj->getPosition() );
}

//-------------------------------------------------------------------------------------------------
Bool SpectreGunshipUpdate::initiateIntentToDoSpecialPower(const SpecialPowerTemplate *specialPowerTemplate, const Object *targetObj, const Coord3D *targetPos, const Waypoint *way, UnsignedInt commandOptions )
{
	const SpectreGunshipUpdateModuleData *data = getSpectreGunshipUpdateModuleData();

	if( m_specialPowerModule->getSpecialPowerTemplate() != specialPowerTemplate )
	{
		//Check to make sure our modules are connected.
		return FALSE;
	}

	if( !BitIsSet( commandOptions, COMMAND_FIRED_BY_SCRIPT ) )
	{
		m_initialTargetPosition.set( *targetPos );
		m_overrideTargetDestination.set( *targetPos );
    m_gattlingTargetPosition.set( *targetPos );
	}
	else
	{
		UnsignedInt now = TheGameLogic->getFrame();
		m_specialPowerModule->setReadyFrame( now );
   	m_initialTargetPosition.set( *targetPos );
		setLogicalStatus( GUNSHIP_STATUS_INSERTING );
	}


  Object * gunShip = getObject();


  if ( gunShip )
  {
    // MAKE TWEAKS TO AI SO SHIP MOVES PRETTY
    AIUpdateInterface *shipAI = gunShip->getAIUpdateInterface();
    if ( shipAI)
    {
     shipAI->chooseLocomotorSet( LOCOMOTORSET_PANIC );
	    shipAI->getCurLocomotor()->setAllowInvalidPosition(TRUE);
	    shipAI->getCurLocomotor()->setUltraAccurate(TRUE);	// set ultra-accurate just so AI won't try to adjust our dest
    }

    Drawable *draw = gunShip->getDrawable();
    if ( draw )
      draw->clearAndSetModelConditionState( MODELCONDITION_DOOR_1_OPENING, MODELCONDITION_DOOR_1_CLOSING );
    friend_enableAfterburners(TRUE);

    setLogicalStatus( GUNSHIP_STATUS_INSERTING ); // The gunship is en route to the tharget area, from map-edge


    // TELL THE GUNNERS ABOARD THE GUNSHIP TO HOLD THEIR FIRE UNTIL ORBIT INSERTION
        ContainModuleInterface *shipContain = gunShip->getContain();
    if ( shipContain )
    {

      Object *newGattling = TheGameLogic->findObjectByID( m_gattlingID );
	    const ThingTemplate *gattlingTemplate = TheThingFactory->findTemplate( data->m_gattlingTemplateName );
	    if( newGattling != nullptr )
      {
        m_gattlingID = INVALID_ID;
        newGattling = nullptr;
      }
      if ( gattlingTemplate )
      {
        newGattling = TheThingFactory->newObject( gattlingTemplate, getObject()->getTeam() );
        DEBUG_ASSERTCRASH( gunShip, ("SpecterGunshipUpdate failed to find or create a GATTLING object"));
        shipContain->addToContain( newGattling );
        m_gattlingID = newGattling->getID();
      }


      Object *gattling = TheGameLogic->findObjectByID( m_gattlingID );
      if ( gattling )
        gattling->setDisabled ( DISABLED_PARALYZED );

    }

  }


	data->m_attackAreaDecalTemplate.createRadiusDecal( *getObject()->getPosition(), data->m_attackAreaRadius, getObject()->getControllingPlayer(), m_attackAreaDecal);
	data->m_targetingReticleDecalTemplate.createRadiusDecal( *getObject()->getPosition(), data->m_targetingReticleRadius, getObject()->getControllingPlayer(), m_targetingReticleDecal);


#if defined TRACKERS
	data->m_targetingReticleDecalTemplate.createRadiusDecal( *getObject()->getPosition(), data->m_targetingReticleRadius, getObject()->getControllingPlayer(), m_howitzerTrackerDecal);
#endif


	SpecialPowerModuleInterface *spmInterface = getObject()->getSpecialPowerModule( specialPowerTemplate );
	if( spmInterface )
	{
		SpecialPowerModule *spModule = (SpecialPowerModule*)spmInterface;
		spModule->markSpecialPowerTriggered( &m_initialTargetPosition );
	}

	return TRUE;
}

//-------------------------------------------------------------------------------------------------
Bool SpectreGunshipUpdate::isPowerCurrentlyInUse( const CommandButton *command ) const
{
	return false;
}

//-------------------------------------------------------------------------------------------------
void SpectreGunshipUpdate::setSpecialPowerOverridableDestination( const Coord3D *loc )
{
	Object *me = getObject();
	if( !me->isDisabled() )
	{
		m_overrideTargetDestination = *loc;

		if( me->getControllingPlayer()  &&  me->getControllingPlayer()->isLocalPlayer() )
		{
			AudioEventRTS soundToPlay = *me->getTemplate()->getVoiceAttack();
			soundToPlay.setObjectID( me->getID() );
			TheAudio->addAudioEvent(&soundToPlay);
		}
	}
}

//-------------------------------------------------------------------------------------------------
Bool SpectreGunshipUpdate::isPointOffMap( const Coord3D& testPos ) const
{
	Region3D mapRegion;
	TheTerrainLogic->getExtentIncludingBorder( &mapRegion );

	if (!mapRegion.containsWithin( testPos.asCoord2D() ))
		return true;

	return false;
}


// PARTITION FILTERS!
//-----------------------------------------------------------------------------
class PartitionFilterLiveMapEnemies : public PartitionFilter
{
private:
	const Object *m_obj;
public:
	PartitionFilterLiveMapEnemies(const Object *obj) : m_obj(obj) { }

	virtual Bool allow(Object *objOther) override
	{
		// this is way fast (bit test) so do it first.
		if (objOther->isEffectivelyDead())
			return false;

		// this is also way fast (bit test) so do it next.
		if (objOther->isOffMap() != m_obj->isOffMap())
			return false;

		Relationship r = m_obj->getRelationship(objOther);
		if (r != ENEMIES)
			return false;

		return true;
	}

#if defined(RTS_DEBUG)
	virtual const char* debugGetName() override { return "PartitionFilterLiveMapEnemies"; }
#endif
};
//-----------------------------------------------------------------------------





//-------------------------------------------------------------------------------------------------
/** The update callback. */
//-------------------------------------------------------------------------------------------------
UpdateSleepTime SpectreGunshipUpdate::update()
{
	const SpectreGunshipUpdateModuleData *data = getSpectreGunshipUpdateModuleData();

   Object *gunship = getObject();
   if ( gunship )
   {


      if ( gunship->isEffectivelyDead() )
        return UPDATE_SLEEP_FOREVER;




      m_attackAreaDecal.update();
      m_targetingReticleDecal.update();
#if defined TRACKERS
	    m_howitzerTrackerDecal.update();
#endif

      AIUpdateInterface *shipAI = gunship->getAIUpdateInterface();
      AIUpdateInterface *gattlingAI = nullptr;

      Object *gattling = TheGameLogic->findObjectByID( m_gattlingID );
      if ( gattling )
      {
				gattlingAI = gattling->getAIUpdateInterface();
      }



      if ( m_status == GUNSHIP_STATUS_INSERTING || m_status == GUNSHIP_STATUS_ORBITING )
      {


  //   init'l    apogee
  //   target *<-------->*
  //    posi  ^\         /
  //          | \      /
  //  perigee |  \   /
  //          |   */ declination
  //          |  / \
  //          v/    * m_satelliteposition
  //          *
  //          |
  //          |
  //          |
  //          |
  //          |
  //          * gunship->getPosition()

        //perigee is the point in the orbital arc nearest the satellite being captured
        Coord3D perigee = *gunship->getPosition();
        perigee.sub( m_initialTargetPosition );
        perigee.z = zero;
        Real distanceToTarget = perigee.length();
        perigee.normalize();

        //apogee is the anteclockwise point farthest from the perigee line
        Coord3D apogee;
        apogee.z = zero;
        apogee.x = -perigee.y;
        apogee.y =  perigee.x;

        // declination intersects line [p][a], given an attack slope of n1/n2
        Coord3D declination;
        Real n1 = min( ORBIT_INSERTION_SLOPE_MAX, max(ORBIT_INSERTION_SLOPE_MIN, data->m_orbitInsertionSlope) );
        Real n2 = ONE - n1;
        declination.z = zero;
        declination.x = ( perigee.x * n1 ) + ( apogee.x * n2 );
        declination.y = ( perigee.y * n1 ) + ( apogee.y * n2 );

        //scale out to the orbital radius
        Real orbitalRadius = data->m_gunshipOrbitRadius;
        declination.x *= orbitalRadius;
        declination.y *= orbitalRadius;

        m_satellitePosition.x = m_initialTargetPosition.x + declination.x;
        m_satellitePosition.y = m_initialTargetPosition.y + declination.y;

        if ( shipAI)
        {
           shipAI->aiMoveToPosition( &m_satellitePosition, CMD_FROM_AI );
        }

        Real constraintRadius = data->m_attackAreaRadius - data->m_targetingReticleRadius;

        //Constrain Target Override to the targeting radius
        Coord3D overrideTargetDelta = m_initialTargetPosition;
        overrideTargetDelta.sub( m_overrideTargetDestination );
        if ( overrideTargetDelta.length() > constraintRadius )
        {
          overrideTargetDelta.normalize();
          overrideTargetDelta.x *= constraintRadius;
          overrideTargetDelta.y *= constraintRadius;

          m_overrideTargetDestination.x = m_initialTargetPosition.x - overrideTargetDelta.x;
          m_overrideTargetDestination.y = m_initialTargetPosition.y - overrideTargetDelta.y;

        }

        m_attackAreaDecal.setPosition( m_initialTargetPosition );
        m_targetingReticleDecal.setPosition( m_overrideTargetDestination );


#if defined TRACKERS
	 m_howitzerTrackerDecal.setPosition( m_gattlingTargetPosition );
#endif


        if ( (m_status == GUNSHIP_STATUS_INSERTING) && (distanceToTarget < orbitalRadius ) )// close enough to shoot
        {
          setLogicalStatus( GUNSHIP_STATUS_ORBITING );
          m_orbitEscapeFrame = TheGameLogic->getFrame() + data->m_orbitFrames;

          Object *gattling = TheGameLogic->findObjectByID( m_gattlingID );
          if ( gattling )
            gattling->clearDisabled ( DISABLED_PARALYZED );

          AIUpdateInterface *shipAI = gunship->getAIUpdateInterface();
          if ( shipAI)
          {
            shipAI->chooseLocomotorSet( LOCOMOTORSET_NORMAL );
	          shipAI->getCurLocomotor()->setAllowInvalidPosition(TRUE);
	          shipAI->getCurLocomotor()->setUltraAccurate(TRUE);	// set ultra-accurate just so AI won't try to adjust our dest
          }

          Drawable *draw = gunship->getDrawable();
          if ( draw )
            draw->clearAndSetModelConditionState( MODELCONDITION_DOOR_1_CLOSING, MODELCONDITION_DOOR_1_OPENING );
          friend_enableAfterburners(FALSE);

        }

      }


      if ( m_status == GUNSHIP_STATUS_ORBITING )
      {
        Object *validTargetObject = nullptr;


        if ( TheGameLogic->getFrame() >= m_orbitEscapeFrame )
        {
          cleanUp();
          setLogicalStatus( GUNSHIP_STATUS_DEPARTING );

          // CEASE FIRE, RETURN TO BASE
          disengageAndDepartAO( gunship );


        }
        else
        {

          // ONLY EVERY FEW FRAMES DO WE RE_EVALUATE THE TARGET OBJECT
          if ( TheGameLogic->getFrame() %data->m_howitzerFiringRate < ONE )
          {

            m_positionToShootAt = m_overrideTargetDestination; // unless we get a hit, below

	          PartitionFilterLiveMapEnemies filterObvious( gunship );
	          PartitionFilterStealthedAndUndetected filterStealth( gunship, false );
	          PartitionFilterPossibleToAttack filterAttack(ATTACK_NEW_TARGET, gunship, CMD_FROM_AI);
	          PartitionFilterFreeOfFog filterFogged( gunship->getControllingPlayer()->getPlayerIndex() );
	          PartitionFilter *filters[6];
	          Int numFilters = 0;
	          filters[numFilters++] = &filterObvious;
	          filters[numFilters++] = &filterStealth;
	          filters[numFilters++] = &filterAttack;
	          filters[numFilters++] = &filterFogged;
	          filters[numFilters] = nullptr;



            // THIS WILL FIND A VALID TARGET WITHIN THE TARGETING RETICLE
	          ObjectIterator *iter = ThePartitionManager->iterateObjectsInRange(&m_overrideTargetDestination,
              data->m_targetingReticleRadius,
              FROM_BOUNDINGSPHERE_2D,
              filters,
              ITER_SORTED_NEAR_TO_FAR);
	          MemoryPoolObjectHolder holder(iter);
	          for (Object *theEnemy = iter->first(); theEnemy; theEnemy = iter->next())
	          {
              if ( theEnemy && isFairDistanceFromShip( theEnemy ) )
              {
                validTargetObject = theEnemy;
                break;
              }
	          }



            // WE WANT THE WIDE_RANGE AUTOACQUIRE POWER DISABLED FOR HUMAN PLAYERS
            // SO THAT THE SPECTREGUNSHIP REQUIRES BABYSITTING AT ALL TIMES
            if (gunship->getControllingPlayer()->getPlayerType() != PLAYER_HUMAN )
            {
              if ( ! validTargetObject )
              {
                // set a flag to start the targeting decal fading, since there is nothing to kill there
                // THIS WILL FIND A VALID TARGET ANYWHERE INSIDE THE TARGETING AREA (THE BIG CIRCLE)
	              ObjectIterator *iter = ThePartitionManager->iterateObjectsInRange(&m_initialTargetPosition,
                  data->m_attackAreaRadius,
                  FROM_BOUNDINGSPHERE_2D,
                  filters,
                  ITER_SORTED_NEAR_TO_FAR);
	              MemoryPoolObjectHolder holder(iter);
	              for (Object *theEnemy = iter->first(); theEnemy; theEnemy = iter->next())
	              {
                  if ( theEnemy && isFairDistanceFromShip( theEnemy ) )
                  {
                    // WE GOT A HIT!!!! SHOOT HIM!
                    validTargetObject = theEnemy;
                    m_positionToShootAt = *validTargetObject->getPosition();

                    break;
                  }
	              }
              }
            }



            //lets keep a constant barrage of gattling bullets on the current aim location
				    if( gattlingAI )
				    {
              if ( validTargetObject )// either in the reticle or the targeting area
                gattlingAI->aiAttackObject( validTargetObject, LOTS_OF_SHOTS, CMD_FROM_AI );
              else
  					    gattlingAI->aiAttackPosition( &m_gattlingTargetPosition, LOTS_OF_SHOTS, CMD_FROM_AI );
				    }




            // IF THE GATTLING GUN HAS BEEN PLINKING THE TARGET LONG ENOUGH, LETS FOLLOW WITH A VOLLEY OF HOWITZER FIRE
            if ( m_okToFireHowitzerCounter > data->m_howitzerFollowLag )
            {
              WeaponTemplate *wt = data->m_howitzerWeaponTemplate;
              if( wt )
              {
                Coord3D attackPositionWithRandomOffset;
                Real offs = data->m_randomOffsetForHowitzer;
                attackPositionWithRandomOffset.x = m_gattlingTargetPosition.x + GameLogicRandomValue( -offs, offs );
                attackPositionWithRandomOffset.y = m_gattlingTargetPosition.y + GameLogicRandomValue( -offs, offs );
                attackPositionWithRandomOffset.z = m_gattlingTargetPosition.z;
	              TheWeaponStore->createAndFireTempWeapon( wt, gunship, &attackPositionWithRandomOffset );

                m_howitzerFireSound.setObjectID(gunship->getID());
                TheAudio->addAudioEvent( &m_howitzerFireSound );

              }
            }


          }





          // GATTLING TARGETING LOGIC------------------------------------------
#if RETAIL_COMPATIBLE_CRC
				  // TheSuperHackers @fix The particle system is now decoupled from the logic crc
				  const ParticleSystemTemplate *tmp = data->m_gattlingStrafeFXParticleSystem;
				  if (tmp && gattling && gattling->testStatus( OBJECT_STATUS_IS_FIRING_WEAPON) )
#else
				  if (gattling && gattling->testStatus( OBJECT_STATUS_IS_FIRING_WEAPON) )
#endif
				  {



            // I am going to wind my gattling gun toward the next good spot,
            //whether an object's position or a cursor position


            Coord3D delta = m_positionToShootAt;
            delta.sub( m_gattlingTargetPosition );
            Real dist = delta.length();
            if ( dist < data->m_strafingIncrement )
            {
              m_gattlingTargetPosition = m_positionToShootAt;
              ++m_okToFireHowitzerCounter;
            }
            else
            {
              m_okToFireHowitzerCounter = ZERO;
              delta.normalize();
              delta.scale( data->m_strafingIncrement );
              m_gattlingTargetPosition.add( delta );
            }


			const Player *localPlayer = rts::getObservedOrLocalPlayer();

			//Make sure the gunship is visible to the player before drawing effects.
			if ( gunship->getShroudedStatus( localPlayer->getPlayerIndex() ) <= OBJECTSHROUD_PARTIAL_CLEAR )
			{

				// This makes the client smoke effects of the gattling cannon strafing the ground toward the attack position
						  ParticleSystem *sys = TheParticleSystemManager->createParticleSystem(data->m_gattlingStrafeFXParticleSystem);
						  if (sys)
				{
				  Coord3D impactPosition;
				  impactPosition.x = m_gattlingTargetPosition.x + GameClientRandomValueReal( -5.0f, 5.0f );
				  impactPosition.y = m_gattlingTargetPosition.y + GameClientRandomValueReal( -5.0f, 5.0f );
				  impactPosition.z = TheTerrainLogic->getGroundHeight( impactPosition.x, impactPosition.y );
							  sys->setPosition( &impactPosition );

				}
			}

          }
        }


      }
      else if ( m_status == GUNSHIP_STATUS_DEPARTING )
      {
        if ( isPointOffMap( *gunship->getPosition() ) )
        {

          TheGameLogic->destroyObject( gunship );
          setLogicalStatus( GUNSHIP_STATUS_IDLE );

          cleanUp();

          // HERE WE NEED TO CLEAN UP THE TERRAIN DECALS, AND ANYTHING ELSE THAT WAS CREATED IN INIT-INTENT[]

        }
      }

   }
   else if ( m_status != GUNSHIP_STATUS_IDLE )
   {
     //OH MY GOODNESS, THE GUNSHIP MUST HAVE GOTTEN SHOT DOWN!
      setLogicalStatus( GUNSHIP_STATUS_IDLE );

      cleanUp();
   }










	return UPDATE_SLEEP_NONE;

}


//-------------------------------------------------------------------------------------------------
void SpectreGunshipUpdate::friend_enableAfterburners(Bool v)
{
	Object* gunship = getObject();
	if (v)
	{
		gunship->setModelConditionState(MODELCONDITION_JETAFTERBURNER);
		if (!m_afterburnerSound.isCurrentlyPlaying())
		{
			m_afterburnerSound.setObjectID(gunship->getID());
			m_afterburnerSound.setPlayingHandle(TheAudio->addAudioEvent(&m_afterburnerSound));
		}
	}
	else
	{
		gunship->clearModelConditionState(MODELCONDITION_JETAFTERBURNER);
		if (m_afterburnerSound.isCurrentlyPlaying())
		{
			TheAudio->removeAudioEvent(m_afterburnerSound.getPlayingHandle());
		}
	}
}



Bool SpectreGunshipUpdate::isFairDistanceFromShip( Object *target )
{

  Object *gunship = getObject();
  if ( !gunship )
    return FALSE;

  if ( ! target )
    return FALSE;

  const Coord3D *targetPosition = target->getPosition();
  const Coord3D *gunshipPosition = gunship->getPosition();

  Coord3D shipToTargetDelta;
  shipToTargetDelta.x = gunshipPosition->x - targetPosition->x;
  shipToTargetDelta.y = gunshipPosition->y - targetPosition->y;
  shipToTargetDelta.z = 0.0f;

  return (shipToTargetDelta.length() > getSpectreGunshipUpdateModuleData()->m_gunshipOrbitRadius * 0.75f );

}







//-------------------------------------------------------------------------------------------------
void SpectreGunshipUpdate::cleanUp()
{
  m_attackAreaDecal.clear();
  m_targetingReticleDecal.clear();


  Object *gattling = TheGameLogic->findObjectByID( m_gattlingID );
  if ( gattling )
    TheGameLogic->destroyObject( gattling );

#if defined TRACKERS
	 m_howitzerTrackerDecal.clear();
#endif
}





// --------------------------------------------------------------------------------------------------
void SpectreGunshipUpdate::disengageAndDepartAO( Object *gunship )
{

  if ( gunship == nullptr )
    return;

  AIUpdateInterface *shipAI = gunship->getAIUpdateInterface();

  if ( shipAI)
  {
    Coord3D exitPoint;// head off the map in the direction you are facing
    gunship->getUnitDirectionVector3D( exitPoint );
    Real mapSize = 99999.0f;
    exitPoint.x *= mapSize;
    exitPoint.y *= mapSize;
    exitPoint.add( *gunship->getPosition() );

    shipAI->aiMoveToPosition( &exitPoint, CMD_FROM_AI );



  }


    Object *gattling = TheGameLogic->findObjectByID( m_gattlingID );
    if ( gattling )
      gattling->setDisabled ( DISABLED_PARALYZED );


    if ( shipAI)
    {
      shipAI->chooseLocomotorSet( LOCOMOTORSET_PANIC );
	    shipAI->getCurLocomotor()->setAllowInvalidPosition(TRUE);
	    shipAI->getCurLocomotor()->setUltraAccurate(TRUE);	// set ultra-accurate just so AI won't try to adjust our dest
    }

    Drawable *draw = gunship->getDrawable();
    if ( draw )
      draw->clearAndSetModelConditionState( MODELCONDITION_DOOR_1_OPENING, MODELCONDITION_DOOR_1_CLOSING );
          friend_enableAfterburners(TRUE);


  cleanUp();

}




//-------------------------------------------------------------------------------------------------
Bool SpectreGunshipUpdate::doesSpecialPowerHaveOverridableDestinationActive() const
{
	 return m_status < GUNSHIP_STATUS_DEPARTING;
}


// ------------------------------------------------------------------------------------------------
/** CRC */
// ------------------------------------------------------------------------------------------------
void SpectreGunshipUpdate::crc( Xfer *xfer )
{

	// extend base class
	UpdateModule::crc( xfer );

}

// ------------------------------------------------------------------------------------------------
/** Xfer method
	* Version Info:
	* 1: Initial version
	* 2: Can't flat-save decals, that's a hella crash (they aren't saved (no memory) and they have a pointer in them).  And half the class wasn't saved.
*/
// ------------------------------------------------------------------------------------------------
void SpectreGunshipUpdate::xfer( Xfer *xfer )
{
//	const SpectreGunshipUpdateModuleData *data = getSpectreGunshipUpdateModuleData();

	// version
	XferVersion currentVersion = 2;
	XferVersion version = currentVersion;
	xfer->xferVersion( &version, currentVersion );

	// extend base class
	UpdateModule::xfer( xfer );




  // The initial target destination.
	xfer->xferCoord3D( &m_initialTargetPosition );
	// The manual override target destination.
	xfer->xferCoord3D( &m_overrideTargetDestination );
	// The current move-to point of the gunship.
	xfer->xferCoord3D( &m_satellitePosition );
	// status
	xfer->xferUser( &m_status, sizeof( GunshipStatus ) );

  xfer->xferUnsignedInt( &m_orbitEscapeFrame );


	if( version < 2 )
	{
		xfer->xferUser( &m_attackAreaDecal, sizeof( RadiusDecal ) );
		xfer->xferUser( &m_targetingReticleDecal, sizeof( RadiusDecal ) );

#if defined TRACKERS
		xfer->xferUser( &m_howitzerTrackerDecal, sizeof( RadiusDecal ) );
#endif
	}

	if( version >= 2 )
	{
		xfer->xferCoord3D( &m_gattlingTargetPosition );
		xfer->xferCoord3D( &m_positionToShootAt );
	  xfer->xferUnsignedInt( &m_okToFireHowitzerCounter );
		xfer->xferObjectID( &m_gattlingID );
	}

}

// ------------------------------------------------------------------------------------------------
/** Load post process */
// ------------------------------------------------------------------------------------------------
void SpectreGunshipUpdate::loadPostProcess()
{

	// extend base class
	UpdateModule::loadPostProcess();

}
```
