# Translation Packet `PKT-312`: `ChinookAIUpdate`

## 1. Compartmentalization & Routing Metadata
- **Packet ID:** `PKT-312`
- **Work Package:** `WP-5.4` (Phase 5)
- **Complexity & Assigned Tier:** Class `C3` -> `tier:2-engineer`
- **Environment Access:** `env:ephemeral-web`
- **FFI Seam Pattern:** Pattern 3: RustBehaviorModuleAdapter
- **Allowed Rust Output File:** `crates/zh_logic/src/modules/update/chinook_ai_update.rs` *(Plus removing `#[ignore]` in the corresponding `crates/zh_logic/tests/golden_*.rs` test file; do not modify other files)*
- **Mandatory V&V Gates:** `V1, V2-Golden, V2-FFI, V3, V4`
- **Local / Ephemeral-Web Verification Commands:**
  ```bash
  python3 scripts/lint_determinism.py && cargo test --workspace
  ```

## 2. AST/Source-Extracted Determinism Invariants
- **Direct Engine `#include` Dependencies (24):**
  - `Common/ActionManager.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/Common/ActionManager.h`
  - `Common/DrawModule.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/Common/DrawModule.h`
  - `Common/GameState.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/Common/GameState.h`
  - `Common/GameUtility.h` -> `vendor/GeneralsX/Core/GameEngine/Include/Common/GameUtility.h`
  - `Common/GlobalData.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/Common/GlobalData.h`
  - `Common/Player.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/Common/Player.h`
  - `Common/PlayerList.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/Common/PlayerList.h`
  - `Common/RandomValue.h` -> `vendor/GeneralsX/Core/GameEngine/Include/Common/RandomValue.h`
  - `Common/Team.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/Common/Team.h`
  - `Common/ThingFactory.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/Common/ThingFactory.h`
  - `Common/ThingTemplate.h` -> `vendor/GeneralsX/Core/GameEngine/Include/Common/ThingTemplate.h`
  - `Common/Xfer.h` -> `vendor/GeneralsX/Core/GameEngine/Include/Common/Xfer.h`
  - `GameClient/Drawable.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameClient/Drawable.h`
  - `GameClient/GameClient.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameClient/GameClient.h`
  - `GameClient/ParticleSys.h` -> `vendor/GeneralsX/Core/GameEngine/Include/GameClient/ParticleSys.h`
  - `GameLogic/AIPathfind.h` -> `vendor/GeneralsX/Core/GameEngine/Include/GameLogic/AIPathfind.h`
  - `GameLogic/AIStateMachine.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/AIStateMachine.h`
  - `GameLogic/Locomotor.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Locomotor.h`
  - `GameLogic/Module/ChinookAIUpdate.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Module/ChinookAIUpdate.h`
  - `GameLogic/Module/ContainModule.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Module/ContainModule.h`
  - `GameLogic/Module/PhysicsUpdate.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Module/PhysicsUpdate.h`
  - `GameLogic/Module/SupplyTruckAIUpdate.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/Module/SupplyTruckAIUpdate.h`
  - `GameLogic/PartitionManager.h` -> `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Include/GameLogic/PartitionManager.h`
  - `PreRTS.h`
- **INI `FieldParse` Table Entries (16):**
  - `"RappelSpeed" => INI::parseVelocityReal`
  - `"RopeDropSpeed" => INI::parseVelocityReal`
  - `"RopeName" => INI::parseAsciiString`
  - `"RopeFinalHeight" => INI::parseReal`
  - `"RopeWidth" => INI::parseReal`
  - `"RopeWobbleLen" => INI::parseReal`
  - `"RopeWobbleAmplitude" => INI::parseReal`
  - `"RopeWobbleRate" => INI::parseAngularVelocityReal`
  - `"RopeColor" => INI::parseRGBColor`
  - `"NumRopes" => INI::parseUnsignedInt`
  - `"PerRopeDelayMin" => INI::parseDurationUnsignedInt`
  - `"PerRopeDelayMax" => INI::parseDurationUnsignedInt`
  - `"MinDropHeight" => INI::parseReal`
  - `"WaitForRopesToDrop" => INI::parseBool`
  - `"RotorWashParticleSystem" => INI::parseAsciiString`
  - `"UpgradedSupplyBoost" => INI::parseInt`
- **`Snapshot::crc` / `Snapshot::xfer` Serialization Sequence (22 calls — preserve order identically):**
  1. `xferVersion( &version, currentVersion )`
  2. `xferCoord3D(&m_destLoc)`
  3. `xferBool(&m_landing)`
  4. `xferVersion( &version, currentVersion )`
  5. `xferInt(&numRopes)`
  6. `xferDrawableID(&info.ropeID)`
  7. `xferMatrix3D(&info.dropStartMtx)`
  8. `xferReal(&info.ropeSpeed)`
  9. `xferReal(&info.ropeLen)`
  10. `xferReal(&info.ropeLenMax)`
  11. `xferUnsignedInt(&info.nextDropTime)`
  12. `xferSTLObjectIDList(&info.rappellerIDs)`
  13. `xferVersion( &version, currentVersion )`
  14. `xferReal(&m_oldPreferredHeight)`
  15. `xferReal(&m_newPreferredHeight)`
  16. `xferReal(&m_destZ)`
  17. `xferVersion( &version, currentVersion )`
  18. `xferVersion( &version, currentVersion )`
  19. `xferBool(&m_hasPendingCommand)`
  20. `xferUser(&m_flightStatus, sizeof(m_flightStatus))`
  21. `xferObjectID(&m_airfieldForHealing)`
  22. `xferCoord3D( &m_originalPos )`
- **PRNG Calls (3 — preserve call order & `lo >= hi` no-advance guard):**
  - `GameLogicRandomValue(d->m_perRopeDelayMin, d->m_perRopeDelayMax)`
  - `GameLogicRandomValue(d->m_perRopeDelayMin, d->m_perRopeDelayMax)`
  - `GameClientRandomValueReal( 0.0f, chopperElevation ) < 5.0f ) { const ParticleSystemTemplate *tmp = TheParticleSystemManager->findTemplate( getChinookAIUpdateModuleData()->m_rotorWashParticleSystem )`
- **Compile-Time `RETAIL_COMPATIBLE_*` Guards (translate to `#[cfg(feature = "retail-crc")]`):**
  - `#if !RETAIL_COMPATIBLE_CRC`
  - `#if RETAIL_COMPATIBLE_CRC`
  - `#if RETAIL_COMPATIBLE_CRC || PRESERVE_CHINOOK_PASSENGER_DUMPING`

## 2.5 Existing Rust Symbol Index (Use These Exact Paths)
- `zh_logic::modules::update::ai_update`: `FAST_AS_POSSIBLE`, `MAX_WAYPOINTS`, `MAX_TURRETS`, `GUARDTARGET_LOCATION`, `GUARDTARGET_OBJECT`, `GUARDTARGET_AREA`, `GUARDTARGET_NONE`, `LocoGoalType`, `AiUpdateModuleData`, `AiCommandType`, `AiCommandParms`, `AiCall`, `AiCallEntry`, `AiCollisionEntry`, ... (+4)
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
- `zh_logic::modules::update::hack_internet_ai_update`: `HackInternetAi`
- `zh_logic::modules::update::height_die_update`: `HeightDieUpdateModuleData`, `HeightDieUpdate`
- `zh_logic::modules::update::helicopter_slow_death_update`: `HelicopterSlowDeathBehaviorModuleData`, `HelicopterSlowDeathBehavior`
- `zh_logic::modules::update::horde_update`: `HordeActionType`, `TerrainDecalType`, `HordeUpdateModuleData`, `HordeUpdate`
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
- `zh_logic::modules::update::tensile_formation_update`: `TensileFormationUpdateModuleData`, `TensileLink`, `TensileFormationUpdate`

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

### `GeneralsMD/Code/GameEngine/Include/GameLogic/Module/ChinookAIUpdate.h`
```cpp
// ChinookAIUpdate.h //////////
// Author: Steven Johnson, June 2002

#pragma once

#include "GameLogic/AIStateMachine.h"
#include "GameLogic/Module/SupplyTruckAIUpdate.h"

//-------------------------------------------------------------------------------------------------
//-------------------------------------------------------------------------------------------------
//-------------------------------------------------------------------------------------------------

//-------------------------------------------------------------------------------------------------
//-------------------------------------------------------------------------------------------------
//-------------------------------------------------------------------------------------------------

//-------------------------------------------------------------------------------------------------
class ChinookAIUpdateModuleData : public SupplyTruckAIUpdateModuleData
{
public:
	AsciiString		m_ropeName;
  AsciiString   m_rotorWashParticleSystem;
  Real					m_rappelSpeed;
	Real					m_ropeDropSpeed;
	Real					m_ropeWidth;
	Real					m_ropeFinalHeight;
	Real					m_ropeWobbleLen;
	Real					m_ropeWobbleAmp;
	Real					m_ropeWobbleRate;
	RGBColor			m_ropeColor;
	UnsignedInt		m_numRopes;
	UnsignedInt		m_perRopeDelayMin;
	UnsignedInt		m_perRopeDelayMax;
	Real					m_minDropHeight;
	Bool					m_waitForRopesToDrop;
	Int						m_upgradedSupplyBoost;

	ChinookAIUpdateModuleData();
	static void buildFieldParse(MultiIniFieldParse& p);
};

//-------------------------------------------------------------------------------------------------
enum ChinookFlightStatus CPP_11(: Int) // Stored in save file, don't renumber.  jba.
{
	CHINOOK_TAKING_OFF				= 0,
	CHINOOK_FLYING						= 1,
	CHINOOK_DOING_COMBAT_DROP	= 2,
	CHINOOK_LANDING						= 3,
	CHINOOK_LANDED						= 4
};

//-------------------------------------------------------------------------------------------------
class ChinookAIUpdate : public SupplyTruckAIUpdate
{

	MEMORY_POOL_GLUE_WITH_USERLOOKUP_CREATE( ChinookAIUpdate, "ChinookAIUpdate" )
	MAKE_STANDARD_MODULE_MACRO_WITH_MODULE_DATA( ChinookAIUpdate, ChinookAIUpdateModuleData )

public:

	ChinookAIUpdate( Thing *thing, const ModuleData* moduleData );
	// virtual destructor prototype provided by memory pool declaration

	virtual UpdateSleepTime update() override;
 	virtual void aiDoCommand(const AICommandParms* parms) override;
	virtual Bool chooseLocomotorSet(LocomotorSetType wst) override;
	// this is present solely for some transports to override, so that they can land before
	// allowing people to exit...
	virtual AIFreeToExitType getAiFreeToExit(const Object* exiter) const override;
	virtual Bool isAllowedToAdjustDestination() const override;
	virtual ObjectID getBuildingToNotPathAround() const override;

	// this is present for subclasses (eg, Chinook) to override, to
	// prevent supply-ferry behavior in some cases (eg, when toting passengers)
	virtual Bool isAvailableForSupplying() const override;
	virtual Bool isCurrentlyFerryingSupplies() const override;

	virtual Bool isIdle() const override;

	const ChinookAIUpdateModuleData* friend_getData() const { return getChinookAIUpdateModuleData(); }
	void friend_setFlightStatus(ChinookFlightStatus a) { m_flightStatus = a; }

	void recordOriginalPosition( const Coord3D &pos ) { m_originalPos.set( pos ); }
	const Coord3D* getOriginalPosition() const { return &m_originalPos; }

	virtual Int getUpgradedSupplyBoost() const override;

protected:

	virtual AIStateMachine* makeStateMachine() override;

	virtual void privateCombatDrop( Object *target, const Coord3D& pos, CommandSourceType cmdSource ) override;
	virtual void privateGetRepaired( Object *repairDepot, CommandSourceType cmdSource ) override;///< get repaired at repair depot


	virtual void privateAttackObject( Object *victim, Int maxShotsToFire, CommandSourceType cmdSource ) override;///< Extension.  Also tell occupants to attackObject
	virtual void privateAttackPosition( const Coord3D *pos, Int maxShotsToFire, CommandSourceType cmdSource ) override;///< Extension.  Also tell occupants to attackPosition
	virtual void privateForceAttackObject( Object *victim, Int maxShotsToFire, CommandSourceType cmdSource ) override;///< Extension.  Also tell occupants to forceAttackObject

  virtual void privateIdle(CommandSourceType cmdSource) override;

  void private___TellPortableStructureToAttackWithMe( Object *victim, Int maxShotsToFire, CommandSourceType cmdSource );


private:

	void setMyState( StateID cmd, Object* target, const Coord3D* pos, CommandSourceType cmdSource );
	void setAirfieldForHealing(ObjectID id);

	AICommandParmsStorage		m_pendingCommand;
	ChinookFlightStatus			m_flightStatus;
	ObjectID								m_airfieldForHealing;
	Coord3D									m_originalPos;
	Bool										m_hasPendingCommand;
};
```

### `GeneralsMD/Code/GameEngine/Source/GameLogic/Object/Update/AIUpdate/ChinookAIUpdate.cpp`
```cpp
// ChinookAIUpdate.cpp //////////

#include "PreRTS.h"	// This must go first in EVERY cpp file in the GameEngine

#define DEFINE_VETERANCY_NAMES				// for TheVeterancyNames[]

#include "Common/ActionManager.h"
#include "Common/DrawModule.h"
#include "Common/GameState.h"
#include "Common/GameUtility.h"
#include "Common/GlobalData.h"
#include "Common/RandomValue.h"
#include "Common/Team.h"
#include "Common/ThingFactory.h"
#include "Common/ThingTemplate.h"
#include "Common/Xfer.h"
#include "Common/Player.h"
#include "Common/PlayerList.h"
#include "GameClient/Drawable.h"
#include "GameClient/GameClient.h"
#include "GameClient/ParticleSys.h"
#include "GameLogic/AIPathfind.h"
#include "GameLogic/Locomotor.h"
#include "GameLogic/Module/ContainModule.h"
#include "GameLogic/Module/ChinookAIUpdate.h"
#include "GameLogic/Module/PhysicsUpdate.h"
#include "GameLogic/PartitionManager.h"

const Real BIGNUM = 99999.0f;


//-------------------------------------------------------------------------------------------------
enum ChinookAIStateType CPP_11(: Int)
{
	// note that these must be distinct (numerically) from AIStateType. ick.
	ChinookAIStateType_FIRST = 1000,

	TAKING_OFF,
	LANDING,

	MOVE_TO_AND_LAND,

	MOVE_TO_AND_EVAC,
	LAND_AND_EVAC,
	EVAC_AND_TAKEOFF,

	MOVE_TO_AND_EVAC_AND_EXIT,
	LAND_AND_EVAC_AND_EXIT,
	EVAC_AND_EXIT,
	TAKEOFF_AND_EXIT,
	HEAD_OFF_MAP,

	MOVE_TO_COMBAT_DROP,
	DO_COMBAT_DROP,
	MOVE_TO_AND_EVAC_AND_EXIT_INIT
};


//-------------------------------------------------------------------------------------------------
//-------------------------------------------------------------------------------------------------
//-------------------------------------------------------------------------------------------------

//-------------------------------------------------------------------------------------------------
static Real calcDistSqr(const Coord3D& a, const Coord3D& b)
{
	return sqr(a.x-b.x) + sqr(a.y-b.y) + sqr(a.z-b.z);
}

//-------------------------------------------------------------------------------------------------
static Object* getPotentialRappeller(Object* obj)
{
	const ContainedItemsList* items = obj->getContain() ? obj->getContain()->getContainedItemsList() : nullptr;
	if (items)
	{
		for (ContainedItemsList::const_iterator it = items->begin(); it != items->end(); ++it )
		{
			Object* rider = *it;
			if (rider->isKindOf(KINDOF_CAN_RAPPEL))
			{
				return rider;
			}
		}
	}
	return nullptr;
}

//----------------------------------------------------------------------------------------------------------
class ChinookEvacuateState : public State
{
	MEMORY_POOL_GLUE_WITH_USERLOOKUP_CREATE(ChinookEvacuateState, "ChinookEvacuateState")
protected:
	// snapshot interface	STUBBED - no member vars to save. jba.
	virtual void crc( Xfer *xfer ) override {};
	virtual void xfer( Xfer *xfer ) override {};
	virtual void loadPostProcess() override {};
public:
	ChinookEvacuateState( StateMachine *machine ) : State( machine, "ChinookEvacuateState" ) { }

	virtual StateReturnType onEnter() override
	{
		Object* obj = getMachineOwner();
		if( obj->getContain() )
		{
			obj->getContain()->removeAllContained(FALSE);
		}
		obj->getTeam()->setActive();	// why? I don't know.
		return STATE_SUCCESS;
	}

	virtual StateReturnType update() override
	{
		return STATE_SUCCESS;
	}
};
EMPTY_DTOR(ChinookEvacuateState)

//-------------------------------------------------------------------------------------------------
class ChinookHeadOffMapState :  public State
{
	MEMORY_POOL_GLUE_WITH_USERLOOKUP_CREATE(ChinookHeadOffMapState, "ChinookHeadOffMapState")
	//I'm outta here
protected:
	// snapshot interface	STUBBED - no member vars to save. jba.
	virtual void crc( Xfer *xfer ) override {};
	virtual void xfer( Xfer *xfer ) override {};
	virtual void loadPostProcess() override {};
public:
	ChinookHeadOffMapState( StateMachine *machine ) : State( machine, "ChinookHeadOffMapState" ) {}

	virtual StateReturnType onEnter() override // Give move order out of town
	{
		Object *owner = getMachineOwner();
		ChinookAIUpdate* ai = (ChinookAIUpdate*)owner->getAIUpdateInterface();

		owner->setStatus( MAKE_OBJECT_STATUS_MASK( OBJECT_STATUS_RIDER8 ) );
		ai->aiMoveToPosition( ai->getOriginalPosition(), CMD_FROM_AI );
		ai->getCurLocomotor()->setAllowInvalidPosition(true);

		return STATE_CONTINUE;
	}

	virtual StateReturnType update() override
	{
		Object *owner = getMachineOwner();

		Region3D mapRegion;
		TheTerrainLogic->getExtentIncludingBorder( &mapRegion );
		if( !mapRegion.containsWithin( owner->getPosition()->asCoord2D() ) )
		{
			TheGameLogic->destroyObject(owner);
			return STATE_SUCCESS;
		}

		return STATE_CONTINUE;
	}

	void onExit()
	{
		Object *owner = getMachineOwner();
		owner->clearStatus( MAKE_OBJECT_STATUS_MASK( OBJECT_STATUS_RIDER8 ) );
	}
};
EMPTY_DTOR(ChinookHeadOffMapState)

//-------------------------------------------------------------------------------------------------
class ChinookTakeoffOrLandingState : public State
{
	MEMORY_POOL_GLUE_WITH_USERLOOKUP_CREATE(ChinookTakeoffOrLandingState, "ChinookTakeoffOrLandingState")
private:
	Coord3D		m_destLoc;
	Bool			m_landing;

protected:
	// snapshot interface
	virtual void crc( Xfer *xfer ) override
	{
		// empty
	}

	virtual void xfer( Xfer *xfer ) override
	{
		// version
		XferVersion currentVersion = 1;
		XferVersion version = currentVersion;
		xfer->xferVersion( &version, currentVersion );

		xfer->xferCoord3D(&m_destLoc);
		xfer->xferBool(&m_landing);
	}

	virtual void loadPostProcess() override
	{
		// empty
	}

public:
	ChinookTakeoffOrLandingState( StateMachine *machine, Bool landing ) : m_landing(landing), State( machine, "ChinookTakeoffOrLandingState" )
	{
		m_destLoc.zero();
	}

	virtual StateReturnType onEnter() override
	{
		Object* obj = getMachineOwner();
		ChinookAIUpdate* ai = (ChinookAIUpdate*)obj->getAIUpdateInterface();

		ai->friend_setFlightStatus(m_landing ? CHINOOK_LANDING : CHINOOK_TAKING_OFF);

		if( m_landing )
		{
			// A chinook given transport duty loses his supplies.
			while( ai->loseOneBox() );
		}

		// kill any drift...
		obj->getPhysics()->scrubVelocity2D(0);

		ai->chooseLocomotorSet(LOCOMOTORSET_NORMAL);
		Locomotor* loco = ai->getCurLocomotor();
		loco->setUsePreciseZPos(true);
		loco->setUltraAccurate(true);

		m_destLoc = *obj->getPosition();
		const Bool onlyHealthyBridges = true;	// ignore dead bridges.
		PathfindLayerEnum layerAtDest = TheTerrainLogic->getHighestLayerForDestination(&m_destLoc, onlyHealthyBridges);
		m_destLoc.z = TheTerrainLogic->getLayerHeight(m_destLoc.x, m_destLoc.y, layerAtDest);
		if (m_landing)
		{
			Coord3D tmp;
			FindPositionOptions options;
			options.maxRadius = obj->getGeometryInfo().getBoundingCircleRadius() * 100.0f;
			if (ThePartitionManager->findPositionAround(&m_destLoc, &options, &tmp))
			{
				m_destLoc = tmp;
				TheAI->pathfinder()->adjustToLandingDestination(obj, &m_destLoc);
			}
			// recalc, since it may have changed. note that findPositionAround() will ALWAYS
			// return a position on the ground proper, so if our initial search start pos was
			// above a bridge, this will put us below the bridge, which would be unfortunate.
			// so recheck to be sure. (note that the partitionmgr is 2d-only, so if it sez that
			// the position on the ground at that xy is clear, it will be clear for both the
			// ground proper and the bridge itself.) also note: don't call objectInteractsWithBridgeLayer(),
			// since it assumes that things that aren't close in z shouldn't interact.
			tmp = m_destLoc;
			tmp.z = obj->getPosition()->z;
			layerAtDest = TheTerrainLogic->getHighestLayerForDestination(&tmp, onlyHealthyBridges);
			m_destLoc.z = TheTerrainLogic->getLayerHeight(m_destLoc.x, m_destLoc.y, layerAtDest);
			obj->setLayer(layerAtDest);
		}
		else
		{
			m_destLoc.z += loco->getPreferredHeight();
			obj->setLayer(LAYER_GROUND);
		}

		return STATE_CONTINUE;
	}

	virtual StateReturnType update() override
	{
		Object* obj = getMachineOwner();
		if (obj->isEffectivelyDead())
			return STATE_FAILURE;

		ChinookAIUpdate* ai = (ChinookAIUpdate*)obj->getAIUpdateInterface();

		ai->setLocomotorGoalPositionExplicit(m_destLoc);

		const Real THRESH = 3.0f;
		const Real THRESH_SQR = THRESH*THRESH;
		if (calcDistSqr(*obj->getPosition(), m_destLoc) <= THRESH_SQR)
			return STATE_SUCCESS;

		return STATE_CONTINUE;
	}

	virtual void onExit( StateExitType status ) override
	{
		Object* obj = getMachineOwner();
		ChinookAIUpdate* ai = (ChinookAIUpdate*)obj->getAIUpdateInterface();

		ai->friend_setFlightStatus(m_landing ? CHINOOK_LANDED : CHINOOK_FLYING);

		// Paranoia checks - sometimes onExit is called when we are
		// shutting down, and not all pieces are valid.  CurLocomotor
		// is definitely null in some cases. jba.
		Locomotor* loco = ai->getCurLocomotor();
		if (loco)
		{
			loco->setUsePreciseZPos(false);
			loco->setUltraAccurate(false);
			// don't restore lift if dead -- this may fight with JetSlowDeathBehavior!
			if (!obj->isEffectivelyDead())
				loco->setMaxLift(BIGNUM);
		}

		if (m_landing)
		{
			ai->chooseLocomotorSet(LOCOMOTORSET_TAXIING);
		}
		else
		{
			// when takeoff is complete, always go back to layer-ground, rather than
			// some bridge layer.
			obj->setLayer(LAYER_GROUND);
		}


	}

};
EMPTY_DTOR(ChinookTakeoffOrLandingState)

//-------------------------------------------------------------------------------------------------
class ChinookCombatDropState : public State
{
	MEMORY_POOL_GLUE_WITH_USERLOOKUP_CREATE(ChinookCombatDropState, "ChinookCombatDropState")

private:

	struct RopeInfo
	{
		Drawable*								ropeDrawable;
		DrawableID							ropeID;	// used only during save-load process
		Matrix3D								dropStartMtx;
		Real										ropeSpeed;
		Real										ropeLen;
		Real										ropeLenMax;
		UnsignedInt							nextDropTime;
		std::list<ObjectID>			rappellerIDs;
	};
	std::vector<RopeInfo>			m_ropes;

	void removeDoneRappellers()
	{
		for (std::vector<RopeInfo>::iterator it = m_ropes.begin(); it != m_ropes.end(); ++it)
		{
			for (std::list<ObjectID>::iterator oit = it->rappellerIDs.begin(); oit != it->rappellerIDs.end(); )
			{
				Object* rappeller = TheGameLogic->findObjectByID(*oit);
#if RETAIL_COMPATIBLE_CRC
				if (rappeller == nullptr || rappeller->isEffectivelyDead() || !rappeller->isAboveTerrain())
#else
				if (rappeller == nullptr || rappeller->isEffectivelyDead() || !rappeller->isAboveTerrain() || rappeller->isContained())
#endif
				{
					oit = it->rappellerIDs.erase(oit);
				}
				else
				{
					++oit;
				}
			}
		}
	}

	static void initRopeParms(Drawable* rope, Real length, Real width, const RGBColor& color, Real wobbleLen, Real wobbleAmp, Real wobbleRate)
	{
		RopeDrawInterface* tdi = nullptr;
		for (DrawModule** d = rope->getDrawModules(); *d; ++d)
		{
			if ((tdi = (*d)->getRopeDrawInterface()) != nullptr)
			{
				tdi->initRopeParms(length, width, color, wobbleLen, wobbleAmp, wobbleRate);
			}
		}
	}

	static void setRopeCurLen(Drawable* rope, Real length)
	{
		RopeDrawInterface* tdi = nullptr;
		for (DrawModule** d = rope->getDrawModules(); *d; ++d)
		{
			if ((tdi = (*d)->getRopeDrawInterface()) != nullptr)
			{
				tdi->setRopeCurLen(length);
			}
		}
	}

	static void setRopeSpeed(Drawable* rope, Real curSpeed, Real maxSpeed, Real accel)
	{
		RopeDrawInterface* tdi = nullptr;
		for (DrawModule** d = rope->getDrawModules(); *d; ++d)
		{
			if ((tdi = (*d)->getRopeDrawInterface()) != nullptr)
			{
				tdi->setRopeSpeed(curSpeed, maxSpeed, accel);
			}
		}
	}

protected:
	// snapshot interface
	virtual void crc( Xfer *xfer ) override
	{
		// empty
	}

	virtual void xfer( Xfer *xfer ) override
	{
		// version
		const XferVersion currentVersion = 2;
		XferVersion version = currentVersion;
		xfer->xferVersion( &version, currentVersion );

		Int numRopes = m_ropes.size();
		xfer->xferInt(&numRopes);

		if (version >= 2)
		{
			if (xfer->getXferMode() == XFER_LOAD)
			{
				if (!m_ropes.empty())
				{
					DEBUG_CRASH(( "ChinookCombatDropState - ropes should be empty" ));
					throw SC_INVALID_DATA;
				}
				m_ropes.resize(numRopes);
			}

			for (Int i = 0; i < numRopes; ++i)
			{
				RopeInfo info;
				if (xfer->getXferMode() == XFER_SAVE)
				{
					info = m_ropes[i];
					// always overwrite this, since it's probably stale
					info.ropeID = info.ropeDrawable ? info.ropeDrawable->getID() : INVALID_DRAWABLE_ID;
				}
				xfer->xferDrawableID(&info.ropeID);
				xfer->xferMatrix3D(&info.dropStartMtx);
				xfer->xferReal(&info.ropeSpeed);
				xfer->xferReal(&info.ropeLen);
				xfer->xferReal(&info.ropeLenMax);
				xfer->xferUnsignedInt(&info.nextDropTime);
				xfer->xferSTLObjectIDList(&info.rappellerIDs);
				if (xfer->getXferMode() == XFER_LOAD)
				{
					info.ropeDrawable = nullptr;	// filled in via loadPostProcess
					m_ropes[i] = info;
				}
			}
		}
	}

	virtual void loadPostProcess() override
	{
		for (std::vector<RopeInfo>::iterator it = m_ropes.begin(); it != m_ropes.end(); ++it)
		{
			it->ropeDrawable = TheGameClient->findDrawableByID(it->ropeID);
			// always nuke this, since we're done with it till we save/load again
			it->ropeID = INVALID_DRAWABLE_ID;
		}
	}

public:
	ChinookCombatDropState( StateMachine *machine ): State( machine, "ChinookCombatDropState" ) { }

	// --------------
	virtual StateReturnType onEnter() override
	{
		Object* obj = getMachineOwner();
		Drawable* draw = obj->getDrawable();
		if (draw == nullptr)
			return STATE_FAILURE;

		ChinookAIUpdate* ai = (ChinookAIUpdate*)obj->getAIUpdateInterface();
		const ChinookAIUpdateModuleData* d = ai->friend_getData();

		obj->setDisabled( DISABLED_HELD );
		ai->friend_setFlightStatus(CHINOOK_DOING_COMBAT_DROP);

		// A chinook given combat drop duty also loses his supplies.
		while( ai->loseOneBox() );

		UnsignedInt now = TheGameLogic->getFrame();

		const ThingTemplate* ropeTmpl = TheThingFactory->findTemplate(d->m_ropeName);

		const Int MAX_BONES = 32;
    Coord3D ropePos[MAX_BONES];
    Matrix3D dropMtx[MAX_BONES];

		Int ropeCount = draw->getPristineBonePositions("RopeStart", 1, ropePos, nullptr, MAX_BONES);
		Int dropCount = draw->getPristineBonePositions("RopeEnd", 1, nullptr, dropMtx, MAX_BONES);

		Int numRopes = d->m_numRopes;
		if (numRopes > ropeCount) numRopes = ropeCount;
		if (numRopes > dropCount) numRopes = dropCount;
		if (numRopes <= 0)
			return STATE_FAILURE;

		m_ropes.clear();
		for (Int i = 0; i < numRopes; ++i)
		{
			RopeInfo info;

			obj->convertBonePosToWorldPos( nullptr, &dropMtx[i], nullptr, &info.dropStartMtx );

			info.ropeDrawable = ropeTmpl ? TheThingFactory->newDrawable(ropeTmpl) : nullptr;
			if (info.ropeDrawable)
			{
				obj->convertBonePosToWorldPos( &ropePos[i], nullptr, &ropePos[i], nullptr );
				info.ropeDrawable->setPosition(&ropePos[i]);
				info.ropeSpeed = 0.0f;
				info.ropeLen = 1.0f;

				const Bool onlyHealthyBridges = true;	// ignore dead bridges.
				PathfindLayerEnum layerAtDest = TheTerrainLogic->getHighestLayerForDestination(&ropePos[i], onlyHealthyBridges);

				info.ropeLenMax = ropePos[i].z - TheTerrainLogic->getLayerHeight(ropePos[i].x, ropePos[i].y, layerAtDest) - d->m_ropeFinalHeight;

				initRopeParms(info.ropeDrawable, info.ropeLenMax, d->m_ropeWidth, d->m_ropeColor, d->m_ropeWobbleLen, d->m_ropeWobbleAmp, d->m_ropeWobbleRate);
			}

			info.nextDropTime = now + GameLogicRandomValue(d->m_perRopeDelayMin, d->m_perRopeDelayMax) - d->m_perRopeDelayMin;
			info.rappellerIDs.clear();

			m_ropes.push_back(info);
		}

		return STATE_CONTINUE;
	}

	// --------------
	virtual StateReturnType update() override
	{
		Object* obj = getMachineOwner();
		ChinookAIUpdate* ai = (ChinookAIUpdate*)obj->getAIUpdateInterface();
		const ChinookAIUpdateModuleData* d = ai->friend_getData();

		if (obj->isEffectivelyDead())
		{
			return STATE_FAILURE;
		}

		// first, eliminate "done" rappellers
		removeDoneRappellers();

		UnsignedInt now = TheGameLogic->getFrame();

		// ok, now check each rope: if it's empty, or we're at the next drop time, spawn a new rappeller
		Int numRopesInUse = 0;
		for (std::vector<RopeInfo>::iterator it = m_ropes.begin(); it != m_ropes.end(); ++it)
		{
			if (it->ropeLen < it->ropeLenMax)
			{
				it->ropeSpeed += WWMath::Fabs(TheGlobalData->m_gravity);
				if (it->ropeSpeed > d->m_ropeDropSpeed)
					it->ropeSpeed = d->m_ropeDropSpeed;
				it->ropeLen += it->ropeSpeed;
				setRopeCurLen(it->ropeDrawable, it->ropeLen);
				if (d->m_waitForRopesToDrop)
				{
					// can't use this rope till it's dropped all the way
					++it->nextDropTime;
					continue;
				}
			}

			if (now >= it->nextDropTime)
			{
				Object* rappeller = getPotentialRappeller(obj);
				if (rappeller != nullptr)
				{
#if RETAIL_COMPATIBLE_CRC
					ExitInterface *exitInterface = obj->getObjectExitInterface();
					ExitDoorType exitDoor = exitInterface ? exitInterface->reserveDoorForExit(rappeller->getTemplate(), rappeller) : DOOR_NONE_AVAILABLE;
					if(exitDoor != DOOR_NONE_AVAILABLE)
					{
						exitInterface->exitObjectViaDoor(rappeller, exitDoor);
					}
					else
					{
						DEBUG_CRASH(("rappeller is not free to exit... what?"));
					}
#else
					// TheSuperHackers @bugfix 03/01/2026 Bypass door reservation as rappellers are always
					// expected to be free to exit. This avoids prior rappel conditions in getAiFreeToExit
					// from allowing rappellers to be freely 'dropped' from the Chinook during this state.
					if (ExitInterface* exitInterface = obj->getObjectExitInterface())
					{
						exitInterface->exitObjectViaDoor(rappeller, DOOR_1);
					}
#endif

					rappeller->setTransformMatrix(&it->dropStartMtx);

					AIUpdateInterface* rappellerAI = rappeller ? rappeller->getAIUpdateInterface() : nullptr;
					if (rappellerAI)
					{
						rappellerAI->setDesiredSpeed(d->m_rappelSpeed);
						rappellerAI->aiRappelInto(getMachineGoalObject(), *getMachineGoalPosition(), CMD_FROM_AI);
					}

					it->rappellerIDs.push_back(rappeller->getID());

					it->nextDropTime = now + GameLogicRandomValue(d->m_perRopeDelayMin, d->m_perRopeDelayMax);
				}
			}

			if (!it->rappellerIDs.empty())
			{
				++numRopesInUse;
			}
		}

		if (numRopesInUse == 0 && getPotentialRappeller(obj) == nullptr)
		{
			// we're done!
			return STATE_SUCCESS;
		}

		return STATE_CONTINUE;
	}

	// --------------
	virtual void onExit( StateExitType status ) override
	{
		Object* obj = getMachineOwner();
		ChinookAIUpdate* ai = (ChinookAIUpdate*)obj->getAIUpdateInterface();
		const ChinookAIUpdateModuleData* d = ai->friend_getData();

		obj->clearDisabled( DISABLED_HELD );
		ai->friend_setFlightStatus(CHINOOK_FLYING);

		if (obj->isEffectivelyDead())
		{
			// oops. drop the rangers.
			for (std::vector<RopeInfo>::iterator it = m_ropes.begin(); it != m_ropes.end(); ++it)
			{
				for (std::list<ObjectID>::iterator oit = it->rappellerIDs.begin(); oit != it->rappellerIDs.end(); ++oit)
				{
					Object* rappeller = TheGameLogic->findObjectByID(*oit);
					AIUpdateInterface* rappellerAI = rappeller ? rappeller->getAIUpdateInterface() : nullptr;
					if (rappellerAI != nullptr)
					{
						rappellerAI->aiIdle(CMD_FROM_AI);
					}
				}
			}
		}

		UnsignedInt now = TheGameLogic->getFrame();
		for (size_t i = 0; i < m_ropes.size(); ++i)
		{
			if (m_ropes[i].ropeDrawable)
			{
				const UnsignedInt ROPE_EXPIRATION_TIME = LOGICFRAMES_PER_SECOND * 5;
				const Real initialSpeed = TheGlobalData->m_gravity * 30;	// give it a little kick
				setRopeSpeed(m_ropes[i].ropeDrawable, initialSpeed, d->m_ropeDropSpeed, TheGlobalData->m_gravity);
				m_ropes[i].ropeDrawable->setExpirationDate(now + ROPE_EXPIRATION_TIME);
				m_ropes[i].ropeDrawable = nullptr; // we're done with it, so null it so we won't save it
			}
		}

		m_ropes.clear();
	}

};
EMPTY_DTOR(ChinookCombatDropState)

//-----------------------------------------------------------------------------------------------------------
/**
 * Move to the GoalPosition, or GoalObject.
 */
class ChinookMoveToBldgState : public AIMoveToState
{
	MEMORY_POOL_GLUE_WITH_USERLOOKUP_CREATE(ChinookMoveToBldgState, "ChinookMoveToBldgState")
private:
	Real m_oldPreferredHeight;
	Real m_newPreferredHeight;
	Real m_destZ;
protected:
	// snapshot interface
	virtual void crc( Xfer *xfer ) override
	{
		// empty
	}

	virtual void xfer( Xfer *xfer ) override
	{
		// version
		XferVersion currentVersion = 1;
		XferVersion version = currentVersion;
		xfer->xferVersion( &version, currentVersion );

		xfer->xferReal(&m_oldPreferredHeight);
		xfer->xferReal(&m_newPreferredHeight);
		xfer->xferReal(&m_destZ);
	}

	virtual void loadPostProcess() override
	{
		// empty
	}

public:
	ChinookMoveToBldgState( StateMachine *machine ): AIMoveToState( machine ) { }

	virtual StateReturnType onEnter() override
	{
		Object* obj = getMachineOwner();
		ChinookAIUpdate* ai = (ChinookAIUpdate*)obj->getAIUpdateInterface();
		const ChinookAIUpdateModuleData* d = ai->friend_getData();
		Locomotor* loco = ai->getCurLocomotor();
		loco->setUltraAccurate(true);
		m_oldPreferredHeight = loco->getPreferredHeight();
		m_newPreferredHeight = m_oldPreferredHeight;

		const Coord3D* destPos;
		Object* bldg = getMachineGoalObject();
		if (bldg != nullptr && !bldg->isEffectivelyDead() && bldg->isKindOf(KINDOF_STRUCTURE))
		{
			destPos = bldg->getPosition();
			m_newPreferredHeight = bldg->getGeometryInfo().getMaxHeightAbovePosition() + d->m_minDropHeight;
			if (m_newPreferredHeight < m_oldPreferredHeight)
				m_newPreferredHeight = m_oldPreferredHeight;
		}
		else
		{
			destPos = getMachineGoalPosition();
		}

		loco->setPreferredHeight(m_newPreferredHeight);

		m_destZ = TheTerrainLogic->getGroundHeight(destPos->x, destPos->y) + m_newPreferredHeight;

		return AIMoveToState::onEnter();
	}

	virtual StateReturnType update() override
	{
		Object* obj = getMachineOwner();

		// the normal moveto state will bail when 2d pos matches; we need z, too
		StateReturnType status = AIMoveToState::update();

		const Real THRESH = 3.0f;
		if (status != STATE_CONTINUE && WWMath::Fabs(obj->getPosition()->z - m_destZ) > THRESH)
			status = STATE_CONTINUE;

		return status;
	}

	virtual void onExit( StateExitType status ) override
	{
		Object* obj = getMachineOwner();
		ChinookAIUpdate* ai = (ChinookAIUpdate*)obj->getAIUpdateInterface();
		Locomotor* loco = ai->getCurLocomotor();
		loco->setPreferredHeight(m_oldPreferredHeight);
		loco->setUltraAccurate(false);
		AIMoveToState::onExit(status);
	}

};
EMPTY_DTOR(ChinookMoveToBldgState)

//-----------------------------------------------------------------------------------------------------------
/**
 * Store the original position we are assigned to for exit.
 */
class ChinookRecordCreationState : public State
{
	MEMORY_POOL_GLUE_WITH_USERLOOKUP_CREATE(ChinookRecordCreationState, "ChinookRecordCreationState")
protected:
	// snapshot interface
	virtual void crc( Xfer *xfer ) override
	{
		// empty
	}

	virtual void xfer( Xfer *xfer ) override
	{
		// version
		XferVersion currentVersion = 1;
		XferVersion version = currentVersion;
		xfer->xferVersion( &version, currentVersion );
	}

	virtual void loadPostProcess() override
	{
		// empty
	}

public:
	ChinookRecordCreationState( StateMachine *machine ): State( machine, "ChinookRecordCreationState" ) { }

	virtual StateReturnType onEnter() override
	{
		Object* obj = getMachineOwner();
		ChinookAIUpdate* ai = (ChinookAIUpdate*)obj->getAIUpdateInterface();
		if( ai )
		{
			ai->recordOriginalPosition( *obj->getPosition() );
		}
		return STATE_SUCCESS;
	}

	virtual StateReturnType update() override
	{
		return STATE_SUCCESS;
	}

};
EMPTY_DTOR(ChinookRecordCreationState)


//-------------------------------------------------------------------------------------------------
//-------------------------------------------------------------------------------------------------
//-------------------------------------------------------------------------------------------------

//-------------------------------------------------------------------------------------------------
class ChinookAIStateMachine : public AIStateMachine
{
	MEMORY_POOL_GLUE_WITH_USERLOOKUP_CREATE( ChinookAIStateMachine, "ChinookAIStateMachine" );

public:
	ChinookAIStateMachine( Object *owner, AsciiString name );

};

//-------------------------------------------------------------------------------------------------
ChinookAIStateMachine::ChinookAIStateMachine(Object *owner, AsciiString name) : AIStateMachine(owner, name)
{
	defineState( TAKING_OFF, newInstance(ChinookTakeoffOrLandingState)( this, false ), AI_IDLE, AI_IDLE );
	defineState( LANDING, newInstance(ChinookTakeoffOrLandingState)( this, true ), AI_IDLE, AI_IDLE );
	defineState( MOVE_TO_COMBAT_DROP, newInstance(ChinookMoveToBldgState)( this ), DO_COMBAT_DROP, AI_IDLE );
	defineState( DO_COMBAT_DROP, newInstance(ChinookCombatDropState)( this ), AI_IDLE, AI_IDLE );

	defineState( MOVE_TO_AND_LAND, newInstance(AIMoveToState)( this ), LANDING, AI_IDLE );

	defineState( MOVE_TO_AND_EVAC, newInstance(AIMoveToState)( this ), LAND_AND_EVAC, AI_IDLE );
	defineState( LAND_AND_EVAC, newInstance(ChinookTakeoffOrLandingState)( this, true ), EVAC_AND_TAKEOFF, AI_IDLE );
	defineState( EVAC_AND_TAKEOFF, newInstance(ChinookEvacuateState)( this ), TAKING_OFF, AI_IDLE );

	defineState( MOVE_TO_AND_EVAC_AND_EXIT_INIT, newInstance(ChinookRecordCreationState)( this ), MOVE_TO_AND_EVAC_AND_EXIT, AI_IDLE );
	defineState( MOVE_TO_AND_EVAC_AND_EXIT, newInstance(AIMoveToState)( this ), LAND_AND_EVAC_AND_EXIT, AI_IDLE );
	defineState( LAND_AND_EVAC_AND_EXIT, newInstance(ChinookTakeoffOrLandingState)( this, true ), EVAC_AND_EXIT, AI_IDLE );
	defineState( EVAC_AND_EXIT, newInstance(ChinookEvacuateState)( this ), TAKEOFF_AND_EXIT, AI_IDLE );
	defineState( TAKEOFF_AND_EXIT, newInstance(ChinookTakeoffOrLandingState)( this, false ), HEAD_OFF_MAP, AI_IDLE );
	defineState( HEAD_OFF_MAP, newInstance(ChinookHeadOffMapState)( this ), AI_IDLE, AI_IDLE );
}

//-------------------------------------------------------------------------------------------------
ChinookAIStateMachine::~ChinookAIStateMachine()
{
}

//-------------------------------------------------------------------------------------------------
//-------------------------------------------------------------------------------------------------
//-------------------------------------------------------------------------------------------------

//-------------------------------------------------------------------------------------------------
ChinookAIUpdateModuleData::ChinookAIUpdateModuleData()
{
	m_numRopes = 4;
	m_ropeWidth = 0.5f;
	m_ropeColor.red = 0.9f;
	m_ropeColor.green = 0.8f;
	m_ropeColor.blue = 0.7f;
	m_perRopeDelayMin = 0x7fffffff;
	m_perRopeDelayMax = 0x7fffffff;
	m_ropeName = "GenericRope";
	m_waitForRopesToDrop = true;
	m_minDropHeight = 30.0f;
	m_ropeFinalHeight = 0.0f;
	m_ropeDropSpeed = 1e10f;		// um, fast.
	m_rappelSpeed = WWMath::Fabs(TheGlobalData->m_gravity) * LOGICFRAMES_PER_SECOND * 0.5f;
	m_ropeWobbleLen = 10.0f;
	m_ropeWobbleAmp = 1.0f;
	m_ropeWobbleRate = 0.1f;
  m_rotorWashParticleSystem.clear();
	m_upgradedSupplyBoost = 0;
}

//-------------------------------------------------------------------------------------------------
/*static*/ void ChinookAIUpdateModuleData::buildFieldParse(MultiIniFieldParse& p)
{
  SupplyTruckAIUpdateModuleData::buildFieldParse(p);

	static const FieldParse dataFieldParse[] =
	{
		{ "RappelSpeed", INI::parseVelocityReal, 0, offsetof(ChinookAIUpdateModuleData, m_rappelSpeed) },
		{ "RopeDropSpeed", INI::parseVelocityReal, 0, offsetof(ChinookAIUpdateModuleData, m_ropeDropSpeed) },
		{ "RopeName", INI::parseAsciiString, 0, offsetof(ChinookAIUpdateModuleData, m_ropeName) },
		{ "RopeFinalHeight", INI::parseReal, 0, offsetof(ChinookAIUpdateModuleData, m_ropeFinalHeight) },
		{ "RopeWidth", INI::parseReal, 0, offsetof(ChinookAIUpdateModuleData, m_ropeWidth) },
		{ "RopeWobbleLen", INI::parseReal, 0, offsetof(ChinookAIUpdateModuleData, m_ropeWobbleLen) },
		{ "RopeWobbleAmplitude", INI::parseReal, 0, offsetof(ChinookAIUpdateModuleData, m_ropeWobbleAmp) },
		{ "RopeWobbleRate", INI::parseAngularVelocityReal, 0, offsetof(ChinookAIUpdateModuleData, m_ropeWobbleRate) },
		{ "RopeColor", INI::parseRGBColor, 0, offsetof(ChinookAIUpdateModuleData, m_ropeColor) },
		{ "NumRopes", INI::parseUnsignedInt, 0, offsetof(ChinookAIUpdateModuleData, m_numRopes) },
		{ "PerRopeDelayMin", INI::parseDurationUnsignedInt, 0, offsetof(ChinookAIUpdateModuleData, m_perRopeDelayMin) },
		{ "PerRopeDelayMax", INI::parseDurationUnsignedInt, 0, offsetof(ChinookAIUpdateModuleData, m_perRopeDelayMax) },
		{ "MinDropHeight", INI::parseReal, 0, offsetof(ChinookAIUpdateModuleData, m_minDropHeight) },
		{ "WaitForRopesToDrop", INI::parseBool, 0, offsetof(ChinookAIUpdateModuleData, m_waitForRopesToDrop) },
		{ "RotorWashParticleSystem", INI::parseAsciiString,	nullptr, offsetof( ChinookAIUpdateModuleData, m_rotorWashParticleSystem ) },
		{ "UpgradedSupplyBoost", INI::parseInt, nullptr, offsetof( ChinookAIUpdateModuleData, m_upgradedSupplyBoost) },

		{ nullptr, nullptr, nullptr, 0 }
	};
  p.add(dataFieldParse);
}

//-------------------------------------------------------------------------------------------------
//-------------------------------------------------------------------------------------------------
//-------------------------------------------------------------------------------------------------

//-------------------------------------------------------------------------------------------------
AIStateMachine* ChinookAIUpdate::makeStateMachine()
{
	return newInstance(ChinookAIStateMachine)( getObject(), "ChinookAIStateMachine");
}

//-------------------------------------------------------------------------------------------------
ChinookAIUpdate::ChinookAIUpdate( Thing *thing, const ModuleData* moduleData ) : SupplyTruckAIUpdate( thing, moduleData )
{
	m_hasPendingCommand = false;
	m_flightStatus = CHINOOK_FLYING;	// yep, that's right, even if we start "on ground"
	m_airfieldForHealing = INVALID_ID;
	m_originalPos.zero();
}

//-------------------------------------------------------------------------------------------------
ChinookAIUpdate::~ChinookAIUpdate()
{

}

//-------------------------------------------------------------------------------------------------
static ParkingPlaceBehaviorInterface* getPP(ObjectID id)
{
	Object* airfield = TheGameLogic->findObjectByID( id );
	if (airfield == nullptr || airfield->isEffectivelyDead() || !airfield->isKindOf(KINDOF_FS_AIRFIELD))
		return nullptr;

	ParkingPlaceBehaviorInterface* pp = nullptr;
	for (BehaviorModule** i = airfield->getBehaviorModules(); *i; ++i)
	{
		if ((pp = (*i)->getParkingPlaceBehaviorInterface()) != nullptr)
			break;
	}

	return pp;
}

//-------------------------------------------------------------------------------------------------
void ChinookAIUpdate::setAirfieldForHealing(ObjectID id)
{
	// make sure we de-register with current one, if any
	if (m_airfieldForHealing != INVALID_ID && m_airfieldForHealing != id)
	{
		ParkingPlaceBehaviorInterface* pp = getPP(m_airfieldForHealing);
		if (pp != nullptr)
		{
			pp->setHealee(getObject(), false);
		}
	}
	m_airfieldForHealing = id;
}

//-------------------------------------------------------------------------------------------------
Bool ChinookAIUpdate::isIdle() const
{
	// we need to do this because we enter an idle state briefly between takeoff/landing in these cases,
	// but scripting relies on us never claiming to be "idle"...
	if (m_hasPendingCommand)
		return false;

	Bool result = SupplyTruckAIUpdate::isIdle();

	if (result && m_flightStatus == CHINOOK_LANDED)
	{
		// ditto: if we are waiting to disgorge some folks, we aren't 'idle'
		ContainModuleInterface* contain = getObject()->getContain();
		if (contain && contain->hasObjectsWantingToEnterOrExit())
			result = false;
	}

	return result;
}

//-------------------------------------------------------------------------------------------------
Bool ChinookAIUpdate::isCurrentlyFerryingSupplies() const
{
	return SupplyTruckAIUpdate::isCurrentlyFerryingSupplies();
}

//-------------------------------------------------------------------------------------------------
Bool ChinookAIUpdate::isAvailableForSupplying() const
{
	if (!SupplyTruckAIUpdate::isAvailableForSupplying())
		return false;

	ContainModuleInterface* contain = getObject()->getContain();
	if( !contain || contain->hasObjectsWantingToEnterOrExit() || contain->getContainCount() || contain->isSpecialOverlordStyleContainer())
		return false;

	return true;
}

//-------------------------------------------------------------------------------------------------
Bool ChinookAIUpdate::isAllowedToAdjustDestination() const
{
	if (m_flightStatus == CHINOOK_LANDED)
		return false;

	if( getCurLocomotor()->isInvalidPositionAllowed() )
	{
		return FALSE;
	}

	return SupplyTruckAIUpdate::isAllowedToAdjustDestination();
}

//-------------------------------------------------------------------------------------------------
ObjectID ChinookAIUpdate::getBuildingToNotPathAround() const
{
	if (getAIStateType() == MOVE_TO_COMBAT_DROP || getAIStateType() == DO_COMBAT_DROP)
	{
		const Object* goalObj = getStateMachine()->getGoalObject();
		if (goalObj)
			return goalObj->getID();
	}

	return INVALID_ID;
}

//-------------------------------------------------------------------------------------------------
AIFreeToExitType ChinookAIUpdate::getAiFreeToExit(const Object* exiter) const
{
#if RETAIL_COMPATIBLE_CRC
	 if (m_flightStatus == CHINOOK_LANDED ||
				(m_flightStatus == CHINOOK_DOING_COMBAT_DROP && exiter->isKindOf(KINDOF_CAN_RAPPEL)))
#else
	if (m_flightStatus == CHINOOK_LANDED)
#endif
		return FREE_TO_EXIT;

	return WAIT_TO_EXIT;
}

//-------------------------------------------------------------------------------------------------
Bool ChinookAIUpdate::chooseLocomotorSet(LocomotorSetType wst)
{
	if (m_flightStatus == CHINOOK_LANDED)
		wst = LOCOMOTORSET_TAXIING;
	return SupplyTruckAIUpdate::chooseLocomotorSet(wst);
}

//-------------------------------------------------------------------------------------------------
UpdateSleepTime ChinookAIUpdate::update()
{
	ParkingPlaceBehaviorInterface* pp = getPP(m_airfieldForHealing);
	const ContainModuleInterface* contain = getObject()->getContain();
	const Bool waitingToEnterOrExit = contain && contain->hasObjectsWantingToEnterOrExit();

	if (pp != nullptr)
	{
		if (m_flightStatus == CHINOOK_LANDED &&
#if !RETAIL_COMPATIBLE_CRC
				// TheSuperHackers @bugfix Stubbjax 03/11/2025 Prevent Chinooks from taking off while there are still units wanting to enter or exit.
				!waitingToEnterOrExit &&
#endif
				!m_hasPendingCommand &&
				getObject()->getBodyModule()->getHealth() == getObject()->getBodyModule()->getMaxHealth())
		{
			// we're completely healed, so take off again
			pp->setHealee(getObject(), false);
			setMyState(TAKING_OFF, nullptr, nullptr, CMD_FROM_AI);

#if !RETAIL_COMPATIBLE_CRC
			// TheSuperHackers @bugfix arcticdolphin 02/03/2026 Move healed Chinook to rally point if present.
			if (Object *airfield = TheGameLogic->findObjectByID( m_airfieldForHealing ))
			{
				if (ExitInterface *exitInterface = airfield->getObjectExitInterface())
				{
					if (const Coord3D *rallyPoint = exitInterface->getRallyPoint())
					{
						aiMoveToPosition( rallyPoint, CMD_FROM_AI );
					}
				}
			}
#endif
		}
		else
		{
			pp->setHealee(getObject(), m_flightStatus == CHINOOK_LANDED);
		}
	}
	else
	{
		setAirfieldForHealing(INVALID_ID);
	}



	// have to call our parent's isIdle, because we override it to never return true
	// when we have a pending command...
	if( contain )
	{
	  if (SupplyTruckAIUpdate::isIdle())
		{
			if (m_hasPendingCommand)
			{
				AICommandParms parms(AICMD_MOVE_TO_POSITION, CMD_FROM_AI);	// values don't matter, will be wiped by next line
				m_pendingCommand.reconstitute(parms);
				m_hasPendingCommand = false;
				aiDoCommand(&parms);
			}
			else if (waitingToEnterOrExit && m_flightStatus != CHINOOK_LANDED)
			{
				setMyState(LANDING, nullptr, nullptr, CMD_FROM_AI);
			}
			else if (!waitingToEnterOrExit && m_flightStatus == CHINOOK_LANDED && m_airfieldForHealing == INVALID_ID)
			{
				setMyState(TAKING_OFF, nullptr, nullptr, CMD_FROM_AI);
			}
		}


    if ( TheGameLogic->getFrame()%10 == 1 )
    {
	    Object *victim = getCurrentVictim();
      if ( victim )
      {
       // privateAttackObject( victim, 9999, CMD_FROM_AI );

        //If we are attacking something, lets make sure our passengers follow suit
        if ( contain->isPassengerAllowedToFire() )
        {
			    const ContainedItemsList *passengerList = contain->getContainedItemsList();
			    ContainedItemsList::const_iterator passengerIterator;
			    passengerIterator = passengerList->begin();

			    while( passengerIterator != passengerList->end() )
			    {
				    Object *passenger = *passengerIterator;
				    //Advance to the next iterator
				    passengerIterator++;

				    AIUpdateInterface *passengerAI = passenger->getAIUpdateInterface();
				    if( passengerAI && (passengerAI->getCurrentVictim() == nullptr) )
				    {
					    passengerAI->aiAttackObject( victim, 999, CMD_FROM_AI );
				    }
			    }
        }

      }
    }




	}




  // Just a handy spot to handle that groovy client effect of the rotor wash
  const Int playerIndex = rts::getObservedOrLocalPlayer()->getPlayerIndex();

  if ( getObject()->getShroudedStatus(playerIndex) == OBJECTSHROUD_CLEAR )
  {
    if ( m_flightStatus == CHINOOK_LANDING || m_flightStatus == CHINOOK_TAKING_OFF || m_flightStatus == CHINOOK_LANDED )
    {
      Coord3D pos = *getObject()->getPosition();
      Real chopperElevation = pos.z;
      pos.z = TheTerrainLogic->getGroundHeight( pos.x, pos.y ) + 3.0f;
      chopperElevation -= pos.z;

      if ( GameClientRandomValueReal( 0.0f, chopperElevation ) < 5.0f )
      {
	      const ParticleSystemTemplate *tmp = TheParticleSystemManager->findTemplate( getChinookAIUpdateModuleData()->m_rotorWashParticleSystem );
	      ParticleSystem *system;
	      if( tmp )
	      {
		      system = TheParticleSystemManager->createParticleSystem( tmp );
		      if( system )
		      {
			      system->setPosition( &pos );
		      }
	      }
      }

    }
  }




	return SupplyTruckAIUpdate::update();
}

//-------------------------------------------------------------------------------------------------
void ChinookAIUpdate::setMyState( StateID cmd, Object* target, const Coord3D* pos, CommandSourceType cmdSource )
{
	getStateMachine()->clear();
	getStateMachine()->setGoalObject( target );
	setGoalPositionClipped(pos, cmdSource); // yeah, null is ok here.
	setLastCommandSource( cmdSource );
	getStateMachine()->setState( cmd );
}

//----------------------------------------------------------------------------------------
/**
 * Get repaired at the repair depot
 */
void ChinookAIUpdate::privateGetRepaired( Object *repairDepot, CommandSourceType cmdSource )
{
	// we are already landing. just ignore it.
	if (m_flightStatus == CHINOOK_LANDING || m_flightStatus == CHINOOK_LANDED)
		return;

	// sanity, if we can't get repaired from here get out of here
	if( TheActionManager->canGetRepairedAt( getObject(), repairDepot, cmdSource ) == FALSE )
		return;

	setAirfieldForHealing(repairDepot->getID());

	Coord3D pos = *repairDepot->getPosition();
	Coord3D tmp;
	FindPositionOptions options;
	options.maxRadius = repairDepot->getGeometryInfo().getBoundingCircleRadius() * 100.0f;
	if (ThePartitionManager->findPositionAround(&pos, &options, &tmp))
		pos = tmp;

	setMyState(MOVE_TO_AND_LAND, nullptr, &pos, cmdSource);

}

//-------------------------------------------------------------------------------------------------
void ChinookAIUpdate::privateCombatDrop( Object* target, const Coord3D& pos, CommandSourceType cmdSource )
{

	//
	// when there is a target present, we must verify that we can logically do the action when
	// we get commands from players (we'll assume AI knows what its doing)
	//
	if( target != nullptr && cmdSource == CMD_FROM_PLAYER &&
			TheActionManager->canEnterObject( getObject(), target, cmdSource, COMBATDROP_INTO ) == FALSE )
		return;

	Coord3D localPos = pos;
	if (target == nullptr)
	{
		// if target is null, we are dropping at a pos, not into a bldg.
		// in this case, ensure there is no structure at the pos... this can happen
		// if you combat-drop into a spot in the fog-of-war.
		Coord3D tmp;
		FindPositionOptions options;
		options.maxRadius = getObject()->getGeometryInfo().getBoundingCircleRadius() * 100.0f;
		if (ThePartitionManager->findPositionAround(&localPos, &options, &tmp))
		{
			localPos = tmp;
		}
	}

	// start the combat drop process
	setMyState(MOVE_TO_COMBAT_DROP, target, &localPos, cmdSource);

}

//-------------------------------------------------------------------------------------------------
void ChinookAIUpdate::aiDoCommand(const AICommandParms* parms)
{
#if RETAIL_COMPATIBLE_CRC
	// this gets reset every time a command is issued.
	setAirfieldForHealing(INVALID_ID);
#else
	// TheSuperHackers @bugfix Stubbjax 31/10/2025 Don't leave healing state for evacuation commands.
	if (parms->m_cmd != AICMD_EVACUATE && parms->m_cmd != AICMD_EXIT)
		setAirfieldForHealing(INVALID_ID);
#endif

	if (!isAllowedToRespondToAiCommands(parms))
		return;

	if (m_flightStatus == CHINOOK_TAKING_OFF ||
				m_flightStatus == CHINOOK_LANDING ||
				m_flightStatus == CHINOOK_DOING_COMBAT_DROP)
	{
		// have to wait for takeoff or landing (or rappel) to complete, just store the sucker.
		m_pendingCommand.store(*parms);
		m_hasPendingCommand = true;
		return;
	}

	Bool passItThru = true;
	switch (parms->m_cmd)
	{
		case AICMD_IDLE:
		case AICMD_BUSY:
		case AICMD_FOLLOW_EXITPRODUCTION_PATH:
		{
			// don't need (or want) to take off for these...
			// just pass it thru.
		}
		break;
#if !RETAIL_COMPATIBLE_CRC
		case AICMD_ENTER:
		{
			// TheSuperHackers @bugfix Stubbjax 12/08/2026 Ignore the command if we are told to enter ourselves (we can be in the same group).
			if (parms->m_obj && parms->m_obj->getID() == getObject()->getID())
				return;

			// TheSuperHackers @bugfix Stubbjax 12/08/2026 Ignore the command if we are told to enter something we cannot (we can be in the same group).
			if (!TheActionManager->canEnterObject(getObject(), parms->m_obj, parms->m_cmdSource, DONT_CHECK_CAPACITY))
				return;
		}
		break;
#endif

		case AICMD_MOVE_TO_POSITION_AND_EVACUATE:
		case AICMD_MOVE_TO_POSITION_AND_EVACUATE_AND_EXIT:
		{
			const Real THRESH = 3.0f;
			const Real THRESH_SQR = THRESH*THRESH;
#if RETAIL_COMPATIBLE_CRC || PRESERVE_CHINOOK_PASSENGER_DUMPING
			const bool allowExit = true;
#else
			// TheSuperHackers @bugfix Stubbjax 04/11/2025 Passengers are no longer all dumped in a single frame.
			const ContainModuleInterface* contain = getObject()->getContain();
			const bool allowExit = contain && contain->hasObjectsWantingToEnterOrExit();
#endif

			if (calcDistSqr(*getObject()->getPosition(), parms->m_pos) > THRESH_SQR &&
					m_flightStatus == CHINOOK_LANDED)
			{
				// gotta take off first!
				m_pendingCommand.store(*parms);
				m_hasPendingCommand = true;

				setMyState(TAKING_OFF, nullptr, nullptr, CMD_FROM_AI);
				passItThru = false;
			}
			else if (allowExit)
			{
				// do this INSTEAD of the standard stuff
				setMyState(
					(parms->m_cmd == AICMD_MOVE_TO_POSITION_AND_EVACUATE) ? MOVE_TO_AND_EVAC : MOVE_TO_AND_EVAC_AND_EXIT_INIT,
					nullptr, &parms->m_pos, CMD_FROM_AI);
				passItThru = false;
			}
		}
		break;

		case AICMD_EXIT:
		case AICMD_EVACUATE:
		{
			if (m_flightStatus != CHINOOK_LANDED)
			{
				// gotta land first!
				m_pendingCommand.store(*parms);
				m_hasPendingCommand = true;

				setMyState(LANDING, nullptr, nullptr, CMD_FROM_AI);
				passItThru = false;
			}
		}
		break;

		default:
		{
			if (m_flightStatus != CHINOOK_FLYING)
			{
				// gotta take off first!
				m_pendingCommand.store(*parms);
				m_hasPendingCommand = true;

				setMyState(TAKING_OFF, nullptr, nullptr, CMD_FROM_AI);
				passItThru = false;
			}
		}
		break;
	}

	if (passItThru)
	{
		m_hasPendingCommand = false;
		SupplyTruckAIUpdate::aiDoCommand(parms);
	}
}

// ------------------------------------------------------------------------------------------------
/** CRC */
// ------------------------------------------------------------------------------------------------
void ChinookAIUpdate::crc( Xfer *xfer )
{
	SupplyTruckAIUpdate::crc(xfer);
}

// ------------------------------------------------------------------------------------------------
/** Xfer method
	* Version Info:
	* 1: Initial version */
// ------------------------------------------------------------------------------------------------
void ChinookAIUpdate::xfer( Xfer *xfer )
{

  // version
  XferVersion currentVersion = 2;
  XferVersion version = currentVersion;
  xfer->xferVersion( &version, currentVersion );
	// extend base class
	SupplyTruckAIUpdate::xfer(xfer);

	xfer->xferBool(&m_hasPendingCommand);
	if (m_hasPendingCommand) {
		m_pendingCommand.doXfer(xfer);
	}
	xfer->xferUser(&m_flightStatus, sizeof(m_flightStatus));
	xfer->xferObjectID(&m_airfieldForHealing);

	if( version >= 2 )
	{
		xfer->xferCoord3D( &m_originalPos );
	}

}

// ------------------------------------------------------------------------------------------------
/** Load post process */
// ------------------------------------------------------------------------------------------------
void ChinookAIUpdate::loadPostProcess()
{
	SupplyTruckAIUpdate::loadPostProcess();
}





//----------------------------------------------------------------------------------------
/**
 * Enter idle state.
 */
void ChinookAIUpdate::privateIdle(CommandSourceType cmdSource)
{

  // Just an extra step, here, before extending idle to parent classes.
  // Living in you own privateIdle-ho.
  ContainModuleInterface* contain = getObject()->getContain();
	if( contain != nullptr )
	{
    Object *rider = (Object*)contain->friend_getRider();
    if ( rider )
    {
			AIUpdateInterface *riderAI = rider->getAIUpdateInterface();
			if( riderAI )
				riderAI->aiIdle( cmdSource );
		}
  }

  SupplyTruckAIUpdate::privateIdle( cmdSource );

}


//-------------------------------------------------------------------------------------------------
/**
 * Attack given object
 */
void ChinookAIUpdate::privateAttackObject( Object *victim, Int maxShotsToFire, CommandSourceType cmdSource )
{

  if ( ! getObject()->isKindOf( KINDOF_CAN_ATTACK ) )
    return;

  ContainModuleInterface* contain = getObject()->getContain();
	if( contain != nullptr )
	{
		// As an extension of the normal attack, I may want to tell my passengers to attack
		// too, but only if this is a direct command.  (As opposed to a passive acquire)
		if( (cmdSource == CMD_FROM_PLAYER  ||  cmdSource == CMD_FROM_SCRIPT) )
		{
      //if ( contain->isPassengerAllowedToFire() )//moved to below
      {
			  const ContainedItemsList *passengerList = contain->getContainedItemsList();
			  ContainedItemsList::const_iterator passengerIterator;
			  passengerIterator = passengerList->begin();

			  while( passengerIterator != passengerList->end() )
			  {
				  Object *passenger = *passengerIterator;
				  //Advance to the next iterator
				  passengerIterator++;


          if ( ! contain->isPassengerAllowedToFire( passenger->getID() ) )
            continue;

          if ( ! passenger->isKindOf( KINDOF_INFANTRY ))
            continue;

				  // If I am an overlord with a gattling upgrade, I do not tell it to fire if it is disabled
				  if ( passenger->isKindOf( KINDOF_PORTABLE_STRUCTURE ) )
				  {
					  if( passenger->isDisabledByType( DISABLED_HACKED ) ||
						  passenger->isDisabledByType( DISABLED_EMP ) ||
						  passenger->isDisabledByType( DISABLED_SUBDUED ) ||
						  passenger->isDisabledByType( DISABLED_PARALYZED) )
						  continue;
				  }

				  AIUpdateInterface *passengerAI = passenger->getAIUpdateInterface();
				  if( passengerAI )
				  {
					  passengerAI->aiAttackObject( victim, maxShotsToFire, cmdSource );
				  }
			  }

      }

      private___TellPortableStructureToAttackWithMe( victim, maxShotsToFire, cmdSource );

		}
	}

	AIUpdateInterface::privateAttackObject( victim, maxShotsToFire, cmdSource );
}



void ChinookAIUpdate::private___TellPortableStructureToAttackWithMe( Object *victim, Int maxShotsToFire, CommandSourceType cmdSource )
{
  ContainModuleInterface* contain = getObject()->getContain();
	if( contain != nullptr )
	{
    //--------- THE GATTLING UPGRADE OR THE GUYS IN THE BUNKER_NOT_A_BUNKER-------------
    Object *rider = (Object*)contain->friend_getRider();
		if ( rider &&
      rider->isKindOf( KINDOF_PORTABLE_STRUCTURE ) &&
      !rider->isDisabledByType( DISABLED_HACKED ) &&
			!rider->isDisabledByType( DISABLED_EMP ) &&
			!rider->isDisabledByType( DISABLED_SUBDUED ) &&
			!rider->isDisabledByType( DISABLED_PARALYZED) )
    {
			AIUpdateInterface *riderAI = rider->getAIUpdateInterface();
			if( riderAI )
			{
				riderAI->aiAttackObject( victim, maxShotsToFire, cmdSource );
			}
		}
  }
}


//-------------------------------------------------------------------------------------------------
/**
 * Attack given object
 */
void ChinookAIUpdate::privateForceAttackObject( Object *victim, Int maxShotsToFire, CommandSourceType cmdSource )
{

  if ( ! getObject()->isKindOf( KINDOF_CAN_ATTACK ) )
    return;

  ContainModuleInterface* contain = getObject()->getContain();
	if( contain != nullptr )
	{
		// As an extension of the normal attack, I may want to tell my passengers to attack
		// too, but only if this is a direct command.  (As opposed to a passive acquire)
		if( (cmdSource == CMD_FROM_PLAYER  ||  cmdSource == CMD_FROM_SCRIPT) )
		{
//      if ( contain->isPassengerAllowedToFire() )
      {
			  const ContainedItemsList *passengerList = contain->getContainedItemsList();
			  ContainedItemsList::const_iterator passengerIterator;
			  passengerIterator = passengerList->begin();

			  while( passengerIterator != passengerList->end() )
			  {
				  Object *passenger = *passengerIterator;
				  //Advance to the next iterator
				  passengerIterator++;

          if ( ! contain->isPassengerAllowedToFire( passenger->getID() ) )
            continue;

          if ( ! passenger->isKindOf( KINDOF_INFANTRY ))
            continue;

				  // If I am an overlord with a gattling upgrade, I do not tell it to fire if it is disabled
				  if ( passenger->isKindOf( KINDOF_PORTABLE_STRUCTURE ) )
				  {
					  if( passenger->isDisabledByType( DISABLED_HACKED ) ||
						  passenger->isDisabledByType( DISABLED_EMP ) ||
						  passenger->isDisabledByType( DISABLED_SUBDUED ) ||
						  passenger->isDisabledByType( DISABLED_PARALYZED) )
						  continue;
				  }

				  AIUpdateInterface *passengerAI = passenger->getAIUpdateInterface();
				  if( passengerAI )
				  {
					  passengerAI->aiForceAttackObject( victim, maxShotsToFire, cmdSource );
				  }

			  }
      }


      //--------- THE GATTLING UPGRADE OR THE GUYS IN THE BUNKER_NOT_A_BUNKER-------------
      Object *rider = (Object*)contain->friend_getRider();
			if ( rider &&
        rider->isKindOf( KINDOF_PORTABLE_STRUCTURE ) &&
        !rider->isDisabledByType( DISABLED_HACKED ) &&
				!rider->isDisabledByType( DISABLED_EMP ) &&
				!rider->isDisabledByType( DISABLED_SUBDUED ) &&
				!rider->isDisabledByType( DISABLED_PARALYZED) )
      {
				AIUpdateInterface *riderAI = rider->getAIUpdateInterface();
				if( riderAI )
				{
					riderAI->aiForceAttackObject( victim, maxShotsToFire, cmdSource );
				}
			}

		}
	}

	AIUpdateInterface::privateForceAttackObject( victim, maxShotsToFire, cmdSource );
}

//-------------------------------------------------------------------------------------------------
/**
 * Attack given position
 */
void ChinookAIUpdate::privateAttackPosition( const Coord3D *pos, Int maxShotsToFire, CommandSourceType cmdSource )
{

  if ( ! getObject()->isKindOf( KINDOF_CAN_ATTACK ) )
    return;

	ContainModuleInterface* contain = getObject()->getContain();
	if( contain != nullptr )
	{
		// As an extension of the normal attack, I may want to tell my passengers to attack
		// too, but only if this is a direct command.  (As opposed to a passive acquire)
		if( (cmdSource == CMD_FROM_PLAYER  ||  cmdSource == CMD_FROM_SCRIPT) )
		{

      //if ( contain->isPassengerAllowedToFire() )
      {
			  const ContainedItemsList *passengerList = contain->getContainedItemsList();
			  ContainedItemsList::const_iterator passengerIterator;
			  passengerIterator = passengerList->begin();

			  while( passengerIterator != passengerList->end() )
			  {
				  Object *passenger = *passengerIterator;
				  //Advance to the next iterator
				  passengerIterator++;

          if ( ! contain->isPassengerAllowedToFire( passenger->getID() ) )
            continue;

          if ( ! passenger->isKindOf( KINDOF_INFANTRY ))
            continue;

          // If I am an overlord with a gattling upgrade, I do not tell it ti fire if it is disabled
				  if ( passenger->isKindOf( KINDOF_PORTABLE_STRUCTURE ) )
				  {
					  if( passenger->isDisabledByType( DISABLED_HACKED ) ||
						  passenger->isDisabledByType( DISABLED_EMP) ||
						  passenger->isDisabledByType( DISABLED_SUBDUED) ||
						  passenger->isDisabledByType( DISABLED_PARALYZED) )
						  continue;
				  }

				  AIUpdateInterface *passengerAI = passenger->getAIUpdateInterface();
				  if( passengerAI )
				  {
					  passengerAI->aiAttackPosition( pos, maxShotsToFire, cmdSource );
				  }

			  }
      }

      //--------- THE GATTLING UPGRADE OR THE GUYS IN THE BUNKER_NOT_A_BUNKER-------------
      Object *rider = (Object*)contain->friend_getRider();
			if ( rider &&
        rider->isKindOf( KINDOF_PORTABLE_STRUCTURE ) &&
        !rider->isDisabledByType( DISABLED_HACKED ) &&
				!rider->isDisabledByType( DISABLED_EMP ) &&
				!rider->isDisabledByType( DISABLED_SUBDUED ) &&
				!rider->isDisabledByType( DISABLED_PARALYZED) )
      {
				AIUpdateInterface *riderAI = rider->getAIUpdateInterface();
				if( riderAI )
				{
					riderAI->aiAttackPosition( pos, maxShotsToFire, cmdSource );
				}
			}
		}
	}

	AIUpdateInterface::privateAttackPosition( pos, maxShotsToFire, cmdSource );
}

//------------------------------------------------------------------------------------------------
Int ChinookAIUpdate::getUpgradedSupplyBoost() const
{
	Player *player = getObject()->getControllingPlayer();
	static const UpgradeTemplate *supplyLinesTemplate = TheUpgradeCenter->findUpgrade( "Upgrade_AmericaSupplyLines" );

	if (player && supplyLinesTemplate && player->hasUpgradeComplete(supplyLinesTemplate))
		return getChinookAIUpdateModuleData()->m_upgradedSupplyBoost;
	else
		return 0;
}
```
