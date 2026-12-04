//! `WP-5.0` / `WP-5.1`: Core simulation spine (`SimContext`, `RulesRegistry`, `SimWorld`,
//! `ObjectRecord`, `SimView`, `SimApi`, `ClientSink`, and `MockSimApi`).
//!
//! Enforces strict three-layer separation (`docs/ARCHITECTURE_SPEC.md` §1.2–§1.5):
//! 1. [`RulesRegistry`] (immutable during a match; reset truncates map overrides)
//! 2. [`SimWorld`] (all mutable state hashed by `GameLogic::getCRC`)
//! 3. [`ClientSink`] (write-only visual/audio notifications, no-op in headless simulation)

mod bridges;
mod client_events;
mod kill_scoring;
mod load_support;
mod pathfind_map;
mod player_commands;
mod player_update;
mod production;
mod radar_objects;
pub use radar_objects::{
    create_event_at as radar_create_event_at, is_locally_controlled, RadarEventCall, RadarFeedback,
    UnderAttackKind,
};
pub mod relations;
mod script_queries;

use crate::combat::WhichTurretType;
use crate::modules::update::battle_plan_update::{self, PlayerBattlePlans};
use crate::rules::AcademyClassificationType;
use crate::modules::contain::helix_contain::HelixContainModuleData;
use crate::modules::contain::overlord_contain::{OverlordContain, OverlordContainModuleData};
use crate::modules::module::{CanMakeType, ProductionFacet};
use std::collections::{BTreeMap, BTreeSet};

use crate::combat::firing_tracker::FiredWeaponInfo;
use crate::arena::{
    DeferredSelfOp, FacetMask, ModuleArena, ModuleContext, ModuleDataId, ModuleMeta,
    ModuleSidecar, ModuleSlot, ObjectArena, ObjectSlot, TakeError, ThingTemplateId,
};
use crate::combat::armor::{Armor, ArmorStore};
use crate::combat::damage::{DamageInfo, PlayerMaskType, PLAYERMASK_ALL};
use crate::combat::damage_fx::DamageFXStore;
use crate::combat::locomotor::{Locomotor, LocomotorStore};
use crate::combat::locomotor_set::LocomotorSetType;
use crate::economy::energy::EnergyObjectInfo;
use crate::object::object_script_status_bits::OBJECT_STATUS_SCRIPT_UNSELLABLE;
use crate::economy::MAX_PLAYER_COUNT;
use crate::gamelogic::global_data::{
    BodyDamageType, GlobalData, PlayerType, WeaponBonusConditionType,
};
use crate::modules::module_factory::ModuleParseContext;
use crate::modules::update::deletion_update::DeletionUpdate;
use crate::modules::update::ocl_update::OclUpdate;
use crate::modules::update::physics_update::{self, PhysicsState};
use crate::modules::update::spy_vision_update::SpyVisionUpdate;
use crate::modules::{
    AttitudeType, BehaviorModule, BridgeTowerType, CommandSourceType, ExitDoorType, ObjectEnterExitType,
    MaxHealthChangeType, ModuleData, ModuleDataStore, ModuleRegistry, ModuleType,
    JetAiState, ParkingPlaceFacet, ParkingPlaceInfo, StealthParams,
};
use crate::modules::module::{CollideFacet, DockFacet, SupplyTruckAiFacet};
use crate::modules::module::{BridgeScaffoldFacet, ScaffoldTargetMotion};
use crate::ai::seams::{NoPathServices, PathServices, SharedAiSeams};
use crate::modules::module::AiUpdateFacet;
use crate::modules::update::ai_update::{ProjectileCall, AiCall, AiCommandParms, AiCommandType, AiUpdate};
use crate::rules::special_power::{SpecialPowerObjectAccess, SpecialPowerTemplate};
use crate::modules::update::special_ability_update::{AbilityFeedback, SpecialAbilityUpdateModuleData};
use crate::rules::command_button::{CommandButtonId, CommandStore, ControlBarOverrideKey};
use crate::modules::module::SpawnBehaviorFacet;
use crate::modules::update::prone_update::ProneUpdate;
use crate::object::experience_tracker::{ExperienceParentAccess, ExperienceTrackerState};
use crate::object::thing::{make_align_to_normal_matrix, Thing, ThingTerrainAccess};
use crate::object::thing_factory::ThingFactory;
use crate::object::thing_template::{
    DefaultModuleMaskLookup, GameTextLookup, ThingTemplate, ThingTemplateParseContext,
};
use crate::object::weapon::WeaponStore;
use crate::player::player_list::PlayerList;
use crate::player::player::Player;
use crate::player::player_snapshots::UPGRADE_STATUS_COMPLETE;
use crate::player::seams::AiKind;
use crate::object::weapon_effects::WeaponStoreState;
use crate::object::weapon_set::{
    self,
    CanAttackResult, WeaponLockType, WeaponSet, WeaponSetConditionType, WeaponSlotType,
    WEAPONSLOT_COUNT,
};
use crate::pathfinder::pathfind_cell::CellType as PathfindCellType;
use crate::pathfinder::pathfind_constants::PathfindLayerEnum;
use crate::rules::combat_types::{
    WeaponStatus,
    is_subdual_damage, ArmorSetFlags, ArmorSetType, DamageType, WeaponSetFlags, WeaponSetType,
    ARMORSET_COUNT,
};
use crate::rules::disabled_types::{DisabledMaskType, DisabledType, DISABLED_COUNT};
use crate::rules::kind_of::{KindOfMaskType, KindOfType};
use crate::rules::model_state::{ModelConditionFlagType, ModelConditionFlags};
use crate::rules::object_status_types::{ObjectStatusMaskType, ObjectStatusType};
use crate::rules::science::{ScienceStore, ScienceType};
use crate::rules::special_power::SpecialPowerStore;
use crate::rules::special_power_types::SpecialPowerType;
use crate::rules::upgrade::{UpgradeCenter, UpgradeMaskType, UpgradeType};
use crate::scheduler::{
    should_process_disabled_update, ScheduleStore, SleepyUpdateHeap, SleepyUpdatePhase,
};
use crate::modules::die::special_power_completion_die::SpecialPowerCompletionDie;
use crate::modules::update::projectile_stream_update::ProjectileStreamUpdate;
use crate::spatial::cave_system::{CaveSystem, CaveTunnelTracker};
use crate::spatial::crate_system::CrateSystem;
use crate::spatial::partition_collide::{
    geom_collides_with_geom, process_contacts, CollideInfo, CollisionHost,
};
use crate::spatial::partition_grid::{PartitionGrid, PartitionObject};
use crate::modules::module::{SpecialPowerCaller, SpecialPowerFacet};
use crate::modules::update::horde_update::TerrainDecalType;
use crate::spatial::partition_query::{
    measure_distance_squared, DistanceCalculationType, IterOrderType, QueryCenter,
};
use crate::spatial::partition_shroud::{CellShroudStatus, ShroudStatusStoreRestore, SightingInfo};
use zh_common::core::name_key_generator::NameKeyGenerator;
use zh_common::ini::{IniError, IniReader};
use zh_common::math::geometry::{GeometryInfo, GeometryType};
use zh_common::math::{
    div_safe_f32, gm_cosf, gm_sinf, gm_sqrtf, real_to_int_ceil, real_to_int_floor, Coord3D, Matrix3D,
    Region3D,
};
use zh_common::random_value::PrngState;
use zh_common::types::{
    Bool, Int, NameKeyType, ObjectId, Real, Relationship, TeamId, UnsignedInt, UnsignedShort,
    UpdateSleepTime, VeterancyLevel, XferVersion, FALSE, TRUE,
};
use zh_common::xfer::{Snapshot, Xfer, XferError, XferMode};

pub type FindPositionFlags = UnsignedInt;
/// `TheWeaponSetTypeToModelConditionTypeMap` (`WeaponSet.h`).
fn weapon_set_model_condition(flag: WeaponSetType) -> Option<ModelConditionFlagType> {
    use ModelConditionFlagType as Mc;
    Some(match flag {
        WeaponSetType::Veteran => Mc::WeaponSetVeteran,
        WeaponSetType::Elite => Mc::WeaponSetElite,
        WeaponSetType::Hero => Mc::WeaponSetHero,
        WeaponSetType::PlayerUpgrade => Mc::WeaponSetPlayerUpgrade,
        WeaponSetType::CrateUpgradeOne => Mc::WeaponSetCrateUpgradeOne,
        WeaponSetType::CrateUpgradeTwo => Mc::WeaponSetCrateUpgradeTwo,
        WeaponSetType::VehicleHijack
        | WeaponSetType::Carbomb
        | WeaponSetType::MineClearingDetail
        | WeaponSetType::Count => return None,
        WeaponSetType::Rider1 => Mc::Rider1,
        WeaponSetType::Rider2 => Mc::Rider2,
        WeaponSetType::Rider3 => Mc::Rider3,
        WeaponSetType::Rider4 => Mc::Rider4,
        WeaponSetType::Rider5 => Mc::Rider5,
        WeaponSetType::Rider6 => Mc::Rider6,
        WeaponSetType::Rider7 => Mc::Rider7,
        WeaponSetType::Rider8 => Mc::Rider8,
    })
}

/// `IDLE_COUNTDOWN_DELAY` (`AIStates.cpp`, two seconds of logic frames).
const AI_IDLE_COUNTDOWN_DELAY: Int = 60;

pub const FPF_NONE: UnsignedInt = 0;
pub const FPF_IGNORE_WATER: UnsignedInt = 1 << 0;
pub const FPF_WATER_ONLY: UnsignedInt = 1 << 1;
pub const FPF_IGNORE_ALL_OBJECTS: UnsignedInt = 1 << 2;
pub const FPF_IGNORE_ALLY_OR_NEUTRAL_UNITS: UnsignedInt = 1 << 3;
pub const FPF_IGNORE_ENEMY_UNITS: UnsignedInt = 1 << 4;
pub const FPF_IGNORE_ALLY_OR_NEUTRAL_STRUCTURES: UnsignedInt = 1 << 5;
pub const FPF_IGNORE_ENEMY_STRUCTURES: UnsignedInt = 1 << 6;
pub const FPF_USE_HIGHEST_LAYER: UnsignedInt = 1 << 7;
pub const FPF_CLEAR_CELLS_ONLY: UnsignedInt = 1 << 8;

/// Legal-position search parameters matching `PartitionManager.h` `FindPositionOptions`.
#[derive(Debug, Clone, Copy)]
pub struct FindPositionOptions {
    pub flags: UnsignedInt,
    pub min_radius: Real,
    pub max_radius: Real,
    pub start_angle: Option<Real>,
    pub max_z_delta: Real,
    pub ignore_object: Option<ObjectSlot>,
    pub source_to_path_to_dest: Option<ObjectSlot>,
    pub relationship_object: Option<ObjectSlot>,
}

impl Default for FindPositionOptions {
    fn default() -> Self {
        Self {
            flags: FPF_NONE,
            min_radius: 0.0,
            max_radius: 0.0,
            start_angle: None,
            max_z_delta: 1e10,
            ignore_object: None,
            source_to_path_to_dest: None,
            relationship_object: None,
        }
    }
}

/// Per-player or per-cave shared tunnel containment tracker (`TunnelTracker.h` / `TunnelTracker.cpp`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TunnelTrackerState {
    pub tunnel_ids: Vec<ObjectId>,
    pub contain_list: Vec<ObjectId>,
    pub contain_list_size: Int,
    pub hero_units_contained: UnsignedInt,
    pub tunnel_count: UnsignedInt,
    pub frames_for_full_heal: UnsignedInt,
    pub needs_full_heal_time_update: Bool,
    pub cur_nemesis_id: ObjectId,
    pub nemesis_timestamp: UnsignedInt,
}

impl Default for TunnelTrackerState {
    fn default() -> Self {
        Self::new()
    }
}

impl TunnelTrackerState {
    pub const fn new() -> Self {
        Self {
            tunnel_ids: Vec::new(),
            contain_list: Vec::new(),
            contain_list_size: 0,
            hero_units_contained: 0,
            tunnel_count: 0,
            frames_for_full_heal: 0,
            needs_full_heal_time_update: FALSE,
            cur_nemesis_id: ObjectId::INVALID,
            nemesis_timestamp: 0,
        }
    }

    pub fn on_tunnel_created(&mut self, tunnel_id: ObjectId) {
        self.tunnel_ids.push(tunnel_id);
        #[cfg(feature = "retail-crc")]
        {
            self.tunnel_count = self.tunnel_count.wrapping_add(1);
        }
        #[cfg(not(feature = "retail-crc"))]
        {
            self.tunnel_count = self.tunnel_ids.len() as UnsignedInt;
        }
        self.needs_full_heal_time_update = TRUE;
    }

    /// Removes `tunnel_id` and returns `TRUE` when zero entrances remain (signaling kill-all).
    /// The world half is `tunnel_contain::tracker_on_tunnel_destroyed`.
    pub fn on_tunnel_destroyed(&mut self, tunnel_id: ObjectId) -> Bool {
        #[cfg(feature = "retail-crc")]
        {
            self.tunnel_ids.retain(|&id| id != tunnel_id);
            self.tunnel_count = self.tunnel_count.wrapping_sub(1);
            Bool::from(self.tunnel_count == 0)
        }
        #[cfg(not(feature = "retail-crc"))]
        {
            if let Some(pos) = self.tunnel_ids.iter().position(|&id| id == tunnel_id) {
                self.tunnel_ids.remove(pos);
                self.needs_full_heal_time_update = TRUE;
            }
            self.tunnel_count = self.tunnel_ids.len() as UnsignedInt;
            Bool::from(self.tunnel_ids.is_empty())
        }
    }

    #[inline]
    pub fn tunnel_count_effective(&self) -> UnsignedInt {
        #[cfg(feature = "retail-crc")]
        {
            self.tunnel_count
        }
        #[cfg(not(feature = "retail-crc"))]
        {
            self.tunnel_ids.len() as UnsignedInt
        }
    }

    pub fn add_to_contain_list(&mut self, obj_id: ObjectId, is_hero: Bool) {
        self.contain_list.push(obj_id);
        self.contain_list_size += 1;
        if is_hero != FALSE {
            self.hero_units_contained = self.hero_units_contained.saturating_add(1);
        }
    }

    pub fn remove_from_contain(&mut self, obj_id: ObjectId, is_hero: Bool) -> Bool {
        if let Some(pos) = self.contain_list.iter().position(|&id| id == obj_id) {
            self.contain_list.remove(pos);
            self.contain_list_size -= 1;
            if is_hero != FALSE {
                self.hero_units_contained = self.hero_units_contained.saturating_sub(1);
            }
            return TRUE;
        }
        FALSE
    }

    #[inline]
    pub fn is_in_container(&self, obj_id: ObjectId) -> Bool {
        Bool::from(self.contain_list.contains(&obj_id))
    }
}

impl CaveTunnelTracker for TunnelTrackerState {
    #[inline]
    fn contain_count(&self) -> UnsignedInt {
        if self.contain_list_size > 0 {
            self.contain_list_size as UnsignedInt
        } else {
            0
        }
    }
}

impl Snapshot for TunnelTrackerState {
    fn crc(&self, _xfer: &mut dyn Xfer) {}

    fn xfer(&mut self, xfer: &mut dyn Xfer) -> Result<(), XferError> {
        #[cfg(feature = "retail-xfer-save")]
        let current_version: XferVersion = 1;
        #[cfg(not(feature = "retail-xfer-save"))]
        let current_version: XferVersion = 2;

        let mut version = current_version;
        xfer.xfer_version(&mut version, current_version)?;
        xfer.xfer_stl_object_id_vec(&mut self.tunnel_ids)?;
        xfer.xfer_int(&mut self.contain_list_size)?;

        if xfer.mode() == XferMode::Save || xfer.mode() == XferMode::Crc {
            for id in &mut self.contain_list {
                xfer.xfer_object_id(id)?;
            }
        } else {
            self.contain_list.clear();
            let count = if self.contain_list_size > 0 {
                self.contain_list_size as usize
            } else {
                0
            };
            for _ in 0..count {
                let mut id = ObjectId::INVALID;
                xfer.xfer_object_id(&mut id)?;
                self.contain_list.push(id);
            }
            self.needs_full_heal_time_update = TRUE;
        }

        if version <= 1 {
            #[cfg(feature = "retail-crc")]
            {
                xfer.xfer_unsigned_int(&mut self.tunnel_count)?;
            }
            #[cfg(not(feature = "retail-crc"))]
            {
                let mut tunnel_count = self.tunnel_ids.len() as UnsignedInt;
                xfer.xfer_unsigned_int(&mut tunnel_count)?;
                if xfer.mode() == XferMode::Load {
                    self.tunnel_count = tunnel_count;
                }
            }
        } else if xfer.mode() == XferMode::Load {
            self.tunnel_count = self.tunnel_ids.len() as UnsignedInt;
        }
        Ok(())
    }

    fn load_post_process(&mut self) {}
}

/// `Object::ObjectPrivateStatusBits` bit flags (`Object.h:694-700`).
pub const PRIVATE_STATUS_EFFECTIVELY_DEAD: u8 = 1 << 0;
pub const PRIVATE_STATUS_UNDETECTED_DEFECTOR: u8 = 1 << 1;
pub const PRIVATE_STATUS_CAPTURED: u8 = 1 << 2;
pub const PRIVATE_STATUS_OFF_MAP: u8 = 1 << 3;

/// Per-weapon-slot clearing mask matching `s_allWeaponFireFlags[]` (`Object.cpp:125-149`).
pub fn all_weapon_fire_flags(slot: WeaponSlotType) -> ModelConditionFlags {
    let mut flags = ModelConditionFlags::new();
    match slot {
        WeaponSlotType::Primary => {
            flags.set(ModelConditionFlagType::FiringA.as_i32(), 1);
            flags.set(ModelConditionFlagType::BetweenFiringShotsA.as_i32(), 1);
            flags.set(ModelConditionFlagType::ReloadingA.as_i32(), 1);
            flags.set(ModelConditionFlagType::PreAttackA.as_i32(), 1);
            flags.set(ModelConditionFlagType::UsingWeaponA.as_i32(), 1);
        }
        WeaponSlotType::Secondary => {
            flags.set(ModelConditionFlagType::FiringB.as_i32(), 1);
            flags.set(ModelConditionFlagType::BetweenFiringShotsB.as_i32(), 1);
            flags.set(ModelConditionFlagType::ReloadingB.as_i32(), 1);
            flags.set(ModelConditionFlagType::PreAttackB.as_i32(), 1);
            flags.set(ModelConditionFlagType::UsingWeaponB.as_i32(), 1);
        }
        WeaponSlotType::Tertiary => {
            flags.set(ModelConditionFlagType::FiringC.as_i32(), 1);
            flags.set(ModelConditionFlagType::BetweenFiringShotsC.as_i32(), 1);
            flags.set(ModelConditionFlagType::ReloadingC.as_i32(), 1);
            flags.set(ModelConditionFlagType::PreAttackC.as_i32(), 1);
            flags.set(ModelConditionFlagType::UsingWeaponC.as_i32(), 1);
        }
    }
    flags
}

/// Decodes an 8-bit [`ArmorSetFlags`] bitmask stored inside [`ModuleSidecar::Body`].
#[inline]
pub fn armor_set_flags_from_u8(bits: u8) -> ArmorSetFlags {
    let mut flags = ArmorSetFlags::new();
    let mut i = 0;
    while i < ARMORSET_COUNT {
        if ((bits >> i) & 1) != 0 {
            flags.set(i as Int, 1);
        }
        i += 1;
    }
    flags
}

/// Encodes an [`ArmorSetFlags`] bitmask into an 8-bit integer for [`ModuleSidecar::Body`].
#[inline]
pub fn armor_set_flags_to_u8(flags: &ArmorSetFlags) -> u8 {
    let mut bits = 0u8;
    let mut i = 0;
    while i < ARMORSET_COUNT {
        if flags.test(i as Int) != FALSE {
            bits |= 1u8 << i;
        }
        i += 1;
    }
    bits
}

/// Headless `GameTextLookup` returning the label ASCII characters for `ThingFactory` INI parsing.
#[derive(Debug, Default)]
pub struct NoopGameText;

impl GameTextLookup for NoopGameText {
    fn fetch_utf16(&mut self, label: &str) -> Vec<u16> {
        label.bytes().map(u16::from).collect()
    }
}

/// The answers of `Object`'s attack queries that a test gives in place of the object's
/// weapon sets.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AttackAbility {
    pub able: Bool,
    pub specific_object: CanAttackResult,
    pub weapon_against_target: CanAttackResult,
}

/// What `WaveGuideUpdate` shows and plays (`WaveGuideUpdate.cpp`): particle systems,
/// sounds, the water grid and the radar are client state, so they are said here and
/// none of it reaches the simulation.
#[derive(Debug, Clone, PartialEq)]
pub enum WaveGuideEvent<'a> {
    /// `startMoving`: the looping sound of the wave, with the guide as its object.
    LoopingSound { sound: &'a str },
    /// The random splash sound (`m_randomSplashSound`) on the guide.
    RandomSplashSound { sound: &'a str },
    /// `initWaveGuide`: the `WaveSpray01` and `WaveSpray02` systems at every point of
    /// the wave shape (object space), `WaveSpray03` at every fifth, attached to the guide.
    Sprays { points: &'a [Coord3D] },
    /// `doShapeEffects`: the spray systems follow the ground under the wave while it
    /// is under the preferred height (world space points).
    ShapeHeights { points: &'a [Coord3D], preferred_height: Real },
    /// `doWaterMotion`: `TheTerrainVisual->addWaterVelocity`.
    WaterVelocity { x: Real, y: Real, velocity: Real, preferred_height: Real },
    /// `doShoreEffects`: `WaveSplashRight01` or `WaveSplashLeft01` where the wave meets
    /// a shore.
    ShoreSplash { right: Bool, position: Coord3D },
    /// `doDamage`: `WaveHit01` on the guide for something the wave reached.
    WaveHit { position: Coord3D },
    /// `doDamage`: a bridge was flooded; `particle` is `m_bridgeParticle`, to stand at
    /// `position` along `particle_angle` (the bridge's angle plus the fudge).
    BridgeFlooded {
        position: Coord3D,
        angle: Real,
        particle: Option<&'a str>,
        particle_angle: Real,
    },
    /// The wave reached the end of its path: `WaveSplash01` at the guide's transform,
    /// then `TheRadar->refreshTerrain`.
    Finished { transform: zh_common::math::Matrix3D },
}

/// Write-only client/audio notification sink (`GameClient` boundary in `SimContext`).
pub trait ClientSink: Send {
    /// A step of `WaveGuideUpdate`.
    fn on_wave_guide(&mut self, _guide: ObjectId, _event: &WaveGuideEvent<'_>) {}
    /// `ChinookCombatDropState::onEnter`: a rope of `template` made at `pos`
    /// (`newDrawable`, `setPosition`, `initRopeParms`). The id of the drawable made,
    /// which a save holds; `INVALID` when the client made none.
    fn on_rope_create(
        &mut self,
        _template: &str,
        _pos: &Coord3D,
        _rope: &crate::modules::update::chinook_ai_update::RopeParms,
    ) -> zh_common::types::DrawableId {
        zh_common::types::DrawableId::INVALID
    }
    /// `RopeDrawInterface::setRopeCurLen`.
    fn on_rope_length(&mut self, _rope: zh_common::types::DrawableId, _length: Real) {}
    /// The end of a combat drop: `setRopeSpeed` and `setExpirationDate` of a rope.
    fn on_rope_release(
        &mut self,
        _rope: zh_common::types::DrawableId,
        _speed: Real,
        _max_speed: Real,
        _accel: Real,
        _expiration_frame: UnsignedInt,
    ) {
    }
    /// `Drawable::flashAsSelected`: the drawable of `id` flashes, in `color` (red, green and blue
    /// from 0 to 1) or, with none, the way a selection flashes.
    fn on_drawable_flash(&mut self, _id: ObjectId, _color: Option<[Real; 3]>) {}
    /// `Drawable::setTerrainDecal`. A drawable ignores the type it already has.
    fn on_terrain_decal(&mut self, _id: ObjectId, _decal: TerrainDecalType) {}
    /// `Drawable::setTerrainDecalSize`.
    fn on_terrain_decal_size(&mut self, _id: ObjectId, _x: Real, _y: Real) {}
    /// `Drawable::setTerrainDecalFadeTarget`. A drawable ignores the target it has.
    fn on_terrain_decal_fade_target(&mut self, _id: ObjectId, _target: Real, _rate: Real) {}
    /// The fire FX and recoil of `fireWeaponTemplate`; the client looks the weapon up.
    fn on_weapon_fire(
        &mut self,
        _source: ObjectId,
        _weapon_name: &str,
        _victim_pos: &Coord3D,
        _is_detonation: Bool,
    ) {
    }
    /// `LaserUpdate::initLaser` on the drawable of `laser`.
    fn on_laser_init(
        &mut self,
        _laser: ObjectId,
        _parent: ObjectId,
        _target: ObjectId,
        _start: Coord3D,
        _end: Coord3D,
    ) {
    }
    /// Sounds, EVA lines, radar events and drawable effects of a special ability.
    fn on_special_ability_feedback(&mut self, _source: ObjectId, _feedback: &AbilityFeedback<'_>) {}
    fn on_object_created(&mut self, _id: ObjectId, _template_id: ThingTemplateId) {}
    fn on_object_destroyed(&mut self, _id: ObjectId) {}
    fn on_damage(&mut self, _target: ObjectId, _amount: Real) {}
    fn on_veterancy_changed(&mut self, _target: ObjectId, _old_level: Int, _new_level: Int) {}
    /// The welding sparks and sound of a repairing slave (`SlavedUpdate`).
    fn on_welding_sparks(&mut self, _slave: ObjectId, _system: &str, _bone: &str, _frames: Int) {}
    fn on_body_damage_state_change(
        &mut self,
        _target: ObjectId,
        _damage_state: BodyDamageType,
    ) {
    }
}

/// Headless no-op [`ClientSink`] used for Gate V2 tests and headless simulation.
#[derive(Debug, Default)]
pub struct NoopClientSink;

impl ClientSink for NoopClientSink {}

/// Flat zero-altitude terrain stub implementing [`ThingTerrainAccess`] for unit/headless tests.
#[derive(Debug, Default)]
pub struct FlatTerrain;

impl ThingTerrainAccess for FlatTerrain {
    fn get_ground_height(&self, _x: Real, _y: Real, normal: Option<&mut Coord3D>) -> Real {
        if let Some(n) = normal {
            *n = Coord3D::new(0.0, 0.0, 1.0);
        }
        0.0
    }

    fn align_on_terrain(
        &self,
        angle: Real,
        pos: &Coord3D,
        _stick_to_ground: Bool,
        mtx: &mut zh_common::math::Matrix3D,
    ) -> PathfindLayerEnum {
        make_align_to_normal_matrix(angle, pos, &Coord3D::new(0.0, 0.0, 1.0), mtx);
        PathfindLayerEnum::Ground
    }

    fn is_underwater(
        &self,
        _x: Real,
        _y: Real,
        water_z: Option<&mut Real>,
        terrain_z: Option<&mut Real>,
    ) -> Bool {
        if let Some(wz) = water_z {
            *wz = 0.0;
        }
        if let Some(tz) = terrain_z {
            *tz = 0.0;
        }
        FALSE
    }
}

/// Immutable INI-loaded simulation rules and module factories.
pub struct RulesRegistry {
    pub name_keys: NameKeyGenerator,
    pub thing_factory: ThingFactory,
    pub module_registry: ModuleRegistry,
    pub module_data_store: ModuleDataStore,
    pub armor_store: ArmorStore,
    pub weapon_store: WeaponStore,
    pub locomotor_store: LocomotorStore,
    pub science_store: ScienceStore,
    /// `TheRankInfoStore`.
    pub ranks: crate::rules::rank_info::RankInfoStore,
    pub upgrade_center: UpgradeCenter,
    pub command_sets: crate::rules::command_set::CommandSetStore,
    pub damage_fx_store: DamageFXStore,
    pub special_power_store: SpecialPowerStore,
    pub crate_system: CrateSystem,
    pub global_data: GlobalData,
    /// `TheAI`'s `TAiData`.
    pub ai_data: crate::ai::ai::AiData,
    /// `TheObjectCreationListStore`.
    pub ocl_store: crate::object::object_creation_list::ObjectCreationListStore,
    /// `TheTerrainRoads`.
    pub terrain_roads: zh_common::ini::ini_terrain_road::TerrainRoadCollection,
    pub fx_list_names: BTreeSet<String>,
    pub damage_fx_names: BTreeSet<String>,
    pub ocl_names: BTreeSet<String>,
    pub particle_system_names: BTreeSet<String>,
    /// `TheControlBar`'s buttons and sets.
    pub command_store: CommandStore,
    /// The bones of the models, for games started with them.
    pub model_bones: Option<std::sync::Arc<crate::object::model_bones::ModelBoneCatalog>>,
}

impl Default for RulesRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl RulesRegistry {
    pub fn new() -> Self {
        let mut rules = Self::without_startup_names();
        rules.register_module_factory();
        rules.upgrade_center.init(&mut rules.name_keys);
        rules
    }

    /// `ModuleFactory::init`.
    pub(crate) fn register_module_factory(&mut self) {
        let name_keys = &mut self.name_keys;
        let mut module_registry = ModuleRegistry::with_builtin_zh_modules(name_keys);
        // Preserve C++ 1..=198 decorated key interning order by running category registrars
        // strictly after `with_builtin_zh_modules`.
        crate::modules::body::register_body_modules(&mut module_registry, name_keys);
        crate::modules::create::register_create_modules(&mut module_registry, name_keys);
        crate::modules::damage::register_damage_modules(&mut module_registry, name_keys);
        crate::modules::destroy::register_destroy_modules(&mut module_registry, name_keys);
        crate::modules::die::register_die_modules(&mut module_registry, name_keys);
        crate::modules::upgrade::register_upgrade_modules(&mut module_registry, name_keys);
        crate::modules::special_power::register_special_power_modules(
            &mut module_registry,
            name_keys,
        );
        crate::modules::collide::register_collide_modules(&mut module_registry, name_keys);
        crate::modules::behavior::register_behavior_modules(&mut module_registry, name_keys);
        crate::modules::contain::register_contain_modules(&mut module_registry, name_keys);
        crate::modules::update::register_update_modules(&mut module_registry, name_keys);
        crate::modules::module_data::register_data_only_modules(
            &mut module_registry,
            name_keys,
        );
        self.module_registry = module_registry;
    }

    /// The registry before any name has been interned: the data loader runs
    /// the module factory and `UpgradeCenter::init` where the engine's start
    /// does, which fixes the `NameKeyType` numbers.
    pub(crate) fn without_startup_names() -> Self {
        let mut name_keys = NameKeyGenerator::new();
        name_keys.init();
        let mut science_store = ScienceStore::new();
        science_store.init();
        let upgrade_center = UpgradeCenter::new();
        let mut crate_system = CrateSystem::new();
        crate_system.init();
        Self {
            name_keys,
            thing_factory: ThingFactory::new(),
            module_registry: ModuleRegistry::new(),
            module_data_store: ModuleDataStore::new(),
            armor_store: ArmorStore::new(),
            weapon_store: WeaponStore::new(),
            locomotor_store: LocomotorStore::new(),
            science_store,
            ranks: Default::default(),
            upgrade_center,
            command_sets: Default::default(),
            damage_fx_store: DamageFXStore::new(),
            special_power_store: SpecialPowerStore::new(),
            crate_system,
            global_data: GlobalData::new(),
            ai_data: Default::default(),
            ocl_store: Default::default(),
            terrain_roads: Default::default(),
            fx_list_names: BTreeSet::new(),
            damage_fx_names: BTreeSet::new(),
            ocl_names: BTreeSet::new(),
            particle_system_names: BTreeSet::new(),
            command_store: CommandStore::default(),
            model_bones: None,
        }
    }

    /// Parses `Object ... End` INI definitions into [`Self::thing_factory`] and
    /// [`Self::module_data_store`] with all registered module parsers active.
    pub fn load_thing_templates_from_ini(
        &mut self,
        ini: &mut IniReader<'_>,
    ) -> Result<UnsignedInt, IniError> {
        let default_masks = DefaultModuleMaskLookup;
        let mut game_text = NoopGameText;
        let mut ctx = ThingTemplateParseContext {
            name_keys: &mut self.name_keys,
            armor_store: &self.armor_store,
            weapon_store: &self.weapon_store,
            science_store: &self.science_store,
            fx_list_names: &self.fx_list_names,
            damage_fx_names: &self.damage_fx_names,
            game_text: &mut game_text,
            module_masks: &default_masks,
            default_occlusion_delay: self.global_data.default_occlusion_delay,
            locomotor_store: Some(&self.locomotor_store),
            module_registry: Some(&self.module_registry),
            module_data_store: Some(&mut self.module_data_store),
            upgrade_center: Some(&self.upgrade_center),
            ocl_names: Some(&self.ocl_names),
            particle_system_names: Some(&self.particle_system_names),
            special_power_store: Some(&self.special_power_store),
            crate_system: Some(&self.crate_system),
        };
        self.thing_factory.load_from_ini(ini, &mut ctx)
    }

    /// Snapshots base INI boundary before loading map-local overrides.
    pub fn mark_base_loaded(&mut self) {
        self.module_data_store.mark_base_loaded();
    }

    /// Cleans up map-local overrides between matches (`ThingFactory::reset` + `ModuleDataStore::reset`).
    pub fn reset(&mut self) {
        self.thing_factory.reset();
        self.module_data_store.reset();
        self.crate_system.reset();
    }

    /// Constructs a standalone [`ModuleParseContext`] for direct module INI parser invocation.
    pub fn module_parse_context(&mut self) -> ModuleParseContext<'_> {
        ModuleParseContext {
            name_keys: &mut self.name_keys,
            science_store: &self.science_store,
            upgrade_center: &self.upgrade_center,
            armor_store: &self.armor_store,
            weapon_store: &self.weapon_store,
            fx_list_names: &self.fx_list_names,
            damage_fx_names: &self.damage_fx_names,
            ocl_names: &self.ocl_names,
            particle_system_names: &self.particle_system_names,
            special_power_store: &self.special_power_store,
            crate_system: &self.crate_system,
        }
    }
}

/// `CONSTRUCTION_COMPLETE` (`BuildAssistant.h`).
pub const CONSTRUCTION_COMPLETE: Real = -1.0;

/// Slot-stored object state (`Object` in `ObjectArena<ObjectRecord>`), embedding [`Thing`].
#[derive(Debug, Clone)]
pub struct ObjectRecord {
    pub id: ObjectId,
    pub thing: Thing,
    pub team_id: TeamId,
    pub status: ObjectStatusMaskType,
    pub private_status: u8,
    /// `Object::m_scriptStatus` (`OBJECT_STATUS_SCRIPT_*`).
    pub script_status: u8,
    pub geometry: GeometryInfo,
    pub disabled_mask: DisabledMaskType,
    pub disabled_till_frame: [UnsignedInt; DISABLED_COUNT],
    pub upgrades_completed: UpgradeMaskType,
    pub model_condition: ModelConditionFlags,
    pub special_model_condition_until: UnsignedInt,
    pub weapon_bonus_condition: UnsignedInt,
    /// `Object::m_isReceivingDifficultyBonus`.
    pub is_receiving_difficulty_bonus: Bool,
    /// `Object::m_indicatorColor`: 0, or the colour a script gave the object in place of its
    /// player's (`setCustomIndicatorColor`). Saved, in no CRC.
    pub indicator_color: Int,
    /// `Object::m_singleUseCommandUsed` (`markSingleUseCommandUsed`; nothing in the reference
    /// calls it, so only a loaded save sets it). Saved from version 2 of the object.
    pub single_use_command_used: Bool,
    /// `Object::m_originalTeamName` when it is not the name of the team the object is on.
    /// `Object::setTeam` writes the new team's name and `setTemporaryTeam` (the brainwash of
    /// `PropagandaCenterBehavior`, which has no port) does not, so `None` stands for the name of
    /// the current team and `Some` is a name read from a save. A team change clears it.
    pub original_team_name: Option<String>,
    pub experience_tracker: ExperienceTrackerState,
    pub weapon_set: WeaponSet,
    /// A barrel count to answer in place of `Drawable::getBarrelCount`'s models; 0 for none.
    pub weapon_barrel_count: [Int; WEAPONSLOT_COUNT],
    pub armor_set_flags: ArmorSetFlags,
    pub layer: PathfindLayerEnum,
    /// `m_destinationLayer`: the layer of the path goal.
    pub destination_layer: PathfindLayerEnum,
    pub contained_by: Option<ObjectSlot>,
    pub contained_by_frame: UnsignedInt,
    /// `Object::m_group`.
    pub ai_group: Option<crate::ai::ai_group::GroupId>,
    /// `m_formationID` and, while it is set, `m_formationOffset`.
    pub formation_id: UnsignedInt,
    pub formation_offset: zh_common::math::Coord2D,
    /// `AIUpdateInterface::m_lastCommandSource` of an object with no resident AI module.
    pub ai_last_command_source: CommandSourceType,
    pub producer_id: ObjectId,
    pub builder_id: ObjectId,
    pub sole_healing_benefactor_id: ObjectId,
    pub sole_healing_benefactor_expiration_frame: UnsignedInt,
    pub last_weapon_condition: [WeaponSetConditionType; WEAPONSLOT_COUNT],
    pub behaviors: Vec<(ModuleSlot, FacetMask)>,
    pub body_slot: Option<ModuleSlot>,
    pub contain_slot: Option<ModuleSlot>,
    /// `isWeaponBonusPassedToPassengers` of the contain module. It is module data, kept here
    /// so that it can be read while that module is executing.
    pub contain_passes_weapon_bonus: Bool,
    pub stealth_slot: Option<ModuleSlot>,
    pub ai_slot: Option<ModuleSlot>,
    pub physics_slot: Option<ModuleSlot>,
    pub bridge_slot: Option<ModuleSlot>,
    pub bridge_tower_slot: Option<ModuleSlot>,
    pub bridge_scaffold_slot: Option<ModuleSlot>,
    pub parking_slot: Option<ModuleSlot>,
    pub spawn_slot: Option<ModuleSlot>,
    pub projectile_slot: Option<ModuleSlot>,
    pub countermeasures_slot: Option<ModuleSlot>,
    pub exit_slot: Option<ModuleSlot>,
    pub rebuild_hole_slot: Option<ModuleSlot>,
    pub overcharge_slot: Option<ModuleSlot>,
    pub land_mine_slot: Option<ModuleSlot>,
    pub cave_slot: Option<ModuleSlot>,
    pub slaved_slot: Option<ModuleSlot>,
    pub smc_helper_slot: Option<ModuleSlot>,
    pub status_damage_helper_slot: Option<ModuleSlot>,
    pub subdual_damage_helper_slot: Option<ModuleSlot>,
    pub repulsor_helper_slot: Option<ModuleSlot>,
    pub defection_helper_slot: Option<ModuleSlot>,
    pub weapon_status_helper_slot: Option<ModuleSlot>,
    pub firing_tracker_slot: Option<ModuleSlot>,
    pub temp_weapon_bonus_helper_slot: Option<ModuleSlot>,
    pub command_set_override: String,
    pub weapon_set_flags: WeaponSetFlags,
    pub cur_locomotor_set: LocomotorSetType,
    pub partition_last_look: SightingInfo,
    pub partition_reveal_all_last_look: SightingInfo,
    pub partition_last_shroud: SightingInfo,
    pub vision_spied_by: [Int; MAX_PLAYER_COUNT],
    pub vision_spied_mask: PlayerMaskType,
    pub vision_range: Real,
    pub shroud_clearing_range: Real,
    pub shroud_range: Real,
    pub passengers_allowed_to_fire: Bool,
    pub sub_objects_shown: BTreeSet<String>,
    pub sub_objects_hidden: BTreeSet<String>,
    pub ai_goal_object: Option<ObjectSlot>,
    pub ai_dead: Bool,
    pub ai_enter_target: Option<ObjectSlot>,
    /// `Object::m_physics`: the members of the object's `PhysicsBehavior`.
    pub physics: Option<Box<PhysicsState>>,
    /// The members of the object's `RailroadBehavior`.
    pub railroad: Option<Box<crate::modules::update::railroad_guide_ai_update::RailroadState>>,
    pub ai_attitude: AttitudeType,
    pub ai_free_to_exit: Bool,
    pub ai_current_victim: Option<ObjectSlot>,
    pub ai_current_victim_pos: Option<Coord3D>,
    pub ai_has_locomotor: Bool,
    pub loco_max_lift: Real,
    pub loco_max_turn_rate: Real,
    pub loco_max_braking: Real,
    pub loco_ultra_accurate: Bool,
    pub loco_close_enough_dist: Real,
    pub loco_close_enough_dist_3d: Bool,
    /// `AIUpdateInterface::m_curLocomotorSet` (`None` = `LOCOMOTORSET_INVALID`).
    pub ai_locomotor_set: Option<LocomotorSetType>,
    /// `AIUpdateInterface::m_curLocomotor`.
    pub ai_locomotor: Option<Box<Locomotor>>,
    /// Set once the AI behaviour state machine exists (`AIUpdateInterface::onObjectCreated`).
    pub ai_state_machine_ready: Bool,
    /// `Object::m_constructionPercent`.
    pub construction_percent: Real,
    /// `Object::m_healthBoxOffset`.
    pub health_box_offset: Coord3D,
    /// Copy of the body's last damage type, read while the body is executing.
    pub body_last_damage_type: Option<DamageType>,
    /// `Object::m_triggerInfo` and what goes with it.
    pub trigger_state: crate::object::trigger_areas::TriggerState,
    /// `Object::m_isSelectable` once `setSelectable` has set it; until then it is
    /// the template's `SELECTABLE`.
    pub selectable: Option<Bool>,
    /// `Object::m_safeOcclusionFrame`.
    pub safe_occlusion_frame: UnsignedInt,
}

impl ObjectRecord {
    pub fn new(
        id: ObjectId,
        template_id: ThingTemplateId,
        team_id: TeamId,
        geometry: GeometryInfo,
    ) -> Self {
        Self {
            id,
            thing: Thing::new(template_id),
            team_id,
            status: ObjectStatusMaskType::new(),
            private_status: 0,
            script_status: 0,
            trigger_state: Default::default(),
            selectable: None,
            safe_occlusion_frame: 0,
            geometry,
            disabled_mask: DisabledMaskType::new(),
            disabled_till_frame: [0; DISABLED_COUNT],
            upgrades_completed: UpgradeMaskType::new(),
            model_condition: ModelConditionFlags::new(),
            special_model_condition_until: 0,
            weapon_bonus_condition: 0,
            is_receiving_difficulty_bonus: FALSE,
            indicator_color: 0,
            single_use_command_used: FALSE,
            original_team_name: None,
            experience_tracker: ExperienceTrackerState::default(),
            weapon_set: WeaponSet::new(),
            weapon_barrel_count: [0; WEAPONSLOT_COUNT],
            armor_set_flags: ArmorSetFlags::new(),
            layer: PathfindLayerEnum::Ground,
            destination_layer: PathfindLayerEnum::Invalid,
            contained_by: None,
            contained_by_frame: 0,
            ai_group: None,
            formation_id: crate::ai::ai_group::NO_FORMATION_ID,
            formation_offset: zh_common::math::Coord2D::default(),
            ai_last_command_source: CommandSourceType::FromAi,
            producer_id: ObjectId::INVALID,
            builder_id: ObjectId::INVALID,
            sole_healing_benefactor_id: ObjectId::INVALID,
            sole_healing_benefactor_expiration_frame: 0,
            last_weapon_condition: [WeaponSetConditionType::Invalid; WEAPONSLOT_COUNT],
            behaviors: Vec::new(),
            body_slot: None,
            contain_slot: None,
            contain_passes_weapon_bonus: FALSE,
            stealth_slot: None,
            ai_slot: None,
            physics_slot: None,
            bridge_slot: None,
            bridge_tower_slot: None,
            bridge_scaffold_slot: None,
            parking_slot: None,
            spawn_slot: None,
            projectile_slot: None,
            countermeasures_slot: None,
            exit_slot: None,
            rebuild_hole_slot: None,
            overcharge_slot: None,
            land_mine_slot: None,
            cave_slot: None,
            slaved_slot: None,
            smc_helper_slot: None,
            status_damage_helper_slot: None,
            subdual_damage_helper_slot: None,
            repulsor_helper_slot: None,
            defection_helper_slot: None,
            weapon_status_helper_slot: None,
            firing_tracker_slot: None,
            temp_weapon_bonus_helper_slot: None,
            command_set_override: String::new(),
            weapon_set_flags: WeaponSetFlags::new(),
            cur_locomotor_set: LocomotorSetType::Normal,
            partition_last_look: SightingInfo::default(),
            partition_reveal_all_last_look: SightingInfo::default(),
            partition_last_shroud: SightingInfo::default(),
            vision_spied_by: [0; MAX_PLAYER_COUNT],
            vision_spied_mask: 0,
            vision_range: 0.0,
            shroud_clearing_range: 0.0,
            shroud_range: 0.0,
            passengers_allowed_to_fire: FALSE,
            sub_objects_shown: BTreeSet::new(),
            sub_objects_hidden: BTreeSet::new(),
            ai_goal_object: None,
            ai_dead: FALSE,
            ai_enter_target: None,
            physics: None,
            railroad: None,
            ai_attitude: AttitudeType::Normal,
            ai_free_to_exit: TRUE,
            ai_current_victim: None,
            ai_current_victim_pos: None,
            ai_has_locomotor: FALSE,
            loco_max_lift: 1e10,
            loco_max_turn_rate: 1e10,
            loco_max_braking: 1e10,
            loco_ultra_accurate: FALSE,
            loco_close_enough_dist: 1.0,
            loco_close_enough_dist_3d: FALSE,
            ai_locomotor_set: None,
            ai_locomotor: None,
            ai_state_machine_ready: FALSE,
            health_box_offset: Coord3D::default(),
            construction_percent: CONSTRUCTION_COMPLETE,
            body_last_damage_type: None,
        }
    }

    #[inline]
    pub fn is_destroyed(&self) -> bool {
        self.status.test(ObjectStatusType::Destroyed.as_i32()) != FALSE
    }

    #[inline]
    pub fn is_effectively_dead(&self) -> Bool {
        if (self.private_status & PRIVATE_STATUS_EFFECTIVELY_DEAD) != 0 {
            TRUE
        } else {
            FALSE
        }
    }

    #[inline]
    pub fn set_effectively_dead(&mut self, dead: Bool) {
        if dead != FALSE {
            self.private_status |= PRIVATE_STATUS_EFFECTIVELY_DEAD;
        } else {
            self.private_status &= !PRIVATE_STATUS_EFFECTIVELY_DEAD;
        }
    }

    #[inline]
    pub fn is_undetected_defector(&self) -> Bool {
        if (self.private_status & PRIVATE_STATUS_UNDETECTED_DEFECTOR) != 0 {
            TRUE
        } else {
            FALSE
        }
    }

    /// Serializes the vision, shroud, and sighting fields of `Object::xfer`
    /// (`Object.cpp:4228-4257`) in exact wire order.
    pub fn xfer_vision_and_shroud(&mut self, xfer: &mut dyn Xfer) -> Result<(), XferError> {
        xfer.xfer_snapshot(&mut self.partition_last_look)?;
        xfer.xfer_snapshot(&mut self.partition_reveal_all_last_look)?;
        xfer.xfer_snapshot(&mut self.partition_last_shroud)?;

        let mut spied_bytes = [0u8; 4 * MAX_PLAYER_COUNT];
        for (val, chunk) in self
            .vision_spied_by
            .iter()
            .zip(spied_bytes.chunks_exact_mut(4))
        {
            chunk.copy_from_slice(&val.to_le_bytes());
        }
        xfer.xfer_user(&mut spied_bytes)?;
        for (val, chunk) in self
            .vision_spied_by
            .iter_mut()
            .zip(spied_bytes.chunks_exact(4))
        {
            *val = Int::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }

        let mut mask_bytes = self.vision_spied_mask.to_le_bytes();
        xfer.xfer_user(&mut mask_bytes)?;
        self.vision_spied_mask = PlayerMaskType::from_le_bytes(mask_bytes);

        xfer.xfer_real(&mut self.vision_range)?;
        xfer.xfer_real(&mut self.shroud_clearing_range)?;
        xfer.xfer_real(&mut self.shroud_range)
    }

    #[inline]
    pub fn set_undetected_defector(&mut self, status: Bool) {
        if status != FALSE {
            self.private_status |= PRIVATE_STATUS_UNDETECTED_DEFECTOR;
        } else {
            self.private_status &= !PRIVATE_STATUS_UNDETECTED_DEFECTOR;
        }
    }

    #[inline]
    pub fn is_disabled(&self) -> Bool {
        if self.disabled_mask.any() != FALSE {
            TRUE
        } else {
            FALSE
        }
    }

    #[inline]
    pub fn is_disabled_by_type(&self, dt: DisabledType) -> Bool {
        self.disabled_mask.test(dt.as_i32())
    }

    #[inline]
    pub fn set_model_condition_state(&mut self, flag: ModelConditionFlagType) {
        if flag != ModelConditionFlagType::Invalid {
            self.model_condition.set(flag.as_i32(), 1);
        }
    }

    #[inline]
    pub fn clear_model_condition_state(&mut self, flag: ModelConditionFlagType) {
        if flag != ModelConditionFlagType::Invalid {
            self.model_condition.set(flag.as_i32(), 0);
        }
    }

    #[inline]
    pub fn clear_and_set_model_condition_flags(
        &mut self,
        clear: &ModelConditionFlags,
        set: &ModelConditionFlags,
    ) {
        self.model_condition.clear_and_set(clear, set);
    }

    #[inline]
    pub fn clear_special_model_condition_states(&mut self) {
        self.model_condition
            .set(ModelConditionFlagType::SpecialCheering.as_i32(), 0);
        self.special_model_condition_until = 0;
    }

    #[inline]
    pub fn set_weapon_bonus_condition(&mut self, cond: WeaponBonusConditionType) {
        let idx = cond.as_i32();
        if (0..32).contains(&idx) {
            self.weapon_bonus_condition |= 1u32 << idx;
        }
    }

    #[inline]
    pub fn clear_weapon_bonus_condition(&mut self, cond: WeaponBonusConditionType) {
        let idx = cond.as_i32();
        if (0..32).contains(&idx) {
            self.weapon_bonus_condition &= !(1u32 << idx);
        }
    }

    /// Updates [`Self::model_condition`] for active weapon firing/reloading/preattack status
    /// (`Object::adjustModelConditionForWeaponStatus`, `Object.cpp:4883-4962`).
    pub fn adjust_model_condition_for_weapon_status(&mut self, now: UnsignedInt) {
        let is_attacking = self.status.test(ObjectStatusType::IsAttacking.as_i32()) != FALSE;
        let is_aiming = self
            .status
            .test(ObjectStatusType::IsAimingWeapon.as_i32())
            != FALSE;
        let is_firing = self
            .status
            .test(ObjectStatusType::IsFiringWeapon.as_i32())
            != FALSE;
        let cur_slot = self.weapon_set.get_cur_weapon_slot();

        for i in 0..WEAPONSLOT_COUNT {
            let slot = WeaponSlotType::from_i32(i as Int).unwrap_or(WeaponSlotType::Primary);
            let Some(w) = self.weapon_set.get_weapon_in_weapon_slot_mut(slot) else {
                self.last_weapon_condition[i] = WeaponSetConditionType::None;
                continue;
            };
            // The drawable's clip display asks every weapon its remaining ammo,
            // so each one's status is brought up to date and stored.
            let current_status = w.get_status(now);

            let condition_to_set = if slot != cur_slot {
                WeaponSetConditionType::None
            } else if w.last_fire_frame == now {
                WeaponSetConditionType::Firing
            } else if !is_attacking {
                WeaponSetConditionType::None
            } else {
                let status = current_status;
                let base = match status {
                    crate::rules::combat_types::WeaponStatus::ReadyToFire
                    | crate::rules::combat_types::WeaponStatus::OutOfAmmo
                    | crate::rules::combat_types::WeaponStatus::Count => {
                        WeaponSetConditionType::None
                    }
                    crate::rules::combat_types::WeaponStatus::BetweenFiringShots => {
                        WeaponSetConditionType::Between
                    }
                    crate::rules::combat_types::WeaponStatus::ReloadingClip => {
                        WeaponSetConditionType::Reloading
                    }
                    crate::rules::combat_types::WeaponStatus::PreAttack => {
                        WeaponSetConditionType::Preattack
                    }
                };
                if matches!(status, crate::rules::combat_types::WeaponStatus::ReadyToFire)
                    && base == WeaponSetConditionType::None
                    && (is_aiming || is_firing)
                {
                    WeaponSetConditionType::Between
                } else {
                    base
                }
            };

            if condition_to_set != WeaponSetConditionType::Invalid
                && condition_to_set != self.last_weapon_condition[i]
            {
                self.last_weapon_condition[i] = condition_to_set;
                let clr = all_weapon_fire_flags(slot);
                let set = WeaponSet::get_model_condition_for_weapon_slot(slot, condition_to_set);
                self.model_condition.clear_and_set(&clr, &set);
            }
        }
    }
}

/// Read-only simulation view passed to `Snapshot::xfer` and const module queries.
pub trait SimView {
    /// `GameLogic::getDrawIconUI`.
    fn draw_icon_ui(&self) -> Bool;
    /// `isTrueHordeMember` of the object's `HordeUpdateInterface`, if it has one.
    fn horde_member_state(&self, owner: ObjectSlot) -> Option<Bool>;
    /// `AIUpdateInterface::isIdle`; `TRUE` without an AI.
    fn ai_is_idle(&self, owner: ObjectSlot) -> Bool;
    /// `AIUpdateInterface::isBusy`; `FALSE` without an AI.
    fn ai_is_busy(&self, owner: ObjectSlot) -> Bool;
    /// `getCurLocomotor()->getPreferredHeight()`.
    fn ai_cur_locomotor_preferred_height(&self, owner: ObjectSlot) -> Option<Real>;
    /// `TerrainLogic::getExtent`.
    fn terrain_extent(&self) -> Region3D;
    /// `Object::isAbleToAttack`.
    fn object_is_able_to_attack(&self, owner: ObjectSlot) -> Bool;
    /// `Drawable::findClientUpdateModule` on the object's drawable.
    fn object_has_client_update(&self, owner: ObjectSlot, name: &str) -> Bool;
    /// `ContainModuleInterface::getApparentControllingPlayer`, as a player index.
    fn contain_apparent_controlling_player(&self, container: ObjectSlot, observer: Int) -> Option<Int>;
    /// `AIUpdateInterface::isMoving`.
    fn ai_is_moving(&self, owner: ObjectSlot) -> Bool;
    /// `SpawnBehaviorInterface::maySpawnSelfTaskAI` of the owner's spawn behavior;
    /// `None` without one.
    fn spawn_may_self_task_ai(&self, owner: ObjectSlot, max_self_taskers_ratio: Real) -> Option<Bool>;
    /// `AIUpdateInterface::getAIStateType`; `-1` without an AI.
    fn ai_current_state_id(&self, owner: ObjectSlot) -> Int;
    /// The owner's `getAttackInfo()->getPriority(victim)`; `None` without attack info.
    fn ai_attack_priority(&self, owner: ObjectSlot, victim: ObjectSlot) -> Option<Int>;
    /// The answers of the owner's `JetAIUpdate`.
    fn object_jet_ai(&self, owner: ObjectSlot) -> Option<JetAiState>;
    /// `AIUpdateInterface::getWhichTurretForCurWeapon`; invalid without an AI.
    fn ai_turret_for_cur_weapon(&self, owner: ObjectSlot) -> WhichTurretType;
    fn ai_turret_in_natural_position(&self, owner: ObjectSlot, turret: WhichTurretType) -> Bool;
    /// The battle plan members of the player with this index.
    fn player_battle_plans(&self, player: Int) -> Option<&PlayerBattlePlans>;
    /// `Object::findSpecialAbilityUpdate`. Reads module data, so it also finds a running module.
    fn find_special_ability_update(&self, owner: ObjectSlot, power_type: SpecialPowerType) -> Option<ModuleSlot>;
    /// `SpecialPowerUpdateInterface::isActive`.
    fn special_ability_is_active(&self, module: ModuleSlot) -> Bool;
    /// `Object::hasCountermeasures`: a countermeasures module whose upgrade is active.
    fn has_countermeasures(&self, object: ObjectSlot) -> Bool;
    /// `(getSpecialObjectCount, getSpecialObjectMax, findSpecialObjectWithProducerID)`.
    fn special_ability_charges(&self, module: ModuleSlot, producer: ObjectId) -> Option<(UnsignedInt, UnsignedInt, bool)>;
    /// A test's answer in place of an `ActionManager::can...` call; `None` in a game.
    fn scripted_action_answer(&self, actor: ObjectSlot, target: ObjectSlot, query: ActionQuery) -> Option<Bool>;
    /// The terrain half of `PartitionFilterLineOfSight`; the whole filter is
    /// `ai_update::line_of_sight_filter`.
    fn is_clear_line_of_sight(&self, owner: ObjectSlot, other: ObjectSlot) -> Bool;
    /// Whether `iterateObjectsInRange(owner, radius, FROM_BOUNDINGSPHERE_2D)` yields `target`.
    fn is_in_range_bounding_2d(&self, owner: ObjectSlot, target: ObjectSlot, radius: Real) -> Bool;
    /// `iterateObjectsInRange(center, radius, FROM_CENTER_2D, ITER_SORTED_NEAR_TO_FAR)`.
    fn find_objects_near_to_far(&self, center: &Coord3D, radius: Real) -> Vec<ObjectSlot>;
    /// `ThePartitionManager->getClosestObject(owner, radius, rule, filters)`; `filter`
    /// is the filter chain, `true` keeping an object.
    fn closest_object_from(&self, owner: ObjectSlot, radius: Real, rule: DistanceCalculationType, filter: &mut dyn FnMut(ObjectSlot) -> bool) -> Option<ObjectSlot>;
    /// `iterateObjectsInRange(owner, radius, rule, filters, ITER_SORTED_NEAR_TO_FAR)`.
    fn objects_from_near_to_far(&self, owner: ObjectSlot, radius: Real, rule: DistanceCalculationType, filter: &mut dyn FnMut(ObjectSlot) -> bool) -> Vec<ObjectSlot>;
    /// `iterateObjectsInRange(pos, radius, rule, filters, ITER_SORTED_NEAR_TO_FAR)`.
    fn objects_near_to_far_at(&self, pos: &Coord3D, radius: Real, rule: DistanceCalculationType, filter: &mut dyn FnMut(ObjectSlot) -> bool) -> Vec<ObjectSlot>;
    /// `getClosestObject(pos, radius, rule, filters)`.
    fn closest_object_to_position(&self, pos: &Coord3D, radius: Real, rule: DistanceCalculationType, filter: &mut dyn FnMut(ObjectSlot) -> bool) -> Option<ObjectSlot>;
    /// `getSpawnBehaviorInterface()->getCanAnySlavesUseWeaponAgainstTarget`; `None`
    /// without a spawn behaviour.
    fn spawn_slaves_use_weapon_against_target(&self, owner: ObjectSlot, attack_type: UnsignedInt, victim: Option<ObjectSlot>, pos: &Coord3D, cmd_source: CommandSourceType) -> Option<CanAttackResult>;
    /// `Pathfinder::isAttackViewBlockedByObstacle`; never without a pathfind map.
    fn attack_view_blocked(&self, owner: ObjectSlot, from: &Coord3D, victim: Option<ObjectSlot>, to: &Coord3D) -> bool;
    /// `Pathfinder::adjustTargetDestination` for an aircraft that adjusts its
    /// destination: moves `dest` to a free cell for which `in_range` holds.
    fn adjust_aircraft_target(&self, source: ObjectSlot, in_range: &mut dyn FnMut(&Coord3D) -> Bool, dest: &mut Coord3D);
    /// `getClosestObject(center, FROM_CENTER_2D)` among the objects of `kind` that the player
    /// controlling `team_id` owns.
    fn find_closest_team_object_of_kind(&self, center: &Coord3D, radius: Real, kind: KindOfType, team_id: TeamId) -> Option<ObjectSlot>;
    /// Whether the owner's template lists a behavior or client update module called `name`.
    fn object_has_template_module(&self, owner: ObjectSlot, name: &str) -> Bool;
    /// `getDieFrame` of the owner's `LifetimeUpdate`, if it has one.
    fn lifetime_die_frame(&self, owner: ObjectSlot) -> Option<UnsignedInt>;
    /// `CommandSet::getCommandButton`, including the script overrides.
    fn command_set_button(&self, set_name: &str, index: usize) -> Option<CommandButtonId>;
    /// `Object::getCommandSetString`.
    fn object_command_set_string(&self, owner: ObjectSlot) -> String;
    fn frame(&self) -> UnsignedInt;
    /// `GameLogic::getFrameObjectsChangedTriggerAreas`, which an area guard asks.
    fn frame_objects_changed_trigger_areas(&self) -> UnsignedInt;
    fn rules(&self) -> &RulesRegistry;
    fn module_data(&self, id: ModuleDataId) -> Option<&dyn ModuleData>;
    fn find_object(&self, id: ObjectId) -> Option<ObjectSlot>;
    fn object(&self, slot: ObjectSlot) -> Option<&ObjectRecord>;
    fn module_sidecar(&self, slot: ModuleSlot) -> ModuleSidecar;
    fn terrain(&self) -> &dyn ThingTerrainAccess;

    fn get_wake_frame(&self, slot: ModuleSlot) -> UpdateSleepTime;
    fn module_schedule(&self, slot: ModuleSlot) -> Option<crate::scheduler::UpdateModuleScheduleState>;
    fn get_subdual_damage_heal_rate(&self, owner: ObjectSlot) -> UnsignedInt;
    fn get_subdual_damage_heal_amount(&self, owner: ObjectSlot) -> Real;
    fn has_any_subdual_damage(&self, owner: ObjectSlot) -> Bool;
    fn player_relationship(&self, a: ObjectSlot, b: ObjectSlot) -> Relationship;
    fn player_has_science(&self, team_id: TeamId, science: ScienceType) -> Bool;
    fn player_is_preorder(&self, team_id: TeamId) -> Bool;
    fn player_has_upgrade(&self, team_id: TeamId, mask: &UpgradeMaskType) -> Bool;
    /// `getControllingPlayer()->getCompletedUpgradeMask()`.
    fn player_completed_upgrades(&self, team_id: TeamId) -> UpgradeMaskType;
    /// The condition flags `Weapon::computeBonus` reads: the object's own, plus its
    /// container's when that container passes weapon bonuses to passengers.
    fn weapon_bonus_condition_flags(&self, owner: ObjectSlot) -> UnsignedInt;
    /// `Object::isReloadTimeShared`.
    fn is_reload_time_shared(&self, owner: ObjectSlot) -> Bool;
    /// `Drawable::getBarrelCount`.
    fn weapon_barrel_count(&self, owner: ObjectSlot, wslot: WeaponSlotType) -> Int;
    /// `Object::getLastShotFiredFrame`.
    fn last_shot_fired_frame(&self, owner: ObjectSlot) -> UnsignedInt;
    fn adjust_damage_by_armor(
        &self,
        target: ObjectSlot,
        armor_set_flags: &ArmorSetFlags,
        damage_type: DamageType,
        amount: Real,
    ) -> Real;
    fn ai_enable_repulsors(&self) -> Bool;
    fn has_module_by_name_key(&self, owner: ObjectSlot, mod_name_key: NameKeyType) -> bool;

    /// `wouldIgnite` of the owner's `FlammableUpdate`; `FALSE` without one.
    fn object_would_ignite(&self, owner: ObjectSlot) -> Bool;

    /// `getClosestObject(owner, range, FROM_CENTER_3D)` over the objects that would ignite.
    fn closest_would_ignite_object(&self, owner: ObjectSlot, range: Real) -> Option<ObjectSlot>;

    fn player_money(&self, team_id: TeamId) -> UnsignedInt;
    fn player_is_human(&self, team_id: TeamId) -> Bool;
    /// `Player::getAiBaseCenter`.
    fn player_ai_base_center(&self, team_id: TeamId) -> Option<Coord3D>;
    fn is_neutral_controlled(&self, owner: ObjectSlot) -> Bool;
    fn object_is_kind_of(&self, owner: ObjectSlot, kindof: KindOfType) -> Bool;
    fn object_is_kind_of_multi(
        &self,
        owner: ObjectSlot,
        must_be_set: &KindOfMaskType,
        must_be_clear: &KindOfMaskType,
    ) -> Bool;
    fn object_veterancy_level(&self, owner: ObjectSlot) -> VeterancyLevel;
    fn object_health_ratio(&self, owner: ObjectSlot) -> Real;
    fn object_max_health(&self, owner: ObjectSlot) -> Real;
    /// `BodyModuleInterface::getPreviousHealth`.
    fn object_previous_health(&self, owner: ObjectSlot) -> Real;
    /// `BodyModuleInterface::getCurrentSubdualDamageAmount`.
    fn object_current_subdual_damage(&self, owner: ObjectSlot) -> Real;
    /// `BodyModuleInterface::getHealth`.
    fn object_health(&self, owner: ObjectSlot) -> Real;
    /// `BodyModuleInterface::getDamageState`.
    fn object_body_damage_state(&self, owner: ObjectSlot) -> BodyDamageType;
    /// `DockUpdateInterface::isDockOpen`; `TRUE` for an object without a dock.
    fn dock_is_open(&self, owner: ObjectSlot) -> Bool;
    /// `StealthUpdate::isTemporaryGrant` of the owner.
    fn stealth_is_temporary_grant(&self, owner: ObjectSlot) -> Bool;
    /// `Player::isPlayableSide` of the player controlling `team_id`.
    fn player_is_playable_side(&self, team_id: TeamId) -> Bool;
    fn object_has_upgrade(&self, owner: ObjectSlot, mask: &UpgradeMaskType) -> Bool;
    fn object_can_crush(&self, crusher: ObjectSlot, victim: ObjectSlot) -> Bool;
    fn object_is_above_terrain(&self, owner: ObjectSlot) -> Bool;
    fn object_has_ai(&self, owner: ObjectSlot) -> Bool;
    fn object_ai_goal_object(&self, owner: ObjectSlot) -> Option<ObjectSlot>;
    /// `PartitionManager::iterateObjectsInRange(pos, radius, FROM_CENTER_2D)` with
    /// `ITER_FASTEST` and no filters; the caller applies its own. Only objects filed
    /// by the last [`SimContext::update_partition`] and strictly closer than `radius`.
    fn find_objects_in_range(&self, center: &Coord3D, radius: Real) -> Vec<ObjectSlot>;
    /// `Object::estimateDamage`: what the body says the damage would do.
    fn estimate_object_damage(&self, owner: ObjectSlot, damage: &DamageInfo) -> Real;
    /// `SpawnBehaviorInterface::getSlaveCount`; `None` without the module.
    fn spawn_slave_count(&self, owner: ObjectSlot) -> Option<Int>;
    /// `Object::getNumConsecutiveShotsFiredAtTarget`.
    fn consecutive_shots_at_target(&self, owner: ObjectSlot, victim: Option<ObjectSlot>) -> Int;
    /// `PartitionManager::iteratePotentialCollisions`: the objects `geom` at `pos` would
    /// collide with.
    fn find_potential_collisions(
        &self,
        pos: &Coord3D,
        geom: &GeometryInfo,
        angle: Real,
        use_2d: Bool,
    ) -> Vec<ObjectSlot>;
    /// `isClearingMines` of the owner's AI module. `FALSE` without one.
    fn ai_is_clearing_mines(&self, owner: ObjectSlot) -> Bool;
    /// The same search from an object, which is never part of the result.
    fn find_objects_in_range_of(&self, owner: ObjectSlot, radius: Real) -> Vec<ObjectSlot>;
    /// The object form of the search under `FROM_BOUNDINGSPHERE_3D`.
    fn find_objects_in_range_bounding_sphere_3d(
        &self,
        owner: ObjectSlot,
        radius: Real,
    ) -> Vec<ObjectSlot>;
    /// The position form of the search under `FROM_BOUNDINGSPHERE_2D`.
    fn find_objects_in_range_bounding_sphere_2d_at(
        &self,
        pos: &Coord3D,
        radius: Real,
    ) -> Vec<ObjectSlot>;
    /// The position form of the search under `FROM_BOUNDINGSPHERE_3D`.
    fn find_objects_in_range_bounding_sphere_3d_at(
        &self,
        pos: &Coord3D,
        radius: Real,
    ) -> Vec<ObjectSlot>;
    fn find_special_power_module(
        &self,
        owner: ObjectSlot,
        template_id: UnsignedInt,
    ) -> Option<ModuleSlot>;
    fn special_power_uses_delay(&self) -> Bool;
    fn player_energy_production(&self, team_id: TeamId) -> Int;
    fn player_radar_counts(&self, team_id: TeamId) -> (Int, Int);
    fn production_cost_change(&self, team_id: TeamId, kindof: &KindOfMaskType) -> Real;
    fn world_object_slots(&self) -> Vec<ObjectSlot>;
    fn object_is_significantly_above_terrain(&self, owner: ObjectSlot) -> Bool;
    /// What `isAttackViewBlockedByObstacle` reads from an attacker or a victim.
    fn view_party(&self, owner: ObjectSlot) -> Option<crate::pathfinder::ViewParty>;
    fn player_is_active(&self, team_id: TeamId) -> Bool;
    fn player_bounty_percent(&self, team_id: TeamId) -> Real;
    fn object_is_trainable(&self, owner: ObjectSlot) -> Bool;
    fn object_crusher_level(&self, owner: ObjectSlot) -> Int;
    fn object_crushable_level(&self, owner: ObjectSlot) -> Int;

    fn contain_count(&self, owner: ObjectSlot) -> UnsignedInt;
    fn contain_max(&self, owner: ObjectSlot) -> Int;
    fn is_valid_container_for(
        &self,
        container: ObjectSlot,
        obj: ObjectSlot,
        check_capacity: Bool,
    ) -> Bool;
    /// `Player::getTunnelSystem` of the player at `player_index`.
    fn tunnel_tracker(&self, player_index: Int) -> Option<&TunnelTrackerState>;
    /// `GlobalData::m_maxTunnelCapacity`.
    fn max_tunnel_capacity(&self) -> Int;
    /// `getLastDamageInfo()->in.m_sourceID` and `getLastDamageTimestamp` of the body.
    fn object_last_damage(&self, owner: ObjectSlot) -> Option<(ObjectId, UnsignedInt)>;
    /// `out.m_noEffect` of the body's last damage.
    fn object_last_damage_had_no_effect(&self, owner: ObjectSlot) -> Bool;
    /// `Team::m_commonAttackTarget` of the team of `owner`, whatever its
    /// prototype says; the tunnel network guard writes it for any team.
    fn team_stored_target(&self, owner: ObjectSlot) -> Option<ObjectId>;
    fn cave_tracker(&self, cave_index: Int) -> Option<&TunnelTrackerState>;
    fn cave_can_switch_index(&self, old_index: Int, new_index: Int) -> Bool;
    fn bridge_is_passable(&self, bridge_id: ObjectId) -> Bool;
    /// `TerrainLogic::getBridgeAttackPoints`; `None` without a record of the bridge.
    fn bridge_attack_points_of(&self, bridge_id: ObjectId) -> Option<[Coord3D; 2]>;
    fn neutral_team_id(&self) -> TeamId;
    fn player_index(&self, team_id: TeamId) -> Int;
    fn player_mask(&self, team_id: TeamId) -> UnsignedShort;
    /// `Team::m_commonAttackTarget` of the team of `owner`; `None` unless its
    /// prototype has `m_attackCommonTarget`.
    fn team_common_target(&self, owner: ObjectSlot) -> Option<ObjectId>;
    /// Whether `Team::setTeamTargetObject` keeps a target for the team of `owner`:
    /// only a computer player that is not easy does.
    fn team_keeps_common_target(&self, owner: ObjectSlot) -> Bool;
    /// The attack priority set of the name; `None` for the empty name or one no
    /// script has set.
    fn attack_priority_set(&self, name: &str) -> Option<&crate::ai::ai::AttackPriorityInfo>;
    /// `Player::getUnitsShouldHunt` of the controlling player.
    fn player_units_should_hunt(&self, owner: ObjectSlot) -> Bool;
    /// `Player::getPlayerDifficulty` of the controlling player: 0 easy, 1
    /// normal, 2 hard.
    fn player_difficulty_of(&self, owner: ObjectSlot) -> Int;
    /// `owner->getShroudedStatus(player_index) == OBJECTSHROUD_CLEAR`.
    fn object_is_clear_of_shroud(&self, owner: ObjectSlot, player_index: Int) -> Bool;
    /// `PartitionManager::getDistanceSquared` from `owner` to `other`, or to `pos`.
    fn partition_distance_squared(
        &self,
        owner: ObjectSlot,
        other: Option<ObjectSlot>,
        pos: &Coord3D,
        rule: DistanceCalculationType,
    ) -> Real;
    /// `iterateObjectsInRange(pos, radius, FROM_BOUNDINGSPHERE_3D)` with squared distances.
    fn damage_candidates(&self, pos: &Coord3D, radius: Real) -> Vec<(ObjectSlot, Real)>;
    /// `ProjectileUpdateInterface::projectileGetLauncherID`, if it has that interface.
    fn projectile_launcher_id(&self, projectile: ObjectSlot) -> Option<ObjectId>;
    fn ai_is_in_dead_state(&self, owner: ObjectSlot) -> Bool;
    fn object_ai_enter_target(&self, owner: ObjectSlot) -> Option<ObjectSlot>;
    fn object_height_above_terrain(&self, owner: ObjectSlot) -> Real;
    fn slow_death_scale(&self) -> Real;
    fn hulk_max_lifetime_override(&self) -> Int;
    fn physics_last_collidee(&self, owner: ObjectSlot) -> ObjectId;
    /// `Object::getDrawable() != nullptr`: drawables are bound after `onObjectCreated`.
    fn object_has_drawable(&self, owner: ObjectSlot) -> Bool;
    fn local_player_index(&self) -> Int;
    /// `Player::getDefaultTeam()` of the player controlling `team_id`.
    fn player_default_team(&self, team_id: TeamId) -> TeamId;
    /// `BuildAssistant::canMakeUnit`.
    fn production_can_make_unit(&self, builder: ObjectSlot, tmpl: ThingTemplateId, own: Option<&dyn ProductionFacet>) -> CanMakeType;
    /// `ThingTemplate::calcCostToBuild`.
    fn unit_cost_to_build(&self, team_id: TeamId, tmpl: ThingTemplateId) -> Int;
    /// `ThingTemplate::calcTimeToBuild`.
    fn unit_time_to_build(&self, team_id: TeamId, tmpl: ThingTemplateId) -> Int;
    /// `Player::allowedToBuild`.
    fn player_allowed_to_build(&self, team_id: TeamId, tmpl: ThingTemplateId) -> Bool;
    /// `Object::canProduceUpgrade`.
    fn can_produce_upgrade(&self, owner: ObjectSlot, upgrade: NameKeyType) -> Bool;
    /// `Object::affectedByUpgrade`.
    fn affected_by_upgrade(&self, owner: ObjectSlot, upgrade: NameKeyType) -> Bool;
    /// `Player::hasUpgradeInProduction`.
    fn player_has_upgrade_in_production(&self, team_id: TeamId, mask: &UpgradeMaskType) -> Bool;
    /// Whether a parking place wants a door at queue time, and whether it is full.
    fn parking_door_requirement(&self, owner: ObjectSlot, tmpl: ThingTemplateId) -> (Bool, Bool);
    /// Whether `Object::getObjectExitInterface` finds one.
    fn object_has_exit_interface(&self, owner: ObjectSlot) -> Bool;
    fn player_is_skirmish_ai(&self, team_id: TeamId) -> Bool;
    /// `Player::getRelationship` from the controller of `team_id` toward the default
    /// team of `player_index`.
    fn team_relationship_to_player(&self, team_id: TeamId, player_index: Int) -> Relationship;
    /// `Team::getRelationship`.
    fn team_relationship(&self, this: TeamId, that: TeamId) -> Relationship;
    /// `Team::getRelationship` toward the default team of `player_index`, which
    /// the team's overrides take part in.
    fn team_to_player_relationship(&self, this: TeamId, player_index: Int) -> Relationship;
    /// `Player::getRelationship(const Team*)` of the player `from_player` toward
    /// that very team, whose player need not have it as the default team.
    fn player_to_team_relationship(&self, from_player: Int, that: TeamId) -> Relationship;
    fn contain_is_special_zero_slot(&self, owner: ObjectSlot) -> Bool;
    /// `ContainModuleInterface::isBustable`.
    fn contain_is_bustable(&self, owner: ObjectSlot) -> Bool;
    /// `ContainModuleInterface::isEnclosingContainerFor`.
    fn contain_is_enclosing_container_for(&self, owner: ObjectSlot, rider: ObjectSlot) -> Bool;
    /// `BridgeBehaviorInterface::getTowerID`; `None` if the object has no such interface.
    fn bridge_tower_id(&self, owner: ObjectSlot, tower_type: BridgeTowerType) -> Option<ObjectId>;
    /// `TheTerrainLogic->findBridgeAt`.
    fn find_bridge_at(&self, pos: &Coord3D) -> Option<crate::terrain::Bridge>;
    /// `BridgeScaffoldBehaviorInterface::getCurrentMotion`; `None` without one.
    fn bridge_scaffold_motion(&self, owner: ObjectSlot) -> Option<ScaffoldTargetMotion>;
    fn contain_is_special_overlord_style(&self, owner: ObjectSlot) -> Bool;
    fn contain_items(&self, owner: ObjectSlot) -> Vec<ObjectId>;
    /// The contain module itself, `None` without one or while it runs.
    fn contain_module(&self, owner: ObjectSlot) -> Option<(&dyn BehaviorModule, ModuleContext)>;
    fn contain_is_passenger_allowed_to_fire(&self, owner: ObjectSlot, id: ObjectId) -> Bool;
    /// `getObjectExitInterface()->getRallyPoint()`.
    fn exit_rally_point(&self, owner: ObjectSlot) -> Option<Coord3D>;
    fn exit_use_spawn_rally_point(&self, owner: ObjectSlot) -> Bool;
    fn has_physics(&self, owner: ObjectSlot) -> Bool;
    fn physics_velocity(&self, owner: ObjectSlot) -> Coord3D;
    fn physics_mass(&self, owner: ObjectSlot) -> Real;
    fn physics_center_of_mass_offset(&self, owner: ObjectSlot) -> Real;
    /// `BodyModuleInterface::getFrontCrushed` and `getBackCrushed`.
    fn object_crushed_ends(&self, owner: ObjectSlot) -> (Bool, Bool);
    /// `OpenContain::m_containList`, which tunnels and caves leave empty.
    fn contain_items_for_mass(&self, owner: ObjectSlot) -> Vec<ObjectId>;
    /// `AIUpdateInterface::getIgnoredObstacleID`; invalid without an AI.
    fn ai_ignored_obstacle_id(&self, owner: ObjectSlot) -> ObjectId;
    /// `Object::getCarrierDeckHeight`.
    fn carrier_deck_height(&self, owner: ObjectSlot) -> Real;
    fn has_ai(&self, owner: ObjectSlot) -> Bool;
    fn ai_free_to_exit(&self, owner: ObjectSlot) -> Bool;
    fn ai_current_victim(&self, owner: ObjectSlot) -> Option<ObjectSlot>;
    fn ai_current_victim_pos(&self, owner: ObjectSlot) -> Option<Coord3D>;
    fn ai_has_cur_locomotor(&self, owner: ObjectSlot) -> Bool;
    fn valid_movement_terrain(&self, layer: PathfindLayerEnum, rider: ObjectSlot, pos: &Coord3D) -> Bool;
    /// `TheAI->pathfinder()`; `None` until `new_pathfind_map` has run.
    fn pathfinder(&self) -> Option<&crate::pathfinder::Pathfinder>;
    fn pathfind_cell_type(
        &self,
        layer: PathfindLayerEnum,
        cell_x: Int,
        cell_y: Int,
    ) -> PathfindCellType;
    fn get_layer_for_destination(&self, pos: &Coord3D) -> PathfindLayerEnum;
    fn get_layer_height(&self, x: Real, y: Real, layer: PathfindLayerEnum) -> Real;
    /// Value reads of one object field, which an engine adapter can answer
    /// (`object()` returns a Rust record). `None` when there is no such object.
    fn object_transform(&self, owner: ObjectSlot) -> Option<Matrix3D>;
    fn object_orientation(&self, owner: ObjectSlot) -> Option<Real>;
    fn object_layer(&self, owner: ObjectSlot) -> Option<PathfindLayerEnum>;
    /// `Pathfinder::snapPosition`: moves `pos` onto the owner's footprint grid.
    fn pathfinder_snap_position(&self, owner: ObjectSlot, pos: &mut Coord3D);
    /// `AIUpdateInterface::isDoingGroundMovement`.
    fn ai_is_doing_ground_movement(&self, owner: ObjectSlot) -> Bool;
    /// The context of the owner's AI, if it is a resident module.
    fn ai_context(&self, owner: ObjectSlot) -> Option<ModuleContext>;
    /// What the pathfinder reads from a unit.
    fn ai_path_view(&self, owner: ObjectSlot) -> Option<crate::pathfinder::AdjustUnit>;
    /// The units the pathfinder looks up.
    fn path_units(&self) -> &dyn crate::pathfinder::PathUnits;
    /// The buildings aircraft go around.
    fn tall_buildings(&self) -> &dyn crate::pathfinder::TallBuildings;
    /// `Drawable::getPristineBonePositions` of the bone named `bone_prefix`.
    fn pristine_bone_transforms(&self, owner: ObjectSlot, bone_prefix: &str) -> Vec<Matrix3D>;
    /// `Drawable::getPristineBonePositions`: `bone_prefix` itself (`start_index` 0) or
    /// `prefix01`.. up to `max_bones`, in model space. An entry of
    /// `SimWorld::pristine_bones` answers in place of the models.
    fn pristine_bone_transforms_indexed(
        &self,
        owner: ObjectSlot,
        bone_prefix: &str,
        start_index: Int,
        max_bones: usize,
    ) -> Vec<Matrix3D>;
    /// `GarrisonContain::loadGarrisonPoints`' query: `FIREPOINT01`.. of the owner's
    /// art garrisoned, with `damage` as its only damage flag.
    fn garrison_fire_point_bones(
        &self,
        owner: ObjectSlot,
        damage: Option<crate::rules::model_state::ModelConditionFlagType>,
        max_bones: usize,
    ) -> Vec<Matrix3D>;
    /// `GarrisonContain::loadStationGarrisonPoints`' query: `STATION01`.. of the owner's art
    /// garrisoned and pristine.
    fn garrison_station_bones(&self, owner: ObjectSlot, max_bones: usize) -> Vec<Matrix3D>;
    /// `ContainModuleInterface::calcBestGarrisonPosition` of `container`.
    fn contain_best_garrison_position(
        &self,
        container: ObjectSlot,
        target: &Coord3D,
    ) -> Option<Coord3D>;
    fn get_highest_layer_for_destination(
        &self,
        pos: &Coord3D,
        only_healthy_bridges: Bool,
    ) -> PathfindLayerEnum;
    fn object_vision_range(&self, owner: ObjectSlot) -> Real;
    fn object_shroud_clearing_range(&self, owner: ObjectSlot) -> Real;
    fn object_shroud_range(&self, owner: ObjectSlot) -> Real;
    fn contain_is_garrisonable(&self, owner: ObjectSlot) -> Bool;
    /// `PartitionManager::estimateTerrainExtremesAlongLine`, the high extreme only. `None`
    /// when no cell of the line is on the map.
    fn estimate_highest_terrain_along_line(&self, start: &Coord3D, end: &Coord3D) -> Option<Real>;
    /// `PartitionManager::getClosestObject(pos, radius, FROM_CENTER_2D)` without filters.
    fn find_closest_object_to_position(&self, pos: &Coord3D, radius: Real) -> Option<ObjectSlot>;
    /// `isImmuneToClearBuildingAttacks` of the object's contain module.
    fn contain_is_immune_to_clear(&self, owner: ObjectSlot) -> Bool;
    /// `ParkingPlaceBehaviorInterface::hasReservedSpace` on any module of `airfield`.
    fn object_has_reserved_space(&self, airfield: ObjectSlot, id: ObjectId) -> Bool;
    /// `Player::getPlayerColor` of the team's player.
    fn player_color(&self, team_id: TeamId) -> Int;
    /// `PlayerTemplate::getSide` of the team's player.
    fn player_side(&self, team_id: TeamId) -> String;
    /// `getStealth()` and its accessors. `None` without a `StealthUpdate`, or while it runs.
    fn stealth_params(&self, owner: ObjectSlot) -> Option<StealthParams>;
    /// `*getBodyModule()->getLastDamageTimestamp()`.
    fn object_last_damage_timestamp(&self, owner: ObjectSlot) -> Option<UnsignedInt>;
    /// `getWeaponInWeaponSlot(slot)->getLastShotFrame()`.
    fn weapon_slot_last_shot_frame(&self, owner: ObjectSlot, slot: usize) -> Option<UnsignedInt>;
    fn object_has_contain(&self, owner: ObjectSlot) -> Bool;
    fn contain_stealth_units_contained(&self, owner: ObjectSlot) -> UnsignedInt;
    fn contain_is_rider_change(&self, owner: ObjectSlot) -> Bool;
    /// Whether `ThingFactory::findTemplate` knows the name.
    fn thing_template_exists(&self, name: &str) -> Bool;
    /// `SpawnBehaviorInterface::getClosestSlave`; `None` without a spawn behavior.
    fn spawn_closest_slave(&self, owner: ObjectSlot, pos: &Coord3D) -> Option<Option<ObjectSlot>>;
    /// `ContainModuleInterface::getClosestRider`; `None` without a contain.
    fn contain_closest_rider(&self, owner: ObjectSlot, pos: &Coord3D)
        -> Option<Option<ObjectSlot>>;
    /// `SlavedUpdateInterface::isSelfTasking`; `FALSE` without a slaved update.
    fn slaved_is_self_tasking(&self, owner: ObjectSlot) -> Bool;
    /// The last node of `AIUpdateInterface::getPath`; `None` without a path.
    fn ai_path_destination(&self, owner: ObjectSlot) -> Option<Coord3D>;
    /// `Object::getAbleToAttackSpecificObject`. An entry in
    /// `SimWorld::attack_abilities` answers instead.
    fn able_to_attack_specific_object(
        &self,
        owner: ObjectSlot,
        attack_type: UnsignedInt,
        target: ObjectSlot,
        cmd_source: CommandSourceType,
    ) -> CanAttackResult;
    /// `Object::getAbleToUseWeaponAgainstTarget`. An entry in
    /// `SimWorld::attack_abilities` answers instead.
    fn able_to_use_weapon_against_target(
        &self,
        owner: ObjectSlot,
        attack_type: UnsignedInt,
        victim: Option<ObjectSlot>,
        pos: &Coord3D,
        cmd_source: CommandSourceType,
    ) -> CanAttackResult;
    /// `AIUpdateInterface::getLastCommandSource`.
    fn ai_last_command_source(&self, owner: ObjectSlot) -> CommandSourceType;
    /// The AI seams, for [`crate::ai::seams::ai_seams`].
    fn shared_ai_seams(&self) -> SharedAiSeams;
    /// `getAI()->getCurLocomotor()`, from the AI module or the stand-in record.
    fn cur_locomotor(&self, owner: ObjectSlot) -> Option<&Locomotor>;
    /// The id of the object a module belongs to.
    fn module_owner_id(&self, module: ModuleSlot) -> Option<ObjectId>;
    /// The AI goal object id and goal position of the owner.
    fn ai_goal_of(&self, owner: ObjectSlot) -> (Option<ObjectId>, Coord3D);
    /// `CollideModuleInterface::wouldLikeToCollideWith` of any collide module of
    /// `crate_slot`.
    fn would_like_to_collide(&self, crate_slot: ObjectSlot, other: ObjectSlot) -> bool;
    /// The same for a collide module that `pick` also accepts.
    fn would_like_to_collide_as(
        &self,
        crate_slot: ObjectSlot,
        other: ObjectSlot,
        pick: fn(&dyn CollideFacet) -> Bool,
    ) -> bool;
    /// `owner->getShroudedStatus(player_index)`, as far as `ActionManager` tells
    /// the values apart.
    fn object_shroud_status(&self, owner: ObjectSlot, player_index: Int) -> ObjectShroud;
    /// `Object::findSpecialPowerModuleInterface`.
    fn find_special_power_module_of_type(
        &self,
        owner: ObjectSlot,
        power: SpecialPowerType,
    ) -> Option<ModuleSlot>;
    /// The members of a team, from the head of its list.
    fn team_members_of(&self, team: TeamId) -> Vec<ObjectSlot>;
    /// The controlling player's objects, in `Player::iterateObjects` order.
    fn controlling_player_objects(&self, team_id: TeamId) -> Vec<ObjectSlot>;
    /// The objects of every player who counts `team_id`'s player as an enemy, in player order.
    fn enemy_player_objects(&self, team_id: TeamId) -> Vec<ObjectSlot>;

    /// `Object::getConstructionPercent`.
    fn object_construction_percent(&self, owner: ObjectSlot) -> Real;
    /// `Object::isLogicallyVisible`, for the local player.
    fn object_is_logically_visible(&self, owner: ObjectSlot) -> Bool;
    /// The damage type of `BodyModuleInterface::getLastDamageInfo`. `None` is the
    /// null pointer of a body that keeps none.
    fn object_last_damage_type(&self, owner: ObjectSlot) -> Option<DamageType>;
    /// `ScriptEngine::adjustToppleDirection`.
    fn adjust_topple_direction(&self, owner: ObjectSlot, direction: &mut Coord3D);
}

/// Mutable simulation interface passed into all [`BehaviorModule`] facet callbacks.
pub trait SimApi: SimView {
    /// `Drawable::getProjectileLaunchOffset`; `None` without a drawable's models.
    fn projectile_launch_offset(
        &mut self,
        owner: ObjectSlot,
        wslot: WeaponSlotType,
        barrel: Int,
        turret: crate::combat::WhichTurretType,
    ) -> Option<crate::object::model_bones::ProjectileLaunch>;
    fn ai_set_turret_enabled(&mut self, owner: ObjectSlot, turret: WhichTurretType, enabled: Bool);
    fn ai_recenter_turret(&mut self, owner: ObjectSlot, turret: WhichTurretType);
    /// `Object::reactToTurretChange`: tell the contain module that a turret turned.
    fn contain_react_to_turret_change(&mut self, owner: ObjectSlot);
    /// `BodyModuleInterface::applyDamageScalar`.
    fn apply_damage_scalar(&mut self, owner: ObjectSlot, scalar: Real);
    fn player_battle_plans_mut(&mut self, player: Int) -> &mut PlayerBattlePlans;
    /// `AcademyStats::recordBattlePlanSelected` for the owner's player.
    fn record_battle_plan_selected(&mut self, owner: ObjectSlot);
    /// Runs `f` on the special power module in `module`.
    fn with_special_power_module(
        &mut self,
        module: ModuleSlot,
        f: &mut dyn FnMut(&mut dyn SpecialPowerFacet, &mut dyn SimApi, ModuleContext),
    );
    /// `initiateIntentToDoSpecialPower` on the update module in `update`; `None`
    /// when that module has no `SpecialPowerUpdateInterface` here.
    fn initiate_special_power_update(
        &mut self,
        update: ModuleSlot,
        caller: SpecialPowerCaller<'_>,
        template_id: UnsignedInt,
        target_obj: Option<ObjectSlot>,
        target_pos: Option<&Coord3D>,
        command_options: UnsignedInt,
    ) -> Option<Bool>;
    /// `GameLogic::selectObject`; selection state is recorded, not kept.
    fn select_object(&mut self, owner: ObjectSlot, create_new: Bool, player_mask: UnsignedShort);
    /// `AICommandInterface::aiGetHealed`.
    fn ai_get_healed(&mut self, owner: ObjectSlot, heal_unit: ObjectSlot, cmd_source: CommandSourceType);
    /// `AICommandInterface::aiAttackObject`.
    fn ai_attack_object(
        &mut self,
        owner: ObjectSlot,
        victim: ObjectSlot,
        max_shots_to_fire: Int,
        cmd_source: CommandSourceType,
    );
    /// The tail of the weapon's assistance request (`makeAssistanceRequest`):
    /// `assistant` attacks `victim` if it is free to. `TRUE` when it did.
    fn request_assist_from(
        &mut self,
        assistant: ObjectSlot,
        requesting: ObjectSlot,
        victim: ObjectSlot,
    ) -> Bool;
    fn ai_busy(&mut self, owner: ObjectSlot, cmd_source: CommandSourceType);
    fn ai_move_to_object(&mut self, owner: ObjectSlot, target: ObjectSlot, cmd_source: CommandSourceType);
    fn ai_face_object(&mut self, owner: ObjectSlot, target: ObjectSlot, cmd_source: CommandSourceType);
    fn ai_face_position(&mut self, owner: ObjectSlot, pos: &Coord3D, cmd_source: CommandSourceType);
    fn ai_enter(&mut self, owner: ObjectSlot, target: ObjectSlot, cmd_source: CommandSourceType);
    fn ai_ignore_obstacle(&mut self, owner: ObjectSlot, obstacle: ObjectId);
    /// The module loop of `SpecialPowerModule::initiateIntentToDoSpecialPower`.
    /// `SpecialAbilityUpdate::onExit` of another module.
    fn exit_special_ability(&mut self, module: ModuleSlot, cleanup: Bool);
    /// `ExperienceTracker::addExperiencePoints`, following the experience sink.
    fn add_experience_points(&mut self, owner: ObjectSlot, gain: Int);
    /// `Player::addSkillPoints` on the team's player; the world also totals what was
    /// awarded.
    fn add_skill_points(&mut self, team_id: TeamId, points: Int);
    /// `AcademyStats::recordSpecialPowerUsed` on the controlling player.
    fn record_special_power_used(
        &mut self,
        owner: ObjectSlot,
        classification: AcademyClassificationType,
    );
    /// `AcademyStats::recordBuildingCapture`.
    fn record_building_capture(&mut self, team_id: TeamId);
    /// `AcademyStats::recordFirestormCreated` of the team's player.
    fn record_firestorm_created(&mut self, team_id: TeamId);
    /// `ThePlayerList->getNeutralPlayer()->getAcademyStats()->recordVehicleSniped`.
    fn record_vehicle_sniped(&mut self);
    /// `StickyBombUpdate::initStickyBomb` of the charge.
    fn sticky_bomb_init(&mut self, charge: ObjectSlot, target: ObjectSlot, bomber: ObjectSlot);
    /// `StickyBombUpdate::detonate`; `FALSE` without the module.
    fn sticky_bomb_detonate(&mut self, charge: ObjectSlot) -> Bool;
    /// `RebuildHoleBehavior::transferBombs`: the sticky bomb mines on `from` move to `to`.
    fn transfer_sticky_bombs(&mut self, from: ObjectId, to: ObjectId);
    /// `Object::checkAndDetonateBoobyTrap`.
    fn check_and_detonate_booby_trap(&mut self, owner: ObjectSlot, victim: ObjectSlot) -> Bool;
    /// `Object::doSpecialPowerAtObject`.
    fn do_special_power_at_object(&mut self, owner: ObjectSlot, template_id: UnsignedInt, target: ObjectSlot, command_options: UnsignedInt, forced: Bool);
    /// `startPowerRecharge` of the owner's special power module.
    fn special_power_start_recharge(&mut self, owner: ObjectSlot, template_id: UnsignedInt);
    /// `markSpecialPowerTriggered(nullptr)` of the owner's special power module.
    fn special_power_mark_triggered(&mut self, owner: ObjectSlot, template_id: UnsignedInt);
    /// `GeometryInfo::makeRandomOffsetWithinFootprint` on the logic stream.
    fn random_offset_within_footprint(&mut self, geometry: &GeometryInfo, offset: &mut Coord3D);
    /// `CommandButtonHuntUpdate::setCommandButton`, as the hunt scripts call it.
    fn set_command_button_hunt(&mut self, owner: ObjectSlot, button_name: &str);
    /// Applies a shared reload time to every weapon in the owner's weapon set.
    fn share_weapon_reload(&mut self, owner: ObjectSlot, when: UnsignedInt, status: WeaponStatus);
    #[cfg_attr(feature = "call-sites", track_caller)]
    fn rng_logic_int(&mut self, lo: Int, hi: Int) -> Int;
    #[cfg_attr(feature = "call-sites", track_caller)]
    fn rng_logic_real(&mut self, lo: Real, hi: Real) -> Real;
    fn object_mut(&mut self, slot: ObjectSlot) -> Option<&mut ObjectRecord>;
    fn set_module_sidecar(&mut self, slot: ModuleSlot, sidecar: ModuleSidecar);
    fn awaken_module(&mut self, slot: ModuleSlot, when: UnsignedInt) -> bool;
    fn set_wake_frame(&mut self, slot: ModuleSlot, sleep: UpdateSleepTime);
    fn set_module_schedule(
        &mut self,
        slot: ModuleSlot,
        schedule: crate::scheduler::UpdateModuleScheduleState,
    );
    fn spawn_object(
        &mut self,
        tmpl: ThingTemplateId,
        team: TeamId,
        pos: Coord3D,
        angle: Real,
    ) -> ObjectSlot;
    fn destroy_object(&mut self, slot: ObjectSlot);
    /// `GameLogic::destroyObject` for an object whose container is the module running
    /// now, which cannot be reached through the sim: `leave` takes the object out of that
    /// container where `Object::onDestroy` would, after it is marked destroyed and
    /// before its modules are deleted.
    fn destroy_object_leaving(
        &mut self,
        slot: ObjectSlot,
        leave: &mut dyn FnMut(&mut dyn SimApi),
    );
    fn attempt_damage(&mut self, target: ObjectSlot, dmg: &mut DamageInfo);
    fn attempt_healing(&mut self, target: ObjectSlot, healing: &mut DamageInfo);
    fn attempt_healing_from_sole_benefactor(
        &mut self,
        target: ObjectSlot,
        amount: Real,
        source: ObjectId,
        duration: UnsignedInt,
    ) -> Bool;
    fn dispatch_on_damage(&mut self, owner: ObjectSlot, dmg: &mut DamageInfo);
    /// Files `module` back at `slot`, which is executing, while `f` runs, so that callbacks
    /// reach it as they reach a C++ module further up the stack. Returns it with what they
    /// changed, or `None` if the slot was freed. See `behavior_module::lend_self`.
    fn lend_module(
        &mut self,
        slot: ModuleSlot,
        module: Box<dyn BehaviorModule>,
        f: &mut dyn FnMut(&mut dyn SimApi),
    ) -> Option<Box<dyn BehaviorModule>>;
    /// `BodyModuleInterface::internalChangeHealth` on the owner's body.
    fn body_internal_change_health(&mut self, owner: ObjectSlot, delta: Real);
    /// `setScootParms` on the first `LandMineInterface` module of the owner.
    fn set_land_mine_scoot_parms(&mut self, owner: ObjectSlot, start: &Coord3D, end: &Coord3D);
    /// `AutoHealBehavior::stopHealing` on the owner's first `AutoHealBehavior`.
    fn stop_auto_healing(&mut self, owner: ObjectSlot);
    /// `attempt_damage` by a module on its own owner. A module cannot be called back while it
    /// executes: this returns the owner's status when the `onDamage` loop reached `watch`.
    fn attempt_damage_watching(
        &mut self,
        target: ObjectSlot,
        dmg: &mut DamageInfo,
        watch: ModuleSlot,
    ) -> Option<ObjectStatusMaskType>;
    /// `tryToIgnite` on the owner's `FlammableUpdate`, if it has one.
    fn try_to_ignite(&mut self, owner: ObjectSlot);
    /// `startFireSpreading` on the owner's `FireSpreadUpdate`, if it has one.
    fn start_fire_spreading(&mut self, owner: ObjectSlot);
    /// `BodyModuleInterface::setAflame`, which only rebuilds client effects.
    fn set_body_aflame(&mut self, owner: ObjectSlot, setting: Bool);
    fn dispatch_on_healing(&mut self, owner: ObjectSlot, dmg: &mut DamageInfo);
    fn dispatch_on_body_damage_state_change(
        &mut self,
        owner: ObjectSlot,
        dmg: &DamageInfo,
        old_state: BodyDamageType,
        new_state: BodyDamageType,
    );
    fn dispatch_on_die(&mut self, owner: ObjectSlot, dmg: &DamageInfo);
    fn dispatch_on_build_complete(&mut self, owner: ObjectSlot);
    /// `Money::deposit` without income tracking.
    fn deposit_player_money(&mut self, team_id: TeamId, amount: UnsignedInt, track_income: Bool);
    /// The retaliation end of `ActiveBody::attemptDamage`.
    fn retaliate_after_damage(&mut self, victim: ObjectSlot, source: ObjectId);
    /// `Player::addUpgrade` with `UPGRADE_STATUS_IN_PRODUCTION`.
    fn player_add_upgrade_in_production(&mut self, team_id: TeamId, upgrade: NameKeyType);
    /// `Player::removeUpgrade`.
    fn player_remove_upgrade(&mut self, team_id: TeamId, upgrade: NameKeyType);
    /// A factory finished researching an upgrade.
    fn complete_production_upgrade(&mut self, owner: ObjectSlot, upgrade: NameKeyType);
    /// `ExitInterface::reserveDoorForExit`.
    fn reserve_exit_door(&mut self, owner: ObjectSlot, tmpl: ThingTemplateId) -> ExitDoorType;
    /// As `reserve_exit_door` with no template, for callers that must know whether
    /// there is an exit interface at all (`None` if not, or while it runs).
    fn try_reserve_exit_door(&mut self, owner: ObjectSlot) -> Option<ExitDoorType>;
    /// `ExitInterface::unreserveDoorForExit`.
    fn unreserve_exit_door(&mut self, owner: ObjectSlot, door: ExitDoorType);
    /// `ThingFactory::newObject`.
    fn factory_new_object(&mut self, tmpl: ThingTemplateId, team_id: TeamId) -> ObjectSlot;
    /// `Player::onUnitCreated`.
    fn production_unit_created(&mut self, factory: ObjectSlot, unit: ObjectSlot);
    /// `AcademyStats::recordProduction`.
    fn record_unit_production(&mut self, factory: ObjectSlot, unit: ObjectSlot);
    /// `ProductionUpdateInterface::setHoldDoorOpen` of `owner`.
    fn production_set_hold_door_open(&mut self, owner: ObjectSlot, door: ExitDoorType, hold: Bool);
    fn notify_object_killed(&mut self, victim: ObjectSlot, killer: ObjectId, dmg: &DamageInfo);
    fn record_attacked_by(&mut self, victim: ObjectSlot, attacker: ObjectId);
    fn notify_subdual_damage(&mut self, owner: ObjectSlot, amount: Real);
    fn set_disabled(&mut self, owner: ObjectSlot, disabled_type: DisabledType);
    fn set_disabled_until(
        &mut self,
        owner: ObjectSlot,
        disabled_type: DisabledType,
        till_frame: UnsignedInt,
    );
    fn clear_disabled(&mut self, owner: ObjectSlot, disabled_type: DisabledType) -> Bool;
    fn grant_upgrade(&mut self, owner: ObjectSlot, upgrade_name: &str, record_stats: Bool);
    fn lock_weapon_slot(
        &mut self,
        owner: ObjectSlot,
        weapon_slot: WeaponSlotType,
        lock_type: WeaponLockType,
    ) -> Bool;
    fn set_veterancy_level(
        &mut self,
        owner: ObjectSlot,
        level: VeterancyLevel,
        min_only: Bool,
        provide_feedback: Bool,
    );
    fn register_supply_center(&mut self, owner: ObjectSlot);
    fn register_supply_warehouse(&mut self, owner: ObjectSlot);
    fn on_special_power_creation(&mut self, owner: ObjectSlot);
    fn notify_bone_fx_damage_state_change(
        &mut self,
        owner: ObjectSlot,
        old_state: BodyDamageType,
        new_state: BodyDamageType,
    );
    /// `ScriptEngine::notifyOfObjectCreationOrDestruction` for a change the sim
    /// does not see as one: the unit-count conditions re-evaluate after it.
    fn notify_object_count_changed(&mut self);
    fn set_model_condition_state(&mut self, owner: ObjectSlot, flag: ModelConditionFlagType);
    fn clear_model_condition_state(&mut self, owner: ObjectSlot, flag: ModelConditionFlagType);
    fn clear_and_set_model_condition_flags(
        &mut self,
        owner: ObjectSlot,
        clear: &ModelConditionFlags,
        set: &ModelConditionFlags,
    );
    fn set_special_model_condition_state(
        &mut self,
        owner: ObjectSlot,
        flag: ModelConditionFlagType,
        frames: UnsignedInt,
    );
    fn clear_special_model_condition_states(&mut self, owner: ObjectSlot);
    fn set_status(&mut self, owner: ObjectSlot, status: ObjectStatusType);
    fn clear_status(&mut self, owner: ObjectSlot, status: ObjectStatusType);
    fn set_weapon_bonus_condition(
        &mut self,
        owner: ObjectSlot,
        cond: WeaponBonusConditionType,
    );
    fn clear_weapon_bonus_condition(
        &mut self,
        owner: ObjectSlot,
        cond: WeaponBonusConditionType,
    );
    fn spawn_ocl(&mut self, ocl_name: &str, creator: ObjectSlot, pos: &Coord3D, target_pos: &Coord3D);
    fn create_ocl(
        &mut self,
        ocl_name: &str,
        args: crate::object::ocl_runtime::OclCreateArgs,
    ) -> Option<ObjectSlot>;
    fn trigger_fx_list(&mut self, fx_name: &str, pos: &Coord3D);
    /// `GameClient::addScorch`; drawing only, so the call is just recorded.
    fn add_scorch(&mut self, pos: &Coord3D, radius: Real);
    /// `PartitionManager::doShroudReveal` followed at once by `undoShroudReveal`.
    fn temporary_shroud_reveal(&mut self, pos: &Coord3D, radius: Real, mask: UnsignedShort);
    fn trigger_damage_fx(
        &mut self,
        damage_fx_name: &str,
        damage_type: DamageType,
        damage_amount: Real,
        source: ObjectId,
        victim: ObjectSlot,
    );
    /// `TheScriptEngine->transferObjectName(from->getName(), to)`: the name of `from`
    /// (none, nothing happens) passes to `to`. The names live with the script engine,
    /// outside the simulation, so the pair waits in
    /// [`SimWorld::transferred_object_names`] and the engine takes it, in order,
    /// before it next looks at a name.
    fn transfer_object_name(&mut self, from: ObjectSlot, to: ObjectSlot);
    fn defect_object(
        &mut self,
        owner: ObjectSlot,
        new_team: TeamId,
        detection_frames: UnsignedInt,
        with_fx: Bool,
    );
    fn trigger_smc_helper(&mut self, owner: ObjectSlot, duration: UnsignedInt);
    fn trigger_status_damage(
        &mut self,
        owner: ObjectSlot,
        status: ObjectStatusType,
        duration: Real,
    );
    fn trigger_subdual_damage(&mut self, owner: ObjectSlot, amount: Real);
    fn trigger_defection(
        &mut self,
        owner: ObjectSlot,
        detection_frames: UnsignedInt,
        with_fx: Bool,
    );
    fn trigger_temp_weapon_bonus(
        &mut self,
        owner: ObjectSlot,
        bonus_type: WeaponBonusConditionType,
        duration: UnsignedInt,
    );
    fn trigger_weapon_status(&mut self, owner: ObjectSlot);
    fn trigger_repulsor(&mut self, owner: ObjectSlot, until_frame: UnsignedInt);
    fn trigger_slow_death(&mut self, owner: ObjectSlot, dmg: &DamageInfo);

    /// Runs `f` on the owner's `ParkingPlaceBehavior`; `FALSE` without one, or
    /// while it is itself running.
    fn with_parking_place(
        &mut self,
        owner: ObjectSlot,
        f: &mut dyn FnMut(&mut dyn ParkingPlaceFacet, &mut dyn SimApi, ModuleContext),
    ) -> Bool;

    fn add_player_money(&mut self, team_id: TeamId, amount: Int) -> Int;
    fn withdraw_player_money(&mut self, team_id: TeamId, amount: UnsignedInt) -> UnsignedInt;
    fn grant_player_science(&mut self, team_id: TeamId, science: ScienceType) -> Bool;
    fn add_cost_modifier(&mut self, team_id: TeamId, kindof: &KindOfMaskType, percent: Real);
    fn remove_cost_modifier(&mut self, team_id: TeamId, kindof: &KindOfMaskType, percent: Real);
    fn remove_upgrade(&mut self, owner: ObjectSlot, upgrade_name: &str);
    fn set_armor_set_flag(&mut self, owner: ObjectSlot, flag: ArmorSetType, set: Bool);
    fn set_weapon_set_flag(&mut self, owner: ObjectSlot, flag: WeaponSetType, set: Bool);
    fn set_max_health(
        &mut self,
        owner: ObjectSlot,
        new_max: Real,
        change_type: MaxHealthChangeType,
    );
    fn set_experience_scalar(&mut self, owner: ObjectSlot, scalar: Real);
    fn add_experience_scalar(&mut self, owner: ObjectSlot, delta: Real);
    fn set_command_set(&mut self, owner: ObjectSlot, command_set: &str);
    fn set_locomotor_set(&mut self, owner: ObjectSlot, set_type: LocomotorSetType);
    fn set_vision_range(&mut self, owner: ObjectSlot, range: Real);
    fn set_shroud_clearing_range(&mut self, owner: ObjectSlot, range: Real);
    fn set_shroud_range(&mut self, owner: ObjectSlot, range: Real);
    fn set_vision_spied(&mut self, owner: ObjectSlot, setting: Bool, by_whom: Int);
    fn handle_partition_cell_maintenance(&mut self, owner: ObjectSlot);
    fn set_enemy_units_vision_spied(
        &mut self,
        actor_team: TeamId,
        setting: Bool,
        which_units: &KindOfMaskType,
    );
    fn activate_spy_vision(&mut self, owner: ObjectSlot, duration: UnsignedInt);
    fn disable_internet_center_spy_vision(&mut self, victim: ObjectSlot, until_frame: UnsignedInt);
    fn set_deletion_lifetime(
        &mut self,
        owner: ObjectSlot,
        min_frames: UnsignedInt,
        max_frames: UnsignedInt,
    );
    fn grant_stealth(&mut self, owner: ObjectSlot);
    fn set_passengers_allowed_to_fire(&mut self, owner: ObjectSlot, allowed: Bool);
    fn add_radar(&mut self, team_id: TeamId, disable_proof: Bool);
    fn remove_radar(&mut self, team_id: TeamId, disable_proof: Bool);
    /// `getOrStartSpecialPowerReadyFrame` of the controlling player: the first
    /// read of a shared power starts its timer.
    fn shared_special_power_ready_frame(
        &mut self,
        team_id: TeamId,
        template_id: UnsignedInt,
    ) -> UnsignedInt;
    /// `(isReady(), getReadyFrame())` of the owner's special power module.
    fn special_power_module_ready(
        &mut self,
        owner: ObjectSlot,
        template_id: UnsignedInt,
    ) -> Option<(Bool, UnsignedInt)>;
    /// `RadarUpdate::extendRadar` on the owner's first `RadarUpdate`, if any.
    fn extend_radar_update(&mut self, owner: ObjectSlot);
    /// `PowerPlantUpdateInterface::extendRods(TRUE)` on every module that has it.
    fn extend_power_plant(&mut self, owner: ObjectSlot);
    /// `PowerPlantUpdateInterface::extendRods(FALSE)`.
    fn retract_power_plant(&mut self, owner: ObjectSlot);
    /// `DockUpdateInterface::setDockOpen`.
    fn set_dock_open(&mut self, owner: ObjectSlot, open: Bool);
    /// `DockUpdateInterface::setDockCrippled`.
    fn set_dock_crippled(&mut self, owner: ObjectSlot, crippled: Bool);
    /// Runs `f` on the `DockUpdateInterface` of `owner`. `FALSE` without one.
    fn with_dock(
        &mut self,
        owner: ObjectSlot,
        f: &mut dyn FnMut(&mut dyn DockFacet, &mut dyn SimApi, ModuleContext),
    ) -> Bool;
    /// The warehouses or centers of the `ResourceGatheringManager` of the player
    /// of `team_id`, after dropping those that no longer exist.
    fn live_supply_docks(&mut self, team_id: TeamId, warehouses: Bool) -> Vec<ObjectId>;
    /// Runs `f` on the `SupplyTruckAIInterface` of the owner's AI module. `FALSE`
    /// when there is none.
    fn with_supply_truck(
        &mut self,
        owner: ObjectSlot,
        f: &mut dyn FnMut(&mut dyn SupplyTruckAiFacet, &mut dyn SimApi, ModuleContext),
    ) -> Bool;
    /// `ScoreKeeper::addMoneyEarned` of the player controlling `team_id`.
    fn add_money_earned(&mut self, team_id: TeamId, amount: Int);
    /// `StealthUpdate::receiveGrant(TRUE, frames)`; nothing without a `StealthUpdate`.
    fn receive_temporary_stealth_grant(&mut self, owner: ObjectSlot, frames: UnsignedInt);
    fn add_power_bonus(&mut self, team_id: TeamId, owner: ObjectSlot);
    fn remove_power_bonus(&mut self, team_id: TeamId, owner: ObjectSlot);
    fn adjust_player_power(&mut self, team_id: TeamId, delta: Int, adding: Bool);
    fn sabotage_power(&mut self, team_id: TeamId, frames: UnsignedInt);
    fn pause_special_power(
        &mut self,
        owner: ObjectSlot,
        template_id: UnsignedInt,
        pause: Bool,
    );
    fn unpause_special_power(&mut self, owner: ObjectSlot, template_id: UnsignedInt);
    fn reset_special_power_timer(&mut self, owner: ObjectSlot, template_id: UnsignedInt);
    fn express_shared_special_power_ready_frame(
        &mut self,
        team_id: TeamId,
        template_id: UnsignedInt,
        frame: UnsignedInt,
    );
    fn reset_shared_special_power_ready_frame(
        &mut self,
        team_id: TeamId,
        template_id: UnsignedInt,
    ) -> UnsignedInt;
    fn notify_special_power_triggered(
        &mut self,
        team_id: TeamId,
        power_name: &str,
        obj_id: ObjectId,
    );
    fn notify_special_power_complete(&mut self, obj_id: ObjectId, sp_type: SpecialPowerType);
    fn update_public_timer(
        &mut self,
        owner: ObjectSlot,
        template_id: UnsignedInt,
        ready_frame: UnsignedInt,
        add: Bool,
    );
    fn reveal_map_for_player(&mut self, team_id: TeamId);
    /// `FiringTracker::shotFired` of the owner's tracker.
    fn notify_firing_tracker_shot_fired(
        &mut self,
        owner: ObjectSlot,
        fired: &FiredWeaponInfo,
        victim: ObjectId,
    );
    /// What a `DAMAGE_DISARM` shot does to `victim`: a land mine is disarmed, any
    /// other mine or trap destroyed, and the academy told.
    fn disarm_weapon_victim(&mut self, source: ObjectSlot, victim: ObjectSlot);
    /// Notes a shot where `Weapon::privateFireWeapon` calls `fireWeaponTemplate`. `detonation`
    /// carries the bonus flags of a projectile's warhead. `FALSE` means the template is not to
    /// be run: differential suites whose oracle replaces `fireWeaponTemplate` ask for that.
    fn record_weapon_fire(
        &mut self,
        owner: ObjectSlot,
        weapon_name: &str,
        target: Option<ObjectSlot>,
        target_pos: &Coord3D,
        detonation: Option<UnsignedInt>,
    ) -> Bool;
    /// The delayed damage queue and historic damage of `WeaponStore`.
    fn weapon_store_state(&mut self) -> &mut WeaponStoreState;
    /// `findSpecialPowerCompletionDie` and its `notifyScriptEngine`. `FALSE` if there is none.
    fn notify_special_power_completion(&mut self, owner: ObjectSlot) -> Bool;
    /// `ProjectileStreamUpdate::setPosition` then `addProjectile` on `stream`.
    fn add_to_projectile_stream(
        &mut self,
        stream: ObjectSlot,
        source_pos: &Coord3D,
        source_id: ObjectId,
        projectile_id: ObjectId,
        victim_id: ObjectId,
        victim_pos: &Coord3D,
    );
    fn create_crate_at(
        &mut self,
        crate_tmpl_name: &str,
        killer: Option<ObjectSlot>,
        victim: ObjectSlot,
    );
    fn replace_object(&mut self, owner: ObjectSlot, new_tmpl_name: &str) -> Option<ObjectSlot>;
    fn convert_to_car_bomb(&mut self, target: ObjectSlot, crate_owner: ObjectSlot);
    fn hijack_vehicle(&mut self, target: ObjectSlot, hijacker: ObjectSlot);
    fn apply_cash_bounty_percent(&mut self, team_id: TeamId, percent: Real);
    fn trigger_dam_break(&mut self, owner: ObjectSlot);
    fn notify_rebuild_hole_exposed(
        &mut self,
        dead_obj: ObjectSlot,
        hole_obj: ObjectSlot,
        hole_max_health: Real,
    );
    fn trigger_special_ability(
        &mut self,
        owner: ObjectSlot,
        target: Option<ObjectSlot>,
        loc: Option<&Coord3D>,
    );
    /// `CleanupAreaPower`: the owner's `CleanupHazardUpdate` cleans around `loc`.
    fn trigger_cleanup_area(&mut self, owner: ObjectSlot, loc: &Coord3D, range: Real);
    fn trigger_baikonur_launch(&mut self, owner: ObjectSlot);
    fn update_sub_objects(&mut self, owner: ObjectSlot, shown: &[String], hidden: &[String]);
    fn dispatch_on_collide(
        &mut self,
        owner: ObjectSlot,
        other: Option<ObjectSlot>,
        loc: Option<&Coord3D>,
        normal: Option<&Coord3D>,
    );
    fn capture_object(&mut self, owner: ObjectSlot, new_team: TeamId);
    fn update_upgrade_modules(&mut self, owner: ObjectSlot);
    fn set_crushed(&mut self, owner: ObjectSlot, front: Option<Bool>, back: Option<Bool>);
    fn set_special_power_creator(&mut self, owner: ObjectSlot, creator_id: ObjectId);
    fn set_geometry_info(&mut self, owner: ObjectSlot, geom: &GeometryInfo);
    fn set_demoralized(&mut self, owner: ObjectSlot, frames: UnsignedInt);
    fn reset_supply_dropzone_timer(&mut self, owner: ObjectSlot);
    fn eject_pilot_dying(&mut self, owner: ObjectSlot);
    fn dispatch_attempt_upgrade(&mut self, owner: ObjectSlot, mask: &UpgradeMaskType);
    fn dispatch_reset_upgrade(&mut self, owner: ObjectSlot, mask: &UpgradeMaskType);

    fn contain_add(&mut self, container: ObjectSlot, passenger: ObjectSlot);
    fn contain_remove(
        &mut self,
        container: ObjectSlot,
        passenger: ObjectSlot,
        expose_stealthed: Bool,
    );
    fn contain_remove_all(&mut self, container: ObjectSlot, expose_stealthed: Bool);
    fn contain_kill_all(&mut self, container: ObjectSlot);
    /// `ContainModuleInterface::harmAndForceExitAllContained`.
    fn contain_harm_and_force_exit_all(&mut self, container: ObjectSlot, dmg: &DamageInfo);
    fn set_contained_by(&mut self, passenger: ObjectSlot, container: Option<ObjectSlot>);
    /// `PartitionManager::registerObject` (`present`) or `unRegisterObject`. Both do
    /// nothing if the object is already in that state. A newly registered object is
    /// not seen by searches until the next [`SimContext::update_partition`].
    fn set_in_partition(&mut self, owner: ObjectSlot, present: Bool);
    /// `getContain()->setOverrideDestination`; `FALSE` without a contain.
    fn contain_set_override_destination(&mut self, owner: ObjectSlot, pos: &Coord3D) -> Bool;
    /// A dropped item's `GenerateMinefieldBehavior` and
    /// `SmartBombTargetHomingUpdate` learn where it is headed.
    fn set_delivered_payload_targets(&mut self, item: ObjectSlot, pos: &Coord3D);
    /// `BodyModuleInterface::setDamageState`.
    fn set_body_damage_state(&mut self, owner: ObjectSlot, new_state: BodyDamageType);
    fn set_object_position(&mut self, owner: ObjectSlot, pos: &Coord3D);
    fn set_object_orientation(&mut self, owner: ObjectSlot, angle: Real);
    /// `Object::setTransformMatrix`.
    fn set_object_transform_matrix(&mut self, owner: ObjectSlot, mtx: &Matrix3D);
    /// `AIUpdateInterface::processCollision`: whether the collision still pushes.
    fn ai_process_collision(&mut self, owner: ObjectSlot, other: ObjectSlot) -> Bool;
    /// `ProjectileUpdateInterface::projectileHandleCollision`.
    fn projectile_handle_collision(&mut self, owner: ObjectSlot, other: Option<ObjectSlot>)
        -> Bool;
    fn set_object_layer(&mut self, owner: ObjectSlot, layer: PathfindLayerEnum);
    fn tunnel_tracker_mut(&mut self, player_index: Int) -> &mut TunnelTrackerState;
    fn cave_register(&mut self, cave_index: Int);
    fn cave_unregister(&mut self, cave_index: Int);
    /// `CaveInterface::setOriginalTeam` on `cave`'s cave module. `FALSE` when the object
    /// has none to call. The executing module cannot be reached this way.
    fn cave_set_original_team(&mut self, cave: ObjectSlot, team: TeamId) -> Bool;
    fn cave_tracker_mut(&mut self, cave_index: Int) -> Option<&mut TunnelTrackerState>;
    fn launch_projectile(
        &mut self,
        proj: ObjectSlot,
        victim: Option<ObjectSlot>,
        victim_pos: &Coord3D,
        launcher: ObjectSlot,
        wslot: WeaponSlotType,
        weapon_name: &str,
        barrel: Int,
        exhaust_name: &str,
    );
    /// `ProjectileUpdateInterface::projectileFireAtObjectOrPosition` of a projectile
    /// that a transport drops. `FALSE`, and nothing done, for an object that is not
    /// a projectile.
    fn fire_projectile(
        &mut self,
        proj: ObjectSlot,
        victim: Option<ObjectSlot>,
        victim_pos: &Coord3D,
        weapon_name: &str,
        exhaust_name: &str,
    ) -> Bool;
    fn report_missile_to_countermeasures(&mut self, target: ObjectSlot, missile: ObjectSlot);
    /// `Object::calculateCountermeasureToDivertTo`: asked of the victim.
    fn calculate_countermeasure_to_divert_to(&mut self, victim: ObjectSlot) -> ObjectId;
    /// `CountermeasuresBehaviorInterface::reloadCountermeasures` of the object, if any.
    fn reload_countermeasures(&mut self, owner: ObjectSlot);
    /// `ProjectileUpdateInterface::projectileNowJammed`.
    fn projectile_now_jammed(&mut self, projectile: ObjectSlot);
    fn divert_projectile_to_target(&mut self, missile: ObjectSlot, frames: UnsignedInt);
    fn set_bridge_passable(&mut self, bridge_id: ObjectId, passable: Bool);
    fn notify_bridge_tower_damage(&mut self, bridge_slot: ObjectSlot, dmg: &mut DamageInfo);
    /// `TheTerrainLogic->updateBridgeDamageStates`.
    fn update_bridge_damage_states(&mut self);
    /// `Pathfinder::changeBridgeState`.
    fn change_bridge_state(&mut self, layer: PathfindLayerEnum, repaired: Bool);
    /// `TerrainLogic::deleteBridge` of the bridge whose object is `bridge_object`: it
    /// leaves the list, its pathfind layer is closed and its object is destroyed (the
    /// towers go with it).
    fn delete_bridge(&mut self, bridge_object: ObjectId);
    /// `getBodyModule()->setIndestructible`.
    fn set_body_indestructible(&mut self, owner: ObjectSlot, indestructible: Bool);
    /// Runs `f` on the owner's `BridgeScaffoldBehaviorInterface`, if it has one.
    fn with_bridge_scaffold(
        &mut self,
        owner: ObjectSlot,
        f: &mut dyn FnMut(&mut dyn BridgeScaffoldFacet),
    );
    /// The terrain bridge at `pos` takes back its object and tower ids after a load.
    fn restore_bridge_record(&mut self, pos: &Coord3D, id: ObjectId, towers: [ObjectId; 4]);
    fn reserve_parking_space(
        &mut self,
        airfield: ObjectSlot,
        aircraft_id: ObjectId,
        offset: Real,
    ) -> Option<ParkingPlaceInfo>;
    fn release_parking_space(&mut self, airfield: ObjectSlot, aircraft_id: ObjectId);
    fn notify_spawn_slave_died(
        &mut self,
        master: ObjectSlot,
        slave_id: ObjectId,
        dmg: &DamageInfo,
    );
    fn start_rebuild_hole(
        &mut self,
        hole: ObjectSlot,
        rebuild_tmpl: ThingTemplateId,
        spawner_id: ObjectId,
    );
    fn record_mine_detonation(&mut self, mine_id: ObjectId, trigger_id: ObjectId);
    fn order_passenger(&mut self, passenger_id: ObjectId, order: &str);
    fn ai_mark_as_dead(&mut self, owner: ObjectSlot);
    fn deselect_object(
        &mut self,
        owner: ObjectSlot,
        player_mask: UnsignedShort,
        affect_drag_selection: Bool,
    );
    fn trigger_slow_death_with_caller(
        &mut self,
        owner: ObjectSlot,
        caller_slot: ModuleSlot,
        caller_applicable: Bool,
        caller_prob: Int,
        dmg: &DamageInfo,
    ) -> Bool;
    fn apply_fling_physics(&mut self, owner: ObjectSlot, force: &Coord3D, orientation: Real);
    fn notify_slaver_die(&mut self, owner: ObjectSlot);
    fn mark_stealth_detected(&mut self, owner: ObjectSlot, frames: UnsignedInt);
    /// `StealthUpdate::receiveGrant`.
    fn receive_stealth_grant(&mut self, owner: ObjectSlot, active: Bool, frames: UnsignedInt);
    /// `GameClientRandomValueReal`.
    fn rng_client_real(&mut self, lo: Real, hi: Real) -> Real;
    /// `PhysicsBehavior::resetDynamicPhysics`.
    fn reset_dynamic_physics(&mut self, owner: ObjectSlot);
    /// `AcademyStats::recordVehicleDisguised` on the controlling player.
    fn record_vehicle_disguised(&mut self, owner: ObjectSlot);
    /// `AcademyStats::recordUnitEnteredTunnelNetwork` on the controlling player.
    fn record_unit_entered_tunnel_network(&mut self, owner: ObjectSlot);
    /// `AcademyStats::recordProduction` of a structure a dozer finished, on the
    /// structure's controlling player.
    fn record_structure_production(&mut self, structure: ObjectSlot);
    /// `TheRadar->removeObject` and `addObject` of an object whose look changed.
    fn radar_readd_object(&mut self, owner: ObjectSlot);
    /// A call of `TheRadar` that raises an event (`Radar::createEvent`,
    /// `createPlayerEvent`, `tryEvent`, `tryUnderAttackEvent`,
    /// `tryInfiltrationEvent`). `true` when an event was made.
    fn radar_event(&mut self, call: RadarEventCall) -> Bool;
    /// `recalcApparentControllingPlayer` of the object's contain module.
    fn contain_recalc_apparent_controlling_player(&mut self, container: ObjectSlot);
    /// `SpawnBehaviorInterface::revealSlaves`.
    fn spawn_reveal_slaves(&mut self, owner: ObjectSlot);
    /// `areAllSlavesStealthed`; `None` without a spawn behavior.
    fn spawn_all_slaves_stealthed(&mut self, owner: ObjectSlot) -> Option<Bool>;
    /// The owner's `StealthUpdate::allowedToStealth(owner)`; `FALSE` without one.
    fn stealth_allowed_to_stealth(&mut self, owner: ObjectSlot) -> Bool;
    fn spawn_give_slaves_stealth_upgrade(&mut self, owner: ObjectSlot, grant_stealth: Bool);
    /// `ThingFactory::newObject(findTemplate(name), team)`, build variations included.
    fn new_object_from_template(&mut self, name: &str, team: TeamId) -> Option<ObjectSlot>;
    /// `Player::onUnitCreated` of the unit's controlling player.
    fn on_unit_created(&mut self, factory: ObjectSlot, unit: ObjectSlot);
    fn exit_object_by_budding(
        &mut self,
        owner: ObjectSlot,
        new_obj: ObjectSlot,
        bud_host: Option<ObjectSlot>,
    );
    /// `SlavedUpdateInterface::onEnslave`.
    fn slaved_on_enslave(&mut self, slave: ObjectSlot, slaver: ObjectSlot);
    /// `SlavedUpdateInterface::onSlaverDamage`.
    fn slaved_on_slaver_damage(&mut self, slave: ObjectSlot, dmg: &DamageInfo);
    /// `BodyModuleInterface::setInitialHealth`.
    fn set_initial_health(&mut self, owner: ObjectSlot, initial_percent: Int);
    /// `AIUpdateInterface::aiForceAttackObject`.
    fn ai_force_attack_object(
        &mut self,
        owner: ObjectSlot,
        victim: ObjectSlot,
        max_shots_to_fire: Int,
        cmd_source: CommandSourceType,
    );
    /// `AIUpdateInterface::aiAttackPosition`.
    fn ai_attack_position(
        &mut self,
        owner: ObjectSlot,
        pos: &Coord3D,
        max_shots_to_fire: Int,
        cmd_source: CommandSourceType,
    );
    /// `AIUpdateInterface::aiAttackMoveToPosition`.
    fn ai_attack_move_to_position(
        &mut self,
        owner: ObjectSlot,
        pos: &Coord3D,
        max_shots_to_fire: Int,
        cmd_source: CommandSourceType,
    );
    /// `AIUpdateInterface::setAllowedToChase`.
    fn ai_set_allowed_to_chase(&mut self, owner: ObjectSlot, allow: Bool);
    /// `AssaultTransportAIInterface::beginAssault` of the owner's AI, if it is
    /// an assault transport.
    fn ai_begin_assault(&mut self, owner: ObjectSlot, designated_target: Option<ObjectId>);
    /// `AIUpdateInterface::aiGoProne`.
    fn ai_go_prone(&mut self, owner: ObjectSlot, dmg: &DamageInfo, cmd_source: CommandSourceType);
    /// `Locomotor::setUsePreciseZPos` on the owner's current locomotor.
    fn set_locomotor_use_precise_z_pos(&mut self, owner: ObjectSlot, precise: Bool);
    /// `StealthUpdate::disguiseAsObject`.
    fn stealth_disguise_as_object(&mut self, owner: ObjectSlot, target: Option<ObjectSlot>);
    /// `setSDEnabled` on the owner's first `StealthDetectorUpdate`.
    fn set_stealth_detector_enabled(&mut self, owner: ObjectSlot, enabled: Bool);
    fn order_ai_exit(
        &mut self,
        rider: ObjectSlot,
        container: ObjectSlot,
        cmd_source: CommandSourceType,
    );
    /// Runs `f` on the container's contain module; `FALSE` without one, or while it
    /// runs.
    fn with_contain(
        &mut self,
        container: ObjectSlot,
        f: &mut dyn FnMut(&mut dyn BehaviorModule, &mut dyn SimApi, ModuleContext),
    ) -> Bool;
    /// `findUpdateModule(NAMEKEY(name))`: runs `f` on the owner's first behavior of that
    /// module name; `FALSE` without one, or while it runs.
    fn with_behavior_named(
        &mut self,
        owner: ObjectSlot,
        name: &str,
        f: &mut dyn FnMut(&mut dyn BehaviorModule, &mut dyn SimApi, ModuleContext),
    ) -> Bool;
    /// `onObjectWantsToEnterOrExit` of the container's contain module, deferred
    /// while that runs.
    fn contain_object_wants(
        &mut self,
        container: ObjectSlot,
        obj: ObjectId,
        wants: ObjectEnterExitType,
    );
    fn contain_process_damage_to_contained(&mut self, container: ObjectSlot, percent_damage: Real);
    fn exit_object_via_door(&mut self, container: ObjectSlot, obj: ObjectSlot, door: ExitDoorType);
    fn set_object_team(&mut self, owner: ObjectSlot, new_team: TeamId);
    fn set_physics_allow_to_fall(&mut self, owner: ObjectSlot, allow: Bool);
    fn physics_clear_acceleration(&mut self, owner: ObjectSlot);
    fn physics_scrub_velocity_2d(&mut self, owner: ObjectSlot, desired_velocity: Real);
    fn physics_apply_force(&mut self, owner: ObjectSlot, force: &Coord3D);
    fn physics_apply_shock(&mut self, owner: ObjectSlot, force: &Coord3D);
    fn physics_apply_motive_force(&mut self, owner: ObjectSlot, force: &Coord3D);
    fn physics_apply_random_rotation(&mut self, owner: ObjectSlot);
    fn physics_set_roll_rate(&mut self, owner: ObjectSlot, rate: Real);
    fn physics_set_pitch_rate(&mut self, owner: ObjectSlot, rate: Real);
    /// `Locomotor::setMaxBraking` on the current locomotor.
    fn set_locomotor_max_braking(&mut self, owner: ObjectSlot, max_braking: Real);
    /// `PhysicsBehavior::setYawRate`.
    fn physics_set_yaw_rate(&mut self, owner: ObjectSlot, rate: Real);
    /// `Pathfinder::createAWallFromMyFootprint`. Only the membership is recorded.
    fn pathfinder_create_wall(&mut self, owner: ObjectSlot);
    /// `Pathfinder::removeWallFromMyFootprint`.
    fn pathfinder_remove_wall(&mut self, owner: ObjectSlot);
    /// `AcademyStats::recordClearedGarrisonedBuilding` on the controlling player.
    fn record_cleared_garrisoned_building(&mut self, owner: ObjectSlot);
    fn physics_set_is_in_free_fall(&mut self, owner: ObjectSlot, in_free_fall: Bool);
    fn ai_idle(&mut self, owner: ObjectSlot, cmd_source: CommandSourceType);
    /// `getDozerAIInterface()->cancelAllTasks()`; nothing for an AI without a dozer machine.
    fn ai_cancel_all_dozer_tasks(&mut self, owner: ObjectSlot);
    fn ai_hunt(&mut self, owner: ObjectSlot, cmd_source: CommandSourceType);
    fn ai_move_to_position(
        &mut self,
        owner: ObjectSlot,
        pos: &Coord3D,
        cmd_source: CommandSourceType,
    );
    fn ai_follow_path(
        &mut self,
        owner: ObjectSlot,
        path: &[Coord3D],
        ignore_obj: Option<ObjectSlot>,
        cmd_source: CommandSourceType,
    );
    fn ai_hack_internet(&mut self, owner: ObjectSlot, cmd_source: CommandSourceType);
    /// `aiFollowWaypointPath(waypoint, cmd_source)` on the owner's AI; `waypoint` is the
    /// id of a waypoint of the terrain.
    fn ai_follow_waypoint_path(
        &mut self,
        owner: ObjectSlot,
        waypoint: UnsignedInt,
        cmd_source: CommandSourceType,
    );
    /// `AIUpdateInterface::setPathExtraDistance`.
    fn ai_set_path_extra_distance(&mut self, owner: ObjectSlot, distance: Real);
    /// `AIUpdateInterface::setDesiredSpeed`.
    fn ai_set_desired_speed(&mut self, owner: ObjectSlot, speed: Real);
    /// `AIUpdateInterface::aiRappelInto`.
    fn ai_rappel_into(
        &mut self,
        owner: ObjectSlot,
        target: Option<ObjectId>,
        pos: &Coord3D,
        cmd_source: CommandSourceType,
    );
    fn ai_set_attitude(&mut self, owner: ObjectSlot, attitude: AttitudeType);
    fn ai_wake_up_and_attempt_to_target(&mut self, owner: ObjectSlot);
    /// Stores the common target of the team of `owner`, if it has one at all.
    fn set_team_common_target(&mut self, owner: ObjectSlot, target: ObjectId);
    /// `getClearableLastAttacker` of the body, and `clearLastAttacker` if it names
    /// one.
    fn object_take_clearable_last_attacker(&mut self, owner: ObjectSlot) -> ObjectId;
    fn set_locomotor_max_lift(&mut self, owner: ObjectSlot, max_lift: Real);
    fn set_locomotor_max_turn_rate(&mut self, owner: ObjectSlot, max_turn_rate: Real);
    fn set_locomotor_ultra_accurate(&mut self, owner: ObjectSlot, ultra: Bool);
    /// `getCurLocomotor()->setAllowInvalidPosition`.
    fn set_locomotor_allow_invalid_position(&mut self, owner: ObjectSlot, allow: Bool);
    fn set_locomotor_close_enough_dist(&mut self, owner: ObjectSlot, dist: Real);
    fn set_locomotor_close_enough_dist_3d(&mut self, owner: ObjectSlot, is_3d: Bool);
    #[cfg_attr(feature = "call-sites", track_caller)]
    fn find_position_around(
        &mut self,
        center: &Coord3D,
        options: &FindPositionOptions,
    ) -> Option<Coord3D>;
    fn pathfinder_add_object(&mut self, owner: ObjectSlot);
    /// `Pathfinder::adjustDestination`. Without a pathfind map, only the goal cell
    /// is tried, against the cells scripted by a test.
    fn pathfinder_adjust_destination(&mut self, owner: ObjectSlot, dest: &mut Coord3D) -> Bool;
    /// `AIUpdateInterface::aiFollowExitProductionPath`. Recorded only.
    fn ai_follow_exit_production_path(
        &mut self,
        owner: ObjectSlot,
        path: &[Coord3D],
        ignore_obj: Option<ObjectSlot>,
        cmd_source: CommandSourceType,
    );
    fn pathfinder_adjust_to_possible_destination(
        &mut self,
        owner: ObjectSlot,
        dest: &mut Coord3D,
    ) -> Bool;
    fn pathfinder_update_goal(
        &mut self,
        owner: ObjectSlot,
        pos: &Coord3D,
        layer: PathfindLayerEnum,
    );
    /// `Pathfinder::updatePos` for the unit where it stands.
    fn pathfinder_update_pos(&mut self, owner: ObjectSlot);
    /// PRNG-visible part of the `AIUpdateInterface` constructor: `chooseLocomotorSet(NORMAL)`.
    fn ai_construct(&mut self, owner: ObjectSlot);
    /// `DozerAIInterface::construct` with `isRebuild` set.
    fn rebuild_hole_construct(
        &mut self,
        worker: ObjectSlot,
        what: ThingTemplateId,
        pos: &Coord3D,
        angle: Real,
        team: TeamId,
    ) -> Option<ObjectSlot>;
    /// `aiResumeConstruction` from the AI.
    fn ai_resume_construction(&mut self, builder: ObjectSlot, target: ObjectSlot);
    /// `AIUpdateInterface::transferAttack`.
    fn ai_transfer_attack(&mut self, owner: ObjectSlot, from: ObjectId, to: ObjectId);
    /// `Pathfinder::queueForPath`.
    fn queue_for_path(&mut self, id: ObjectId) -> Bool;
    /// `removeUnitFromPathfindMap`, `updatePos` and `updateGoal` where the unit stands.
    fn pathfinder_reseat_unit(&mut self, owner: ObjectSlot);
    /// `Pathfinder::removeGoal` on the pathfind map.
    fn pathfinder_remove_goal(&mut self, owner: ObjectSlot);
    /// `Pathfinder::snapClosestGoalPosition` on the pathfind map.
    fn pathfinder_snap_closest_goal_position(&mut self, owner: ObjectSlot, pos: &mut Coord3D);
    /// `Pathfinder::adjustToLandingDestination`; `dest` is left without a map.
    fn pathfinder_adjust_to_landing_destination(&mut self, owner: ObjectSlot, dest: &mut Coord3D);
    /// `AIGroup::getSpeed` of the unit's group, for a unit in a formation.
    fn ai_formation_speed(&mut self, owner: ObjectSlot) -> Option<Real>;
    /// `AIGroup::getSpeed` and `getCenter` of the unit's group.
    fn ai_group_speed_and_center(&mut self, owner: ObjectSlot) -> Option<(Real, Coord3D)>;
    /// `AIGroup::recomputeGroupSpeed` of the unit's group, if it is in one.
    fn ai_group_recompute_speed(&mut self, owner: ObjectSlot);
    /// `Team::getCurrentWaypoint` of the unit's team.
    fn ai_team_waypoint(&mut self, owner: ObjectSlot) -> Option<UnsignedInt>;
    /// `Team::setCurrentWaypoint`.
    fn ai_set_team_waypoint(&mut self, owner: ObjectSlot, waypoint: Option<UnsignedInt>);
    /// `Team::getTeamAsAIGroup` into a new group, which stays, and then its
    /// centre and size.
    fn ai_team_as_group_center(&mut self, owner: ObjectSlot) -> (Coord3D, Int);
    /// `TheAI->pathfinder()` out of the sim, for a search that reads the rest of
    /// the world while it changes the map. Hand it back with
    /// [`SimApi::put_pathfinder`].
    fn take_pathfinder(&mut self) -> Option<Box<crate::pathfinder::Pathfinder>>;
    fn put_pathfinder(&mut self, pathfinder: Box<crate::pathfinder::Pathfinder>);
    /// `TheLocomotorStore->newLocomotor` by name; draws from the logic stream.
    fn new_locomotor(&mut self, name: &str) -> Option<Locomotor>;
    /// The calls queued for a module while it ran, for it to answer now.
    fn take_deferred_ops(&mut self, module: ModuleSlot) -> Vec<crate::arena::DeferredSelfOp>;
    /// `aiEvacuateInstantly(TRUE, source)`.
    fn ai_evacuate_instantly(&mut self, owner: ObjectSlot, cmd_source: CommandSourceType);
    /// `aiExitInstantly(container, source)` of the rider.
    fn order_ai_exit_instantly(
        &mut self,
        rider: ObjectSlot,
        container: ObjectSlot,
        cmd_source: CommandSourceType,
    );
    /// `ExperienceTracker::setExperienceAndLevel` without feedback.
    fn set_experience_and_level(&mut self, owner: ObjectSlot, experience: Int);
    /// `ContainModuleInterface::markAllPassengersDetected`.
    fn contain_mark_all_detected(&mut self, owner: ObjectSlot);
    /// `ContainModuleInterface::orderAllPassengersToIdle` (`CMD_FROM_AI`).
    fn contain_order_all_to_idle(&mut self, owner: ObjectSlot);
    /// `ContainModuleInterface::orderAllPassengersToHackInternet` (`CMD_FROM_AI`).
    fn contain_order_all_to_hack_internet(&mut self, owner: ObjectSlot);
    /// `ContainModuleInterface::orderAllPassengersToExit`.
    fn contain_order_all_to_exit(
        &mut self,
        owner: ObjectSlot,
        cmd_source: CommandSourceType,
        instantly: Bool,
    );
    /// `friend_setGoalObject(nullptr)` of the owner's AI.
    fn ai_clear_goal_object(&mut self, owner: ObjectSlot);
    /// PRNG-visible part of `AIUpdateInterface::onObjectCreated` (state machine creation).
    fn ai_init_state_machine(&mut self, owner: ObjectSlot);
    /// `AIUpdateInterface::chooseLocomotorSet`.
    fn ai_choose_locomotor_set(&mut self, owner: ObjectSlot, set_type: LocomotorSetType);
    /// `AIUpdateInterface::getLocomotorDistanceToGoal`, which moves the path's cached
    /// point; `0` without a resident AI.
    fn ai_locomotor_distance_to_goal(&mut self, owner: ObjectSlot) -> Real;
    /// `AIUpdateInterface::getNextMoodTarget`; `None` without a resident AI.
    fn ai_next_mood_target(
        &mut self,
        owner: ObjectSlot,
        called_by_ai: Bool,
        called_during_idle: Bool,
    ) -> Option<ObjectSlot>;
    fn client(&mut self) -> &mut dyn ClientSink;

    /// The state of a resident module, for its own entry points and its callers.
    /// `None` while a `&mut self` method of it is running.
    fn resident_state_mut(&mut self, module: ModuleSlot) -> Option<&mut dyn std::any::Any>;
    /// `TheAI->pathfinder()`.
    fn paths(&mut self) -> &mut dyn PathServices;

    /// `GameClientRandomValue`.
    fn rng_client_int(&mut self, lo: Int, hi: Int) -> Int;
    fn set_object_construction_percent(&mut self, owner: ObjectSlot, percent: Real);
    /// `BodyModuleInterface::evaluateVisualCondition`.
    fn body_evaluate_visual_condition(&mut self, owner: ObjectSlot);
    /// `Player::onStructureConstructionComplete`, without the computer player's
    /// `onStructureProduced`.
    fn player_on_structure_construction_complete(
        &mut self,
        structure: ObjectSlot,
        is_rebuild: Bool,
    );
    /// `Object::getTemplate`.
    fn object_template_id(&self, owner: ObjectSlot) -> Option<ThingTemplateId>;
    /// `Object::topple`.
    fn topple_object(
        &mut self,
        owner: ObjectSlot,
        direction: &Coord3D,
        speed: Real,
        options: UnsignedInt,
    );
    /// `Pathfinder::removeObjectFromPathfindMap`.
    fn pathfinder_remove_object(&mut self, owner: ObjectSlot);
    /// What `ActiveBody::setCorrectDamageState` tells the pathfinder about a
    /// structure that became rubble: remove it and add it again.
    fn pathfinder_reclassify_rubble(&mut self, owner: ObjectSlot);
    /// `Object::leaveGroup`.
    fn leave_ai_group(&mut self, owner: ObjectSlot);
    /// `BoneFXUpdate::stopAllBoneFX`; the call is also recorded.
    fn stop_all_bone_fx(&mut self, owner: ObjectSlot);
    /// `InGameUI::addFloatingText` of an "add cash" message.
    fn add_floating_money_text(&mut self, owner: ObjectSlot, pos: &Coord3D, amount: Int);
    /// The mask of the template in the `static` of `AutoDepositUpdate`'s
    /// `getUpgradedSupplyBoost`: the first call looks `name` up, later calls ignore it.
    fn auto_deposit_boost_upgrade(&mut self, name: &str) -> Option<UpgradeMaskType>;
}

/// An `aiFollowExitProductionPath` order, as logged.
#[derive(Debug, Clone, PartialEq)]
pub struct ExitPathOrder {
    pub object: ObjectId,
    pub path: Vec<Coord3D>,
    pub ignore: ObjectId,
    pub cmd_source: CommandSourceType,
}

impl SimContext {
    /// `Pathfinder::getRadiusAndCenter` and `worldToCell`: the grid cell a goal for
    /// `owner` at `pos` falls in, and whether the unit centers in it.
    fn pathfind_goal_cell(&self, owner: ObjectSlot, pos: &Coord3D) -> (Int, Int, bool) {
        let cell = crate::pathfinder::pathfind_constants::PATHFIND_CELL_SIZE_F;
        let mut center = true;
        if let Some(obj) = self.world.objects.get(owner) {
            let mut diameter = 2.0 * obj.geometry.get_bounding_circle_radius();
            if diameter > cell && diameter < 2.0 * cell {
                diameter = 2.0 * cell;
            }
            let radius = real_to_int_floor(diameter / cell + 0.3).max(1);
            // An odd cell count centers; so does a footprint clipped to the maximum.
            center = radius & 1 != 0 || radius / 2 > 2;
        }
        let shift = if center { 0.0 } else { cell / 2.0 };
        let hi = self.world.map_extent_hi;
        let index = |v: Real, hi: Real| {
            let last = real_to_int_floor(hi / cell).wrapping_sub(1);
            real_to_int_floor((v + shift) / cell).min(last).max(0)
        };
        (index(pos.x, hi.x), index(pos.y, hi.y), center)
    }

    /// `Pathfinder::adjustCoordToCell`.
    fn adjust_coord_to_cell(
        &self,
        cell_x: Int,
        cell_y: Int,
        center: bool,
        pos: &mut Coord3D,
        layer: PathfindLayerEnum,
    ) {
        let size = crate::pathfinder::pathfind_constants::PATHFIND_CELL_SIZE_F;
        let coord = |c: Int| {
            if center {
                (c as Real + 0.5) * size
            } else {
                // The 0.05 is a double in the reference.
                ((f64::from(c as Real) + 0.05) * f64::from(size)) as Real
            }
        };
        pos.x = coord(cell_x);
        pos.y = coord(cell_y);
        pos.z = self.get_layer_height(pos.x, pos.y, layer);
    }
}

/// The smallest change of position or angle `Object::reactToTransformChange` acts on.
const TRANSFORM_THRESHOLD: Real = 0.01;

/// `PartitionCellSize` in the retail `GameData.ini`.
pub const DEFAULT_PARTITION_CELL_SIZE: Real = 40.0;

impl SimContext {
    /// `getClosestObject` from a position, 2D centres, with the distance found.
    pub fn closest_object_and_distance(&self, pos: &Coord3D, radius: Real, filter: &mut dyn FnMut(ObjectSlot) -> bool) -> Option<(ObjectSlot, Real)> {
        let objects = &self.world.objects;
        let factory = &self.rules.thing_factory;
        let lookup = |id| partition_object(objects, factory, id);
        let mut allow = |id| objects.slot_by_id(id).is_some_and(&mut *filter);
        let found = self.world.partition.get_closest_object(QueryCenter::Position(*pos), radius, DistanceCalculationType::FromCenter2d, &lookup, &mut allow);
        found.id.and_then(|id| objects.slot_by_id(id)).map(|slot| (slot, found.dist))
    }

    /// `iterateObjectsInRange` with `ITER_SORTED_EXPENSIVE_TO_CHEAP`, 2D centres.
    pub fn objects_expensive_to_cheap(&self, pos: &Coord3D, radius: Real, filter: &mut dyn FnMut(ObjectSlot) -> bool) -> Vec<ObjectSlot> {
        let objects = &self.world.objects;
        let factory = &self.rules.thing_factory;
        let lookup = |id| partition_object(objects, factory, id);
        let mut allow = |id| objects.slot_by_id(id).is_some_and(&mut *filter);
        self.world
            .partition
            .iterate_objects_in_range(QueryCenter::Position(*pos), radius, DistanceCalculationType::FromCenter2d, IterOrderType::SortedExpensiveToCheap, &lookup, &mut allow)
            .into_iter()
            .filter_map(|(id, _)| objects.slot_by_id(id))
            .collect()
    }
}

/// What the partition grid reads from the object `id`.
fn partition_object(
    objects: &ObjectArena<ObjectRecord>,
    factory: &ThingFactory,
    id: ObjectId,
) -> Option<PartitionObject> {
    let obj = objects.get(objects.slot_by_id(id)?)?;
    let tmpl = obj.thing.template_override().get_final(factory);
    Some(PartitionObject {
        id,
        pos: *obj.thing.get_position(),
        angle: obj.thing.get_orientation(),
        geometry: obj.geometry.clone(),
        is_immobile: tmpl.map_or(FALSE, |t| t.is_kind_of(KindOfType::Immobile)),
        build_cost: tmpl.map_or(0, |t| Int::from(t.get_build_cost())),
    })
}

/// What `canUseSpecialPower` asks of an object.
struct PowerUser<'a> {
    sim: &'a SimContext,
    team_id: TeamId,
    has_module: bool,
}

impl SpecialPowerObjectAccess for PowerUser<'_> {
    fn has_special_power_module(&self, _template: &SpecialPowerTemplate) -> bool {
        self.has_module
    }
    fn controlling_player_has_science(&self, science: ScienceType) -> bool {
        self.sim.player_has_science(self.team_id, science) != FALSE
    }
}

/// `ObjectShroudStatus`, without the invalid states. Used by
/// [`SimView::object_shroud_status`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectShroud {
    Clear,
    /// Some of the object's cells are clear and some are not.
    PartialClear,
    Fogged,
    Shrouded,
}

impl ObjectShroud {
    /// The status the counts of an object's cells give (`PartitionData::getShroudedStatus`,
    /// `PartitionManager.cpp:1610`): shrouded when every cell is, clear only when no cell is
    /// shrouded or fogged, partially clear when some cell is clear and some is not. `None`
    /// when every cell is fogged or shrouded: the object's kind decides.
    pub fn from_cells(cells: &[CellShroudStatus]) -> Option<ObjectShroud> {
        let shrouded = cells
            .iter()
            .filter(|&&s| s == CellShroudStatus::Shrouded)
            .count();
        let fogged = cells
            .iter()
            .filter(|&&s| s == CellShroudStatus::Fogged)
            .count();
        if shrouded == cells.len() {
            Some(ObjectShroud::Shrouded)
        } else if shrouded + fogged == cells.len() {
            None
        } else if shrouded == 0 && fogged == 0 {
            Some(ObjectShroud::Clear)
        } else {
            Some(ObjectShroud::PartialClear)
        }
    }
}

/// An `ActionManager` question a test may answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ActionQuery {
    /// `canDoSpecialPowerAtObject` with the template of this id.
    SpecialPowerAtObject(UnsignedInt),
    HijackVehicle,
    SabotageBuilding,
    ConvertToCarBomb,
}

/// Whether a refused re-entrant call of the reference hook `hook` on `module` is
/// what the reference does, so that the refusal changes nothing: the reference's
/// method is empty for that module (the base class, or an empty override), only
/// other modules act on the hook, the work is client-only, or the module makes up
/// for the call itself. Diagnostics for `SimWorld::refused_dispatches`.
pub fn reentry_is_accounted(hook: &str, module: &str) -> bool {
    const OPEN_CONTAIN: [&str; 3] = ["ParachuteContain", "TransportContain", "OpenContain"];
    match hook {
        // Overridden only by DozerAIUpdate, WorkerAIUpdate and SpyVisionUpdate.
        "onDisabledEdge" => {
            !matches!(module, "DozerAIUpdate" | "WorkerAIUpdate" | "SpyVisionUpdate")
        }
        // `RadarUpgrade` asks only the `RadarUpdate`.
        "extendRadar" => module != "RadarUpdate",
        // `PowerPlantUpgrade` asks only the `PowerPlantUpdate`.
        "extendRods" => module != "PowerPlantUpdate",
        // `FlammableUpdate::tryToIgnite` asks only the `FireSpreadUpdate`.
        "startFireSpreading" => module != "FireSpreadUpdate",
        // `ActiveBody::setAflame` only updates the body's particle systems (client).
        "setAflame" => true,
        // Only an `AutoHealBehavior` takes `undoUpgrade` from a sniped pilot.
        "undoUpgrade" => module != "AutoHealBehavior",
        // The body that is executing gets its veterancy afterwards
        // (`veterancy_level_changed`).
        "onVeterancyLevelChanged" => true,
        // Empty: AutoHealBehavior.h:131, BaseRegenerateUpdate.h:74,
        // FlammableUpdate.h:93, OpenContain.h:123.
        "onHealing" => {
            matches!(module, "AutoHealBehavior" | "BaseRegenerateUpdate" | "FlammableUpdate")
                || OPEN_CONTAIN.contains(&module)
        }
        // Empty: PoisonedBehavior.h:75, AutoHealBehavior.h:132,
        // BaseRegenerateUpdate.h:75, FlammableUpdate.h:94, OpenContain.h:124.
        "onBodyDamageStateChange" => {
            matches!(
                module,
                "PoisonedBehavior" | "AutoHealBehavior" | "BaseRegenerateUpdate" | "FlammableUpdate"
            ) || OPEN_CONTAIN.contains(&module)
        }
        // PoisonedBehavior deals itself DAMAGE_UNRESISTABLE, which its `onDamage`
        // ignores; FlammableUpdate's own flame damage is applied to it afterwards
        // (`attempt_damage_watching`); OpenContain.h:122 is empty. AutoHealBehavior
        // executes only in its own update, and its `onDamage` only sets its wake
        // frame, which the update's return replaces.
        "onDamage" => {
            matches!(module, "PoisonedBehavior" | "FlammableUpdate" | "AutoHealBehavior")
                || OPEN_CONTAIN.contains(&module)
        }
        // OpenContain.h:104 is empty and a body has none; TechBuildingBehavior's own
        // wake-up is applied by its `onDie`, which made the capture.
        "onCapture" => {
            module == "TechBuildingBehavior"
                || module == "GarrisonContain"
                || module.ends_with("Body")
                || OPEN_CONTAIN.contains(&module)
        }
        // Only an `AutoHealBehavior` stops healing.
        "stopHealing" => module != "AutoHealBehavior",
        // The helper refused is the one healing its object's subdual damage: the
        // amount is negative, which `notifySubdualDamage` ignores
        // (SubdualDamageHelper.cpp:81).
        "notifySubdualDamage" => module == "SubdualDamageHelper",
        // BattleBusSlowDeathBehavior kills its object with DEATH_EXTRA_4, which its own
        // die mux excludes (BattleBusSlowDeathBehavior.cpp:253).
        "isDieApplicable" => module == "BattleBusSlowDeathBehavior",
        _ => false,
    }
}

/// Mutable per-match simulation state (`GameLogic`).
pub struct SimWorld {
    pub frame: UnsignedInt,
    pub rng: PrngState,
    /// `TheAI`'s groups.
    pub ai_groups: crate::ai::ai_group::AiGroups,
    pub objects: ObjectArena<ObjectRecord>,
    pub modules: ModuleArena<Box<dyn BehaviorModule>>,
    pub sleepy_updates: SleepyUpdateHeap<ModuleSlot>,
    pub objects_to_destroy: Vec<(ObjectSlot, u32)>,
    pub next_object_id: Int,
    /// Only while a saved object is made: the counter after its id is taken, so that
    /// what its constructor makes gets counter ids, as in the reference.
    pub counter_after_loaded_object: Option<Int>,
    /// `ThePlayerList`.
    pub players: PlayerList,
    pub team_players: BTreeMap<TeamId, Int>,
    /// The teams' relationship overrides.
    pub team_overrides: BTreeMap<TeamId, relations::TeamOverrides>,
    pub team_members: BTreeMap<TeamId, Vec<ObjectSlot>>,
    /// `Team::m_currentWaypoint` of the teams on a waypoint path. The sim's
    /// copy: the one the `TeamFactory` saves does not follow it.
    pub team_waypoints: BTreeMap<TeamId, UnsignedInt>,
    /// `Player::m_playerTeamPrototypes` by player index: each prototype is its team
    /// instances, newest first. Filled by [`SimContext::add_player_team`]; a team
    /// listed nowhere counts as a prototype of its own, after the listed ones.
    pub player_team_prototypes: BTreeMap<Int, Vec<Vec<TeamId>>>,
    pub kills_scored: Vec<(ObjectId, ObjectId)>,
    pub upgrades_recorded: Vec<(TeamId, String)>,
    pub spawned_ocls: Vec<(String, ObjectId, Coord3D, Coord3D)>,
    pub delivered_payloads: Vec<crate::object::ocl_runtime::DeliveredPayloadRecord>,
    pub transferred_object_names: Vec<(ObjectId, ObjectId)>,
    /// The module `attempt_damage_watching` waits for, and the status seen at its turn.
    pub damage_watch: Option<(ModuleSlot, Option<ObjectStatusMaskType>)>,
    pub triggered_fx_lists: Vec<(String, Coord3D)>,
    /// `GameClient::addScorch` calls: position and radius.
    pub scorches: Vec<(Coord3D, Real)>,
    pub triggered_damage_fx: Vec<(String, DamageType, Real, ObjectId, ObjectId)>,
    pub team_is_neutral: BTreeMap<TeamId, Bool>,
    /// `TeamTemplateInfo::m_initialTeamAttitude` of every team.
    pub team_attitudes: BTreeMap<TeamId, AttitudeType>,
    /// The prototype's `m_attackPriorityName` by team instance, once a script gave one.
    pub team_attack_priorities: BTreeMap<TeamId, String>,
    /// `Player::m_ai` of every computer player, by player index.
    pub ai_players: BTreeMap<Int, crate::ai::ai_player::AiPlayer>,
    pub special_power_uses_delay: Bool,
    /// `ScriptEngine::m_toppleDirections`, keyed by the named object's id (objects
    /// have no name yet).
    /// The script engine's named attack priority sets, as the searches for
    /// enemies read them.
    pub attack_priorities: Vec<crate::ai::ai::AttackPriorityInfo>,
    pub script_topple_directions: BTreeMap<ObjectId, Coord3D>,
    /// `BoneFXUpdate::stopAllBoneFX` calls.
    pub bone_fx_stops: Vec<ObjectId>,
    /// "Add cash" floating texts: object, position, amount.
    pub floating_money_texts: Vec<(ObjectId, Coord3D, Int)>,
    /// The `static const UpgradeTemplate*` of `AutoDepositUpdate`: unset until the
    /// first lookup, then its result for good.
    pub auto_deposit_boost_upgrade: Option<Option<UpgradeMaskType>>,
    pub car_bombed_objects: Vec<(ObjectId, ObjectId)>,
    pub hijacked_objects: Vec<(ObjectId, ObjectId)>,
    pub dam_break_events: Vec<ObjectId>,
    pub rebuild_hole_events: Vec<(ObjectId, ObjectId, Real)>,
    pub special_power_triggered_events: Vec<(TeamId, String, ObjectId)>,
    pub special_power_completed_events: Vec<(ObjectId, SpecialPowerType)>,
    pub public_timer_events: Vec<(ObjectId, UnsignedInt, UnsignedInt, Bool)>,
    pub weapon_fires: Vec<(ObjectId, String, Option<ObjectId>, Coord3D)>,
    pub crate_spawns: Vec<(String, ObjectId, Option<ObjectId>)>,
    pub special_ability_events: Vec<(ObjectId, Option<ObjectId>, Option<Coord3D>)>,
    pub cleanup_area_events: Vec<(ObjectId, Coord3D)>,
    pub baikonur_launch_events: Vec<ObjectId>,
    pub stealth_granted: BTreeSet<ObjectId>,
    pub player_inactive: BTreeSet<TeamId>,
    pub demoralized_events: Vec<(ObjectId, UnsignedInt)>,
    pub supply_dropzone_resets: Vec<ObjectId>,
    pub neutral_team_id: TeamId,
    /// Keyed by player index.
    pub tunnel_trackers: BTreeMap<Int, TunnelTrackerState>,
    pub cave_system: CaveSystem<TunnelTrackerState>,
    pub bridge_passable: BTreeMap<ObjectId, Bool>,
    pub mine_detonations: Vec<(ObjectId, ObjectId)>,
    pub projectile_launches: Vec<(ObjectId, Option<ObjectId>, Coord3D)>,
    pub countermeasure_reports: Vec<(ObjectId, ObjectId)>,
    pub parking_reservations: BTreeMap<ObjectId, ObjectId>,
    pub passenger_orders: Vec<(ObjectId, String)>,
    pub slow_death_scale: Real,
    pub hulk_max_lifetime_override: Int,
    /// `GameLogic::m_rankLevelLimit`: reset to 1000 for every game, set by a script.
    pub rank_level_limit: Int,
    /// `GameLogic::isInSinglePlayerGame`: a campaign or challenge mission, never a skirmish, a
    /// multiplayer game or a replay.
    pub single_player_game: Bool,
    /// `ScriptEngine::m_objectsShouldReceiveDifficultyBonus`, which a new object follows.
    pub objects_should_receive_difficulty_bonus: Bool,
    /// What `Team::updateState` asks of each member for one team: whether it sees an enemy,
    /// worked out by the scripts' world just before the team updates.
    pub team_sightings: BTreeMap<ObjectId, bool>,
    pub deselected_objects: Vec<(ObjectId, UnsignedShort, Bool)>,
    /// `BuildAssistant::m_sellList`, newest first.
    pub sell_list: Vec<crate::player::build_assistant::ObjectSellInfo>,
    /// `Player::m_currentSelection` and `m_squads` as orders keep them, by player
    /// index.
    pub player_squads: BTreeMap<Int, crate::player::squad::PlayerSquads>,
    pub stealth_detected_events: Vec<(ObjectId, UnsignedInt)>,
    /// `TheAI->pathfinder()`'s map. `None` in a world without one; footprint
    /// calls then only record membership.
    pub pathfinder: Option<Box<crate::pathfinder::Pathfinder>>,
    /// Footprints registered by `createAWallFromMyFootprint`.
    pub pathfind_walls: BTreeSet<ObjectId>,
    /// The detonations `record_weapon_fire` logged: source, weapon, position, extra bonus flags.
    pub projectile_detonations: Vec<(ObjectId, String, Coord3D, UnsignedInt)>,
    /// Set only by differential suites whose C++ oracle replaces `fireWeaponTemplate`.
    pub weapon_templates_stubbed: bool,
    pub weapon_store_state: WeaponStoreState,
    pub slaved_die_notifications: Vec<ObjectId>,
    pub ai_exit_orders: Vec<(ObjectId, ObjectId, CommandSourceType)>,
    pub ai_commands: Vec<(ObjectId, String)>,
    /// `GameLogic::m_drawIconUI`.
    pub draw_icon_ui: Bool,
    /// `GameLogic::selectObject` calls: object, new selection, player mask, local.
    pub selected_objects: Vec<(ObjectId, Bool, UnsignedShort, Bool)>,
    /// What each object's weapons answer where a test sets it; without an entry the
    /// object's weapon sets are asked.
    pub attack_abilities: BTreeMap<ObjectId, AttackAbility>,
    pub exit_path_orders: Vec<ExitPathOrder>,
    /// The exit order of a jet leaving the airfield module that is running.
    pub pending_jet_exit: Option<(ObjectSlot, AiCommandParms)>,
    /// Pristine model bones by template name and bone prefix, as a model loader would
    /// report them. No entry means the model has no such bones.
    pub pristine_bones: BTreeMap<(String, String), Vec<Matrix3D>>,
    /// Not saved, as the reference keeps these in its module data.
    pub attach_bone_offsets: crate::object::model_bones::AttachBoneOffsets,
    pub pathfind_map_objects: BTreeSet<ObjectId>,
    pub pathfind_goals: BTreeMap<ObjectId, (Coord3D, PathfindLayerEnum)>,
    pub blocked_pathfind_cells: BTreeMap<(Int, Int, Int), PathfindCellType>,
    pub valid_movement_terrain_override: Option<Bool>,
    pub map_extent_hi: Coord3D,
    /// `ThePartitionManager`'s cell grid. Sized by [`SimContext::init_partition`].
    pub partition: PartitionGrid,
    /// `TheRadar`.
    pub radar: crate::player::radar::Radar,
    /// `ThePlayerList->getLocalPlayer()` index (only used for apparent-controller visuals).
    pub local_player_index: Int,
    /// The local player's `MSG_ENABLE_RETALIATION_MODE` on its way to the command
    /// list: the player and the mode. Not saved.
    pub pending_retaliation_mode: Option<(Int, Bool)>,
    /// `Player::getDefaultTeam()` by player index.
    pub player_default_teams: BTreeMap<Int, TeamId>,
    /// `TheVictoryConditions`: neither saved nor in a CRC.
    pub victory_conditions: crate::scripts::victory_conditions::VictoryConditions,
    /// `Team::m_commonAttackTarget` of the teams whose prototype attacks a common
    /// target; other teams have no entry. Filled by `sync_teams`.
    pub team_common_targets: BTreeMap<TeamId, ObjectId>,
    /// `Team::m_commonAttackTarget` of the other teams.
    pub team_guard_targets: BTreeMap<TeamId, ObjectId>,
    /// A test's `ActionManager` answers: (actor, target, question) it allows.
    /// `None`, as in every game, asks the ported checks instead.
    pub action_permissions: Option<BTreeSet<(ObjectId, ObjectId, ActionQuery)>>,
    /// `GameLogic::m_controlBarOverrides`: (command set, slot) to button.
    pub control_bar_overrides: BTreeMap<ControlBarOverrideKey, Option<CommandButtonId>>,
    /// Skill points awarded by modules, by player index.
    pub skill_points_awarded: BTreeMap<Int, Int>,
    /// `GameLogic::m_thingTemplateBuildableOverrides` by template name.
    pub buildable_overrides: BTreeMap<String, crate::object::thing_template::BuildableStatus>,
    /// `GameLogic::getSuperweaponRestriction`.
    pub superweapon_restriction: UnsignedShort,
    /// `ScriptEngine::getGlobalDifficulty`, a `GameDifficulty`: easy 0, normal 1, hard 2.
    pub global_difficulty: Int,
    /// `GameLogic::isScoringEnabled`.
    pub scoring_enabled: Bool,
    /// `ScriptEngine::notifyOfCompletedUpgrade`: player index, upgrade, source object.
    pub completed_upgrades: Vec<(Int, String, ObjectId)>,
    /// `ScriptEngine::m_frameObjectCountChanged`, as far as production sets it.
    pub object_count_changed_frame: UnsignedInt,
    /// `GameLogic::m_frameObjectsChangedTriggerAreas`.
    pub trigger_areas_changed_frame: UnsignedInt,
    /// `AIPlayer::onUnitProduced` calls (factory, unit), as logged; the AI player's own
    /// work is `ai::ai_team_queue::on_unit_produced_in_sim`.
    pub units_produced: Vec<(ObjectId, ObjectId)>,
    /// `(obj_id, old_team, new_team)` from same-player team transfers in `SimContext`.
    pub pending_team_member_moves: Vec<(ObjectId, TeamId, TeamId)>,
    /// The members a destroyed team still held (`~Team` gives each `setTeam(nullptr)`), with
    /// the team: the frame hands them no team once the player lists are done
    /// ([`SimContext::detach_destroyed_team_members`]).
    pub detached_team_members: Vec<(ObjectId, TeamId)>,
    /// `Team::m_enteredOrExited` of the teams, until their next `updateState`.
    pub teams_entered_exited: Vec<TeamId>,
    /// `Drawable::m_captionText` of the objects `MSG_SET_BEACON_TEXT` named. The
    /// drawable is the client's; the message reaches it through the logic, so the
    /// client reads the text back here. In no CRC.
    pub drawable_captions: BTreeMap<ObjectId, String>,
    /// The beacons `BeaconClientUpdate::hideBeacon` hid for the local player
    /// (`MSG_REMOVE_BEACON` of a teammate's beacon). In no CRC.
    pub hidden_beacons: BTreeSet<ObjectId>,
    /// What `GameLogic::onPlaceBeacon` tells the client, in order, until the client takes it.
    /// In no CRC.
    pub beacon_events: Vec<BeaconEvent>,
    /// What the radar's callers tell the player beside an event (message, sound, EVA line), in
    /// order, until the client has read the frame. In no CRC and no save.
    pub radar_feedback: Vec<radar_objects::RadarFeedback>,
    /// `(player, structure_id)` structures completed synchronously during step 10.
    pub pending_structures_produced: Vec<(Int, ObjectId)>,
    /// `(script_name, calling_team)` deferred script actions from `create_inactive_team`
    /// or `build_specific_ai_team` when invoked from inside `ScriptEngine`.
    pub pending_team_actions: Vec<(String, Option<TeamId>)>,
    /// Diagnostics only, outside the CRC and the save: how often
    /// [`SimContext::dispatch_module`] refused a call because the module was already
    /// executing, by `(site, refused module, innermost executing module)`. The site is
    /// the reference hook named by [`SimContext::dispatch_hook`], else `file:line`.
    /// The reference re-enters the object there, so every count not
    /// [`reentry_is_accounted`] is a place where the port may differ.
    pub refused_dispatches: BTreeMap<(String, String, String), u64>,
    /// Diagnostics only: the modules `dispatch_module` has taken out, innermost last,
    /// with their names, so that a refusal can name the module it refused.
    pub dispatch_stack: Vec<(ModuleSlot, NameKeyType)>,
}

impl Default for SimWorld {
    fn default() -> Self {
        Self::new()
    }
}

impl SimWorld {
    pub fn new() -> Self {
        Self {
            frame: 1,
            rng: PrngState::new(),
            objects: ObjectArena::new(),
            modules: ModuleArena::new(),
            sleepy_updates: SleepyUpdateHeap::new(),
            objects_to_destroy: Vec::new(),
            next_object_id: 1,
            counter_after_loaded_object: None,
            ai_groups: Default::default(),
            players: PlayerList::default(),
            team_players: BTreeMap::new(),
            team_overrides: BTreeMap::new(),
            team_members: BTreeMap::new(),
            team_waypoints: BTreeMap::new(),
            player_team_prototypes: BTreeMap::new(),
            kills_scored: Vec::new(),
            upgrades_recorded: Vec::new(),
            spawned_ocls: Vec::new(),
            delivered_payloads: Vec::new(),
            transferred_object_names: Vec::new(),
            damage_watch: None,
            triggered_fx_lists: Vec::new(),
            scorches: Vec::new(),
            triggered_damage_fx: Vec::new(),
            team_is_neutral: BTreeMap::new(),
            team_attitudes: BTreeMap::new(),
            team_attack_priorities: BTreeMap::new(),
            ai_players: BTreeMap::new(),
            special_power_uses_delay: TRUE,
            attack_priorities: Vec::new(),
            script_topple_directions: BTreeMap::new(),
            bone_fx_stops: Vec::new(),
            floating_money_texts: Vec::new(),
            auto_deposit_boost_upgrade: None,
            car_bombed_objects: Vec::new(),
            hijacked_objects: Vec::new(),
            dam_break_events: Vec::new(),
            rebuild_hole_events: Vec::new(),
            special_power_triggered_events: Vec::new(),
            special_power_completed_events: Vec::new(),
            public_timer_events: Vec::new(),
            weapon_fires: Vec::new(),
            crate_spawns: Vec::new(),
            special_ability_events: Vec::new(),
            cleanup_area_events: Vec::new(),
            baikonur_launch_events: Vec::new(),
            stealth_granted: BTreeSet::new(),
            player_inactive: BTreeSet::new(),
            demoralized_events: Vec::new(),
            supply_dropzone_resets: Vec::new(),
            neutral_team_id: TeamId(0),
            tunnel_trackers: BTreeMap::new(),
            cave_system: CaveSystem::new(),
            bridge_passable: BTreeMap::new(),
            mine_detonations: Vec::new(),
            projectile_launches: Vec::new(),
            countermeasure_reports: Vec::new(),
            parking_reservations: BTreeMap::new(),
            passenger_orders: Vec::new(),
            slow_death_scale: 1.0,
            hulk_max_lifetime_override: -1,
            rank_level_limit: 1000,
            single_player_game: FALSE,
            objects_should_receive_difficulty_bonus: TRUE,
            team_sightings: BTreeMap::new(),
            deselected_objects: Vec::new(),
            sell_list: Vec::new(),
            player_squads: BTreeMap::new(),
            stealth_detected_events: Vec::new(),
            pathfinder: None,
            pathfind_walls: BTreeSet::new(),
            projectile_detonations: Vec::new(),
            weapon_templates_stubbed: false,
            weapon_store_state: WeaponStoreState::default(),
            slaved_die_notifications: Vec::new(),
            ai_exit_orders: Vec::new(),
            ai_commands: Vec::new(),
            draw_icon_ui: TRUE,
            selected_objects: Vec::new(),
            attack_abilities: BTreeMap::new(),
            exit_path_orders: Vec::new(),
            pending_jet_exit: None,
            pristine_bones: BTreeMap::new(),
            attach_bone_offsets: Default::default(),
            pathfind_map_objects: BTreeSet::new(),
            pathfind_goals: BTreeMap::new(),
            blocked_pathfind_cells: BTreeMap::new(),
            valid_movement_terrain_override: None,
            map_extent_hi: Coord3D::new(1000.0, 1000.0, 100.0),
            radar: crate::player::radar::Radar::new(),
            partition: PartitionGrid::new(
                DEFAULT_PARTITION_CELL_SIZE,
                Region3D {
                    lo: Coord3D::new(0.0, 0.0, 0.0),
                    hi: Coord3D::new(1000.0, 1000.0, 100.0),
                },
            ),
            local_player_index: 0,
            pending_retaliation_mode: None,
            player_default_teams: BTreeMap::new(),
            victory_conditions: Default::default(),
            team_common_targets: BTreeMap::new(),
            team_guard_targets: BTreeMap::new(),
            action_permissions: None,
            control_bar_overrides: BTreeMap::new(),
            skill_points_awarded: BTreeMap::new(),
            buildable_overrides: BTreeMap::new(),
            superweapon_restriction: 0,
            global_difficulty: 1,
            scoring_enabled: TRUE,
            completed_upgrades: Vec::new(),
            object_count_changed_frame: 0,
            trigger_areas_changed_frame: 0,
            units_produced: Vec::new(),
            pending_team_member_moves: Vec::new(),
            detached_team_members: Vec::new(),
            teams_entered_exited: Vec::new(),
            drawable_captions: BTreeMap::new(),
            hidden_beacons: BTreeSet::new(),
            beacon_events: Vec::new(),
            radar_feedback: Vec::new(),
            pending_structures_produced: Vec::new(),
            pending_team_actions: Vec::new(),
            refused_dispatches: BTreeMap::new(),
            dispatch_stack: Vec::new(),
        }
    }

    pub fn allocate_object_id(&mut self) -> ObjectId {
        let id = ObjectId(self.next_object_id);
        self.next_object_id = self.next_object_id.wrapping_add(1);
        if self.next_object_id <= 0 {
            self.next_object_id = 1;
        }
        if let Some(next) = self.counter_after_loaded_object.take() {
            self.next_object_id = next;
        }
        id
    }

    /// Allocates `module` into [`Self::modules`], links it to `obj_slot`, and pushes any
    /// `UPDATE` facet into [`Self::sleepy_updates`] if the object is linked in the world list.
    pub fn attach_module(
        &mut self,
        obj_slot: ObjectSlot,
        tag_key: NameKeyType,
        data_id: ModuleDataId,
        facet_mask: FacetMask,
        phase: SleepyUpdatePhase,
        module: Box<dyn BehaviorModule>,
    ) -> ModuleSlot {
        let initial_sidecar = module.sync_sidecar();
        let passes_weapon_bonus = module
            .as_contain()
            .map_or(FALSE, |c| c.is_weapon_bonus_passed_to_passengers());
        let owner_id = self.objects.id_of(obj_slot).unwrap_or(ObjectId::INVALID);
        let mut meta = ModuleMeta::new(obj_slot, owner_id, tag_key, data_id, facet_mask, phase);
        meta.sidecar = initial_sidecar;
        let mod_slot = self.modules.allocate(meta, module);

        if let Some(obj) = self.objects.get_mut(obj_slot) {
            obj.behaviors.push((mod_slot, facet_mask));
            if facet_mask.contains(FacetMask::BODY) && obj.body_slot.is_none() {
                obj.body_slot = Some(mod_slot);
            }
            if facet_mask.contains(FacetMask::CONTAIN) && obj.contain_slot.is_none() {
                obj.contain_slot = Some(mod_slot);
                obj.contain_passes_weapon_bonus = passes_weapon_bonus;
            }
            if facet_mask.contains(FacetMask::STEALTH_UPDATE) && obj.stealth_slot.is_none() {
                obj.stealth_slot = Some(mod_slot);
            }
            if facet_mask.contains(FacetMask::AI_UPDATE) && obj.ai_slot.is_none() {
                obj.ai_slot = Some(mod_slot);
            }
            if facet_mask.contains(FacetMask::PHYSICS_UPDATE) && obj.physics_slot.is_none() {
                obj.physics_slot = Some(mod_slot);
            }
            if facet_mask.contains(FacetMask::BRIDGE_BEHAVIOR) && obj.bridge_slot.is_none() {
                obj.bridge_slot = Some(mod_slot);
            }
            if facet_mask.contains(FacetMask::BRIDGE_TOWER) && obj.bridge_tower_slot.is_none() {
                obj.bridge_tower_slot = Some(mod_slot);
            }
            if facet_mask.contains(FacetMask::BRIDGE_SCAFFOLD)
                && obj.bridge_scaffold_slot.is_none()
            {
                obj.bridge_scaffold_slot = Some(mod_slot);
            }
            if facet_mask.contains(FacetMask::PARKING_PLACE) && obj.parking_slot.is_none() {
                obj.parking_slot = Some(mod_slot);
            }
            if facet_mask.contains(FacetMask::SPAWN_BEHAVIOR) && obj.spawn_slot.is_none() {
                obj.spawn_slot = Some(mod_slot);
            }
            if facet_mask.contains(FacetMask::PROJECTILE_UPDATE) && obj.projectile_slot.is_none() {
                obj.projectile_slot = Some(mod_slot);
            }
            if facet_mask.contains(FacetMask::COUNTERMEASURES) && obj.countermeasures_slot.is_none()
            {
                obj.countermeasures_slot = Some(mod_slot);
            }
            // `getObjectExitInterface` asks the update modules first; a container's exit
            // is reached through `contain_slot` when there is none.
            if facet_mask.contains(FacetMask::EXIT_INTERFACE)
                && !facet_mask.contains(FacetMask::CONTAIN)
                && obj.exit_slot.is_none()
            {
                obj.exit_slot = Some(mod_slot);
            }
            if facet_mask.contains(FacetMask::REBUILD_HOLE) && obj.rebuild_hole_slot.is_none() {
                obj.rebuild_hole_slot = Some(mod_slot);
            }
            if facet_mask.contains(FacetMask::OVERCHARGE) && obj.overcharge_slot.is_none() {
                obj.overcharge_slot = Some(mod_slot);
            }
            if facet_mask.contains(FacetMask::LAND_MINE) && obj.land_mine_slot.is_none() {
                obj.land_mine_slot = Some(mod_slot);
            }
            if facet_mask.contains(FacetMask::CAVE_INTERFACE) && obj.cave_slot.is_none() {
                obj.cave_slot = Some(mod_slot);
            }
            if facet_mask.contains(FacetMask::SLAVED_UPDATE) && obj.slaved_slot.is_none() {
                obj.slaved_slot = Some(mod_slot);
            }
        }

        if facet_mask.contains(FacetMask::UPDATE) && self.objects.is_in_world_list(obj_slot) {
            self.sleepy_updates
                .register_update_module(&mut self.modules, mod_slot, self.frame);
        }

        mod_slot
    }

    /// Enqueues `(slot, generation)` for Step 15a destruction (`GameLogic::m_objectsToDestroy`).
    pub fn enqueue_destroy(&mut self, slot: ObjectSlot) {
        if let Some(gen_id) = self.objects.generation(slot) {
            if !self
                .objects_to_destroy
                .iter()
                .any(|&(s, g)| s == slot && g == gen_id)
            {
                self.objects_to_destroy.push((slot, gen_id));
            }
        }
    }

    /// Prepends `slot` to `team`'s member list (`Team::prependTo_TeamMemberList`).
    pub fn team_member_prepend(&mut self, team: TeamId, slot: ObjectSlot) {
        let list = self.team_members.entry(team).or_default();
        list.retain(|&s| s != slot);
        list.insert(0, slot);
    }

    /// Removes `slot` from `team`'s member list (`Team::removeFrom_TeamMemberList`).
    pub fn team_member_remove(&mut self, team: TeamId, slot: ObjectSlot) {
        if let Some(list) = self.team_members.get_mut(&team) {
            list.retain(|&s| s != slot);
        }
    }
}

/// The client's half of `GameLogic::onPlaceBeacon`: the in game messages, sounds and radar event
/// it raises. `pos` is where the beacon was asked for, moved to the map's edge when it was off it.
#[derive(Debug, Clone, PartialEq)]
pub enum BeaconEvent {
    /// The player is at `MaxBeaconsPerPlayer` and is the local player: `GUI:TooManyBeacons` and
    /// the `BeaconPlacementFailed` sound.
    TooMany { player: Int, pos: Coord3D },
    /// No template, or the player was defeated: `GUI:BeaconPlacementFailed` and the sound.
    PlacementFailed { player: Int, pos: Coord3D },
    /// A beacon of the local player or a teammate (or any, for an observer): `GUI:BeaconPlaced`
    /// with the player's name, the `BeaconPlaced` sound, a radar information event and, for an
    /// ally of the local player (`eva`), `EVA_BeaconDetected`.
    Placed {
        player: Int,
        beacon: ObjectId,
        pos: Coord3D,
        eva: bool,
    },
}

/// Top-level three-layer simulation context (`RulesRegistry` + `SimWorld` + `ClientSink`).
pub struct SimContext {
    pub rules: RulesRegistry,
    pub world: SimWorld,
    pub terrain: Box<dyn ThingTerrainAccess>,
    pub client: Box<dyn ClientSink>,
    /// The path queue of a world without a pathfinder.
    pub paths: Box<dyn PathServices>,
    /// What the unit AI asks of the pathfinder where the world has none; a test sets a tape.
    pub ai_seams: SharedAiSeams,
}

impl Default for SimContext {
    fn default() -> Self {
        Self::new()
    }
}

impl SimContext {
    pub fn new() -> Self {
        Self {
            rules: RulesRegistry::new(),
            world: SimWorld::new(),
            terrain: Box::new(FlatTerrain),
            client: Box::new(NoopClientSink),
            paths: Box::new(NoPathServices),
            ai_seams: crate::ai::seams::shared(crate::ai::seams::CountedNoAiSeams::default()),
        }
    }

    /// Resolves the controlling player index for `team_id` (`team_players` override or `team_id.0`).
    #[inline]
    fn player_index_for_team(&self, team_id: TeamId) -> Int {
        self.world
            .team_players
            .get(&team_id)
            .copied()
            .unwrap_or(team_id.0)
    }

    /// Every `ResourceGatheringManager`, last player first.
    fn each_resource_manager(&mut self, mut add: impl FnMut(&mut Player)) {
        for index in (0..MAX_PLAYER_COUNT as Int).rev() {
            if let Some(p) = self.world.players.player_mut(index) {
                if p.has_economy_trackers {
                    add(p);
                }
            }
        }
    }

    /// `Object::setCustomIndicatorColor` (the drawable's `changedTeam` is the client's).
    pub fn set_custom_indicator_color(&mut self, slot: ObjectSlot, color: Int) {
        if let Some(obj) = self.world.objects.get_mut(slot) {
            if obj.indicator_color != color {
                obj.indicator_color = color;
            }
        }
    }

    /// `Object::removeCustomIndicatorColor`.
    pub fn remove_custom_indicator_color(&mut self, slot: ObjectSlot) {
        self.set_custom_indicator_color(slot, 0);
    }

    /// `Object::hasCustomIndicatorColor`.
    pub fn has_custom_indicator_color(&self, slot: ObjectSlot) -> bool {
        self.world.objects.get(slot).is_some_and(|o| o.indicator_color != 0)
    }

    /// `ScriptEngine::transferObjectName`'s colour: a name handed to a new object takes the old
    /// object's custom indicator colour, or loses any of its own.
    pub fn copy_custom_indicator_color(&mut self, from: ObjectSlot, to: ObjectSlot) {
        match self.world.objects.get(from).map(|o| o.indicator_color) {
            Some(color) if color != 0 => self.set_custom_indicator_color(to, color),
            _ => self.remove_custom_indicator_color(to),
        }
    }

    /// `Object::setReceivingDifficultyBonus`, with `Player::friend_applyDifficultyBonusesForObject`:
    /// a single player game scales the health and sets the solo weapon bonus of the player's
    /// type and difficulty.
    pub fn set_receiving_difficulty_bonus(&mut self, slot: ObjectSlot, receive: Bool) {
        let Some(obj) = self.world.objects.get_mut(slot) else {
            return;
        };
        if receive == obj.is_receiving_difficulty_bonus {
            return;
        }
        obj.is_receiving_difficulty_bonus = receive;
        if self.world.single_player_game == FALSE {
            return;
        }
        let team = obj.team_id;
        let difficulty = <Self as SimView>::player_difficulty_of(self, slot).clamp(0, 2) as usize;
        let player_type = self
            .player_of_member(team)
            .map_or(PlayerType::Human, |p| p.player_type) as usize;
        let factor = self.rules.global_data.solo_player_health_bonus_for_difficulty[player_type]
            [difficulty];
        if factor != 1.0 {
            let max = <Self as SimView>::object_max_health(self, slot);
            let new_max = if receive != FALSE { max * factor } else { max / factor };
            <Self as SimApi>::set_max_health(self, slot, new_max, MaxHealthChangeType::PreserveRatio);
        }
        let cond = [
            [
                WeaponBonusConditionType::SoloHumanEasy,
                WeaponBonusConditionType::SoloHumanNormal,
                WeaponBonusConditionType::SoloHumanHard,
            ],
            [
                WeaponBonusConditionType::SoloAiEasy,
                WeaponBonusConditionType::SoloAiNormal,
                WeaponBonusConditionType::SoloAiHard,
            ],
        ][player_type][difficulty];
        if receive != FALSE {
            <Self as SimApi>::set_weapon_bonus_condition(self, slot, cond);
        } else {
            <Self as SimApi>::clear_weapon_bonus_condition(self, slot, cond);
        }
    }

    /// `ScriptActions::doNamedSetBoobytrapped` for one victim: a charge of `template` on the
    /// victim's team, put at a random spot on the perimeter of the victim's footprint and
    /// armed on it (`StickyBombUpdate::initStickyBomb`). Gives the charge.
    pub fn boobytrap_object(&mut self, template: ThingTemplateId, victim: ObjectSlot) -> Option<ObjectSlot> {
        let (team, geometry) = self.world.objects.get(victim).map(|o| (o.team_id, o.geometry.clone()))?;
        let charge = self.spawn_object(template, team, Coord3D::default(), 0.0);
        self.update_upgrade_modules(charge);
        let mut found = None;
        for ms in self.behavior_slots(charge) {
            if self.dispatch_module(ms, |m, _, _| m.as_sticky_bomb_mut().is_some()) == Ok(true) {
                found = Some(ms);
                break;
            }
        }
        let ms = found?;
        // The charge is put randomly on the outside of the perimeter, then taken to the world.
        let mut pos = Coord3D::default();
        geometry.make_random_offset_on_perimeter(&mut pos, &mut self.world.rng);
        let pos = self.world.objects.get(victim)?.thing.transform_point(&pos);
        let _ = self.dispatch_module(ms, |m, sim, ctx| {
            if let Some(f) = m.as_sticky_bomb_mut() {
                f.init_sticky_bomb_with(sim, ctx, victim, None, Some(pos));
            }
        });
        Some(charge)
    }

    /// The player `Object::getRelationship` takes a member of `team_id` for.
    pub(crate) fn player_of_member(&self, team_id: TeamId) -> Option<&Player> {
        self.world.players.player(self.player_index_for_team(team_id))
    }

    /// The test's answers for this object's weapons, if it gave any.
    fn scripted_attack_ability(&self, owner: ObjectSlot) -> Option<AttackAbility> {
        let id = self.world.objects.id_of(owner)?;
        self.world.attack_abilities.get(&id).copied()
    }

    /// `aiDoCommand` for a caller outside the world (`AIGroup`). `false` for an
    /// object without a resident AI module.
    pub(crate) fn deliver_ai_command(&mut self, owner: ObjectSlot, parms: AiCommandParms) -> bool {
        self.call_ai(owner, &AiCall::Command(parms))
    }

    /// `AIUpdateInterface::joinTeam` from the AI player ready-team transition.
    pub fn ai_join_team(&mut self, owner: ObjectSlot) {
        let _ = self.call_ai(owner, &AiCall::JoinTeam);
    }

    /// `AIUpdateInterface::aiDock` from `AIPlayer::onUnitProduced` / `queueSupplyTruck`.
    pub fn ai_dock(
        &mut self,
        owner: ObjectSlot,
        target_id: ObjectId,
        cmd_source: CommandSourceType,
    ) {
        let mut parms = AiCommandParms::new(AiCommandType::Dock, cmd_source);
        parms.obj = Some(target_id);
        let _ = self.deliver_ai_command(owner, parms);
    }

    /// The first lines of `Object::setTeam`: `team`, or the neutral player's default team
    /// (player 0) if `team`'s controlling player is not `isPlayerActive`.
    fn team_unless_player_inactive(&self, team: TeamId) -> TeamId {
        let inactive = self
            .controlling_player(team)
            .and_then(|index| self.world.players.player(index))
            .is_some_and(|p| p.observer || p.is_dead);
        if !inactive {
            return team;
        }
        self.world
            .players
            .player(0)
            .and_then(|neutral| neutral.default_team)
            .unwrap_or(team)
    }

    /// `Object::setTeam` between two teams of the SAME controlling player. All of it
    /// runs, `onCapture` included: only the orders `onCapture` gives a unit are for a
    /// change of player.
    ///
    /// A team whose player is an observer or dead is not joined: `Object::setTeam`
    /// gives the object to the neutral player's default team instead, so that a dead
    /// player's teams get no new units.
    pub fn set_object_team_same_player(&mut self, owner: ObjectSlot, new_team: TeamId) {
        let new_team = self.team_unless_player_inactive(new_team);
        let Some((old_team, obj_id)) = self.world.objects.get(owner).map(|o| (o.team_id, o.id))
        else {
            return;
        };
        if old_team == new_team {
            return;
        }
        // Queued before the capture, so that moves its modules make come after.
        self.world
            .pending_team_member_moves
            .push((obj_id, old_team, new_team));
        SimApi::capture_object(self, owner, new_team);
    }

    /// What `Object::setOrRestoreTeam` gives a unit from its new team's prototype:
    /// `m_initialTeamAttitude`, then the attack priority set if the team has one.
    fn adopt_team_orders(&mut self, owner: ObjectSlot) {
        let team = self.world.objects.get(owner).map(|o| o.team_id);
        if let Some(&attitude) = team.and_then(|t| self.world.team_attitudes.get(&t)) {
            self.write_ai_attitude(owner, attitude);
        }
        let Some(name) = team
            .and_then(|t| self.world.team_attack_priorities.get(&t))
            .filter(|&name| SimView::attack_priority_set(self, name).is_some())
            .cloned()
        else {
            return;
        };
        let ai = self.world.objects.get(owner).and_then(|o| o.ai_slot);
        if let Some(ai) = ai
            .and_then(|ms| self.world.modules.payload_mut(ms))
            .and_then(|m| m.as_any_mut())
            .and_then(|a| a.downcast_mut::<crate::modules::update::ai_update::AiUpdate>())
        {
            ai.attack_info = name;
        }
    }

    /// `AIUpdateInterface::setAttitude`.
    pub(crate) fn write_ai_attitude(&mut self, owner: ObjectSlot, attitude: AttitudeType) {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        obj.ai_attitude = attitude;
        let Some(ai_ms) = obj.ai_slot else {
            return;
        };
        if let Some(ai) = self
            .resident_state_mut(ai_ms)
            .and_then(|state| state.downcast_mut::<AiUpdate>())
        {
            ai.attitude = attitude;
        } else if !self.world.modules.is_executing(ai_ms) {
            let _ = self.dispatch_module(ai_ms, |m, _, _| {
                if let Some(ai) = m.as_ai_mut() {
                    ai.set_attitude(attitude);
                }
            });
        }
    }

    /// Delivers `call` to the owner's AI if that is a resident module with a
    /// command entry. `false` for module stand-ins.
    pub(crate) fn call_ai(&mut self, owner: ObjectSlot, call: &AiCall) -> bool {
        let Some(ms) = self.world.objects.get(owner).and_then(|o| o.ai_slot) else {
            return false;
        };
        let Some(entry) = self
            .world
            .modules
            .payload(ms)
            .and_then(|m| m.ai_call_entry())
        else {
            return false;
        };
        let ctx = self.world.modules.meta(ms).context(ms);
        entry(self, ctx, call);
        true
    }

    /// The projectile entry of a resident AI module; `None` when the module in `ms`
    /// is not one.
    fn call_ai_projectile(&mut self, ms: ModuleSlot, call: &ProjectileCall<'_>) -> Option<Bool> {
        let entry = self
            .world
            .modules
            .payload(ms)
            .and_then(|m| m.ai_projectile_entry())?;
        let ctx = self.world.modules.meta(ms).context(ms);
        Some(entry(self, ctx, call))
    }

    /// [`Self::call_ai`] with a command.
    fn command_ai(
        &mut self,
        owner: ObjectSlot,
        cmd: AiCommandType,
        cmd_source: CommandSourceType,
        fill: impl FnOnce(&SimContext, &mut AiCommandParms),
    ) -> bool {
        let mut parms = AiCommandParms::new(cmd, cmd_source);
        fill(self, &mut parms);
        self.call_ai(owner, &AiCall::Command(parms))
    }

    /// Records an order and sends it to a resident AI. `false`, and nothing
    /// done, for an object with a stand-in record in place of an AI module.
    fn resident_order(
        &mut self,
        owner: ObjectSlot,
        order: &str,
        cmd: AiCommandType,
        cmd_source: CommandSourceType,
        fill: impl FnOnce(&SimContext, &mut AiCommandParms),
    ) -> bool {
        let Some((obj_id, ms)) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.ai_slot.map(|ms| (o.id, ms)))
        else {
            return false;
        };
        let resident = self
            .world
            .modules
            .payload(ms)
            .and_then(|m| m.ai_call_entry())
            .is_some();
        if !resident {
            return false;
        }
        self.world.ai_commands.push((obj_id, order.to_owned()));
        self.command_ai(owner, cmd, cmd_source, fill)
    }

    /// Sends an order to the owner's AI module, which is where the AI port reacts to it.
    #[track_caller]
    fn order_ai(
        &mut self,
        owner: ObjectSlot,
        order: &str,
        f: impl FnOnce(&mut dyn AiUpdateFacet, &mut dyn SimApi, ModuleContext),
    ) {
        let Some((obj_id, ai_ms)) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.ai_slot.map(|ms| (o.id, ms)))
        else {
            return;
        };
        self.world.ai_commands.push((obj_id, order.to_owned()));
        if !self.world.modules.is_executing(ai_ms) {
            let _ = self.dispatch_module(ai_ms, |m, sim, ctx| {
                if let Some(ai) = m.as_ai_mut() {
                    f(ai, sim, ctx);
                }
            });
        }
    }

    /// Runs `f` on the spawn behavior of an object whose spawns are its weapons.
    #[track_caller]
    fn with_weapon_slaves(
        &mut self,
        owner: ObjectSlot,
        f: impl FnOnce(&mut dyn SpawnBehaviorFacet, &mut dyn SimApi),
    ) {
        if self.object_is_kind_of(owner, KindOfType::SpawnsAreTheWeapons) == FALSE {
            return;
        }
        let Some(ss) = self.world.objects.get(owner).and_then(|o| o.spawn_slot) else {
            return;
        };
        if !self.world.modules.is_executing(ss) {
            let _ = self.dispatch_module(ss, |m, sim, _| {
                if let Some(s) = m.as_spawn_behavior_mut() {
                    f(s, sim);
                }
            });
        }
    }

    /// The `AutoDepositUpdate` part of `Player::becomingTeamMember(obj, true)`.
    fn award_capture_bonus(&mut self, owner: ObjectSlot) {
        if self.is_neutral_controlled(owner) != FALSE {
            return;
        }
        // `findUpdateModule("AutoDepositUpdate")`.
        let Some(ms) = self.module_by_name(owner, "AutoDepositUpdate") else {
            return;
        };
        let _ = self.dispatch_module(ms, |m, sim, ctx| {
            if let Some(deposit) = m.as_auto_deposit_mut() {
                deposit.award_initial_capture_bonus(sim, ctx);
            }
        });
    }

    /// `Object::findModule` by module name.
    pub(crate) fn module_by_name(&mut self, owner: ObjectSlot, name: &str) -> Option<ModuleSlot> {
        let key = self.rules.name_keys.name_to_key(name);
        self.behavior_slots(owner).into_iter().find(|&ms| {
            self.world
                .modules
                .payload(ms)
                .is_some_and(|p| p.module_name_key() == key)
        })
    }

    /// `Object::getControllingPlayer` of a member of `team_id`; a null `Team*` has none.
    pub(crate) fn controlling_player(&self, team_id: TeamId) -> Option<Int> {
        (team_id != TeamId::INVALID).then(|| self.player_index_for_team(team_id))
    }

    /// Records the player of a team, and with it `Object::isNeutralControlled`.
    fn assign_team_player(&mut self, team_id: TeamId, player_idx: Int) {
        let neutral = self.player_index_for_team(self.world.neutral_team_id);
        self.world.team_players.insert(team_id, player_idx);
        self.world
            .team_is_neutral
            .insert(team_id, Bool::from(player_idx == neutral));
    }

    /// The player's team prototypes in `Player::m_playerTeamPrototypes` order. Teams
    /// that are in no list follow: the default team first, then by id.
    fn player_prototypes(&self, player_idx: Int) -> Vec<Vec<TeamId>> {
        let owned = |team: TeamId| self.player_index_for_team(team) == player_idx;
        let listed: BTreeSet<TeamId> = self
            .world
            .player_team_prototypes
            .values()
            .flatten()
            .flatten()
            .copied()
            .collect();
        let mut out: Vec<Vec<TeamId>> = self
            .world
            .player_team_prototypes
            .get(&player_idx)
            .into_iter()
            .flatten()
            .map(|p| p.iter().copied().filter(|&t| owned(t)).collect())
            .collect();
        let default_team = self.world.player_default_teams.get(&player_idx).copied();
        let others = self.world.team_members.keys().copied();
        let unlisted = default_team
            .into_iter()
            .chain(others.filter(|&t| Some(t) != default_team));
        out.extend(
            unlisted
                .filter(|&t| !listed.contains(&t) && owned(t))
                .map(|t| vec![t]),
        );
        out
    }

    /// `TeamPrototype`'s constructor with its first instance: the prototype joins the
    /// end of the player's list (`Player::addTeamToList`).
    pub fn add_player_team(&mut self, team_id: TeamId, player_idx: Int) {
        let mut list = self.player_prototypes(player_idx);
        list.retain(|p| !p.contains(&team_id));
        list.push(vec![team_id]);
        self.assign_team_player(team_id, player_idx);
        self.world.player_team_prototypes.insert(player_idx, list);
    }

    /// `TeamFactory::createTeamOnPrototype`: another instance of `sibling`'s prototype,
    /// ahead of the older ones.
    pub fn add_team_instance(&mut self, team_id: TeamId, sibling: TeamId) {
        let player_idx = self.player_index_for_team(sibling);
        let mut list = self.player_prototypes(player_idx);
        match list.iter_mut().find(|p| p.contains(&sibling)) {
            Some(prototype) => prototype.insert(0, team_id),
            None => list.push(vec![team_id, sibling]),
        }
        self.assign_team_player(team_id, player_idx);
        if let Some(&attitude) = self.world.team_attitudes.get(&sibling) {
            self.world.team_attitudes.insert(team_id, attitude);
        }
        if let Some(name) = self.world.team_attack_priorities.get(&sibling).cloned() {
            self.world.team_attack_priorities.insert(team_id, name);
        }
        self.world.player_team_prototypes.insert(player_idx, list);
    }

    /// `TeamPrototype::setControllingPlayer`: every instance changes player, and the
    /// prototype goes to the end of the new player's list.
    fn move_team_prototype(&mut self, team_id: TeamId, new_player: Int) {
        let old_player = self.player_index_for_team(team_id);
        let mut old_list = self.player_prototypes(old_player);
        let prototype = match old_list.iter().position(|p| p.contains(&team_id)) {
            Some(at) => old_list.remove(at),
            None => vec![team_id],
        };
        self.world
            .player_team_prototypes
            .insert(old_player, old_list);
        let mut new_list = self.player_prototypes(new_player);
        // If the player does not change, the instances just removed from its list are
        // back as unlisted teams, one entry each.
        new_list.retain(|p| !p.iter().any(|t| prototype.contains(t)));
        for &instance in &prototype {
            self.assign_team_player(instance, new_player);
        }
        new_list.push(prototype);
        self.world
            .player_team_prototypes
            .insert(new_player, new_list);
    }

    /// Collects the objects of `player_idx` in `Player::iterateObjects` order: team
    /// prototypes, their instances, then each team's member list.
    pub(crate) fn player_object_slots(&self, player_idx: Int) -> Vec<ObjectSlot> {
        self.player_prototypes(player_idx)
            .iter()
            .flatten()
            .filter_map(|team| self.world.team_members.get(team))
            .flatten()
            .copied()
            .collect()
    }

    /// The next member after `slot` in the list it is in now.
    fn team_member_after(&self, slot: ObjectSlot) -> Option<ObjectSlot> {
        let team = self.world.objects.get(slot)?.team_id;
        let members = self.world.team_members.get(&team)?;
        let at = members.iter().position(|&s| s == slot)?;
        members.get(at + 1).copied()
    }

    /// `Player::addUpgrade(.., UPGRADE_STATUS_COMPLETE)` and `Player::onUpgradeCompleted`:
    /// every object of the player rechecks its upgrade modules, even if the player
    /// already had the upgrade. The member lists are walked live (`DLINK_ITERATOR`).
    fn complete_player_upgrade(&mut self, player_idx: Int, name: &str, mask: &UpgradeMaskType) {
        if let Some(player) = self.world.players.player_mut(player_idx) {
            player.add_upgrade(name, mask, UPGRADE_STATUS_COMPLETE);
        }
        let teams: Vec<TeamId> = self
            .player_prototypes(player_idx)
            .into_iter()
            .flatten()
            .collect();
        for team in teams {
            let members = self.world.team_members.get(&team);
            let mut next = members.and_then(|m| m.first().copied());
            while let Some(slot) = next {
                self.update_upgrade_modules(slot);
                next = self.team_member_after(slot);
            }
        }
    }

    /// Sets the map extent, rebuilds the partition grid with `cell_size` over it,
    /// preserves fogged and permanently revealed cells (`TerrainLogic::setActiveBoundary`),
    /// and re-registers every object in world list order (`friend_prepareForMapBoundaryAdjust`
    /// and `friend_notifyOfNewMapBoundary`).
    pub fn init_partition(&mut self, cell_size: Real, extent: Region3D) {
        let mut store = ShroudStatusStoreRestore::default();
        let players = self.partition_player_count();
        self.world
            .partition
            .process_all_pending_undo_shroud_reveals(players);
        self.world.partition.store_fogged_cells(&mut store, TRUE);

        let slots: Vec<ObjectSlot> = self.world.objects.world_iter().collect();
        for &slot in &slots {
            if let Some(id) = self.world.objects.id_of(slot) {
                self.world.partition.unregister(id);
            }
            if let Some(obj) = self.world.objects.get_mut(slot) {
                obj.partition_last_look.reset();
                obj.partition_reveal_all_last_look.reset();
                obj.partition_last_shroud.reset();
            }
        }

        self.world.partition.store_fogged_cells(&mut store, FALSE);
        self.world.map_extent_hi = extent.hi;
        self.world.partition = PartitionGrid::new(cell_size, extent);
        self.world.partition.cache_terrain_heights(self.terrain.as_ref());
        self.world.partition.restore_fogged_cells(&store, FALSE);

        for &slot in &slots {
            if let Some(id) = self.world.objects.id_of(slot) {
                self.world.partition.register(id);
            }
            self.handle_partition_cell_maintenance(slot);
            self.update_off_map(slot);
        }

        self.world.partition.restore_fogged_cells(&store, TRUE);
    }

    /// Sets or clears `OFF_MAP` from the object's position: on the edge counts as off.
    fn update_off_map(&mut self, owner: ObjectSlot) {
        let extent = *self.world.partition.world_extents();
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        let pos = obj.thing.get_position();
        let inside = extent.lo.x < pos.x
            && pos.x < extent.hi.x
            && extent.lo.y < pos.y
            && pos.y < extent.hi.y;
        if inside {
            obj.private_status &= !PRIVATE_STATUS_OFF_MAP;
        } else {
            obj.private_status |= PRIVATE_STATUS_OFF_MAP;
        }
    }

    /// `PartitionManager::update`: re-files the dirty objects, refreshes shroud for any
    /// whose center cell changed (`Object::onPartitionCellChange`), runs the contacts, and
    /// drains due delayed unlooks (`processPendingUndoShroudRevealQueue`). Call it after
    /// [`Self::step_sleepy_updates`] and before [`Self::process_destroy_list`].
    pub fn update_partition(&mut self) {
        let changed = {
            let SimContext { rules, world, .. } = self;
            let SimWorld {
                partition, objects, ..
            } = world;
            partition.update(&|id| partition_object(objects, &rules.thing_factory, id))
        };
        for id in changed {
            if let Some(slot) = self.world.objects.slot_by_id(id) {
                self.handle_partition_cell_maintenance(slot);
            }
        }
        process_contacts(self);
        let frame = self.world.frame;
        let players = self.partition_player_count();
        self.world
            .partition
            .process_pending_undo_shroud_reveals(frame, players);
    }

    /// Number of active player slots derived from `player_default_teams` (`max_index + 1`).
    pub fn partition_player_count(&self) -> usize {
        self.world
            .player_default_teams
            .keys()
            .copied()
            .filter(|&p| (0..MAX_PLAYER_COUNT as Int).contains(&p))
            .max()
            .map_or(0, |m| (m + 1) as usize)
    }

    fn controlling_player_index(&self, team_id: TeamId) -> Option<usize> {
        let idx = self.player_index_for_team(team_id);
        if (0..MAX_PLAYER_COUNT as Int).contains(&idx)
            && self.world.player_default_teams.contains_key(&idx)
        {
            Some(idx as usize)
        } else {
            None
        }
    }

    /// `PlayerList::getPlayersWithRelationship` derived from `player_default_teams`.
    fn players_with_relationship(
        &self,
        team_id: TeamId,
        allow_same: bool,
        allow_allies: bool,
        allow_enemies: bool,
        allow_neutral: bool,
    ) -> PlayerMaskType {
        if !allow_same && !allow_allies && !allow_enemies && !allow_neutral {
            return 0;
        }
        let Some(src_idx) = self.controlling_player_index(team_id) else {
            return 0;
        };
        let mut mask: PlayerMaskType = 0;
        if allow_same {
            mask |= 1u16 << (src_idx as u32);
        }
        for (&idx, &def_team) in &self.world.player_default_teams {
            if !(0..MAX_PLAYER_COUNT as Int).contains(&idx) || idx as usize == src_idx {
                continue;
            }
            let target_player = self.player_index_for_team(def_team);
            let include = match self.team_relationship_to_player(team_id, target_player) {
                Relationship::Enemies => allow_enemies,
                Relationship::Allies => allow_allies,
                Relationship::Neutral => allow_neutral,
            };
            if include {
                mask |= 1u16 << (idx as u32);
            }
        }
        mask
    }

    /// `Object::look`.
    fn object_look(&mut self, owner: ObjectSlot) {
        let Some((
            team_id,
            last_invalid,
            destroyed,
            eff_dead,
            contained_by,
            pos,
            vision_spied_mask,
            under_construction,
            stealthed_and_not_detected,
            reveal_all_range,
        )) = self.world.objects.get(owner).map(|o| {
            let reveal_all_range = o
                .thing
                .template_override()
                .get_final(&self.rules.thing_factory)
                .map_or(0.0, |t| t.get_shroud_reveal_to_all_range());
            let stealthed = o.status.test(ObjectStatusType::Stealthed.as_i32()) != FALSE;
            let detected = o.status.test(ObjectStatusType::Detected.as_i32()) != FALSE;
            let disguised = o.status.test(ObjectStatusType::Disguised.as_i32()) != FALSE;
            (
                o.team_id,
                o.partition_last_look.is_invalid(),
                o.is_destroyed(),
                o.is_effectively_dead() != FALSE,
                o.contained_by,
                *o.thing.get_position(),
                o.vision_spied_mask,
                o.status.test(ObjectStatusType::UnderConstruction.as_i32()) != FALSE,
                stealthed && !detected && !disguised,
                reveal_all_range,
            )
        })
        else {
            return;
        };

        if !last_invalid {
            return;
        }
        if self.controlling_player_index(team_id).is_none() {
            return;
        }
        if destroyed || eff_dead {
            return;
        }
        if let Some(container) = contained_by {
            let has_contain = self
                .world
                .objects
                .get(container)
                .is_some_and(|c| c.contain_slot.is_some());
            if has_contain && self.contain_is_garrisonable(container) == FALSE {
                return;
            }
        }

        let player_count = self.partition_player_count();
        let shroud_clearing_range = self.object_shroud_clearing_range(owner);
        if shroud_clearing_range > 0.0 {
            let looking_mask = if self.object_is_kind_of(owner, KindOfType::RevealToAll) != FALSE {
                PLAYERMASK_ALL
            } else {
                let mut mask: PlayerMaskType = 0;
                for (&idx, &def_team) in self.world.player_default_teams.iter().rev() {
                    if !(0..MAX_PLAYER_COUNT as Int).contains(&idx) {
                        continue;
                    }
                    let target_player = self.player_index_for_team(def_team);
                    if self.team_relationship_to_player(team_id, target_player)
                        == Relationship::Allies
                    {
                        mask |= 1u16 << (idx as u32);
                    }
                }
                mask | vision_spied_mask
            };
            self.world.partition.do_shroud_reveal(
                pos.x,
                pos.y,
                shroud_clearing_range,
                looking_mask,
                player_count,
            );
            if let Some(obj) = self.world.objects.get_mut(owner) {
                obj.partition_last_look.center = pos;
                obj.partition_last_look.for_whom = looking_mask;
                obj.partition_last_look.how_far = shroud_clearing_range;
            }
        }

        if reveal_all_range > 0.0 && !under_construction && !stealthed_and_not_detected {
            let the_players_mask =
                self.players_with_relationship(team_id, false, false, true, true);
            self.world.partition.do_shroud_reveal(
                pos.x,
                pos.y,
                reveal_all_range,
                the_players_mask,
                player_count,
            );
            if let Some(obj) = self.world.objects.get_mut(owner) {
                obj.partition_reveal_all_last_look.center = pos;
                obj.partition_reveal_all_last_look.for_whom = the_players_mask;
                obj.partition_reveal_all_last_look.how_far = reveal_all_range;
            }
        }
    }

    /// `Object::unlook`.
    fn object_unlook(&mut self, owner: ObjectSlot) {
        let Some((last_look, reveal_all)) = self.world.objects.get(owner).map(|o| {
            (
                o.partition_last_look.clone(),
                o.partition_reveal_all_last_look.clone(),
            )
        }) else {
            return;
        };
        if last_look.is_invalid() {
            return;
        }
        let frame = self.world.frame;
        let persist = self.rules.global_data.unlook_persist_duration;
        self.world.partition.queue_undo_shroud_reveal(
            last_look.center.x,
            last_look.center.y,
            last_look.how_far,
            last_look.for_whom,
            frame,
            persist,
        );
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.partition_last_look.reset();
        }
        if !reveal_all.is_invalid() {
            self.world.partition.queue_undo_shroud_reveal(
                reveal_all.center.x,
                reveal_all.center.y,
                reveal_all.how_far,
                reveal_all.for_whom,
                frame,
                persist,
            );
            if let Some(obj) = self.world.objects.get_mut(owner) {
                obj.partition_reveal_all_last_look.reset();
            }
        }
    }

    /// `Object::shroud`.
    fn object_shroud(&mut self, owner: ObjectSlot) {
        let Some((team_id, last_invalid, under_construction, eff_dead, shroud_range, pos)) =
            self.world.objects.get(owner).map(|o| {
                (
                    o.team_id,
                    o.partition_last_shroud.is_invalid(),
                    o.status.test(ObjectStatusType::UnderConstruction.as_i32()) != FALSE,
                    o.is_effectively_dead() != FALSE,
                    o.shroud_range,
                    *o.thing.get_position(),
                )
            })
        else {
            return;
        };
        if !last_invalid {
            return;
        }
        if self.controlling_player_index(team_id).is_none() {
            return;
        }
        if !under_construction && !eff_dead && shroud_range > 0.0 {
            let mut shrouding_mask: PlayerMaskType = 0;
            for (&idx, &def_team) in self.world.player_default_teams.iter().rev() {
                if !(0..MAX_PLAYER_COUNT as Int).contains(&idx) {
                    continue;
                }
                let target_player = self.player_index_for_team(def_team);
                if self.team_relationship_to_player(team_id, target_player) != Relationship::Allies
                {
                    shrouding_mask |= 1u16 << (idx as u32);
                }
            }
            let player_count = self.partition_player_count();
            self.world.partition.do_shroud_cover(
                pos.x,
                pos.y,
                shroud_range,
                shrouding_mask,
                player_count,
            );
            if let Some(obj) = self.world.objects.get_mut(owner) {
                obj.partition_last_shroud.center = pos;
                obj.partition_last_shroud.for_whom = shrouding_mask;
                obj.partition_last_shroud.how_far = shroud_range;
            }
        }
    }

    /// `Object::unshroud`.
    fn object_unshroud(&mut self, owner: ObjectSlot) {
        let Some(last) = self
            .world
            .objects
            .get(owner)
            .map(|o| o.partition_last_shroud.clone())
        else {
            return;
        };
        if last.is_invalid() {
            return;
        }
        let player_count = self.partition_player_count();
        self.world.partition.undo_shroud_cover(
            last.center.x,
            last.center.y,
            last.how_far,
            last.for_whom,
            player_count,
        );
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.partition_last_shroud.reset();
        }
    }

    /// `Object::handleShroud`.
    fn handle_shroud(&mut self, owner: ObjectSlot) {
        self.object_unlook(owner);
        self.object_unshroud(owner);
        self.object_shroud(owner);
        self.object_look(owner);
    }

    /// `PartitionManager::revealMapForPlayerPermanently`.
    pub fn reveal_map_for_player_permanently(&mut self, team_id: TeamId) {
        let idx = self.player_index_for_team(team_id);
        if (0..MAX_PLAYER_COUNT as Int).contains(&idx) {
            self.world
                .partition
                .reveal_map_for_player_permanently(idx as usize);
        }
    }

    /// `PartitionManager::undoRevealMapForPlayerPermanently`.
    pub fn undo_reveal_map_for_player_permanently(&mut self, team_id: TeamId) {
        let idx = self.player_index_for_team(team_id);
        if (0..MAX_PLAYER_COUNT as Int).contains(&idx) {
            let players = self.partition_player_count();
            self.world
                .partition
                .undo_reveal_map_for_player_permanently(idx as usize, players);
        }
    }

    /// `PartitionManager::shroudMapForPlayer`.
    pub fn shroud_map_for_player(&mut self, team_id: TeamId) {
        let idx = self.player_index_for_team(team_id);
        if (0..MAX_PLAYER_COUNT as Int).contains(&idx) {
            let players = self.partition_player_count();
            self.world
                .partition
                .shroud_map_for_player(idx as usize, players);
        }
    }

    /// `Team::setControllingPlayer`: moves the team's prototype to the new player and
    /// refreshes shroud (or runs `onCapture` in non-retail builds) for all members.
    pub fn set_team_controlling_player(&mut self, team_id: TeamId, new_player: Int) {
        let old_player = self.player_index_for_team(team_id);
        self.move_team_prototype(team_id, new_player);
        let slots: Vec<ObjectSlot> = self
            .world
            .team_members
            .get(&team_id)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|&slot| {
                self.world
                    .objects
                    .get(slot)
                    .is_some_and(|o| o.team_id == team_id)
            })
            .collect();
        #[cfg(feature = "retail-crc")]
        let _ = old_player;
        // The modules and the score keeper name players by a team they own. A player
        // whose default team is the one that moved gets a stand-in for the call.
        #[cfg(not(feature = "retail-crc"))]
        let stand_in = TeamId(-1 - old_player);
        #[cfg(not(feature = "retail-crc"))]
        let (old_owner_team, new_owner_team, ally_key) = {
            let default = |p: &Int| self.world.player_default_teams.get(p).copied();
            let owned_by = |p: Int| default(&p).filter(|&t| self.player_index_for_team(t) == p);
            // `oldOwner->getRelationship(newOwner->getDefaultTeam())`: whoever owns it.
            let ally_key =
                default(&new_player).map_or(new_player, |t| self.player_index_for_team(t));
            (
                owned_by(old_player).unwrap_or(stand_in),
                owned_by(new_player).unwrap_or(team_id),
                ally_key,
            )
        };
        #[cfg(not(feature = "retail-crc"))]
        if old_owner_team == stand_in {
            self.world.team_players.insert(stand_in, old_player);
        }
        for slot in slots {
            #[cfg(feature = "retail-crc")]
            self.handle_partition_cell_maintenance(slot);
            #[cfg(not(feature = "retail-crc"))]
            {
                let beh_slots: Vec<ModuleSlot> = self
                    .world
                    .objects
                    .get(slot)
                    .map_or_else(Vec::new, |o| o.behaviors.iter().map(|&(ms, _)| ms).collect());
                if old_player != new_player
                    && self.world.player_relation(old_player, ally_key)
                        != Some(Relationship::Allies)
                {
                    self.ai_idle(slot, CommandSourceType::FromAi);
                    self.call_ai(slot, &AiCall::CancelAllDozerTasks);
                }
                self.record_object_captured(slot, new_owner_team);
                for ms in beh_slots {
                    if self.world.modules.is_alive(ms) {
                        let _ = self.dispatch_module(ms, |m, sim, ctx| {
                            m.on_capture(sim, ctx, old_owner_team, new_owner_team);
                        });
                    }
                }
                self.handle_partition_cell_maintenance(slot);
                self.clear_unsellable(slot);
                self.sell_captured_building(slot, old_player, new_player);
            }
        }
        #[cfg(not(feature = "retail-crc"))]
        self.world.team_players.remove(&stand_in);
    }

    pub(crate) fn search_partition(
        &self,
        center: QueryCenter<'_>,
        radius: Real,
        rule: DistanceCalculationType,
    ) -> Vec<ObjectSlot> {
        let objects = &self.world.objects;
        let factory = &self.rules.thing_factory;
        self.world
            .partition
            .iterate_objects_in_range(
                center,
                radius,
                rule,
                IterOrderType::Fastest,
                &|id| partition_object(objects, factory, id),
                &mut |_| true,
            )
            .into_iter()
            .filter_map(|(id, _)| objects.slot_by_id(id))
            .collect()
    }

    fn search_partition_from_object(
        &self,
        owner: ObjectSlot,
        radius: Real,
        rule: DistanceCalculationType,
    ) -> Vec<ObjectSlot> {
        let Some(me) = self.world.objects.id_of(owner).and_then(|id| {
            partition_object(&self.world.objects, &self.rules.thing_factory, id)
        }) else {
            return Vec::new();
        };
        self.search_partition(QueryCenter::Object(&me), radius, rule)
    }

    /// `Object::isAbleToAttack`.
    fn is_able_to_attack(&self, owner: ObjectSlot) -> bool {
        let Some(me) = self.world.objects.get(owner) else {
            return false;
        };
        let status = |s: ObjectStatusType| me.status.test(s.as_i32()) != FALSE;
        let kind = |k: KindOfType| self.object_is_kind_of(owner, k) != FALSE;
        let disabled = |d: DisabledType| me.is_disabled_by_type(d) != FALSE;
        if status(ObjectStatusType::NoAttack) {
            return false;
        }
        if let Some(container) = me.contained_by {
            if self.object_has_contain(container) != FALSE
                && self.contain_is_passenger_allowed_to_fire(container, me.id) == FALSE
            {
                return false;
            }
        }
        if status(ObjectStatusType::UnderConstruction)
            || status(ObjectStatusType::Sold)
            || disabled(DisabledType::Subdued)
        {
            return false;
        }

        if kind(KindOfType::PortableStructure) || kind(KindOfType::SpawnsAreTheWeapons) {
            if disabled(DisabledType::Hacked) || disabled(DisabledType::Emp) {
                return false;
            }
            // A stinger soldier is subdued with its site.
            if kind(KindOfType::Infantry) {
                let slaver = me
                    .slaved_slot
                    .and_then(|ms| self.world.modules.payload(ms)?.as_slaved_update())
                    .map(|slaved| slaved.get_slaver_id())
                    .and_then(|id| self.world.objects.slot_by_id(id))
                    .and_then(|slot| self.world.objects.get(slot));
                if slaver.is_some_and(|o| o.is_disabled_by_type(DisabledType::Subdued) != FALSE) {
                    return false;
                }
            }
        }

        let ai = me
            .ai_slot
            .and_then(|ms| self.world.modules.payload(ms)?.as_ai());
        // Every weapon on a disabled turret means no attack.
        if let Some(ai) = ai {
            if !kind(KindOfType::CanAttack) {
                let mut any_weapon = false;
                let mut any_enabled = false;
                for slot in [
                    WeaponSlotType::Primary,
                    WeaponSlotType::Secondary,
                    WeaponSlotType::Tertiary,
                ] {
                    if me.weapon_set.get_weapon_in_weapon_slot(slot).is_none() {
                        continue;
                    }
                    any_weapon = true;
                    if ai.is_weapon_slot_enabled(slot) != FALSE {
                        any_enabled = true;
                        break;
                    }
                }
                if any_weapon && !any_enabled {
                    return false;
                }
            }
        }

        if kind(KindOfType::CanAttack) || status(ObjectStatusType::CanAttack) {
            return true;
        }
        if self.object_has_contain(owner) != FALSE
            && self.contain_is_passenger_allowed_to_fire(owner, me.id) != FALSE
            && self.contain_count(owner) > 0
        {
            return true;
        }
        if me.ai_slot.is_some() && me.weapon_set.has_any_weapon() != FALSE {
            return true;
        }
        let slaves_attack = me
            .spawn_slot
            .and_then(|ms| self.world.modules.payload(ms)?.as_spawn_behavior())
            .is_some_and(|spawn| spawn.can_any_slaves_attack(self) != FALSE);
        if slaves_attack {
            return true;
        }
        me.thing
            .template_override()
            .get_final(&self.rules.thing_factory)
            .is_some_and(|t| t.is_enter_guard() != FALSE)
    }

    /// The bit change of `Object::setStatus`. A change of `UnderConstruction`
    /// clears the mines under the object and re-files it (it changes what the
    /// object can see).
    fn change_status(&mut self, owner: ObjectSlot, status: ObjectStatusType, value: Int) {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        let was_set = obj.status.test(status.as_i32()) != FALSE;
        obj.status.set(status.as_i32(), value);
        let id = obj.id;
        let changed = was_set != (value != 0);
        if changed
            && matches!(
                status,
                ObjectStatusType::Stealthed
                    | ObjectStatusType::Detected
                    | ObjectStatusType::Disguised
            )
        {
            let reveal_all = obj
                .thing
                .template_override()
                .get_final(&self.rules.thing_factory)
                .map_or(0.0, |t| t.get_shroud_reveal_to_all_range());
            if reveal_all > 0.0 {
                self.handle_partition_cell_maintenance(owner);
            }
        }
        if status == ObjectStatusType::UnderConstruction && changed {
            self.clear_mines_under(owner);
            self.world.partition.make_dirty(id);
        }
    }

    /// The end of `Object::defect`: whatever is parked here defects too, and every
    /// mine this object produced changes team, in world list order.
    fn defect_parked_and_mines(
        &mut self,
        owner: ObjectSlot,
        new_team: TeamId,
        detection_frames: UnsignedInt,
    ) {
        if let Some(ps) = self.world.objects.get(owner).and_then(|o| o.parking_slot) {
            let _ = self.dispatch_parking(ps, |pp, sim, ctx| {
                pp.defect_all_parked_units(sim, ctx, new_team, detection_frames);
            });
        }
        let Some(id) = self.world.objects.id_of(owner) else {
            return;
        };
        let objects: Vec<ObjectSlot> = self.world.objects.world_iter().collect();
        for mine in objects {
            if self.object_is_kind_of(mine, KindOfType::Mine) != FALSE
                && self.world.objects.get(mine).is_some_and(|o| o.producer_id == id)
            {
                self.set_object_team(mine, new_team);
            }
        }
    }

    /// The mine scan of `Object::setStatus`: enemy mines in the way detonate, all
    /// others are removed.
    fn clear_mines_under(&mut self, owner: ObjectSlot) {
        let Some((pos, geometry, angle)) = self.world.objects.get(owner).map(|o| {
            (
                *o.thing.get_position(),
                o.geometry.clone(),
                o.thing.get_orientation(),
            )
        }) else {
            return;
        };
        for them in self.find_potential_collisions(&pos, &geometry, angle, FALSE) {
            if self.object_is_kind_of(them, KindOfType::Mine) == FALSE {
                continue;
            }
            if self.player_relationship(owner, them) == Relationship::Enemies {
                crate::modules::contain::open_contain::kill_object(
                    self,
                    them,
                    DamageType::Unresistable,
                    crate::rules::DeathType::Normal,
                );
            } else {
                self.destroy_object(them);
            }
        }
    }

    /// The `aiIdle` at the top of `Object::onCapture`. Retail always idles on a change of owner;
    /// later builds let a unit carry on when the new owner is an ally.
    fn idle_on_capture(&mut self, owner: ObjectSlot, old_team: TeamId, new_team: TeamId) {
        let old_player = self.player_index_for_team(old_team);
        let new_player = self.player_index_for_team(new_team);
        if old_player == new_player {
            return;
        }
        #[cfg(not(feature = "retail-crc"))]
        if self.world.player_relation(old_player, new_player) == Some(Relationship::Allies)
        {
            return;
        }
        self.ai_idle(owner, CommandSourceType::FromAi);
        #[cfg(not(feature = "retail-crc"))]
        self.call_ai(owner, &AiCall::CancelAllDozerTasks);
    }

    fn clear_unsellable(&mut self, owner: ObjectSlot) {
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.script_status &= !OBJECT_STATUS_SCRIPT_UNSELLABLE;
        }
    }

    /// The end of `Object::onCapture`: a skirmish computer player does not know what to
    /// do with a faction building it takes, except sell it.
    fn sell_captured_building(&mut self, owner: ObjectSlot, old_player: Int, new_player: Int) {
        let skirmish = self
            .world
            .players
            .player(new_player)
            .is_some_and(|p| p.ai == Some(AiKind::Skirmish));
        if old_player == new_player
            || !skirmish
            || !crate::ai::ai_player::FACTION_STRUCTURE_KINDS
                .iter()
                .any(|&kind| self.object_is_kind_of(owner, kind) != FALSE)
        {
            return;
        }
        if let Some(id) = self.world.objects.id_of(owner) {
            crate::player::build_assistant::sell_object(self, id);
        }
    }

    fn behavior_slots(&self, owner: ObjectSlot) -> Vec<ModuleSlot> {
        self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors.iter().map(|&(ms, _)| ms).collect()
        })
    }

    fn extend_rods(&mut self, owner: ObjectSlot, extend: Bool) {
        for ms in self.behavior_slots(owner) {
            let _ = self.dispatch_hook(Some("extendRods"), ms, |m, sim, ctx| {
                if let Some(f) = m.as_power_plant_mut() {
                    f.extend_rods(sim, ctx, extend);
                }
            });
        }
    }

    /// `Object::getDockUpdateInterface`: the first behavior with a dock facet. A dock
    /// whose module is executing is not found.
    pub fn dock_slot(&self, owner: ObjectSlot) -> Option<ModuleSlot> {
        self.world.objects.get(owner)?.behaviors.iter().find_map(|&(ms, mask)| {
            (mask.contains(FacetMask::DOCK_UPDATE)
                && self.world.modules.payload(ms)?.as_dock().is_some())
            .then_some(ms)
        })
    }

    /// Dispatches `f` on `mod_slot` via Take-and-Restore, draining any re-entrant [`DeferredSelfOp`]s
    /// and refreshing [`ModuleSidecar`] before restoring ownership to `world.modules`.
    #[track_caller]
    pub fn dispatch_module<R>(
        &mut self,
        mod_slot: ModuleSlot,
        f: impl FnOnce(&mut dyn BehaviorModule, &mut dyn SimApi, ModuleContext) -> R,
    ) -> Result<R, TakeError> {
        self.dispatch_hook(None, mod_slot, f)
    }

    /// [`SimContext::dispatch_module`] for the call of the reference hook `hook` (the
    /// C++ method name) on the modules of an object. A refusal is counted under the
    /// hook, and [`reentry_is_accounted`] says whether the reference's call would
    /// have changed anything.
    #[track_caller]
    pub fn dispatch_hook<R>(
        &mut self,
        hook: Option<&'static str>,
        mod_slot: ModuleSlot,
        f: impl FnOnce(&mut dyn BehaviorModule, &mut dyn SimApi, ModuleContext) -> R,
    ) -> Result<R, TakeError> {
        let (mut payload, ctx, gen_id) = match self.world.modules.take_payload(mod_slot) {
            Ok(taken) => taken,
            Err(err) => {
                if err == TakeError::Reentered {
                    self.note_refused_dispatch(hook, mod_slot, std::panic::Location::caller());
                }
                return Err(err);
            }
        };
        self.world.dispatch_stack.push((mod_slot, payload.module_name_key()));
        let out = f(&mut *payload, self, ctx);

        loop {
            let ops = if self.world.modules.is_executing(mod_slot)
                && self.world.modules.meta(mod_slot).generation == gen_id
            {
                self.world.modules.drain_deferred_ops(mod_slot)
            } else {
                Vec::new()
            };
            if ops.is_empty() {
                break;
            }
            for op in ops {
                match op {
                    DeferredSelfOp::Delete => payload.on_delete(self, ctx),
                    other => payload.apply_deferred_op(other, self, ctx),
                }
            }
        }

        if self.world.modules.is_executing(mod_slot)
            && self.world.modules.meta(mod_slot).generation == gen_id
        {
            let sidecar = payload.sync_sidecar();
            if sidecar != ModuleSidecar::None {
                self.world.modules.set_sidecar(mod_slot, sidecar);
            }
        }
        self.world.modules.restore_payload(mod_slot, gen_id, payload);
        self.world.dispatch_stack.pop();
        Ok(out)
    }

    /// Counts a refused re-entrant dispatch (diagnostics, outside the game state).
    fn note_refused_dispatch(
        &mut self,
        hook: Option<&'static str>,
        mod_slot: ModuleSlot,
        site: &'static std::panic::Location<'static>,
    ) {
        let names = &self.rules.name_keys;
        let stack = &self.world.dispatch_stack;
        let module = stack
            .iter()
            .rev()
            .find(|(slot, _)| *slot == mod_slot)
            .map_or("?", |&(_, key)| names.key_to_name(key))
            .to_owned();
        let caller = stack
            .last()
            .map_or("?", |&(_, key)| names.key_to_name(key))
            .to_owned();
        let site = match hook {
            Some(hook) => hook.to_owned(),
            None => format!("{}:{}", site.file(), site.line()),
        };
        *self
            .world
            .refused_dispatches
            .entry((site, module, caller))
            .or_insert(0) += 1;
    }

    /// The context of `mod_slot` if it is a flight deck, which is a resident AI and
    /// so is not moved out of the arena to be called.
    fn flight_deck_context(&self, mod_slot: ModuleSlot) -> Option<ModuleContext> {
        let ai = self.world.modules.payload(mod_slot)?.as_any()?;
        let ai = ai.downcast_ref::<crate::modules::update::ai_update::AiUpdate>()?;
        matches!(ai.derived, crate::modules::update::ai_update::DerivedAi::FlightDeck(_))
            .then(|| self.world.modules.meta(mod_slot).context(mod_slot))
    }

    /// Calls the parking place in `mod_slot`; `None` when it cannot be asked.
    #[track_caller]
    fn dispatch_parking<R>(
        &mut self,
        mod_slot: ModuleSlot,
        f: impl FnOnce(&mut dyn ParkingPlaceFacet, &mut dyn SimApi, ModuleContext) -> R,
    ) -> Option<R> {
        if let Some(ctx) = self.flight_deck_context(mod_slot) {
            let mut deck = crate::modules::behavior::flight_deck_behavior::DeckParking::new(self, ctx);
            return Some(f(&mut deck, self, ctx));
        }
        self.dispatch_module(mod_slot, |m, sim, ctx| {
            m.as_parking_place_mut().map(|p| f(p, sim, ctx))
        })
        .ok()
        .flatten()
    }

    /// `Object::reactToTransformChange`: re-file the owner in the partition, tell its
    /// contain module that it moved, and on a change of position update `OFF_MAP`.
    fn react_to_transform_change(&mut self, owner: ObjectSlot, old_pos: &Coord3D, old_angle: Real) {
        const THRESH: Real = TRANSFORM_THRESHOLD;
        let Some(obj) = self.world.objects.get(owner) else {
            return;
        };
        let pos = obj.thing.get_position();
        let moved = zh_common::math::gm_fabsf(pos.x - old_pos.x) > THRESH
            || zh_common::math::gm_fabsf(pos.y - old_pos.y) > THRESH
            || zh_common::math::gm_fabsf(pos.z - old_pos.z) > THRESH;
        let turned = zh_common::math::gm_fabsf(obj.thing.get_orientation() - old_angle) > THRESH;
        if !moved && !turned {
            return;
        }
        let contain_slot = obj.contain_slot;
        let id = obj.id;
        self.world.partition.make_dirty(id);
        if let Some(cs) = contain_slot {
            if !self.world.modules.is_executing(cs) {
                let _ = self.dispatch_module(cs, |m, sim, ctx| {
                    if let Some(c) = m.as_contain_mut() {
                        c.contain_react_to_transform_change(sim, ctx);
                    }
                });
            }
        }
        if moved {
            self.update_trigger_areas(owner);
            self.update_off_map(owner);
            self.update_pathfind_position_after_move(owner);
        }
    }

    /// `Object::onVeterancyLevelChanged`. The level gain animation is left out.
    fn veterancy_level_changed(
        &mut self,
        owner: ObjectSlot,
        old_level: VeterancyLevel,
        new_level: VeterancyLevel,
        provide_feedback: Bool,
    ) {
        if cfg!(not(feature = "retail-crc"))
            && self.world.objects.get(owner).is_some_and(|o| o.is_effectively_dead() != FALSE)
        {
            return;
        }
        self.update_upgrade_modules(owner);
        let upgrade = self
            .rules
            .upgrade_center
            .find_veterancy_upgrade(new_level, &mut self.rules.name_keys)
            .map(|u| u.upgrade_mask().clone());
        if let Some(mask) = upgrade {
            if let Some(obj) = self.world.objects.get_mut(owner) {
                obj.upgrades_completed.clear_and_set(&Default::default(), &mask);
            }
            self.update_upgrade_modules(owner);
        }
        if let Some(bs) = self.world.objects.get(owner).and_then(|o| o.body_slot) {
            let ran = self.dispatch_hook(Some("onVeterancyLevelChanged"), bs, |m, sim, ctx| {
                if let Some(b) = m.as_body_mut() {
                    b.on_veterancy_level_changed(sim, ctx, old_level, new_level, provide_feedback);
                }
            });
            if ran.is_err() {
                // The body is executing (a pilot snipe, from its own `attemptDamage`).
                let _ = self.world.modules.push_deferred_op(
                    bs,
                    DeferredSelfOp::VeterancyChanged {
                        old_level: old_level.as_i32(),
                        new_level: new_level.as_i32(),
                        provide_feedback,
                    },
                );
            }
        }
        let sets = [
            (VeterancyLevel::Veteran, WeaponSetType::Veteran, WeaponBonusConditionType::Veteran),
            (VeterancyLevel::Elite, WeaponSetType::Elite, WeaponBonusConditionType::Elite),
            (VeterancyLevel::Heroic, WeaponSetType::Hero, WeaponBonusConditionType::Hero),
        ];
        if new_level != VeterancyLevel::Invalid {
            for (level, flag, _) in sets {
                self.set_weapon_set_flag(owner, flag, Bool::from(level == new_level));
            }
            // The level's own bonus is set before the higher ones are cleared.
            for (level, _, bonus) in sets {
                if level == new_level {
                    self.set_weapon_bonus_condition(owner, bonus);
                } else {
                    self.clear_weapon_bonus_condition(owner, bonus);
                }
            }
        }
        if let Some(id) = self.world.objects.id_of(owner) {
            self.client
                .on_veterancy_changed(id, old_level.as_i32(), new_level.as_i32());
        }
    }

    fn add_experience_to(&mut self, owner: ObjectSlot, gain: Int) {
        let Some((sink, scalar, tmpl_ov)) =
            self.world.objects.get(owner).map(|o| {
                (
                    o.experience_tracker.experience_sink,
                    o.experience_tracker.experience_scalar,
                    o.thing.template_override(),
                )
            })
        else {
            return;
        };
        if sink != ObjectId::INVALID {
            if let Some(sink_slot) = self.world.objects.slot_by_id(sink) {
                let scaled = zh_common::math::cpp_mul_i32_f32(gain, scalar);
                self.add_experience_to(sink_slot, scaled);
                return;
            }
        }
        let tmpl = tmpl_ov
            .get_final(&self.rules.thing_factory)
            .cloned()
            .unwrap_or_default();
        let mut parent = ObjectExpParent {
            tmpl: &tmpl,
            killer_rel: Relationship::Neutral,
            level_change: None,
        };
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.experience_tracker
                .add_experience_points(&mut parent, gain, TRUE);
        }
        if let Some((old_lvl, new_lvl, fb)) = parent.level_change {
            self.veterancy_level_changed(owner, old_lvl, new_lvl, fb);
        }
    }

    fn detonate_booby_trap(&mut self, owner: ObjectSlot, victim: Option<ObjectSlot>) -> Bool {
        const BOOBY_TRAP_SCAN_RANGE: Real = 25.0;
        let Some((id, pos, radius, off_map, trapped)) = self.world.objects.get(owner).map(|o| {
            (
                o.id,
                *o.thing.get_position(),
                o.geometry.get_bounding_circle_radius(),
                o.private_status & PRIVATE_STATUS_OFF_MAP,
                o.status.test(ObjectStatusType::BoobyTrapped.as_i32()),
            )
        }) else {
            return FALSE;
        };
        if trapped == FALSE {
            return FALSE;
        }
        let trap = self
            .find_objects_near_to_far(&pos, BOOBY_TRAP_SCAN_RANGE + radius)
            .into_iter()
            .find(|&s| {
                self.object_is_kind_of(s, KindOfType::BoobyTrap) != FALSE
                    && self.world.objects.get(s).is_some_and(|o| {
                        o.private_status & PRIVATE_STATUS_OFF_MAP == off_map && o.producer_id == id
                    })
            });
        let Some(trap) = trap else {
            return FALSE;
        };
        if self.object_has_template_module(trap, "StickyBombUpdate") == FALSE {
            return FALSE;
        }
        let teams = self
            .world
            .objects
            .get(trap)
            .zip(victim.and_then(|v| self.world.objects.get(v)))
            .map(|(t, v)| (t.team_id, v.team_id));
        // The trap's player is asked, not the trap or its team: overrides on the
        // trap's team and undetected defectors do not count.
        if let Some((trap_team, victim_team)) = teams {
            let relation = self.world.relation_of_player(
                self.player_index_for_team(trap_team),
                Some(victim_team),
                self.player_index_for_team(victim_team),
            );
            if relation == Relationship::Allies {
                return FALSE;
            }
        }
        self.sticky_bomb_detonate(trap)
    }

    fn special_power_at_object(
        &mut self,
        owner: ObjectSlot,
        template_id: UnsignedInt,
        target: ObjectSlot,
        command_options: UnsignedInt,
        forced: Bool,
    ) {
        let Some(obj) = self.world.objects.get(owner) else {
            return;
        };
        if obj.is_disabled() != FALSE {
            return;
        }
        let module = self.find_special_power_module(owner, template_id);
        if forced == FALSE {
            let store = &self.rules.special_power_store;
            let user = PowerUser {
                sim: self,
                team_id: obj.team_id,
                has_module: module.is_some(),
            };
            let template = store.find_special_power_template_by_id(template_id);
            if store.can_use_special_power(Some(&user), template) == FALSE {
                return;
            }
        }
        if let Some(ms) = module {
            let _ = self.dispatch_module(ms, |m, sim, ctx| {
                if let Some(sp) = m.as_special_power_mut() {
                    sp.do_special_power_at_object(sim, ctx, target, command_options);
                }
            });
        }
    }

    pub fn destroy_object_now(&mut self, slot: ObjectSlot) {
        self.destroy_object_now_leaving(slot, None);
    }

    /// `GameLogic::destroyObject`. `leave`, if given, takes the object out of its container
    /// in place of the sim's own `removeFromContain`.
    pub fn destroy_object_now_leaving(
        &mut self,
        slot: ObjectSlot,
        leave: Option<&mut dyn FnMut(&mut dyn SimApi)>,
    ) {
        let Some(obj) = self.world.objects.get(slot) else {
            return;
        };
        if obj.is_destroyed() {
            return;
        }
        let obj_id = obj.id;
        let destroy_slots: Vec<ModuleSlot> = obj
            .behaviors
            .iter()
            .filter(|(_, mask)| mask.contains(FacetMask::DESTROY))
            .map(|&(ms, _)| ms)
            .collect();
        let ai_slot = obj.ai_slot;

        for ms in destroy_slots {
            let _ = self.dispatch_module(ms, |m, sim, ctx| {
                if let Some(d) = m.as_destroy_mut() {
                    d.on_destroy(sim, ctx);
                }
            });
        }

        if let Some(obj_mut) = self.world.objects.get_mut(slot) {
            obj_mut.status.set(ObjectStatusType::Destroyed.as_i32(), 1);
        }

        if let Some(ai_ms) = ai_slot {
            let _ = self.dispatch_module(ai_ms, |m, sim, ctx| {
                if let Some(ai) = m.as_ai_mut() {
                    ai.set_locomotor_goal_none(sim, ctx);
                    ai.destroy_path();
                }
            });
        }

        self.world.enqueue_destroy(slot);
        // `Object::onDestroy`: say goodbye to whoever contains us, notify modules (`on_delete`), then unlook/unshroud.
        if let Some(container) = self.world.objects.get(slot).and_then(|o| o.contained_by) {
            match leave {
                Some(leave) => leave(self),
                None => self.contain_remove(container, slot, FALSE),
            }
        }
        let beh_slots: Vec<ModuleSlot> = self
            .world
            .objects
            .get(slot)
            .map_or_else(Vec::new, |o| o.behaviors.iter().map(|&(ms, _)| ms).collect());
        for &ms in &beh_slots {
            if !self.world.modules.is_alive(ms) {
                continue;
            }
            let resident = self.world.objects.get(slot).and_then(|o| o.ai_slot) == Some(ms);
            if resident && self.call_ai(slot, &AiCall::Delete) {
                continue;
            }
            if self.world.modules.is_executing(ms) {
                self.world
                    .modules
                    .push_deferred_op(ms, DeferredSelfOp::Delete);
            } else {
                let child_ids = self
                    .world
                    .modules
                    .payload(ms)
                    .map_or_else(Vec::new, |m| m.delete_child_objects());
                for id in child_ids {
                    if let Some(child_slot) = self.world.objects.slot_by_id(id) {
                        self.destroy_object_now(child_slot);
                    }
                }
                if self.world.modules.is_alive(ms) {
                    let _ = self.dispatch_module(ms, |m, sim, ctx| {
                        m.on_delete(sim, ctx);
                    });
                }
            }
        }
        self.handle_partition_cell_maintenance(slot);
        self.client.on_object_destroyed(obj_id);
    }

    /// Destroys all queued objects (`GameLogic::processDestroyList`), running two-pass heap removal
    /// and arena despawn (`on_delete` already ran inside `destroy_object_now` / `Object::onDestroy`).
    pub fn process_destroy_list(&mut self) {
        let mut i = 0;
        while i < self.world.objects_to_destroy.len() {
            let (slot, gen_id) = self.world.objects_to_destroy[i];
            i += 1;

            if !self.world.objects.is_slot_current(slot, gen_id) {
                continue;
            }
            let beh_slots: Vec<ModuleSlot> = self
                .world
                .objects
                .get(slot)
                .map_or_else(Vec::new, |o| o.behaviors.iter().map(|&(ms, _)| ms).collect());

            let modules = &mut self.world.modules;
            self.world
                .sleepy_updates
                .erase_for_owner(modules, |m, ms| m.meta(ms).owner_slot == slot);

            // `Object::~Object` takes the object off the pathfind map first.
            self.remove_object_from_pathfind_map(slot);
            self.note_object_count_for_trigger_areas(slot);

            // `Object::~Object` leaves its team before it deletes the modules.
            if let Some(team) = self.world.objects.get(slot).map(|o| o.team_id) {
                self.world.team_member_remove(team, slot);
                self.adjust_team_power(slot, team, FALSE);
            }

            for &ms in &beh_slots {
                if self.world.modules.is_alive(ms) {
                    let _ = self.dispatch_module(ms, |m, sim, ctx| {
                        m.on_destruct(sim, ctx);
                    });
                }
            }

            for ms in beh_slots {
                let _ = self.world.modules.free(ms);
            }
            // `Object::~Object`.
            if let Some(id) = self.world.objects.id_of(slot) {
                self.world.partition.unregister(id);
                crate::ai::ai_group::leave_group(self, id);
            }
            let _ = self.world.objects.despawn(slot);
        }
        self.world.objects_to_destroy.clear();
    }

    /// Executes all due sleepy updates for `self.world.frame` (`GameLogic.cpp:4062-4113`).
    pub fn step_sleepy_updates(&mut self) {
        let now = self.world.frame;
        while let Some(u) = self.world.sleepy_updates.peek_due(&self.world.modules, now) {
            let owner_slot = self.world.modules.meta(u).owner_slot;
            let disabled_bits = self
                .world
                .objects
                .get(owner_slot)
                .map_or(0, |o| o.disabled_mask.to_unsigned_int() as u64);
            let resident = self.world.modules.payload(u).and_then(|m| m.resident());
            let proc_bits = match &resident {
                Some(entries) => entries.disabled_types_to_process.to_unsigned_int() as u64,
                None => self
                    .world
                    .modules
                    .payload(u)
                    .and_then(|m| m.as_update())
                    .map_or(0, |upd| upd.disabled_types_to_process().to_unsigned_int() as u64),
            };

            let mut sleep_len = UpdateSleepTime::NONE;
            if should_process_disabled_update(disabled_bits, proc_bits) {
                self.world.sleepy_updates.set_cur_update_module(Some(u));
                if let Some(entries) = resident {
                    let ctx = self.world.modules.meta(u).context(u);
                    sleep_len = (entries.update)(self, ctx);
                } else if let Ok(ret) = self.dispatch_module(u, |m, sim, ctx| {
                    m.as_update_mut()
                        .map_or(UpdateSleepTime::FOREVER, |upd| upd.update(sim, ctx))
                }) {
                    sleep_len = ret;
                }
            }

            if self.world.modules.is_alive(u)
                && self.world.modules.schedule(u).index_in_logic() >= 0
            {
                self.world
                    .sleepy_updates
                    .finish_due_update(&mut self.world.modules, u, now, sleep_len);
            } else {
                self.world.sleepy_updates.set_cur_update_module(None);
            }
        }
    }

    /// Routes damage through `target`'s `BodyFacet`, handling same-slot re-entrancy via
    /// armor/scalar/subdual adjustment, [`ModuleSidecar::Body`] immediate sync, and typed
    /// [`DeferredSelfOp`] queueing.
    pub fn attempt_damage_on(&mut self, target: ObjectSlot, dmg: &mut DamageInfo) {
        self.attempt_body_damage(target, dmg);
        self.apply_shock_wave(target, dmg);
        self.radar_object_damaged(target, dmg);
    }

    /// The shock wave half of `Object::attemptDamage`: units on the ground are thrown.
    fn apply_shock_wave(&mut self, target: ObjectSlot, dmg: &DamageInfo) {
        let input = &dmg.input;
        if !(input.shock_wave_amount > 0.0 && input.shock_wave_radius > 0.0) {
            return;
        }
        let airborne = self.world.objects.get(target).is_none_or(|o| {
            o.status.test(ObjectStatusType::AirborneTarget.as_i32()) != FALSE
        });
        if airborne
            || self.has_physics(target) == FALSE
            || self.object_is_kind_of(target, KindOfType::Projectile) != FALSE
        {
            return;
        }
        let ratio = input.shock_wave_vector.length() / input.shock_wave_radius;
        // `min(1.0f, ratio)`.
        let from_center = if 1.0 < ratio { 1.0 } else { ratio };
        let taper = from_center * (1.0 - input.shock_wave_taper_off);
        let mut force = input.shock_wave_vector;
        force.normalize();
        force.scale(input.shock_wave_amount * (1.0 - taper));
        force.z = force.length();
        physics_update::apply_shock(self, target, &force);
        physics_update::apply_random_rotation(self, target);
        physics_update::set_stunned(self, target);
        self.set_model_condition_state(target, ModelConditionFlagType::StunnedFlailing);
    }

    fn attempt_body_damage(&mut self, target: ObjectSlot, dmg: &mut DamageInfo) {
        let Some(body_slot) = self.world.objects.get(target).and_then(|o| o.body_slot) else {
            return;
        };
        if self.world.modules.is_executing(body_slot) {
            let effectively_dead = self
                .world
                .objects
                .get(target)
                .is_none_or(|o| o.is_effectively_dead() != FALSE);
            if effectively_dead {
                return;
            }
            if let ModuleSidecar::Body {
                mut health,
                max_health,
                prev_health: _,
                initial_health,
                damage_scalar,
                mut damage_state,
                front_crushed,
                back_crushed,
                indestructible,
                mut current_subdual_damage,
                subdued,
                last_damage_ts,
                last_damage_source,
                last_healing_ts,
                armor_set_bits,
            } = self.world.modules.sidecar(body_slot)
            {
                if indestructible != FALSE {
                    return;
                }
                if dmg.input.damage_type == DamageType::Healing {
                    return;
                }
                let armor_flags = armor_set_flags_from_u8(armor_set_bits);
                let mut amount = self.adjust_damage_by_armor(
                    target,
                    &armor_flags,
                    dmg.input.damage_type,
                    dmg.input.amount,
                );
                if is_subdual_damage(dmg.input.damage_type.as_i32()) {
                    current_subdual_damage += amount;
                    #[cfg(not(feature = "retail-crc"))]
                    if current_subdual_damage < 0.0 {
                        current_subdual_damage = 0.0;
                    }
                    self.world.modules.set_sidecar(
                        body_slot,
                        ModuleSidecar::Body {
                            health,
                            max_health,
                            prev_health: health,
                            initial_health,
                            damage_scalar,
                            damage_state,
                            front_crushed,
                            back_crushed,
                            indestructible,
                            current_subdual_damage,
                            subdued,
                            last_damage_ts,
                            last_damage_source,
                            last_healing_ts,
                            armor_set_bits,
                        },
                    );
                    let _ = self
                        .world
                        .modules
                        .push_deferred_op(body_slot, DeferredSelfOp::AddSubdualDamage(amount));
                    return;
                }
                if !matches!(
                    dmg.input.damage_type,
                    DamageType::Status | DamageType::KillPilot | DamageType::KillGarrisoned
                ) {
                    if dmg.input.damage_type != DamageType::Unresistable {
                        amount *= damage_scalar;
                    }
                    if amount > 0.0 || dmg.input.kill != FALSE {
                        let applied = if dmg.input.kill != FALSE { health } else { amount };
                        let prev_health = health;
                        health -= applied;
                        if health < 0.0 {
                            health = 0.0;
                        }
                        if health > max_health && max_health > 0.0 {
                            health = max_health;
                        }
                        if health <= 0.0 {
                            damage_state = BodyDamageType::Rubble.as_i32() as u8;
                        }
                        self.world.modules.set_sidecar(
                            body_slot,
                            ModuleSidecar::Body {
                                health,
                                max_health,
                                prev_health,
                                initial_health,
                                damage_scalar,
                                damage_state,
                                front_crushed,
                                back_crushed,
                                indestructible,
                                current_subdual_damage,
                                subdued,
                                last_damage_ts,
                                last_damage_source,
                                last_healing_ts,
                                armor_set_bits,
                            },
                        );
                        let _ = self.world.modules.push_deferred_op(
                            body_slot,
                            DeferredSelfOp::ApplyAdjustedDamage {
                                amount: applied,
                                damage_type: dmg.input.damage_type.as_i32() as u8,
                                death_type: dmg.input.death_type.as_i32() as u8,
                                damage_fx_override: dmg.input.damage_fx_override.as_i32() as u8,
                                damage_status_type: dmg.input.damage_status_type.as_i32() as u8,
                                kill: dmg.input.kill,
                                source_id: dmg.input.source_id,
                                source_player_mask: dmg.input.source_player_mask,
                            },
                        );
                    }
                }
            }
            return;
        }

        if let Some(p) = self.world.modules.payload(body_slot) {
            let sc = p.sync_sidecar();
            if sc != ModuleSidecar::None {
                self.world.modules.set_sidecar(body_slot, sc);
            }
        }
        let _ = self.dispatch_module(body_slot, |m, sim, ctx| {
            if let Some(body) = m.as_body_mut() {
                body.attempt_damage(sim, ctx, dmg);
            }
        });
    }

    /// Routes healing through `target`'s `BodyFacet`.
    pub fn attempt_healing_on(&mut self, target: ObjectSlot, healing: &mut DamageInfo) {
        let Some(body_slot) = self.world.objects.get(target).and_then(|o| o.body_slot) else {
            return;
        };
        if self.world.modules.is_executing(body_slot) {
            let amount = healing.input.amount;
            if amount > 0.0 {
                let _ = self.world.modules.push_deferred_op(
                    body_slot,
                    DeferredSelfOp::ChangeHealth {
                        delta: amount,
                        change_type: 0,
                    },
                );
            }
            return;
        }
        if let Some(p) = self.world.modules.payload(body_slot) {
            let sc = p.sync_sidecar();
            if sc != ModuleSidecar::None {
                self.world.modules.set_sidecar(body_slot, sc);
            }
        }
        let _ = self.dispatch_module(body_slot, |m, sim, ctx| {
            if let Some(body) = m.as_body_mut() {
                body.attempt_healing(sim, ctx, healing);
            }
        });
    }

    /// `m_weaponSet.updateWeaponSet(this)`.
    fn update_weapon_set(&mut self, owner: ObjectSlot) {
        let frame = self.world.frame;
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        let set = obj
            .thing
            .template_override()
            .get_final(&self.rules.thing_factory)
            .and_then(|t| t.find_weapon_template_set(&obj.weapon_set_flags));
        if let Some(set) = set {
            obj.weapon_set.update_weapon_set(set, frame);
        }
    }

    /// Spawns an object from `tmpl` with explicit `initial_status` flags matching
    /// `ThingFactory::newObject(tmpl, team, statusBits)`.

    pub fn spawn_object_with_status(
        &mut self,
        tmpl: ThingTemplateId,
        team: TeamId,
        pos: Coord3D,
        angle: Real,
        initial_status: ObjectStatusMaskType,
    ) -> ObjectSlot {
        let tmpl = self.pick_build_variation(tmpl);
        // `Object::setTeam`: a dead player or an observer gets nothing new.
        let team = if team != TeamId::INVALID && self.player_is_active(team) == FALSE {
            self.player_default_team(self.world.neutral_team_id)
        } else {
            team
        };
        let id = self.world.allocate_object_id();
        let tmpl_data = self
            .rules
            .thing_factory
            .find_by_template_id_final(tmpl.0 as u16)
            .map(|t| {
                let vision_range = t.friend_calc_vision_range();
                let mut shroud_clearing_range = t.friend_calc_shroud_clearing_range();
                if shroud_clearing_range == -1.0 {
                    shroud_clearing_range = vision_range;
                }
                (
                    t.get_template_geometry_info().clone(),
                    t.is_trainable(),
                    t.get_behavior_module_info().nuggets().to_vec(),
                    vision_range,
                    shroud_clearing_range,
                    t.get_occlusion_delay(),
                )
            });
        let (geom, trainable, nuggets, vision_range, shroud_clearing_range, occlusion) = match tmpl_data {
            Some(data) => data,
            None => (GeometryInfo::default(), FALSE, Vec::new(), 0.0, 0.0, 0),
        };

        let mut record = ObjectRecord::new(id, tmpl, team, geom);
        record.status = initial_status;
        record.experience_tracker.set_trainable(trainable);
        record.vision_range = vision_range;
        record.shroud_clearing_range = shroud_clearing_range;
        record.shroud_range = 0.0;
        record.safe_occlusion_frame = self.world.frame.wrapping_add(occlusion);
        let mut dummy_reactor = crate::object::thing::NoopTransformReactor;
        let has_template = self
            .rules
            .thing_factory
            .find_by_template_id_final(tmpl.0 as u16)
            .is_some();
        if has_template {
            // `setPosition` then `setOrientation`, so that the angle is stored as
            // given (normalized) rather than read back from the matrix.
            let factory = &self.rules.thing_factory;
            let terrain = self.terrain.as_ref();
            record
                .thing
                .set_position(factory, &pos, terrain, &mut dummy_reactor);
            record
                .thing
                .set_orientation(factory, angle, terrain, &mut dummy_reactor);
        } else {
            // A thing without a template has no kind-of bits to consult.
            let mut mtx = zh_common::math::Matrix3D::identity();
            self.terrain.align_on_terrain(angle, &pos, FALSE, &mut mtx);
            record.thing.set_transform_matrix(&mtx, &mut dummy_reactor);
        }
        if !has_template {
            let slot = self.world.objects.spawn(id, record, true);
            self.world.team_member_prepend(team, slot);
            self.world.partition.register(id);
            self.client.on_object_created(id, tmpl);
            return slot;
        }

        // Attach helpers + INI behavior modules while unlinked so constructor initial
        // sleep frames are preserved when pushing UPDATE facets into SleepyUpdateHeap.
        let slot = self.world.objects.spawn(id, record, false);
        self.world.team_member_prepend(team, slot);
        self.adjust_team_power(slot, team, TRUE);
        crate::modules::helper::attach_object_helpers(self, slot);

        let mut unported_ai = false;
        for nug in &nuggets {
            let Some(desc) = self
                .rules
                .module_registry
                .find_descriptor(&nug.name, ModuleType::Behavior)
                .cloned()
            else {
                continue;
            };
            let Some(create_fn) = desc.create_module else {
                if desc.is_ai_module {
                    self.ai_construct(slot);
                    unported_ai = true;
                }
                continue;
            };
            let Some(mod_data) = self.rules.module_data_store.get(nug.data_id) else {
                continue;
            };
            let ctx = ModuleContext {
                mod_slot: ModuleSlot::INVALID,
                owner_slot: slot,
                owner_id: id,
                tag_key: nug.tag_key,
                template_data_id: nug.data_id,
            };
            let module = create_fn(mod_data, ctx);
            let mod_slot = self.world.attach_module(
                slot,
                nug.tag_key,
                nug.data_id,
                desc.facet_mask,
                desc.update_phase,
                module,
            );
            let _ = self.dispatch_module(mod_slot, |m, sim, ctx| {
                m.on_construct(sim, ctx);
            });
        }

        // The end of `Object::Object`'s module loop.
        self.adopt_team_orders(slot);

        let behaviors: Vec<(ModuleSlot, FacetMask)> = self
            .world
            .objects
            .get(slot)
            .map_or_else(Vec::new, |o| o.behaviors.clone());
        // Run `on_object_created` while unlinked (matching C++ `Object::Object`) so
        // constructor-equivalent `set_wake_frame` calls set `next_call_frame` prior to
        // `register_update_module`.
        for &(ms, _) in &behaviors {
            if self.world.modules.is_alive(ms) {
                let entry = self
                    .world
                    .modules
                    .payload(ms)
                    .and_then(|m| m.ai_call_entry());
                if let Some(entry) = entry {
                    let ctx = self.world.modules.meta(ms).context(ms);
                    entry(self, ctx, &AiCall::ObjectCreated);
                    continue;
                }
                let _ = self.dispatch_module(ms, |m, sim, ctx| {
                    m.on_object_created(sim, ctx);
                });
            }
        }
        if unported_ai {
            self.ai_init_state_machine(slot);
        }
        self.world.objects.link_into_world(slot);
        // `sendObjectCreated` binds the drawable after the modules' `onObjectCreated`:
        // `friend_bindToDrawable` gives it the weapon set flags held by then.
        if let Some(obj) = self.world.objects.get_mut(slot) {
            for i in 0..WeaponSetType::Count as Int {
                let Some(flag) = WeaponSetType::from_i32(i) else {
                    continue;
                };
                if let Some(condition) = weapon_set_model_condition(flag) {
                    if obj.weapon_set_flags.test(i) != FALSE {
                        obj.set_model_condition_state(condition);
                    } else {
                        obj.clear_model_condition_state(condition);
                    }
                }
            }
        }
        for &(ms, mask) in &behaviors {
            if mask.contains(FacetMask::UPDATE) {
                self.world.sleepy_updates.register_update_module(
                    &mut self.world.modules,
                    ms,
                    self.world.frame,
                );
            }
        }
        for &(ms, mask) in &behaviors {
            if mask.contains(FacetMask::CREATE) && self.world.modules.is_alive(ms) {
                let _ = self.dispatch_module(ms, |m, sim, ctx| {
                    if let Some(c) = m.as_create_mut() {
                        c.on_create(sim, ctx);
                    }
                });
            }
        }

        // `ThingFactory::newObject` registers with the partition after the create
        // modules and before `initObject`.
        self.world.partition.register(id);

        // `initObject`: a new object takes its player's upgrades, then its active
        // battle plan bonuses.
        self.update_upgrade_modules(slot);
        if self
            .world
            .objects
            .get(slot)
            .is_some_and(|o| o.is_receiving_difficulty_bonus == FALSE)
            && self.world.objects_should_receive_difficulty_bonus != FALSE
        {
            self.set_receiving_difficulty_bonus(slot, TRUE);
        }
        battle_plan_update::battle_plan_team_member(self, team, slot, TRUE);

        self.note_object_count_for_trigger_areas(slot);

        // C++ builds the weapon set last (`updateWeaponSet` closes `initObject`), so module
        // constructors neither see its weapons nor share a reload with them.
        self.update_weapon_set(slot);

        // The original creates the object at the origin and positions it afterwards, so
        // `OFF_MAP` is only evaluated for a position that differs from the origin.
        let placed = self.world.objects.get(slot).is_some_and(|o| {
            let p = o.thing.get_position();
            [p.x, p.y, p.z]
                .iter()
                .any(|&v| zh_common::math::gm_fabsf(v) > TRANSFORM_THRESHOLD)
        });
        if placed {
            self.update_off_map(slot);
        }

        self.client.on_object_created(id, tmpl);
        self.radar_add(slot);
        slot
    }

    /// Completes a player-level upgrade for the player controlling `team_id`
    /// (`Player::addUpgrade`).
    pub fn grant_player_upgrade(&mut self, team_id: TeamId, upgrade_name: &str) {
        let Some(upgrade_mask) = self
            .rules
            .upgrade_center
            .find_upgrade(upgrade_name, &mut self.rules.name_keys)
            .map(|ut| ut.upgrade_mask().clone())
        else {
            return;
        };
        if let Some(player_idx) = self.controlling_player(team_id) {
            self.complete_player_upgrade(player_idx, upgrade_name, &upgrade_mask);
        }
    }

    fn energy_object_info(&self, owner: ObjectSlot) -> Option<EnergyObjectInfo> {
        let obj = self.world.objects.get(owner)?;
        let tmpl = obj
            .thing
            .template_override()
            .get_final(&self.rules.thing_factory)?;
        Some(EnergyObjectInfo {
            energy_production: tmpl.get_energy_production(),
            energy_bonus: tmpl.get_energy_bonus(),
            is_disabled: obj.is_disabled(),
        })
    }

    /// The energy half of `Player::becomingTeamMember`, which every `Object::setTeam`
    /// runs (also at construction and destruction): unless under construction,
    /// `Object::friend_adjustPowerForPlayer`. A disabled producer is not counted.
    fn adjust_team_power(&mut self, owner: ObjectSlot, team_id: TeamId, incoming: Bool) {
        let under_construction = self.world.objects.get(owner).is_none_or(|o| {
            o.status.test(ObjectStatusType::UnderConstruction.as_i32()) != FALSE
        });
        let Some(info) = self.energy_object_info(owner) else {
            return;
        };
        let Some(player_idx) = self.controlling_player(team_id) else {
            return;
        };
        if under_construction
            || info.energy_production == 0
            || (info.is_disabled != FALSE && info.energy_production > 0)
        {
            return;
        }
        self.change_energy(player_idx, |energy, frame, told| {
            if incoming != FALSE {
                energy.object_entering_influence(Some(info), frame, told);
            } else {
                energy.object_leaving_influence(Some(info), frame, told);
            }
        });
    }

    /// `Object::onDisabledEdge`: every behaviour, then the power adjustment.
    fn on_disabled_edge(&mut self, owner: ObjectSlot, becoming_disabled: Bool) {
        let behaviors: Vec<ModuleSlot> = self
            .world
            .objects
            .get(owner)
            .map_or_else(Vec::new, |o| o.behaviors.iter().map(|&(ms, _)| ms).collect());
        let ai = self.world.objects.get(owner).and_then(|o| o.ai_slot);
        for ms in behaviors {
            if self.world.modules.is_alive(ms) {
                if Some(ms) == ai
                    && self.call_ai(owner, &AiCall::DisabledEdge(becoming_disabled))
                {
                    continue;
                }
                let _ = self.dispatch_hook(Some("onDisabledEdge"), ms, |m, sim, ctx| {
                    m.on_disabled_edge(sim, ctx, becoming_disabled);
                });
            }
        }
        self.adjust_power_on_disabled_edge(owner, becoming_disabled);
    }

    /// `Object::pauseAllSpecialPowers`.
    fn pause_all_special_powers(&mut self, owner: ObjectSlot, pause: Bool) {
        let slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::SPECIAL_POWER))
                .map(|&(s, _)| s)
                .collect()
        });
        for ms in slots {
            if self.world.modules.is_executing(ms) {
                let _ = self
                    .world
                    .modules
                    .push_deferred_op(ms, DeferredSelfOp::SpecialPowerPause { pause });
            } else {
                let _ = self.dispatch_module(ms, |m, sim, ctx| {
                    if let Some(sp) = m.as_special_power_mut() {
                        sp.pause_countdown(sim, ctx, pause);
                    }
                });
            }
        }
    }

    /// `WeaponSet::weaponSetOnWeaponBonusChange`.
    fn weapon_set_on_weapon_bonus_change(&mut self, owner: ObjectSlot) {
        for wslot in [
            WeaponSlotType::Primary,
            WeaponSlotType::Secondary,
            WeaponSlotType::Tertiary,
        ] {
            crate::object::weapon_fire::on_weapon_bonus_change(self, owner, wslot);
        }
    }

    fn adjust_power_on_disabled_edge(&mut self, owner: ObjectSlot, becoming_disabled: Bool) {
        let Some((team_id, under_const, power)) = self.world.objects.get(owner).and_then(|o| {
            let tmpl = o
                .thing
                .template_override()
                .get_final(&self.rules.thing_factory)?;
            Some((
                o.team_id,
                o.status.test(ObjectStatusType::UnderConstruction.as_i32()) != FALSE,
                tmpl.get_energy_production(),
            ))
        }) else {
            return;
        };
        #[cfg(feature = "retail-crc")]
        let _ = under_const;
        #[cfg(not(feature = "retail-crc"))]
        if under_const {
            return;
        }
        if power > 0 {
            self.adjust_player_power(team_id, power, Bool::from(becoming_disabled == FALSE));
        }
    }

    fn select_and_trigger_slow_death(
        &mut self,
        owner: ObjectSlot,
        caller_slot: Option<ModuleSlot>,
        caller_applicable: Bool,
        caller_prob: Int,
        dmg: &DamageInfo,
    ) -> Bool {
        let beh_slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::SLOW_DEATH))
                .map(|&(s, _)| s)
                .collect()
        });
        let mut total: Int = 0;
        let mut applicable = Vec::new();
        for &ms in &beh_slots {
            if caller_slot == Some(ms) {
                if caller_applicable != FALSE {
                    total = total.wrapping_add(caller_prob);
                    applicable.push((ms, caller_prob));
                }
            } else if let Ok(Some(w)) = self.dispatch_hook(Some("isDieApplicable"), ms, |m, sim, ctx| {
                let sd = m.as_slow_death()?;
                if sd.is_die_applicable(sim, ctx, dmg) != FALSE {
                    Some(sd.get_probability_modifier(sim, ctx, dmg))
                } else {
                    None
                }
            }) {
                total = total.wrapping_add(w);
                applicable.push((ms, w));
            }
        }
        if total <= 0 {
            return FALSE;
        }
        let mut roll = self.rng_logic_int(1, total);
        for (ms, w) in applicable {
            roll = roll.wrapping_sub(w);
            if roll <= 0 {
                if caller_slot == Some(ms) {
                    return TRUE;
                }
                let _ = self.dispatch_module(ms, |m, sim, ctx| {
                    if let Some(sd) = m.as_slow_death_mut() {
                        sd.begin_slow_death(sim, ctx, dmg);
                    }
                });
                return FALSE;
            }
        }
        FALSE
    }
}

struct ObjectExpParent<'a> {
    tmpl: &'a ThingTemplate,
    killer_rel: Relationship,
    level_change: Option<(VeterancyLevel, VeterancyLevel, Bool)>,
}

impl<'a> ExperienceParentAccess for ObjectExpParent<'a> {
    fn is_template_trainable(&self) -> Bool {
        self.tmpl.is_trainable()
    }

    fn get_experience_required(&self, level: Int) -> Int {
        self.tmpl
            .get_experience_required(level.clamp(0, 3) as usize)
    }

    fn get_experience_value(&self, level: Int) -> Int {
        self.tmpl.get_experience_value(level.clamp(0, 3) as usize)
    }

    fn get_relationship_with_killer(&self) -> Relationship {
        self.killer_rel
    }

    fn on_veterancy_level_changed(
        &mut self,
        old_level: VeterancyLevel,
        new_level: VeterancyLevel,
        provide_feedback: Bool,
    ) {
        self.level_change = Some((old_level, new_level, provide_feedback));
    }

    fn forward_experience_to_sink(
        &mut self,
        _sink_id: ObjectId,
        _scaled_exp_gain: Int,
        _can_scale_for_bonus: Bool,
    ) -> bool {
        false
    }

    fn forward_set_exp_and_level_to_sink(
        &mut self,
        _sink_id: ObjectId,
        _experience_in: Int,
        _provide_feedback: Bool,
    ) -> bool {
        false
    }
}

impl SimView for SimContext {
    fn contain_apparent_controlling_player(&self, container: ObjectSlot, observer: Int) -> Option<Int> {
        let ms = self.world.objects.get(container)?.contain_slot?;
        let contain = self.world.modules.payload(ms)?.as_contain()?;
        let ctx = self.world.modules.meta(ms).context(ms);
        contain.apparent_controlling_player_index(self, ctx, observer)
    }

    fn ai_is_idle(&self, owner: ObjectSlot) -> Bool {
        self.world
            .objects
            .get(owner)
            .and_then(|o| o.ai_slot)
            .and_then(|ms| self.world.modules.payload(ms))
            .and_then(|m| m.as_ai())
            .map_or(TRUE, |ai| ai.is_idle())
    }

    fn ai_is_busy(&self, owner: ObjectSlot) -> Bool {
        self.world
            .objects
            .get(owner)
            .and_then(|o| o.ai_slot)
            .and_then(|ms| self.world.modules.payload(ms))
            .and_then(|m| m.as_ai())
            .map_or(FALSE, |ai| ai.is_busy())
    }

    fn spawn_may_self_task_ai(&self, owner: ObjectSlot, max_self_taskers_ratio: Real) -> Option<Bool> {
        let ms = self.world.objects.get(owner)?.spawn_slot?;
        let spawn = self.world.modules.payload(ms)?.as_spawn_behavior()?;
        let ctx = self.world.modules.meta(ms).context(ms);
        Some(spawn.may_spawn_self_task_ai(self, ctx, max_self_taskers_ratio))
    }

    fn ai_is_moving(&self, owner: ObjectSlot) -> Bool {
        self.world
            .objects
            .get(owner)
            .and_then(|o| o.ai_slot)
            .and_then(|ms| self.world.modules.payload(ms))
            .and_then(|m| m.as_ai())
            .map_or(FALSE, |ai| ai.is_moving())
    }

    fn ai_current_state_id(&self, owner: ObjectSlot) -> Int {
        self.world
            .objects
            .get(owner)
            .and_then(|o| o.ai_slot)
            .and_then(|ms| self.world.modules.payload(ms))
            .and_then(|m| m.as_ai())
            .map_or(-1, |ai| ai.current_state_id())
    }

    fn ai_attack_priority(&self, owner: ObjectSlot, victim: ObjectSlot) -> Option<Int> {
        self.world
            .objects
            .get(owner)
            .and_then(|o| o.ai_slot)
            .and_then(|ms| self.world.modules.payload(ms))
            .and_then(|m| m.as_ai())
            .and_then(|ai| ai.attack_priority(self, victim))
    }

    fn find_special_ability_update(&self, owner: ObjectSlot, power_type: SpecialPowerType) -> Option<ModuleSlot> {
        let obj = self.world.objects.get(owner)?;
        obj.behaviors
            .iter()
            .filter(|&&(_, mask)| mask.contains(FacetMask::SPECIAL_POWER_UPDATE))
            .map(|&(ms, _)| ms)
            .find(|&ms| {
                let data_id = self.world.modules.meta(ms).context(ms).template_data_id;
                self.module_data(data_id)
                    .and_then(|d| d.as_any().downcast_ref::<SpecialAbilityUpdateModuleData>())
                    .is_some_and(|d| d.power_type(self.rules()) == power_type)
            })
    }

    fn special_ability_is_active(&self, module: ModuleSlot) -> Bool {
        self.world
            .modules
            .payload(module)
            .and_then(|m| m.as_special_power_update())
            .map_or(FALSE, |f| f.is_active())
    }

    fn has_countermeasures(&self, object: ObjectSlot) -> Bool {
        self.world
            .objects
            .get(object)
            .and_then(|o| o.countermeasures_slot)
            .and_then(|slot| self.world.modules.payload(slot))
            .and_then(|m| m.as_countermeasures())
            .map_or(FALSE, |f| f.is_active())
    }

    fn object_jet_ai(&self, owner: ObjectSlot) -> Option<JetAiState> {
        let obj = self.world.objects.get(owner)?;
        obj.behaviors.iter().find_map(|&(ms, _)| {
            self.world.modules.payload(ms)?.as_ai()?.jet_ai()
        })
    }

    fn ai_turret_for_cur_weapon(&self, owner: ObjectSlot) -> WhichTurretType {
        let Some(ms) = self.world.objects.get(owner).and_then(|o| o.ai_slot) else {
            return WhichTurretType::Invalid;
        };
        let Some(ai) = self.world.modules.payload(ms).and_then(|m| m.as_ai()) else {
            return WhichTurretType::Invalid;
        };
        let ctx = self.world.modules.meta(ms).context(ms);
        ai.which_turret_for_cur_weapon(self, ctx)
    }

    fn ai_turret_in_natural_position(&self, owner: ObjectSlot, turret: WhichTurretType) -> Bool {
        let under_construction = self.world.objects.get(owner).is_some_and(|o| {
            o.status.test(ObjectStatusType::UnderConstruction as i32) != FALSE
        });
        self.world
            .objects
            .get(owner)
            .and_then(|o| o.ai_slot)
            .and_then(|ms| self.world.modules.payload(ms)?.as_ai())
            .map_or(FALSE, |ai| ai.turret_natural_position(turret, under_construction))
    }

    fn player_battle_plans(&self, player: Int) -> Option<&PlayerBattlePlans> {
        self.world.players.player(player).map(|p| &p.battle_plans)
    }

    fn special_ability_charges(&self, module: ModuleSlot, producer: ObjectId) -> Option<(UnsignedInt, UnsignedInt, bool)> {
        let data_id = self.world.modules.meta(module).context(module).template_data_id;
        let max = self
            .module_data(data_id)?
            .as_any()
            .downcast_ref::<SpecialAbilityUpdateModuleData>()?
            .max_special_objects;
        let update = self.world.modules.payload(module)?.as_special_power_update()?;
        let placed = update.find_special_object_with_producer_id(self, producer).is_some();
        Some((update.special_object_count(), max, placed))
    }

    fn scripted_action_answer(&self, actor: ObjectSlot, target: ObjectSlot, query: ActionQuery) -> Option<Bool> {
        let answers = self.world.action_permissions.as_ref()?;
        let ids = self.world.objects.id_of(actor).zip(self.world.objects.id_of(target));
        Some(Bool::from(ids.is_some_and(|(a, t)| answers.contains(&(a, t, query)))))
    }

    fn is_clear_line_of_sight(&self, owner: ObjectSlot, other: ObjectSlot) -> Bool {
        let top = |slot| {
            self.world.objects.get(slot).map(|o| {
                let mut pos = *o.thing.get_position();
                pos.z += o.geometry.get_max_height_above_position();
                pos
            })
        };
        match (top(owner), top(other)) {
            (Some(a), Some(b)) => self.terrain.is_clear_line_of_sight(&a, &b),
            _ => FALSE,
        }
    }

    fn is_in_range_bounding_2d(&self, owner: ObjectSlot, target: ObjectSlot, radius: Real) -> Bool {
        Bool::from(
            self.search_partition_from_object(owner, radius, DistanceCalculationType::FromBoundingSphere2d)
                .contains(&target),
        )
    }

    fn find_objects_near_to_far(&self, center: &Coord3D, radius: Real) -> Vec<ObjectSlot> {
        let objects = &self.world.objects;
        let factory = &self.rules.thing_factory;
        self.world
            .partition
            .iterate_objects_in_range(
                QueryCenter::Position(*center),
                radius,
                DistanceCalculationType::FromCenter2d,
                IterOrderType::SortedNearToFar,
                &|id| partition_object(objects, factory, id),
                &mut |_| true,
            )
            .into_iter()
            .filter_map(|(id, _)| objects.slot_by_id(id))
            .collect()
    }

    fn closest_object_from(&self, owner: ObjectSlot, radius: Real, rule: DistanceCalculationType, filter: &mut dyn FnMut(ObjectSlot) -> bool) -> Option<ObjectSlot> {
        let objects = &self.world.objects;
        let factory = &self.rules.thing_factory;
        let lookup = |id| partition_object(objects, factory, id);
        let me = lookup(objects.id_of(owner)?)?;
        let mut allow = |id| objects.slot_by_id(id).is_some_and(&mut *filter);
        let found = self.world.partition.get_closest_object(QueryCenter::Object(&me), radius, rule, &lookup, &mut allow);
        found.id.and_then(|id| objects.slot_by_id(id))
    }

    fn objects_near_to_far_at(&self, pos: &Coord3D, radius: Real, rule: DistanceCalculationType, filter: &mut dyn FnMut(ObjectSlot) -> bool) -> Vec<ObjectSlot> {
        let objects = &self.world.objects;
        let factory = &self.rules.thing_factory;
        let lookup = |id| partition_object(objects, factory, id);
        let mut allow = |id| objects.slot_by_id(id).is_some_and(&mut *filter);
        self.world
            .partition
            .iterate_objects_in_range(QueryCenter::Position(*pos), radius, rule, IterOrderType::SortedNearToFar, &lookup, &mut allow)
            .into_iter()
            .filter_map(|(id, _)| objects.slot_by_id(id))
            .collect()
    }

    fn objects_from_near_to_far(&self, owner: ObjectSlot, radius: Real, rule: DistanceCalculationType, filter: &mut dyn FnMut(ObjectSlot) -> bool) -> Vec<ObjectSlot> {
        let objects = &self.world.objects;
        let factory = &self.rules.thing_factory;
        let lookup = |id| partition_object(objects, factory, id);
        let Some(me) = objects.id_of(owner).and_then(lookup) else {
            return Vec::new();
        };
        let mut allow = |id| objects.slot_by_id(id).is_some_and(&mut *filter);
        self.world
            .partition
            .iterate_objects_in_range(QueryCenter::Object(&me), radius, rule, IterOrderType::SortedNearToFar, &lookup, &mut allow)
            .into_iter()
            .filter_map(|(id, _)| objects.slot_by_id(id))
            .collect()
    }

    fn find_closest_team_object_of_kind(&self, center: &Coord3D, radius: Real, kind: KindOfType, team_id: TeamId) -> Option<ObjectSlot> {
        let objects = &self.world.objects;
        let factory = &self.rules.thing_factory;
        let player = self.player_index_for_team(team_id);
        let closest = self.world.partition.get_closest_object(
            QueryCenter::Position(*center),
            radius,
            DistanceCalculationType::FromCenter2d,
            &|id| partition_object(objects, factory, id),
            &mut |id| {
                objects.slot_by_id(id).is_some_and(|s| {
                    self.object_is_kind_of(s, kind) != FALSE
                        && objects
                            .get(s)
                            .is_some_and(|o| self.player_index_for_team(o.team_id) == player)
                })
            },
        );
        closest.id.and_then(|id| objects.slot_by_id(id))
    }

    fn lifetime_die_frame(&self, owner: ObjectSlot) -> Option<UnsignedInt> {
        self.behavior_slots(owner).into_iter().find_map(|ms| {
            self.world
                .modules
                .payload(ms)?
                .as_any()?
                .downcast_ref::<crate::modules::update::lifetime_update::LifetimeUpdate>()
                .map(|m| m.die_frame)
        })
    }

    fn object_has_template_module(&self, owner: ObjectSlot, name: &str) -> Bool {
        Bool::from(self.world.objects.get(owner).is_some_and(|o| {
            o.thing
                .template_override()
                .get_final(&self.rules.thing_factory)
                .is_some_and(|t| {
                    t.get_behavior_module_info()
                        .nuggets()
                        .iter()
                        .chain(t.get_client_update_module_info().nuggets())
                        .any(|n| n.name == name)
                })
        }))
    }

    fn command_set_button(&self, set_name: &str, index: usize) -> Option<CommandButtonId> {
        if let Some(over) = self
            .world
            .control_bar_overrides
            .get(&(set_name.to_owned(), index as Int))
        {
            return *over;
        }
        self.rules
            .command_store
            .find_command_set(set_name)
            .and_then(|set| set.buttons.get(index).copied().flatten())
    }

    fn object_command_set_string(&self, owner: ObjectSlot) -> String {
        let Some(o) = self.world.objects.get(owner) else {
            return String::new();
        };
        if !o.command_set_override.is_empty() {
            return o.command_set_override.clone();
        }
        o.thing
            .template_override()
            .get_final(&self.rules.thing_factory)
            .map_or_else(String::new, |t| t.friend_get_command_set_string().to_owned())
    }

    fn frame(&self) -> UnsignedInt {
        self.world.frame
    }

    fn frame_objects_changed_trigger_areas(&self) -> UnsignedInt {
        self.world.trigger_areas_changed_frame
    }

    fn rules(&self) -> &RulesRegistry {
        &self.rules
    }

    fn module_data(&self, id: ModuleDataId) -> Option<&dyn ModuleData> {
        self.rules.module_data_store.get(id)
    }

    fn find_object(&self, id: ObjectId) -> Option<ObjectSlot> {
        self.world.objects.slot_by_id(id)
    }

    fn object(&self, slot: ObjectSlot) -> Option<&ObjectRecord> {
        self.world.objects.get(slot)
    }

    fn module_sidecar(&self, slot: ModuleSlot) -> ModuleSidecar {
        self.world.modules.sidecar(slot)
    }

    fn terrain(&self) -> &dyn ThingTerrainAccess {
        self.terrain.as_ref()
    }

    fn get_wake_frame(&self, slot: ModuleSlot) -> UpdateSleepTime {
        if !self.world.modules.is_alive(slot) {
            return UpdateSleepTime::FOREVER;
        }
        self.world
            .modules
            .schedule(slot)
            .get_wake_frame(self.world.frame)
    }

    fn module_schedule(&self, slot: ModuleSlot) -> Option<crate::scheduler::UpdateModuleScheduleState> {
        if !self.world.modules.is_alive(slot) {
            return None;
        }
        Some(*self.world.modules.schedule(slot))
    }

    fn get_subdual_damage_heal_rate(&self, owner: ObjectSlot) -> UnsignedInt {
        let Some(bs) = self.world.objects.get(owner).and_then(|o| o.body_slot) else {
            return 0;
        };
        if let Some(body) = self.world.modules.payload(bs).and_then(|m| m.as_body()) {
            return body.get_subdual_damage_heal_rate();
        }
        if !self.world.modules.is_alive(bs) {
            return 0;
        }
        let data_id = self.world.modules.meta(bs).template_data_id;
        self.rules
            .module_data_store
            .get(data_id)
            .map_or(0, |d| d.subdual_damage_heal_rate())
    }

    fn get_subdual_damage_heal_amount(&self, owner: ObjectSlot) -> Real {
        let Some(bs) = self.world.objects.get(owner).and_then(|o| o.body_slot) else {
            return 0.0;
        };
        if let Some(body) = self.world.modules.payload(bs).and_then(|m| m.as_body()) {
            return body.get_subdual_damage_heal_amount();
        }
        if !self.world.modules.is_alive(bs) {
            return 0.0;
        }
        let data_id = self.world.modules.meta(bs).template_data_id;
        self.rules
            .module_data_store
            .get(data_id)
            .map_or(0.0, |d| d.subdual_damage_heal_amount())
    }

    fn has_any_subdual_damage(&self, owner: ObjectSlot) -> Bool {
        let Some(bs) = self.world.objects.get(owner).and_then(|o| o.body_slot) else {
            return FALSE;
        };
        if let Some(body) = self.world.modules.payload(bs).and_then(|m| m.as_body()) {
            return body.has_any_subdual_damage();
        }
        match self.world.modules.sidecar(bs) {
            ModuleSidecar::Body {
                current_subdual_damage,
                ..
            } => Bool::from(current_subdual_damage > 0.0),
            _ => FALSE,
        }
    }

    /// `a`'s `Object::getRelationship(b)`; the argument order matters.
    fn player_relationship(&self, a: ObjectSlot, b: ObjectSlot) -> Relationship {
        let Some(oa) = self.world.objects.get(a) else {
            return Relationship::Neutral;
        };
        let Some(ob) = self.world.objects.get(b) else {
            return Relationship::Neutral;
        };
        // An undetected defector auto-acquires nobody, and everybody takes it for their own.
        if oa.is_undetected_defector() != FALSE {
            return Relationship::Neutral;
        }
        if ob.is_undetected_defector() != FALSE {
            return Relationship::Allies;
        }
        self.world.relation_of_team(oa.team_id, ob.team_id)
    }

    fn player_has_science(&self, team_id: TeamId, science: ScienceType) -> Bool {
        Bool::from(
            self.player_of_team(team_id)
                .is_some_and(|p| p.has_science(science)),
        )
    }

    fn player_is_preorder(&self, team_id: TeamId) -> Bool {
        Bool::from(
            self.player_of_team(team_id)
                .is_some_and(|p| p.is_preorder),
        )
    }

    fn weapon_bonus_condition_flags(&self, owner: ObjectSlot) -> UnsignedInt {
        let Some(obj) = self.world.objects.get(owner) else {
            return 0;
        };
        let mut flags = obj.weapon_bonus_condition;
        if let Some(container) = obj.contained_by.and_then(|c| self.world.objects.get(c)) {
            if container.contain_passes_weapon_bonus != FALSE {
                flags |= container.weapon_bonus_condition;
            }
        }
        flags
    }

    fn is_reload_time_shared(&self, owner: ObjectSlot) -> Bool {
        self.world
            .objects
            .get(owner)
            .map_or(FALSE, |o| o.weapon_set.is_shared_reload_time())
    }

    fn weapon_barrel_count(&self, owner: ObjectSlot, wslot: WeaponSlotType) -> Int {
        let Some(object) = self.world.objects.get(owner) else {
            return 0;
        };
        let slot = wslot.as_i32() as usize;
        match object.weapon_barrel_count[slot] {
            0 => crate::object::model_bones::object_bones(&self.rules, object)
                .map_or(0, |b| b.barrel_count(slot)),
            set => set,
        }
    }

    fn last_shot_fired_frame(&self, owner: ObjectSlot) -> UnsignedInt {
        self.world.objects.get(owner).map_or(0, |o| {
            o.weapon_set
                .weapons
                .iter()
                .flatten()
                .fold(0, |recent, w| recent.max(w.last_fire_frame))
        })
    }

    fn player_completed_upgrades(&self, team_id: TeamId) -> UpgradeMaskType {
        self.controlling_player(team_id)
            .and_then(|p| self.world.players.player(p))
            .map_or_else(UpgradeMaskType::new, |p| p.upgrades_completed.clone())
    }

    fn player_has_upgrade(&self, team_id: TeamId, mask: &UpgradeMaskType) -> Bool {
        if self
            .controlling_player(team_id)
            .and_then(|p| self.world.players.player(p))
            .is_some_and(|p| p.upgrades_completed.test_for_any(mask) != FALSE)
        {
            TRUE
        } else {
            FALSE
        }
    }

    fn adjust_damage_by_armor(
        &self,
        target: ObjectSlot,
        armor_set_flags: &ArmorSetFlags,
        damage_type: DamageType,
        amount: Real,
    ) -> Real {
        let Some(obj) = self.world.objects.get(target) else {
            return amount;
        };
        let Some(tmpl) = obj.thing.template_override().get_final(&self.rules.thing_factory) else {
            return amount;
        };
        let armor_tmpl = tmpl
            .find_armor_template_set(armor_set_flags)
            .and_then(|set| set.get_armor_template());
        Armor::new(armor_tmpl).adjust_damage(damage_type, amount)
    }

    fn ai_enable_repulsors(&self) -> Bool {
        self.rules.ai_data.enable_repulsors
    }

    fn object_would_ignite(&self, owner: ObjectSlot) -> Bool {
        self.world
            .objects
            .get(owner)
            .and_then(|obj| {
                obj.behaviors.iter().find_map(|&(ms, _)| {
                    self.world
                        .modules
                        .payload(ms)
                        .and_then(|m| m.as_flammable())
                })
            })
            .map_or(FALSE, |f| f.would_ignite())
    }

    fn closest_would_ignite_object(&self, owner: ObjectSlot, range: Real) -> Option<ObjectSlot> {
        let objects = &self.world.objects;
        let factory = &self.rules.thing_factory;
        let me = objects
            .id_of(owner)
            .and_then(|id| partition_object(objects, factory, id))?;
        let found = self.world.partition.get_closest_object(
            QueryCenter::Object(&me),
            range,
            DistanceCalculationType::FromCenter3d,
            &|id| partition_object(objects, factory, id),
            &mut |id| {
                objects
                    .slot_by_id(id)
                    .is_some_and(|slot| self.object_would_ignite(slot) != FALSE)
            },
        );
        found.id.and_then(|id| objects.slot_by_id(id))
    }

    fn has_module_by_name_key(&self, owner: ObjectSlot, mod_name_key: NameKeyType) -> bool {
        let Some(obj) = self.world.objects.get(owner) else {
            return false;
        };
        obj.behaviors.iter().any(|&(ms, _)| {
            self.world
                .modules
                .payload(ms)
                .is_some_and(|p| p.module_name_key() == mod_name_key)
        })
    }

    fn player_money(&self, team_id: TeamId) -> UnsignedInt {
        self.controlling_player(team_id)
            .map_or(0, |p| self.money_of(p))
    }

    fn player_ai_base_center(&self, team_id: TeamId) -> Option<Coord3D> {
        self.world
            .ai_players
            .get(&self.player_index_for_team(team_id))
            .filter(|ai| ai.base_center_set != FALSE)
            .map(|ai| ai.base_center)
    }

    fn player_is_human(&self, team_id: TeamId) -> Bool {
        Bool::from(
            self.player_of_member(team_id)
                .is_some_and(|p| p.player_type == PlayerType::Human),
        )
    }

    fn is_neutral_controlled(&self, owner: ObjectSlot) -> Bool {
        let Some(obj) = self.world.objects.get(owner) else {
            return TRUE;
        };
        if let Some(&neutral) = self.world.team_is_neutral.get(&obj.team_id) {
            return neutral;
        }
        Bool::from(obj.team_id.0 <= 0)
    }

    fn object_is_kind_of(&self, owner: ObjectSlot, kindof: KindOfType) -> Bool {
        let Some(obj) = self.world.objects.get(owner) else {
            return FALSE;
        };
        obj.thing
            .template_override()
            .get_final(&self.rules.thing_factory)
            .map_or(FALSE, |t| t.is_kind_of(kindof))
    }

    fn object_is_kind_of_multi(
        &self,
        owner: ObjectSlot,
        must_be_set: &KindOfMaskType,
        must_be_clear: &KindOfMaskType,
    ) -> Bool {
        let Some(obj) = self.world.objects.get(owner) else {
            return FALSE;
        };
        obj.thing
            .template_override()
            .get_final(&self.rules.thing_factory)
            .map_or(FALSE, |t| t.is_kind_of_multi(must_be_set, must_be_clear))
    }

    fn object_veterancy_level(&self, owner: ObjectSlot) -> VeterancyLevel {
        self.world
            .objects
            .get(owner)
            .map_or(VeterancyLevel::Regular, |o| {
                o.experience_tracker.get_veterancy_level()
            })
    }

    fn object_health_ratio(&self, owner: ObjectSlot) -> Real {
        let Some(bs) = self.world.objects.get(owner).and_then(|o| o.body_slot) else {
            return 0.0;
        };
        if let Some(b) = self.world.modules.payload(bs).and_then(|p| p.as_body()) {
            return div_safe_f32(b.get_health(), b.get_max_health());
        }
        match self.world.modules.sidecar(bs) {
            ModuleSidecar::Body {
                health, max_health, ..
            } => div_safe_f32(health, max_health),
            _ => 0.0,
        }
    }

    fn object_health(&self, owner: ObjectSlot) -> Real {
        let Some(bs) = self.world.objects.get(owner).and_then(|o| o.body_slot) else {
            return 0.0;
        };
        if let Some(b) = self.world.modules.payload(bs).and_then(|p| p.as_body()) {
            return b.get_health();
        }
        match self.world.modules.sidecar(bs) {
            ModuleSidecar::Body { health, .. } => health,
            _ => 0.0,
        }
    }

    fn object_body_damage_state(&self, owner: ObjectSlot) -> BodyDamageType {
        self.world
            .objects
            .get(owner)
            .and_then(|o| o.body_slot)
            .and_then(|bs| self.world.modules.payload(bs))
            .and_then(|p| p.as_body())
            .map_or(BodyDamageType::Pristine, |b| b.get_damage_state())
    }

    fn dock_is_open(&self, owner: ObjectSlot) -> Bool {
        self.dock_slot(owner)
            .and_then(|ds| self.world.modules.payload(ds))
            .and_then(|p| p.as_dock())
            .map_or(TRUE, |d| d.is_dock_open())
    }

    fn stealth_is_temporary_grant(&self, owner: ObjectSlot) -> Bool {
        self.world
            .objects
            .get(owner)
            .and_then(|o| o.stealth_slot)
            .and_then(|slot| self.world.modules.payload(slot))
            .and_then(|m| m.as_stealth())
            .and_then(|st| st.stealth_params())
            .map_or(FALSE, |p| p.temporary_grant)
    }

    fn player_is_playable_side(&self, team_id: TeamId) -> Bool {
        Bool::from(self.player_of_team(team_id).is_some_and(|p| p.playable_side))
    }

    fn object_previous_health(&self, owner: ObjectSlot) -> Real {
        let Some(bs) = self.world.objects.get(owner).and_then(|o| o.body_slot) else {
            return 0.0;
        };
        if let Some(b) = self.world.modules.payload(bs).and_then(|p| p.as_body()) {
            return b.get_previous_health();
        }
        // The body is out of its slot while it dispatches its own death.
        match self.world.modules.sidecar(bs) {
            ModuleSidecar::Body { prev_health, .. } => prev_health,
            _ => 0.0,
        }
    }

    fn object_current_subdual_damage(&self, owner: ObjectSlot) -> Real {
        let Some(bs) = self.world.objects.get(owner).and_then(|o| o.body_slot) else {
            return 0.0;
        };
        if let Some(b) = self.world.modules.payload(bs).and_then(|p| p.as_body()) {
            return b.get_current_subdual_damage();
        }
        match self.world.modules.sidecar(bs) {
            ModuleSidecar::Body { current_subdual_damage, .. } => current_subdual_damage,
            _ => 0.0,
        }
    }

    fn object_max_health(&self, owner: ObjectSlot) -> Real {
        let Some(bs) = self.world.objects.get(owner).and_then(|o| o.body_slot) else {
            return 0.0;
        };
        if let Some(b) = self.world.modules.payload(bs).and_then(|p| p.as_body()) {
            return b.get_max_health();
        }
        match self.world.modules.sidecar(bs) {
            ModuleSidecar::Body { max_health, .. } => max_health,
            _ => 0.0,
        }
    }

    fn object_has_upgrade(&self, owner: ObjectSlot, mask: &UpgradeMaskType) -> Bool {
        self.world
            .objects
            .get(owner)
            .map_or(FALSE, |o| o.upgrades_completed.test_for_any(mask))
    }

    fn object_can_crush(&self, crusher: ObjectSlot, victim: ObjectSlot) -> Bool {
        let Some(oc) = self.world.objects.get(crusher) else {
            return FALSE;
        };
        if self.world.objects.get(victim).is_none() {
            return FALSE;
        }
        // An unmanned vehicle crushes nobody; its riders were just booted out around it.
        if oc.is_disabled_by_type(DisabledType::Unmanned) != FALSE {
            return FALSE;
        }
        // Order matters: whether the crusher considers the victim an ally.
        if self.player_relationship(crusher, victim) == Relationship::Allies {
            return FALSE;
        }
        let level = self.object_crusher_level(crusher) as u8;
        let crushable = self.object_crushable_level(victim) as u8;
        Bool::from(level != 0 && level > crushable)
    }

    fn object_is_above_terrain(&self, owner: ObjectSlot) -> Bool {
        self.world
            .objects
            .get(owner)
            .map_or(FALSE, |o| o.thing.is_above_terrain(self.terrain.as_ref()))
    }

    fn object_has_ai(&self, owner: ObjectSlot) -> Bool {
        self.world
            .objects
            .get(owner)
            .map_or(FALSE, |o| Bool::from(o.ai_slot.is_some()))
    }

    fn object_ai_goal_object(&self, owner: ObjectSlot) -> Option<ObjectSlot> {
        let obj = self.world.objects.get(owner)?;
        // The AI holds the goal as an id. The record field is only written for an
        // object whose goal is set up without an order.
        obj.ai_slot
            .and_then(|ms| self.world.modules.payload(ms))
            .and_then(|m| m.as_ai())
            .and_then(|ai| ai.goal_of().0)
            .and_then(|id| self.find_object(id))
            .or(obj.ai_goal_object)
    }

    fn find_objects_in_range(&self, center: &Coord3D, radius: Real) -> Vec<ObjectSlot> {
        self.search_partition(
            QueryCenter::Position(*center),
            radius,
            DistanceCalculationType::FromCenter2d,
        )
    }

    fn estimate_object_damage(&self, owner: ObjectSlot, damage: &DamageInfo) -> Real {
        let Some(ms) = self.world.objects.get(owner).and_then(|o| o.body_slot) else {
            return 0.0;
        };
        let context = self.world.modules.meta(ms).context(ms);
        self.world
            .modules
            .payload(ms)
            .and_then(|m| m.as_body())
            .map_or(0.0, |body| body.estimate_damage(self, context, damage))
    }

    fn spawn_slave_count(&self, owner: ObjectSlot) -> Option<Int> {
        let ms = self.world.objects.get(owner)?.spawn_slot?;
        let spawn = self.world.modules.payload(ms)?.as_spawn_behavior()?;
        Some(spawn.get_slave_count())
    }

    fn consecutive_shots_at_target(&self, owner: ObjectSlot, victim: Option<ObjectSlot>) -> Int {
        let victim = victim.and_then(|v| self.world.objects.id_of(v));
        self.world
            .objects
            .get(owner)
            .and_then(|o| o.firing_tracker_slot)
            .and_then(|ms| self.world.modules.payload(ms))
            .and_then(|m| m.as_firing_tracker())
            .map_or(0, |t| t.get_num_consecutive_shots_at_victim(victim))
    }

    fn find_potential_collisions(
        &self,
        pos: &Coord3D,
        geom: &GeometryInfo,
        angle: Real,
        use_2d: Bool,
    ) -> Vec<ObjectSlot> {
        let rule = if use_2d != FALSE {
            DistanceCalculationType::FromBoundingSphere2d
        } else {
            DistanceCalculationType::FromBoundingSphere3d
        };
        let probe = CollideInfo {
            pos: *pos,
            geometry: geom.clone(),
            angle,
        };
        // "just a little slop"
        let radius = geom.get_bounding_sphere_radius() * 1.1;
        let mut found = self.search_partition(QueryCenter::Position(*pos), radius, rule);
        found.retain(|&other| {
            self.world.objects.get(other).is_some_and(|o| {
                let them = CollideInfo {
                    pos: *o.thing.get_position(),
                    geometry: o.geometry.clone(),
                    angle: o.thing.get_orientation(),
                };
                geom_collides_with_geom(&probe, &them)
            })
        });
        found
    }

    fn ai_is_clearing_mines(&self, owner: ObjectSlot) -> Bool {
        let Some(ms) = self.world.objects.get(owner).and_then(|o| o.ai_slot) else {
            return FALSE;
        };
        let ctx = self.world.modules.meta(ms).context(ms);
        self.world
            .modules
            .payload(ms)
            .and_then(|m| m.as_ai())
            .map_or(FALSE, |ai| ai.is_clearing_mines(self, ctx))
    }

    fn find_objects_in_range_of(&self, owner: ObjectSlot, radius: Real) -> Vec<ObjectSlot> {
        self.search_partition_from_object(owner, radius, DistanceCalculationType::FromCenter2d)
    }

    fn find_objects_in_range_bounding_sphere_3d(
        &self,
        owner: ObjectSlot,
        radius: Real,
    ) -> Vec<ObjectSlot> {
        self.search_partition_from_object(
            owner,
            radius,
            DistanceCalculationType::FromBoundingSphere3d,
        )
    }

    fn find_objects_in_range_bounding_sphere_2d_at(
        &self,
        pos: &Coord3D,
        radius: Real,
    ) -> Vec<ObjectSlot> {
        self.search_partition(
            QueryCenter::Position(*pos),
            radius,
            DistanceCalculationType::FromBoundingSphere2d,
        )
    }

    fn find_objects_in_range_bounding_sphere_3d_at(
        &self,
        pos: &Coord3D,
        radius: Real,
    ) -> Vec<ObjectSlot> {
        self.search_partition(
            QueryCenter::Position(*pos),
            radius,
            DistanceCalculationType::FromBoundingSphere3d,
        )
    }

    fn draw_icon_ui(&self) -> Bool {
        self.world.draw_icon_ui
    }

    fn horde_member_state(&self, owner: ObjectSlot) -> Option<Bool> {
        let obj = self.world.objects.get(owner)?;
        obj.behaviors
            .iter()
            .filter(|&&(_, mask)| mask.contains(FacetMask::HORDE_UPDATE))
            .find_map(|&(ms, _)| self.world.modules.payload(ms)?.as_horde())
            .map(|horde| horde.is_true_horde_member())
    }

    fn ai_cur_locomotor_preferred_height(&self, owner: ObjectSlot) -> Option<Real> {
        self.cur_locomotor(owner).map(|l| l.preferred_height)
    }

    fn closest_object_to_position(&self, pos: &Coord3D, radius: Real, rule: DistanceCalculationType, filter: &mut dyn FnMut(ObjectSlot) -> bool) -> Option<ObjectSlot> {
        let objects = &self.world.objects;
        let factory = &self.rules.thing_factory;
        let lookup = |id| partition_object(objects, factory, id);
        let mut allow = |id| objects.slot_by_id(id).is_some_and(&mut *filter);
        let found = self.world.partition.get_closest_object(QueryCenter::Position(*pos), radius, rule, &lookup, &mut allow);
        found.id.and_then(|id| objects.slot_by_id(id))
    }

    fn spawn_slaves_use_weapon_against_target(&self, owner: ObjectSlot, attack_type: UnsignedInt, victim: Option<ObjectSlot>, pos: &Coord3D, cmd_source: CommandSourceType) -> Option<CanAttackResult> {
        let ms = self.world.objects.get(owner)?.spawn_slot?;
        let spawn = self.world.modules.payload(ms)?.as_spawn_behavior()?;
        Some(spawn.get_can_any_slaves_use_weapon_against_target(self, attack_type, victim, pos, cmd_source))
    }

    fn attack_view_blocked(&self, owner: ObjectSlot, from: &Coord3D, victim: Option<ObjectSlot>, to: &Coord3D) -> bool {
        self.attack_view_blocked_by_obstacle(owner, from, victim, to)
    }

    fn adjust_aircraft_target(&self, source: ObjectSlot, in_range: &mut dyn FnMut(&Coord3D) -> Bool, dest: &mut Coord3D) {
        self.adjust_aircraft_target_on_map(source, in_range, dest);
    }

    fn terrain_extent(&self) -> Region3D {
        *self.world.partition.world_extents()
    }

    fn object_is_able_to_attack(&self, owner: ObjectSlot) -> Bool {
        // An entry in `attack_abilities` answers where a test sets one; without one the
        // object is asked.
        self.world
            .objects
            .id_of(owner)
            .and_then(|id| self.world.attack_abilities.get(&id))
            .map_or_else(|| Bool::from(self.is_able_to_attack(owner)), |entry| entry.able)
    }

    fn object_has_client_update(&self, owner: ObjectSlot, name: &str) -> Bool {
        if self.object_has_drawable(owner) == FALSE {
            return FALSE;
        }
        let found = self.world.objects.get(owner).and_then(|o| {
            o.thing
                .template_override()
                .get_final(&self.rules.thing_factory)
        });
        Bool::from(found.is_some_and(|t| {
            t.get_client_update_module_info()
                .nuggets()
                .iter()
                .any(|n| n.name == name)
        }))
    }

    fn find_special_power_module(
        &self,
        owner: ObjectSlot,
        template_id: UnsignedInt,
    ) -> Option<ModuleSlot> {
        let obj = self.world.objects.get(owner)?;
        for &(ms, mask) in &obj.behaviors {
            if !mask.contains(FacetMask::SPECIAL_POWER) {
                continue;
            }
            if let Some(p) = self.world.modules.payload(ms) {
                if let Some(sp) = p.as_special_power() {
                    let ctx = self.world.modules.meta(ms).context(ms);
                    if sp.is_module_for_power(self, ctx, template_id) != FALSE {
                        return Some(ms);
                    }
                }
            } else if self.world.modules.is_executing(ms) {
                if let ModuleSidecar::SpecialPower {
                    template_id: tid, ..
                } = self.world.modules.sidecar(ms)
                {
                    if tid == template_id {
                        return Some(ms);
                    }
                }
            }
        }
        None
    }

    fn special_power_uses_delay(&self) -> Bool {
        self.world.special_power_uses_delay
    }

    fn player_energy_production(&self, team_id: TeamId) -> Int {
        self.controlling_player(team_id)
            .and_then(|p| self.world.players.player(p))
            .map_or(0, |p| p.energy.get_production(self.world.frame))
    }

    fn player_radar_counts(&self, team_id: TeamId) -> (Int, Int) {
        self.player_of_team(team_id)
            .map_or((0, 0), |p| (p.radar_count, p.disable_proof_radar_count))
    }

    fn production_cost_change(&self, team_id: TeamId, kindof: &KindOfMaskType) -> Real {
        self.player_of_team(team_id)
            .map_or(1.0, |p| p.production_cost_change_for(kindof))
    }

    fn world_object_slots(&self) -> Vec<ObjectSlot> {
        self.world.objects.world_iter().collect()
    }

    fn view_party(&self, owner: ObjectSlot) -> Option<crate::pathfinder::ViewParty> {
        self.view_party_of(owner)
    }

    fn object_is_significantly_above_terrain(&self, owner: ObjectSlot) -> Bool {
        self.world.objects.get(owner).map_or(FALSE, |o| {
            o.thing
                .is_significantly_above_terrain(self.terrain.as_ref(), self.rules.global_data.gravity)
        })
    }

    fn player_is_active(&self, team_id: TeamId) -> Bool {
        let out = self.player_of_member(team_id).is_some_and(|p| p.observer || p.is_dead);
        Bool::from(!out && !self.world.player_inactive.contains(&team_id))
    }

    fn player_bounty_percent(&self, team_id: TeamId) -> Real {
        self.player_of_team(team_id)
            .map_or(0.0, |p| p.cash_bounty_percent)
    }

    fn object_is_trainable(&self, owner: ObjectSlot) -> Bool {
        self.world
            .objects
            .get(owner)
            .map_or(FALSE, |o| o.experience_tracker.is_trainable())
    }

    fn object_crusher_level(&self, owner: ObjectSlot) -> Int {
        self.world
            .objects
            .get(owner)
            .and_then(|o| {
                o.thing
                    .template_override()
                    .get_final(&self.rules.thing_factory)
                    .map(|t| t.get_crusher_level() as Int)
            })
            .unwrap_or(0)
    }

    fn object_crushable_level(&self, owner: ObjectSlot) -> Int {
        self.world
            .objects
            .get(owner)
            .and_then(|o| {
                o.thing
                    .template_override()
                    .get_final(&self.rules.thing_factory)
                    .map(|t| t.get_crushable_level() as Int)
            })
            .unwrap_or(0)
    }

    fn contain_count(&self, owner: ObjectSlot) -> UnsignedInt {
        let Some(cs) = self.world.objects.get(owner).and_then(|o| o.contain_slot) else {
            return 0;
        };
        if let Some(c) = self.world.modules.payload(cs).and_then(|p| p.as_contain()) {
            return c.get_contain_count(self, self.world.modules.meta(cs).context(cs));
        }
        match self.world.modules.sidecar(cs) {
            ModuleSidecar::Contain { count, .. } => count,
            _ => 0,
        }
    }

    fn contain_max(&self, owner: ObjectSlot) -> Int {
        let Some(cs) = self.world.objects.get(owner).and_then(|o| o.contain_slot) else {
            return -1;
        };
        if let Some(c) = self.world.modules.payload(cs).and_then(|p| p.as_contain()) {
            return c.get_contain_max(self, self.world.modules.meta(cs).context(cs));
        }
        match self.world.modules.sidecar(cs) {
            ModuleSidecar::Contain { max, .. } => max,
            _ => -1,
        }
    }

    fn is_valid_container_for(
        &self,
        container: ObjectSlot,
        obj: ObjectSlot,
        check_capacity: Bool,
    ) -> Bool {
        let Some(cs) = self.world.objects.get(container).and_then(|o| o.contain_slot) else {
            return FALSE;
        };
        if let Some(c) = self.world.modules.payload(cs).and_then(|p| p.as_contain()) {
            let ctx = self.world.modules.meta(cs).context(cs);
            return c.is_valid_container_for(self, ctx, obj, check_capacity);
        }
        FALSE
    }

    fn tunnel_tracker(&self, player_index: Int) -> Option<&TunnelTrackerState> {
        self.world.tunnel_trackers.get(&player_index)
    }

    fn max_tunnel_capacity(&self) -> Int {
        self.rules.global_data.max_tunnel_capacity
    }

    fn object_last_damage(&self, owner: ObjectSlot) -> Option<(ObjectId, UnsignedInt)> {
        let bs = self.world.objects.get(owner)?.body_slot?;
        let Some(body) = self.world.modules.payload(bs).and_then(|p| p.as_body()) else {
            // The body is out of its slot while it dispatches its own death.
            return match self.world.modules.sidecar(bs) {
                ModuleSidecar::Body { last_damage_source, last_damage_ts, .. } => {
                    Some((last_damage_source, last_damage_ts))
                }
                _ => None,
            };
        };
        let source = body.get_last_damage_info()?.input.source_id;
        Some((source, body.get_last_damage_timestamp()?))
    }

    fn object_last_damage_had_no_effect(&self, owner: ObjectSlot) -> Bool {
        let info = || {
            let bs = self.world.objects.get(owner)?.body_slot?;
            let body = self.world.modules.payload(bs)?.as_body()?;
            Some(body.get_last_damage_info()?.output.no_effect)
        };
        info().unwrap_or(FALSE)
    }

    fn team_stored_target(&self, owner: ObjectSlot) -> Option<ObjectId> {
        let team = self.world.objects.get(owner)?.team_id;
        let world = &self.world;
        world
            .team_common_targets
            .get(&team)
            .or_else(|| world.team_guard_targets.get(&team))
            .copied()
    }

    fn cave_tracker(&self, cave_index: Int) -> Option<&TunnelTrackerState> {
        self.world
            .cave_system
            .get_tunnel_tracker_for_cave_index(cave_index)
    }

    fn cave_can_switch_index(&self, old_index: Int, new_index: Int) -> Bool {
        self.world
            .cave_system
            .can_switch_index_to_index(old_index, new_index)
    }

    fn bridge_attack_points_of(&self, bridge_id: ObjectId) -> Option<[Coord3D; 2]> {
        self.bridge_list()?.attack_points(bridge_id)
    }

    fn bridge_is_passable(&self, bridge_id: ObjectId) -> Bool {
        self.world
            .bridge_passable
            .get(&bridge_id)
            .copied()
            .unwrap_or(TRUE)
    }

    fn neutral_team_id(&self) -> TeamId {
        self.world.neutral_team_id
    }

    fn player_index(&self, team_id: TeamId) -> Int {
        self.player_index_for_team(team_id)
    }

    fn partition_distance_squared(
        &self,
        owner: ObjectSlot,
        other: Option<ObjectSlot>,
        pos: &Coord3D,
        rule: DistanceCalculationType,
    ) -> Real {
        let info = |slot| {
            let id = self.world.objects.id_of(slot)?;
            partition_object(&self.world.objects, &self.rules.thing_factory, id)
        };
        let Some(from) = info(owner) else { return 0.0 };
        match other.and_then(info) {
            Some(to) => measure_distance_squared(rule, &from.pos, Some(&from), &to),
            None => {
                // A bare position has no geometry.
                let point = PartitionObject {
                    id: ObjectId::INVALID,
                    pos: *pos,
                    angle: 0.0,
                    geometry: GeometryInfo::new(GeometryType::Sphere, TRUE, 0.0, 0.0, 0.0),
                    is_immobile: FALSE,
                    build_cost: 0,
                };
                measure_distance_squared(rule, &from.pos, Some(&from), &point)
            }
        }
    }

    fn damage_candidates(&self, pos: &Coord3D, radius: Real) -> Vec<(ObjectSlot, Real)> {
        let objects = &self.world.objects;
        let factory = &self.rules.thing_factory;
        self.world
            .partition
            .iterate_objects_in_range(
                QueryCenter::Position(*pos),
                radius,
                DistanceCalculationType::FromBoundingSphere3d,
                IterOrderType::Fastest,
                &|id| partition_object(objects, factory, id),
                &mut |_| true,
            )
            .into_iter()
            .filter_map(|(id, d)| objects.slot_by_id(id).map(|s| (s, d)))
            .collect()
    }

    fn projectile_launcher_id(&self, projectile: ObjectSlot) -> Option<ObjectId> {
        let ms = self.world.objects.get(projectile)?.projectile_slot?;
        let module = self.world.modules.payload(ms)?;
        module.as_projectile().map(|p| p.projectile_get_launcher_id())
    }

    fn team_common_target(&self, owner: ObjectSlot) -> Option<ObjectId> {
        let team = self.world.objects.get(owner)?.team_id;
        self.world.team_common_targets.get(&team).copied()
    }

    fn attack_priority_set(&self, name: &str) -> Option<&crate::ai::ai::AttackPriorityInfo> {
        self.world
            .attack_priorities
            .iter()
            .find(|set| !name.is_empty() && set.name == name)
    }

    fn team_keeps_common_target(&self, owner: ObjectSlot) -> Bool {
        let Some(team) = self.world.objects.get(owner).map(|o| o.team_id) else {
            return FALSE;
        };
        // `DIFFICULTY_EASY` is 0.
        Bool::from(
            self.player_is_human(team) == FALSE
                && self
                    .world
                    .ai_players
                    .get(&self.player_index_for_team(team))
                    .is_some_and(|ai| ai.difficulty != 0),
        )
    }

    fn player_units_should_hunt(&self, owner: ObjectSlot) -> Bool {
        let team = self.world.objects.get(owner).map(|o| o.team_id);
        Bool::from(
            team.and_then(|t| self.player_of_member(t))
                .is_some_and(|p| p.units_should_hunt),
        )
    }

    fn player_difficulty_of(&self, owner: ObjectSlot) -> Int {
        // A player without a computer player plays at the script engine's
        // global difficulty.
        self.world
            .objects
            .get(owner)
            .and_then(|o| {
                self.world
                    .ai_players
                    .get(&self.player_index_for_team(o.team_id))
            })
            .map_or(self.world.global_difficulty, |ai| ai.difficulty)
    }

    fn object_is_clear_of_shroud(&self, owner: ObjectSlot, player_index: Int) -> Bool {
        if self.object_is_kind_of(owner, KindOfType::AlwaysVisible) != FALSE {
            return TRUE;
        }
        let Some(id) = self.world.objects.get(owner).map(|o| o.id) else {
            return FALSE;
        };
        let partition = &self.world.partition;
        // No `PartitionData`.
        if !partition.is_registered(id) {
            return TRUE;
        }
        let cells = partition.object_cells(id);
        let clear = |&cell: &usize| {
            partition
                .shroud_cell(cell)
                .is_some_and(|c| c.status(player_index as usize) == CellShroudStatus::Clear)
        };
        Bool::from(
            partition.updated_since_last_reset() && !cells.is_empty() && cells.iter().all(clear),
        )
    }

    fn player_mask(&self, team_id: TeamId) -> UnsignedShort {
        let idx = self.player_index_for_team(team_id);
        if (0..16).contains(&idx) {
            1u16 << (idx as u32)
        } else {
            0
        }
    }

    fn ai_is_in_dead_state(&self, owner: ObjectSlot) -> Bool {
        let Some(obj) = self.world.objects.get(owner) else {
            return FALSE;
        };
        if obj.ai_slot.is_none() {
            return FALSE;
        }
        if let Some(ai_ms) = obj.ai_slot {
            if let Some(ai) = self.world.modules.payload(ai_ms).and_then(|p| p.as_ai()) {
                if ai.is_ai_in_dead_state() != FALSE {
                    return TRUE;
                }
            }
        }
        obj.ai_dead
    }

    fn object_ai_enter_target(&self, owner: ObjectSlot) -> Option<ObjectSlot> {
        let obj = self.world.objects.get(owner)?;
        if let Some(ai_ms) = obj.ai_slot {
            if let Some(ai) = self.world.modules.payload(ai_ms).and_then(|p| p.as_ai()) {
                if let Some(id) = ai.enter_target_id() {
                    return self.world.objects.slot_by_id(id);
                }
                if let Some(tgt) = ai.get_enter_target() {
                    return Some(tgt);
                }
            }
        }
        obj.ai_enter_target
    }

    fn object_height_above_terrain(&self, owner: ObjectSlot) -> Real {
        // `Thing::getHeightAboveTerrain`: the cached `Object::calculateHeightAboveTerrain`,
        // which measures from the height of the object's layer (a bridge deck, a wall).
        let Some(obj) = self.world.objects.get(owner) else {
            return 0.0;
        };
        obj.thing.get_height_above_terrain(self.terrain.as_ref())
    }

    fn slow_death_scale(&self) -> Real {
        self.world.slow_death_scale
    }

    fn hulk_max_lifetime_override(&self) -> Int {
        self.world.hulk_max_lifetime_override
    }

    fn physics_last_collidee(&self, owner: ObjectSlot) -> ObjectId {
        physics_update::physics(self, owner).map_or(ObjectId::INVALID, |p| p.last_collidee)
    }

    fn object_has_drawable(&self, owner: ObjectSlot) -> Bool {
        Bool::from(self.world.objects.is_in_world_list(owner))
    }

    fn local_player_index(&self) -> Int {
        self.world.local_player_index
    }

    fn production_can_make_unit(&self, builder: ObjectSlot, tmpl: ThingTemplateId, own: Option<&dyn ProductionFacet>) -> CanMakeType {
        self.can_make_unit_for(builder, tmpl, own)
    }

    fn unit_cost_to_build(&self, team_id: TeamId, tmpl: ThingTemplateId) -> Int {
        self.unit_cost_for(team_id, tmpl)
    }

    fn unit_time_to_build(&self, team_id: TeamId, tmpl: ThingTemplateId) -> Int {
        self.unit_time_for(team_id, tmpl)
    }

    fn player_allowed_to_build(&self, team_id: TeamId, tmpl: ThingTemplateId) -> Bool {
        self.allowed_to_build_for(team_id, tmpl)
    }

    fn can_produce_upgrade(&self, owner: ObjectSlot, upgrade: NameKeyType) -> Bool {
        self.can_produce_upgrade_for(owner, upgrade)
    }

    fn affected_by_upgrade(&self, owner: ObjectSlot, upgrade: NameKeyType) -> Bool {
        self.affected_by_upgrade_for(owner, upgrade)
    }

    fn player_has_upgrade_in_production(&self, team_id: TeamId, mask: &UpgradeMaskType) -> Bool {
        Bool::from(
            self.controlling_player(team_id)
                .and_then(|p| self.world.players.player(p))
                .is_some_and(|p| p.upgrades_in_progress.test_for_all(mask) != FALSE),
        )
    }

    fn parking_door_requirement(&self, owner: ObjectSlot, tmpl: ThingTemplateId) -> (Bool, Bool) {
        self.parking_requirement_for(owner, tmpl)
    }

    fn object_has_exit_interface(&self, owner: ObjectSlot) -> Bool {
        self.has_exit_interface(owner)
    }

    fn player_default_team(&self, team_id: TeamId) -> TeamId {
        let idx = self.player_index_for_team(team_id);
        self.world
            .player_default_teams
            .get(&idx)
            .copied()
            .unwrap_or(team_id)
    }

    fn player_is_skirmish_ai(&self, team_id: TeamId) -> Bool {
        Bool::from(
            self.player_of_member(team_id)
                .is_some_and(|p| p.ai == Some(AiKind::Skirmish)),
        )
    }

    fn team_relationship_to_player(&self, team_id: TeamId, player_index: Int) -> Relationship {
        let that = self.world.player_default_teams.get(&player_index).copied();
        self.world.relation_of_player(
            self.player_index_for_team(team_id),
            that,
            player_index,
        )
    }

    fn team_relationship(&self, this: TeamId, that: TeamId) -> Relationship {
        self.world.relation_of_team(this, that)
    }

    fn team_to_player_relationship(&self, this: TeamId, player_index: Int) -> Relationship {
        match self.world.player_default_teams.get(&player_index) {
            Some(&that) => self.world.relation_of_team(this, that),
            None => self.team_relationship_to_player(this, player_index),
        }
    }

    fn player_to_team_relationship(&self, from_player: Int, that: TeamId) -> Relationship {
        self.world
            .relation_of_player(from_player, Some(that), self.player_index_for_team(that))
    }

    fn contain_is_special_zero_slot(&self, owner: ObjectSlot) -> Bool {
        let Some(cs) = self.world.objects.get(owner).and_then(|o| o.contain_slot) else {
            return FALSE;
        };
        self.world
            .modules
            .payload(cs)
            .and_then(|p| p.as_contain())
            .map_or(FALSE, |c| c.is_special_zero_slot_container())
    }

    fn contain_is_bustable(&self, owner: ObjectSlot) -> Bool {
        let Some(cs) = self.world.objects.get(owner).and_then(|o| o.contain_slot) else {
            return FALSE;
        };
        self.world
            .modules
            .payload(cs)
            .and_then(|p| p.as_contain())
            .map_or(FALSE, |c| c.is_bustable())
    }

    fn contain_is_enclosing_container_for(&self, owner: ObjectSlot, rider: ObjectSlot) -> Bool {
        let Some(cs) = self.world.objects.get(owner).and_then(|o| o.contain_slot) else {
            return FALSE;
        };
        self.world
            .modules
            .payload(cs)
            .and_then(|p| p.as_contain())
            .map_or(FALSE, |c| c.is_enclosing_container_for(rider))
    }

    fn find_bridge_at(&self, pos: &Coord3D) -> Option<crate::terrain::Bridge> {
        self.bridge_list()?.find_at(pos).cloned()
    }

    fn bridge_scaffold_motion(&self, owner: ObjectSlot) -> Option<ScaffoldTargetMotion> {
        self.bridge_scaffold_motion_of(owner)
    }

    fn bridge_tower_id(&self, owner: ObjectSlot, tower_type: BridgeTowerType) -> Option<ObjectId> {
        let bs = self.world.objects.get(owner)?.bridge_slot?;
        self.world
            .modules
            .payload(bs)
            .and_then(|p| p.as_bridge())
            .map(|b| b.get_tower_id(tower_type))
    }

    fn contain_is_special_overlord_style(&self, owner: ObjectSlot) -> Bool {
        let Some(cs) = self.world.objects.get(owner).and_then(|o| o.contain_slot) else {
            return FALSE;
        };
        if let Some(c) = self.world.modules.payload(cs).and_then(|p| p.as_contain()) {
            return c.is_special_overlord_style_container();
        }
        // The module is running: only the template can answer.
        let data = self.module_data(self.world.modules.meta(cs).template_data_id);
        Bool::from(data.is_some_and(|d| {
            d.as_any().is::<OverlordContainModuleData>()
                || d.as_any().is::<HelixContainModuleData>()
        }))
    }

    fn contain_module(&self, owner: ObjectSlot) -> Option<(&dyn BehaviorModule, ModuleContext)> {
        let cs = self.world.objects.get(owner)?.contain_slot?;
        let module = self.world.modules.payload(cs)?;
        Some((module.as_ref(), self.world.modules.meta(cs).context(cs)))
    }

    fn contain_items(&self, owner: ObjectSlot) -> Vec<ObjectId> {
        let Some(cs) = self.world.objects.get(owner).and_then(|o| o.contain_slot) else {
            return Vec::new();
        };
        self.world
            .modules
            .payload(cs)
            .and_then(|p| p.as_contain())
            .map_or_else(Vec::new, |c| {
                let ctx = self.world.modules.meta(cs).context(cs);
                c.get_contained_items(self, ctx).to_vec()
            })
    }

    fn contain_is_passenger_allowed_to_fire(&self, owner: ObjectSlot, id: ObjectId) -> Bool {
        let Some(cs) = self.world.objects.get(owner).and_then(|o| o.contain_slot) else {
            return FALSE;
        };
        if let Some(c) = self.world.modules.payload(cs).and_then(|p| p.as_contain()) {
            let ctx = self.world.modules.meta(cs).context(cs);
            return c.is_passenger_allowed_to_fire(self, ctx, id);
        }
        FALSE
    }

    fn exit_rally_point(&self, owner: ObjectSlot) -> Option<Coord3D> {
        let obj = self.world.objects.get(owner)?;
        let slot = obj.exit_slot.or(obj.contain_slot)?;
        let exit = self.world.modules.payload(slot)?.as_exit()?;
        exit.get_rally_point().copied()
    }

    fn exit_use_spawn_rally_point(&self, owner: ObjectSlot) -> Bool {
        let Some(obj) = self.world.objects.get(owner) else {
            return FALSE;
        };
        let Some(es) = obj.exit_slot.or(obj.contain_slot) else {
            return FALSE;
        };
        self.world
            .modules
            .payload(es)
            .and_then(|p| p.as_exit())
            .map_or(FALSE, |e| e.use_spawn_rally_point())
    }

    fn has_physics(&self, owner: ObjectSlot) -> Bool {
        Bool::from(self.world.objects.get(owner).is_some_and(|o| o.physics_slot.is_some()))
    }

    fn physics_velocity(&self, owner: ObjectSlot) -> Coord3D {
        physics_update::physics(self, owner).map_or_else(Coord3D::default, |p| p.vel)
    }

    fn physics_mass(&self, owner: ObjectSlot) -> Real {
        physics_update::get_mass(self, owner)
    }

    fn physics_center_of_mass_offset(&self, owner: ObjectSlot) -> Real {
        physics_update::physics(self, owner).map_or(0.0, |p| p.data.center_of_mass_offset)
    }

    fn object_crushed_ends(&self, owner: ObjectSlot) -> (Bool, Bool) {
        self.world
            .objects
            .get(owner)
            .and_then(|o| o.body_slot)
            .and_then(|bs| self.world.modules.payload(bs))
            .and_then(|m| m.as_body())
            .map_or((FALSE, FALSE), |b| (b.get_front_crushed(), b.get_back_crushed()))
    }

    fn contain_items_for_mass(&self, owner: ObjectSlot) -> Vec<ObjectId> {
        let Some(cs) = self.world.objects.get(owner).and_then(|o| o.contain_slot) else {
            return Vec::new();
        };
        let Some(module) = self.world.modules.payload(cs) else {
            return Vec::new();
        };
        // `OverlordContain::getContainedItemsList` may be the rider's list.
        if let Some(rider) = module
            .as_any()
            .and_then(|a| a.downcast_ref::<OverlordContain>())
            .and_then(|o| o.redirect(self))
        {
            return self.contain_items_for_mass(rider);
        }
        module
            .as_contain()
            .map_or_else(Vec::new, |c| c.contain_list_for_mass().to_vec())
    }

    fn ai_ignored_obstacle_id(&self, owner: ObjectSlot) -> ObjectId {
        self.world
            .objects
            .get(owner)
            .and_then(|o| o.ai_slot)
            .and_then(|ms| self.world.modules.payload(ms))
            .and_then(|m| m.as_ai())
            .map_or(ObjectId::INVALID, |ai| ai.get_ignored_obstacle_id())
    }

    fn carrier_deck_height(&self, owner: ObjectSlot) -> Real {
        let Some(obj) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| self.world.objects.slot_by_id(o.producer_id))
            .and_then(|producer| self.world.objects.get(producer))
        else {
            return 0.0;
        };
        obj.behaviors
            .iter()
            .filter_map(|&(ms, _)| self.world.modules.payload(ms))
            .find_map(|m| m.as_parking_place())
            .map_or(0.0, |pp| pp.get_landing_deck_height_offset())
    }

    fn has_ai(&self, owner: ObjectSlot) -> Bool {
        Bool::from(self.world.objects.get(owner).is_some_and(|o| o.ai_slot.is_some()))
    }

    fn ai_free_to_exit(&self, owner: ObjectSlot) -> Bool {
        let Some(obj) = self.world.objects.get(owner) else {
            return TRUE;
        };
        if obj.ai_free_to_exit == FALSE {
            return FALSE;
        }
        if let Some(ai_ms) = obj.ai_slot {
            if let Some(ai) = self.world.modules.payload(ai_ms).and_then(|m| m.as_ai()) {
                let ctx = self.world.modules.meta(ai_ms).context(ai_ms);
                return ai.is_free_to_exit(self, ctx);
            }
        }
        TRUE
    }

    fn ai_current_victim(&self, owner: ObjectSlot) -> Option<ObjectSlot> {
        let obj = self.world.objects.get(owner)?;
        if let Some(ai_ms) = obj.ai_slot {
            if let Some(ai) = self.world.modules.payload(ai_ms).and_then(|m| m.as_ai()) {
                if let Some(id) = ai.current_victim_id() {
                    return self.world.objects.slot_by_id(id);
                }
                if let Some(v) = ai.get_current_victim() {
                    return Some(v);
                }
            }
        }
        obj.ai_current_victim
    }

    fn ai_current_victim_pos(&self, owner: ObjectSlot) -> Option<Coord3D> {
        let obj = self.world.objects.get(owner)?;
        if let Some(ai_ms) = obj.ai_slot {
            if let Some(ai) = self.world.modules.payload(ai_ms).and_then(|m| m.as_ai()) {
                // `getCurrentVictimPos`: attacking with no victim means a spot.
                if let Some(id) = ai.current_victim_id() {
                    let attacking = obj.status.test(ObjectStatusType::IsAttacking.as_i32()) != FALSE;
                    return (attacking && id == ObjectId::INVALID).then(|| ai.goal_of().1);
                }
                if let Some(pos) = ai.get_current_victim_pos() {
                    return Some(pos);
                }
            }
        }
        obj.ai_current_victim_pos
    }

    fn ai_has_cur_locomotor(&self, owner: ObjectSlot) -> Bool {
        let Some(obj) = self.world.objects.get(owner) else {
            return FALSE;
        };
        if let Some(ai_ms) = obj.ai_slot {
            if let Some(ai) = self.world.modules.payload(ai_ms).and_then(|m| m.as_ai()) {
                if ai.has_cur_locomotor() != FALSE {
                    return TRUE;
                }
            }
        }
        obj.ai_has_locomotor
    }

    fn valid_movement_terrain(&self, layer: PathfindLayerEnum, rider: ObjectSlot, pos: &Coord3D) -> Bool {
        if let Some(ov) = self.world.valid_movement_terrain_override {
            return ov;
        }
        if let (Some(pathfinder), Some(loco)) = (self.pathfinder(), self.cur_locomotor(rider)) {
            return Bool::from(pathfinder.valid_movement_terrain(
                layer,
                loco.get_legal_surfaces(),
                pos,
            ));
        }
        // Without a map or a locomotor object: the cells scripted by a test.
        if pos.x < 0.0
            || pos.y < 0.0
            || pos.x > self.world.map_extent_hi.x
            || pos.y > self.world.map_extent_hi.y
        {
            return FALSE;
        }
        let cell_x = real_to_int_floor(pos.x / 10.0_f32);
        let cell_y = real_to_int_floor(pos.y / 10.0_f32);
        Bool::from(self.pathfind_cell_type(layer, cell_x, cell_y) != PathfindCellType::Impassable)
    }

    fn pathfinder(&self) -> Option<&crate::pathfinder::Pathfinder> {
        self.world.pathfinder.as_deref()
    }

    fn pathfind_cell_type(
        &self,
        layer: PathfindLayerEnum,
        cell_x: Int,
        cell_y: Int,
    ) -> PathfindCellType {
        if let Some(&ct) = self
            .world
            .blocked_pathfind_cells
            .get(&(layer as Int, cell_x, cell_y))
        {
            return ct;
        }
        let mapped = self.world.pathfinder.as_ref();
        if let Some(ct) = mapped.and_then(|p| p.cell_type(layer, cell_x, cell_y)) {
            return ct;
        }
        let max_cx = real_to_int_floor(self.world.map_extent_hi.x / 10.0_f32);
        let max_cy = real_to_int_floor(self.world.map_extent_hi.y / 10.0_f32);
        if cell_x < 0 || cell_y < 0 || cell_x >= max_cx || cell_y >= max_cy {
            PathfindCellType::Impassable
        } else {
            PathfindCellType::Clear
        }
    }

    fn get_layer_for_destination(&self, pos: &Coord3D) -> PathfindLayerEnum {
        self.terrain.get_layer_for_destination(pos)
    }

    fn get_layer_height(&self, x: Real, y: Real, layer: PathfindLayerEnum) -> Real {
        self.terrain.get_layer_height(x, y, layer, None, TRUE)
    }

    fn object_transform(&self, owner: ObjectSlot) -> Option<Matrix3D> {
        self.world.objects.get(owner).map(|o| *o.thing.get_transform_matrix())
    }

    fn object_orientation(&self, owner: ObjectSlot) -> Option<Real> {
        self.world.objects.get(owner).map(|o| o.thing.get_orientation())
    }

    fn object_layer(&self, owner: ObjectSlot) -> Option<PathfindLayerEnum> {
        self.world.objects.get(owner).map(|o| o.layer)
    }

    fn pathfinder_snap_position(&self, owner: ObjectSlot, pos: &mut Coord3D) {
        let (cell_x, cell_y, center) = self.pathfind_goal_cell(owner, pos);
        self.adjust_coord_to_cell(cell_x, cell_y, center, pos, PathfindLayerEnum::Ground);
    }

    fn ai_context(&self, owner: ObjectSlot) -> Option<ModuleContext> {
        let ms = self.world.objects.get(owner)?.ai_slot?;
        self.world.modules.payload(ms)?.resident()?;
        Some(self.world.modules.meta(ms).context(ms))
    }

    fn ai_path_view(&self, owner: ObjectSlot) -> Option<crate::pathfinder::AdjustUnit> {
        self.adjust_unit(owner)
    }

    fn path_units(&self) -> &dyn crate::pathfinder::PathUnits {
        self
    }

    fn tall_buildings(&self) -> &dyn crate::pathfinder::TallBuildings {
        self
    }

    fn ai_is_doing_ground_movement(&self, owner: ObjectSlot) -> Bool {
        let Some(obj) = self.world.objects.get(owner) else {
            return FALSE;
        };
        // `JetAIUpdate` overrides the question: never.
        if self.object_jet_ai(owner).is_some() {
            return FALSE;
        }
        if obj.is_disabled_by_type(DisabledType::Unmanned) != FALSE
            && self.object_is_kind_of(owner, KindOfType::ProducedAtHelipad) != FALSE
        {
            return TRUE;
        }
        let air = crate::rules::combat_types::LocomotorSurfaceType::Air.as_i32();
        let valid_surfaces = self.locomotor_set_surfaces(owner);
        if valid_surfaces == air {
            return FALSE;
        }
        let Some(loco) = self.cur_locomotor(owner) else {
            return FALSE;
        };
        if loco.get_legal_surfaces() & air != 0
            || obj.is_disabled_by_type(DisabledType::Held) != FALSE
        {
            return FALSE;
        }
        let allowed_to_fall =
            crate::modules::update::physics_update::physics(self, owner).is_some_and(|p| {
                p.flag(crate::modules::update::physics_update::ALLOW_TO_FALL)
            });
        // The height is read (and cached) first, as in the reference.
        let above = self.object_is_above_terrain(owner) != FALSE;
        Bool::from(!(above && allowed_to_fall))
    }

    fn pristine_bone_transforms(&self, owner: ObjectSlot, bone_prefix: &str) -> Vec<Matrix3D> {
        self.pristine_bone_transforms_indexed(owner, bone_prefix, 0, 1)
    }

    fn pristine_bone_transforms_indexed(
        &self,
        owner: ObjectSlot,
        bone_prefix: &str,
        start_index: Int,
        max_bones: usize,
    ) -> Vec<Matrix3D> {
        let Some(object) = self.world.objects.get(owner) else {
            return Vec::new();
        };
        let forced = object
            .thing
            .template_override()
            .get_final(&self.rules.thing_factory)
            .and_then(|t| {
                self.world
                    .pristine_bones
                    .get(&(t.get_name().to_owned(), bone_prefix.to_owned()))
            });
        if let Some(bones) = forced {
            // The entry lists the bones from index 1 (or the bare name).
            let from = start_index.saturating_sub(1).max(0) as usize;
            return bones.iter().skip(from).take(max_bones).copied().collect();
        }
        crate::object::model_bones::object_bones(&self.rules, object).map_or_else(Vec::new, |b| {
            b.pristine_bone_transforms(bone_prefix, start_index, max_bones)
        })
    }

    fn garrison_fire_point_bones(
        &self,
        owner: ObjectSlot,
        damage: Option<ModelConditionFlagType>,
        max_bones: usize,
    ) -> Vec<Matrix3D> {
        let Some(object) = self.world.objects.get(owner) else {
            return Vec::new();
        };
        crate::object::model_bones::garrison_fire_point_bones(
            &self.rules,
            object,
            &self.world.pristine_bones,
            damage,
            max_bones,
        )
    }

    fn garrison_station_bones(&self, owner: ObjectSlot, max_bones: usize) -> Vec<Matrix3D> {
        let Some(object) = self.world.objects.get(owner) else {
            return Vec::new();
        };
        crate::object::model_bones::garrison_station_bones(
            &self.rules,
            object,
            &self.world.pristine_bones,
            max_bones,
        )
    }

    fn contain_best_garrison_position(
        &self,
        container: ObjectSlot,
        target: &Coord3D,
    ) -> Option<Coord3D> {
        let cs = self.world.objects.get(container)?.contain_slot?;
        let contain = self.world.modules.payload(cs)?.as_contain()?;
        contain.best_garrison_position(self, self.world.modules.meta(cs).context(cs), target)
    }

    fn get_highest_layer_for_destination(
        &self,
        pos: &Coord3D,
        only_healthy_bridges: Bool,
    ) -> PathfindLayerEnum {
        self.terrain
            .get_highest_layer_for_destination(pos, only_healthy_bridges)
    }

    fn object_vision_range(&self, owner: ObjectSlot) -> Real {
        self.world
            .objects
            .get(owner)
            .map_or(0.0, |o| o.vision_range)
    }

    fn object_shroud_clearing_range(&self, owner: ObjectSlot) -> Real {
        let Some(obj) = self.world.objects.get(owner) else {
            return 0.0;
        };
        if obj.status.test(ObjectStatusType::UnderConstruction.as_i32()) != FALSE {
            obj.geometry.get_bounding_circle_radius()
        } else {
            obj.shroud_clearing_range
        }
    }

    fn object_shroud_range(&self, owner: ObjectSlot) -> Real {
        self.world
            .objects
            .get(owner)
            .map_or(0.0, |o| o.shroud_range)
    }

    fn stealth_params(&self, owner: ObjectSlot) -> Option<StealthParams> {
        let ss = self.world.objects.get(owner)?.stealth_slot?;
        self.world.modules.payload(ss)?.as_stealth()?.stealth_params()
    }

    fn object_last_damage_timestamp(&self, owner: ObjectSlot) -> Option<UnsignedInt> {
        let bs = self.world.objects.get(owner)?.body_slot?;
        self.world.modules.payload(bs)?.as_body()?.get_last_damage_timestamp()
    }

    fn weapon_slot_last_shot_frame(&self, owner: ObjectSlot, slot: usize) -> Option<UnsignedInt> {
        let weapon = self.world.objects.get(owner)?.weapon_set.weapons.get(slot)?;
        weapon.as_ref().map(|w| w.last_fire_frame)
    }

    fn object_has_contain(&self, owner: ObjectSlot) -> Bool {
        Bool::from(self.world.objects.get(owner).is_some_and(|o| o.contain_slot.is_some()))
    }

    fn contain_stealth_units_contained(&self, owner: ObjectSlot) -> UnsignedInt {
        self.world
            .objects
            .get(owner)
            .and_then(|o| o.contain_slot)
            .and_then(|cs| self.world.modules.payload(cs))
            .and_then(|p| p.as_contain())
            .map_or(0, |c| c.get_stealth_units_contained())
    }

    fn contain_is_rider_change(&self, owner: ObjectSlot) -> Bool {
        self.world
            .objects
            .get(owner)
            .and_then(|o| o.contain_slot)
            .and_then(|cs| self.world.modules.payload(cs))
            .and_then(|p| p.as_contain())
            .map_or(FALSE, |c| c.is_rider_change_contain())
    }

    fn thing_template_exists(&self, name: &str) -> Bool {
        Bool::from(self.rules.thing_factory.find_template_id(name).is_some())
    }

    fn spawn_closest_slave(&self, owner: ObjectSlot, pos: &Coord3D) -> Option<Option<ObjectSlot>> {
        let ss = self.world.objects.get(owner)?.spawn_slot?;
        let spawn = self.world.modules.payload(ss)?.as_spawn_behavior()?;
        Some(spawn.get_closest_slave(self, pos))
    }

    fn contain_closest_rider(
        &self,
        owner: ObjectSlot,
        pos: &Coord3D,
    ) -> Option<Option<ObjectSlot>> {
        let cs = self.world.objects.get(owner)?.contain_slot?;
        let contain = self.world.modules.payload(cs)?.as_contain()?;
        Some(contain.get_closest_rider(self, pos))
    }

    fn slaved_is_self_tasking(&self, owner: ObjectSlot) -> Bool {
        self.world
            .objects
            .get(owner)
            .and_then(|o| o.slaved_slot)
            .and_then(|ms| self.world.modules.payload(ms))
            .and_then(|m| m.as_slaved_update())
            .map_or(FALSE, |s| s.is_self_tasking())
    }

    fn ai_path_destination(&self, owner: ObjectSlot) -> Option<Coord3D> {
        let ms = self.world.objects.get(owner)?.ai_slot?;
        self.world.modules.payload(ms)?.as_ai()?.get_path_destination()
    }

    fn able_to_attack_specific_object(
        &self,
        owner: ObjectSlot,
        attack_type: UnsignedInt,
        target: ObjectSlot,
        cmd_source: CommandSourceType,
    ) -> CanAttackResult {
        match self.scripted_attack_ability(owner) {
            Some(entry) => entry.specific_object,
            None => weapon_set::able_to_attack_specific_object(
                self, owner, attack_type, target, cmd_source,
            ),
        }
    }

    fn able_to_use_weapon_against_target(
        &self,
        owner: ObjectSlot,
        attack_type: UnsignedInt,
        victim: Option<ObjectSlot>,
        pos: &Coord3D,
        cmd_source: CommandSourceType,
    ) -> CanAttackResult {
        match self.scripted_attack_ability(owner) {
            Some(entry) => entry.weapon_against_target,
            None => weapon_set::able_to_use_weapon_against_target(
                self, owner, attack_type, victim, pos, cmd_source,
            ),
        }
    }

    fn shared_ai_seams(&self) -> SharedAiSeams {
        self.ai_seams.clone()
    }

    fn cur_locomotor(&self, owner: ObjectSlot) -> Option<&Locomotor> {
        let obj = self.world.objects.get(owner)?;
        obj.ai_slot
            .and_then(|ms| self.world.modules.payload(ms))
            .and_then(|m| m.as_ai())
            .and_then(|ai| ai.cur_locomotor())
            .or(obj.ai_locomotor.as_deref())
    }

    fn module_owner_id(&self, module: ModuleSlot) -> Option<ObjectId> {
        if !self.world.modules.is_alive(module) {
            return None;
        }
        let slot = self.world.modules.meta(module).owner_slot;
        self.world.objects.id_of(slot)
    }

    fn ai_goal_of(&self, owner: ObjectSlot) -> (Option<ObjectId>, Coord3D) {
        self.world
            .objects
            .get(owner)
            .and_then(|o| o.ai_slot)
            .and_then(|ms| self.world.modules.payload(ms))
            .and_then(|m| m.as_ai())
            .map_or((None, Coord3D::default()), |ai| ai.goal_of())
    }

    fn would_like_to_collide(&self, crate_slot: ObjectSlot, other: ObjectSlot) -> bool {
        let Some(obj) = self.world.objects.get(crate_slot) else {
            return false;
        };
        obj.behaviors.iter().any(|&(ms, _)| {
            let ctx = self.world.modules.meta(ms).context(ms);
            self.world
                .modules
                .payload(ms)
                .and_then(|m| m.as_collide())
                .is_some_and(|c| c.would_like_to_collide_with(self, ctx, other) != FALSE)
        })
    }

    fn would_like_to_collide_as(
        &self,
        crate_slot: ObjectSlot,
        other: ObjectSlot,
        pick: fn(&dyn CollideFacet) -> Bool,
    ) -> bool {
        let Some(obj) = self.world.objects.get(crate_slot) else {
            return false;
        };
        obj.behaviors.iter().any(|&(ms, _)| {
            let ctx = self.world.modules.meta(ms).context(ms);
            self.world
                .modules
                .payload(ms)
                .and_then(|m| m.as_collide())
                .is_some_and(|c| {
                    c.would_like_to_collide_with(self, ctx, other) != FALSE && pick(c) != FALSE
                })
        })
    }

    fn object_shroud_status(&self, owner: ObjectSlot, player_index: Int) -> ObjectShroud {
        if self.object_is_kind_of(owner, KindOfType::AlwaysVisible) != FALSE {
            return ObjectShroud::Clear;
        }
        let Some(obj) = self.world.objects.get(owner) else {
            return ObjectShroud::Clear;
        };
        let partition = &self.world.partition;
        // Before the first update the status is invalid, which sorts below fogged.
        if !partition.is_registered(obj.id) || !partition.updated_since_last_reset() {
            return ObjectShroud::Clear;
        }
        let statuses: Vec<_> = partition
            .object_cells(obj.id)
            .iter()
            .filter_map(|&cell| partition.shroud_cell(cell))
            .map(|c| c.status(player_index as usize))
            .collect();
        if let Some(status) = ObjectShroud::from_cells(&statuses) {
            return status;
        }
        // Fogged cells: only a structure stays in sight under fog. A mine of
        // someone not neutral does not. The reference also asks that the player
        // has seen it, which is taken for granted here.
        let owner_player = self.player_index_for_team(obj.team_id);
        let neutral = owner_player != player_index
            && self
                .world
                .player_relation(player_index, owner_player)
                .unwrap_or(Relationship::Neutral)
                == Relationship::Neutral;
        if self.object_is_kind_of(owner, KindOfType::Immobile) == FALSE
            || (!neutral && self.object_is_kind_of(owner, KindOfType::Mine) != FALSE)
        {
            ObjectShroud::Shrouded
        } else {
            ObjectShroud::Fogged
        }
    }

    fn find_special_power_module_of_type(
        &self,
        owner: ObjectSlot,
        power: SpecialPowerType,
    ) -> Option<ModuleSlot> {
        let obj = self.world.objects.get(owner)?;
        obj.behaviors.iter().map(|&(ms, _)| ms).find(|&ms| {
            let ctx = self.world.modules.meta(ms).context(ms);
            self.world
                .modules
                .payload(ms)
                .and_then(|m| m.as_special_power())
                .is_some_and(|sp| sp.has_special_power(self, ctx, power) != FALSE)
        })
    }

    fn team_members_of(&self, team: TeamId) -> Vec<ObjectSlot> {
        self.world.team_members.get(&team).cloned().unwrap_or_default()
    }

    fn ai_last_command_source(&self, owner: ObjectSlot) -> CommandSourceType {
        self.world
            .objects
            .get(owner)
            .map_or(CommandSourceType::FromAi, |o| o.ai_last_command_source)
    }

    fn controlling_player_objects(&self, team_id: TeamId) -> Vec<ObjectSlot> {
        self.player_object_slots(self.player_index_for_team(team_id))
    }

    fn enemy_player_objects(&self, team_id: TeamId) -> Vec<ObjectSlot> {
        let them = self.player_index_for_team(team_id);
        (0..MAX_PLAYER_COUNT as Int)
            .filter(|&n| {
                self.world.player_relation(n, them) == Some(Relationship::Enemies)
            })
            .flat_map(|n| self.player_object_slots(n))
            .collect()
    }

    fn estimate_highest_terrain_along_line(
        &self,
        start: &Coord3D,
        end: &Coord3D,
    ) -> Option<Real> {
        crate::spatial::terrain::estimate_highest_terrain_along_line(
            &self.world.partition,
            self.terrain.as_ref(),
            start,
            end,
        )
    }

    fn find_closest_object_to_position(&self, pos: &Coord3D, radius: Real) -> Option<ObjectSlot> {
        let objects = &self.world.objects;
        let factory = &self.rules.thing_factory;
        let found = self.world.partition.get_closest_object(
            QueryCenter::Position(*pos),
            radius,
            DistanceCalculationType::FromCenter2d,
            &|id| partition_object(objects, factory, id),
            &mut |_| true,
        );
        found.id.and_then(|id| objects.slot_by_id(id))
    }

    fn contain_is_immune_to_clear(&self, owner: ObjectSlot) -> Bool {
        self.world
            .objects
            .get(owner)
            .and_then(|o| o.contain_slot)
            .and_then(|cs| self.world.modules.payload(cs))
            .and_then(|p| p.as_contain())
            .map_or(FALSE, |c| c.is_immune_to_clear_building_attacks())
    }

    fn object_has_reserved_space(&self, airfield: ObjectSlot, id: ObjectId) -> Bool {
        let found = self.world.objects.get(airfield).is_some_and(|o| {
            o.behaviors.iter().any(|&(ms, _)| {
                self.world
                    .modules
                    .payload(ms)
                    .and_then(|p| p.as_parking_place())
                    .is_some_and(|p| p.has_reserved_space(id) != FALSE)
            })
        });
        Bool::from(found)
    }

    fn player_color(&self, team_id: TeamId) -> Int {
        self.player_of_team(team_id).map_or(0, |p| p.color)
    }

    fn player_side(&self, team_id: TeamId) -> String {
        self.player_of_team(team_id)
            .map_or_else(String::new, |p| p.side.clone())
    }

    fn contain_is_garrisonable(&self, owner: ObjectSlot) -> Bool {
        let Some(cs) = self.world.objects.get(owner).and_then(|o| o.contain_slot) else {
            return FALSE;
        };
        if let Some(c) = self.world.modules.payload(cs).and_then(|p| p.as_contain()) {
            return c.is_garrisonable(self, self.world.modules.meta(cs).context(cs));
        }
        match self.world.modules.sidecar(cs) {
            ModuleSidecar::Contain { garrisonable, .. } => garrisonable,
            _ => FALSE,
        }
    }

    fn object_construction_percent(&self, owner: ObjectSlot) -> Real {
        self.world
            .objects
            .get(owner)
            .map_or(CONSTRUCTION_COMPLETE, |o| o.construction_percent)
    }

    fn object_is_logically_visible(&self, owner: ObjectSlot) -> Bool {
        // `getOuterObject`.
        let mut outer = owner;
        while let Some(container) = self.world.objects.get(outer).and_then(|o| o.contained_by) {
            outer = container;
        }
        if self.object_is_kind_of(outer, KindOfType::Disguiser) != FALSE {
            return TRUE;
        }
        let Some(obj) = self.world.objects.get(outer) else {
            return TRUE;
        };
        if obj.status.test(ObjectStatusType::Stealthed.as_i32()) == FALSE
            || obj.status.test(ObjectStatusType::Detected.as_i32()) != FALSE
        {
            return TRUE;
        }
        let local = self.world.local_player_index;
        let owner_player = self.player_index_for_team(obj.team_id);
        let relationship = if owner_player == local {
            Relationship::Allies
        } else {
            self.world
                .player_relation(local, owner_player)
                .unwrap_or(Relationship::Neutral)
        };
        let active = self
            .world
            .player_default_teams
            .get(&local)
            .is_none_or(|&team| self.player_is_active(team) != FALSE);
        Bool::from(!active || relationship == Relationship::Allies)
    }

    fn object_last_damage_type(&self, owner: ObjectSlot) -> Option<DamageType> {
        let obj = self.world.objects.get(owner)?;
        match self.world.modules.payload(obj.body_slot?) {
            Some(body) => Some(body.as_body()?.get_last_damage_info()?.input.damage_type),
            // The body is running (a death inside its own damage handling).
            None => obj.body_last_damage_type,
        }
    }

    fn adjust_topple_direction(&self, owner: ObjectSlot, direction: &mut Coord3D) {
        let scripted = self
            .world
            .objects
            .id_of(owner)
            .and_then(|id| self.world.script_topple_directions.get(&id));
        if let Some(&scripted) = scripted {
            *direction = scripted;
            direction.normalize();
        }
    }
}

impl SimContext {
    /// `clientSafeQuickDoesPathExist` from `from`; true without a pathfind map or
    /// an asking unit.
    fn has_quick_path(&self, from: Option<(Coord3D, Int)>, to: &Coord3D) -> bool {
        let Some((from, surfaces)) = from else {
            return true;
        };
        self.world.pathfinder.as_ref().is_none_or(|p| {
            p.quick_path_exists(self.terrain.as_ref(), surfaces, &from, to)
        })
    }

    fn try_find_position(
        &self,
        center: &Coord3D,
        dist: Real,
        angle: Real,
        options: &FindPositionOptions,
    ) -> Option<Coord3D> {
        let mut pos = Coord3D::new(
            dist * gm_cosf(angle) + center.x,
            dist * gm_sinf(angle) + center.y,
            0.0,
        );
        let mut layer = PathfindLayerEnum::Ground;
        if (options.flags & FPF_USE_HIGHEST_LAYER) != 0 {
            pos.z = 99999.0;
            layer = self.terrain.get_highest_layer_for_destination(&pos, FALSE);
            pos.z = self.terrain.get_layer_height(pos.x, pos.y, layer, None, TRUE);
            if layer != PathfindLayerEnum::Ground {
                pos.z += 1.0;
            }
        } else {
            pos.z = self.terrain.get_ground_height(pos.x, pos.y, None);
        }

        if zh_common::math::gm_fabsf(pos.z - center.z) > options.max_z_delta {
            return None;
        }
        if layer == PathfindLayerEnum::Ground && self.terrain.is_cliff_cell(pos.x, pos.y) != FALSE {
            return None;
        }
        let cell_x = real_to_int_floor(pos.x / 10.0_f32);
        let cell_y = real_to_int_floor(pos.y / 10.0_f32);
        let ctype = self.pathfind_cell_type(layer, cell_x, cell_y);
        if ctype == PathfindCellType::Impassable {
            return None;
        }
        if (options.flags & FPF_CLEAR_CELLS_ONLY) != 0 && ctype != PathfindCellType::Clear {
            return None;
        }

        if (options.flags & FPF_IGNORE_WATER) == 0 {
            let underwater = self.terrain.is_underwater(pos.x, pos.y, None, None) != FALSE;
            if (options.flags & FPF_WATER_ONLY) != 0 {
                if !underwater || layer != PathfindLayerEnum::Ground {
                    return None;
                }
            } else if underwater && layer == PathfindLayerEnum::Ground {
                return None;
            }
        }

        if (options.flags & FPF_IGNORE_ALL_OBJECTS) == 0 {
            // `iteratePotentialCollisions` with a sphere of radius 5.
            let probe_geom = GeometryInfo::new(GeometryType::Sphere, TRUE, 5.0, 5.0, 5.0);
            let candidates = if self.world.partition.updated_since_last_reset() {
                SimView::find_potential_collisions(self, &pos, &probe_geom, angle, TRUE)
            } else {
                // Synthetic unit tests where `PartitionGrid` was never updated.
                let probe = CollideInfo {
                    pos,
                    geometry: probe_geom,
                    angle,
                };
                self.world_object_slots()
                    .into_iter()
                    .filter(|&other| {
                        let Some(o) = self.world.objects.get(other) else {
                            return false;
                        };
                        // Riders are taken to be out of the (never built) partition.
                        if o.contained_by.is_some() {
                            return false;
                        }
                        let opos = o.thing.get_position();
                        let dx = opos.x - pos.x;
                        let dy = opos.y - pos.y;
                        // Within 1.1 sphere radii of the other's bounding circle, and touching.
                        let gap =
                            gm_sqrtf(dx * dx + dy * dy) - o.geometry.get_bounding_circle_radius();
                        if gap >= 5.0_f32 * 1.1_f32 {
                            return false;
                        }
                        let shape = CollideInfo {
                            pos: *opos,
                            geometry: o.geometry.clone(),
                            angle: o.thing.get_orientation(),
                        };
                        geom_collides_with_geom(&probe, &shape)
                    })
                    .collect()
            };
            for other in candidates {
                if Some(other) == options.ignore_object || Some(other) == options.source_to_path_to_dest {
                    continue;
                }
                // A rider of an enclosing container left the partition when it went in;
                // a parachute's rider did not, and blocks the spot (generated game g1_015).
                let Some(o) = self.world.objects.get(other) else {
                    continue;
                };
                if let Some(rel_slot) = options.relationship_object {
                    let rel = self.player_relationship(rel_slot, other);
                    let is_unit = o
                        .thing
                        .is_kind_of(&self.rules.thing_factory, KindOfType::Infantry)
                        != FALSE
                        || o
                            .thing
                            .is_kind_of(&self.rules.thing_factory, KindOfType::Vehicle)
                            != FALSE;
                    let is_struct = o
                        .thing
                        .is_kind_of(&self.rules.thing_factory, KindOfType::Structure)
                        != FALSE;
                    if rel != Relationship::Enemies {
                        if (options.flags & FPF_IGNORE_ALLY_OR_NEUTRAL_UNITS) != 0 && is_unit {
                            continue;
                        }
                        if (options.flags & FPF_IGNORE_ALLY_OR_NEUTRAL_STRUCTURES) != 0 && is_struct
                        {
                            continue;
                        }
                    } else {
                        if (options.flags & FPF_IGNORE_ENEMY_UNITS) != 0 && is_unit {
                            continue;
                        }
                        if (options.flags & FPF_IGNORE_ENEMY_STRUCTURES) != 0 && is_struct {
                            continue;
                        }
                    }
                }
                return None;
            }
        }

        Some(pos)
    }

    /// The end of `Object::onDie` (C++ `Object.cpp` ~4817): a building a rebuild hole
    /// was reconstructing has died, so the hole (its producer) starts over, and every
    /// unit attacking the building attacks the hole instead.
    fn reconstruction_lost(&mut self, owner: ObjectSlot) {
        let Some((id, producer_id, reconstructing)) = self.world.objects.get(owner).map(|o| {
            let bit = o.status.test(ObjectStatusType::Reconstructing.as_i32()) != FALSE;
            (o.id, o.producer_id, bit)
        }) else {
            return;
        };
        if !reconstructing {
            return;
        }
        let Some(hole) = self.find_object(producer_id) else {
            return;
        };
        let Some(hole_id) = self.world.objects.id_of(hole) else {
            return;
        };
        if let Some(tmpl) = self.object_template_id(owner) {
            self.start_rebuild_hole(hole, tmpl, id);
        }
        for slot in self.world_object_slots() {
            if self.object_has_ai(slot) != FALSE {
                self.ai_transfer_attack(slot, id, hole_id);
            }
        }
    }
}

impl CollisionHost for SimContext {
    fn grid_mut(&mut self) -> &mut PartitionGrid {
        &mut self.world.partition
    }

    fn partition_object(&self, id: ObjectId) -> Option<PartitionObject> {
        partition_object(&self.world.objects, &self.rules.thing_factory, id)
    }

    fn is_no_collide(&self, id: ObjectId) -> bool {
        self.world.objects.slot_by_id(id).is_some_and(|slot| {
            self.object_is_kind_of(slot, KindOfType::NoCollide) != FALSE
        })
    }

    fn has_no_collisions_status(&self, id: ObjectId) -> bool {
        self.world
            .objects
            .slot_by_id(id)
            .and_then(|slot| self.world.objects.get(slot))
            .is_some_and(|o| o.status.test(ObjectStatusType::NoCollisions.as_i32()) != FALSE)
    }

    fn is_destroyed(&self, id: ObjectId) -> bool {
        self.world
            .objects
            .slot_by_id(id)
            .and_then(|slot| self.world.objects.get(slot))
            .is_none_or(ObjectRecord::is_destroyed)
    }

    fn on_collide(&mut self, id: ObjectId, other: ObjectId, loc: &Coord3D, normal: &Coord3D) {
        let Some(slot) = self.world.objects.slot_by_id(id) else {
            return;
        };
        let other = self.world.objects.slot_by_id(other);
        self.dispatch_on_collide(slot, other, Some(loc), Some(normal));
    }
}

impl SimApi for SimContext {
    fn projectile_launch_offset(
        &mut self,
        owner: ObjectSlot,
        wslot: WeaponSlotType,
        barrel: Int,
        turret: crate::combat::WhichTurretType,
    ) -> Option<crate::object::model_bones::ProjectileLaunch> {
        let object = self.world.objects.get(owner)?;
        let bones = crate::object::model_bones::object_bones(&self.rules, object)?;
        Some(bones.projectile_launch_offset(
            wslot.as_i32() as usize,
            barrel,
            turret,
            &mut self.world.attach_bone_offsets,
        ))
    }

    fn ai_busy(&mut self, owner: ObjectSlot, cmd_source: CommandSourceType) {
        if self.resident_order(owner, "aiBusy", AiCommandType::Busy, cmd_source, |_, _| {}) {
            return;
        }
        self.order_ai(owner, "aiBusy", |ai, sim, ctx| ai.ai_busy(sim, ctx, cmd_source));
    }

    fn ai_move_to_object(&mut self, owner: ObjectSlot, target: ObjectSlot, cmd_source: CommandSourceType) {
        if self.resident_order(owner, "aiMoveToObject", AiCommandType::MoveToObject, cmd_source, |s, p| p.obj = s.world.objects.id_of(target)) {
            return;
        }
        self.order_ai(owner, "aiMoveToObject", |ai, sim, ctx| {
            ai.ai_move_to_object(sim, ctx, target, cmd_source)
        });
    }

    fn ai_attack_object(&mut self, owner: ObjectSlot, target: ObjectSlot, max_shots: Int, cmd_source: CommandSourceType) {
        if self.resident_order(owner, "aiAttackObject", AiCommandType::AttackObject, cmd_source, |s, p| {
            p.obj = s.world.objects.id_of(target);
            p.int_value = max_shots;
        }) {
            return;
        }
        self.order_ai(owner, "aiAttackObject", |ai, sim, ctx| {
            ai.ai_attack_object(sim, ctx, target, max_shots, cmd_source)
        });
    }

    fn ai_face_object(&mut self, owner: ObjectSlot, target: ObjectSlot, cmd_source: CommandSourceType) {
        if self.resident_order(owner, "aiFaceObject", AiCommandType::FaceObject, cmd_source, |s, p| p.obj = s.world.objects.id_of(target)) {
            return;
        }
        self.order_ai(owner, "aiFaceObject", |ai, sim, ctx| {
            ai.ai_face_object(sim, ctx, target, cmd_source)
        });
    }

    fn ai_face_position(&mut self, owner: ObjectSlot, pos: &Coord3D, cmd_source: CommandSourceType) {
        if self.resident_order(owner, "aiFacePosition", AiCommandType::FacePosition, cmd_source, |_, p| p.pos = *pos) {
            return;
        }
        self.order_ai(owner, "aiFacePosition", |ai, sim, ctx| {
            ai.ai_face_position(sim, ctx, pos, cmd_source)
        });
    }

    fn ai_enter(&mut self, owner: ObjectSlot, target: ObjectSlot, cmd_source: CommandSourceType) {
        if self.resident_order(owner, "aiEnter", AiCommandType::Enter, cmd_source, |s, p| p.obj = s.world.objects.id_of(target)) {
            return;
        }
        self.order_ai(owner, "aiEnter", |ai, sim, ctx| ai.ai_enter(sim, ctx, target, cmd_source));
    }

    fn ai_ignore_obstacle(&mut self, owner: ObjectSlot, obstacle: ObjectId) {
        let Some(ai_ms) = self.world.objects.get(owner).and_then(|o| o.ai_slot) else {
            return;
        };
        let _ = self.dispatch_module(ai_ms, |m, _, _| {
            if let Some(ai) = m.as_ai_mut() {
                ai.ignore_obstacle(obstacle);
            }
        });
    }

    fn exit_special_ability(&mut self, module: ModuleSlot, cleanup: Bool) {
        let _ = self.dispatch_module(module, |m, sim, ctx| {
            if let Some(f) = m.as_special_power_update_mut() {
                f.on_exit(sim, ctx, cleanup);
            }
        });
    }

    fn add_experience_points(&mut self, owner: ObjectSlot, gain: Int) {
        self.add_experience_to(owner, gain);
    }

    fn add_skill_points(&mut self, team_id: TeamId, points: Int) {
        let player = self.player_index_for_team(team_id);
        let total = self.world.skill_points_awarded.entry(player).or_insert(0);
        *total = total.wrapping_add(points);
        self.add_player_skill_points(player, points);
    }

    fn record_special_power_used(
        &mut self,
        owner: ObjectSlot,
        classification: AcademyClassificationType,
    ) {
        let Some(team) = self.world.objects.get(owner).map(|o| o.team_id) else {
            return;
        };
        if let Some(academy) = self.academy(team) {
            academy.record_special_power_used(classification);
        }
    }

    fn record_firestorm_created(&mut self, team_id: TeamId) {
        if let Some(academy) = self.academy(team_id) {
            academy.record_firestorm_created();
        }
    }

    fn record_vehicle_sniped(&mut self) {
        let neutral = self.world.neutral_team_id;
        if let Some(academy) = self.academy(neutral) {
            academy.record_vehicle_sniped();
        }
    }

    fn record_building_capture(&mut self, team_id: TeamId) {
        if let Some(academy) = self.academy(team_id) {
            academy.record_building_capture();
        }
    }

    fn sticky_bomb_init(&mut self, charge: ObjectSlot, target: ObjectSlot, bomber: ObjectSlot) {
        for ms in self.behavior_slots(charge) {
            let found = self.dispatch_module(ms, |m, sim, ctx| {
                m.as_sticky_bomb_mut()
                    .map(|f| f.init_sticky_bomb(sim, ctx, target, bomber))
                    .is_some()
            });
            if found == Ok(true) {
                break;
            }
        }
    }

    fn sticky_bomb_detonate(&mut self, charge: ObjectSlot) -> Bool {
        for ms in self.behavior_slots(charge) {
            let found = self.dispatch_module(ms, |m, sim, ctx| {
                m.as_sticky_bomb_mut()
                    .map(|f| f.detonate(sim, ctx))
                    .is_some()
            });
            if found == Ok(true) {
                return TRUE;
            }
        }
        FALSE
    }

    fn transfer_sticky_bombs(&mut self, from: ObjectId, to: ObjectId) {
        for slot in self.world_object_slots() {
            if self.object_is_kind_of(slot, KindOfType::Mine) == FALSE {
                continue;
            }
            for ms in self.behavior_slots(slot) {
                let found = self.dispatch_module(ms, |m, _, _| {
                    m.as_sticky_bomb_mut().map(|f| f.retarget(from, to)).is_some()
                });
                if found == Ok(true) {
                    break;
                }
            }
        }
    }

    fn check_and_detonate_booby_trap(&mut self, owner: ObjectSlot, victim: ObjectSlot) -> Bool {
        self.detonate_booby_trap(owner, Some(victim))
    }

    fn do_special_power_at_object(&mut self, owner: ObjectSlot, template_id: UnsignedInt, target: ObjectSlot, command_options: UnsignedInt, forced: Bool) {
        self.special_power_at_object(owner, template_id, target, command_options, forced);
    }

    fn special_power_start_recharge(&mut self, owner: ObjectSlot, template_id: UnsignedInt) {
        if let Some(ms) = self.find_special_power_module(owner, template_id) {
            let _ = self.dispatch_module(ms, |m, sim, ctx| {
                if let Some(sp) = m.as_special_power_mut() {
                    sp.start_power_recharge(sim, ctx);
                }
            });
        }
    }

    fn special_power_mark_triggered(&mut self, owner: ObjectSlot, template_id: UnsignedInt) {
        if let Some(ms) = self.find_special_power_module(owner, template_id) {
            let _ = self.dispatch_module(ms, |m, sim, ctx| {
                if let Some(sp) = m.as_special_power_mut() {
                    sp.mark_special_power_triggered(sim, ctx, None);
                }
            });
        }
    }

    fn random_offset_within_footprint(&mut self, geometry: &GeometryInfo, offset: &mut Coord3D) {
        geometry.make_random_offset_within_footprint(offset, &mut self.world.rng);
    }

    fn set_command_button_hunt(&mut self, owner: ObjectSlot, button_name: &str) {
        for ms in self.behavior_slots(owner) {
            let found = self.dispatch_module(ms, |m, sim, ctx| {
                m.as_command_button_hunt_mut()
                    .map(|f| f.set_command_button(sim, ctx, button_name))
                    .is_some()
            });
            if found == Ok(true) {
                break;
            }
        }
    }

    fn share_weapon_reload(&mut self, owner: ObjectSlot, when: UnsignedInt, status: WeaponStatus) {
        if let Some(obj) = self.world.objects.get_mut(owner) {
            for w in obj.weapon_set.weapons.iter_mut().flatten() {
                w.set_possible_next_shot_frame(when);
                w.status = status;
            }
        }
    }

    #[cfg_attr(feature = "call-sites", track_caller)]
    fn rng_logic_int(&mut self, lo: Int, hi: Int) -> Int {
        self.world.rng.get_game_logic_random_value(lo, hi)
    }

    #[cfg_attr(feature = "call-sites", track_caller)]
    fn rng_logic_real(&mut self, lo: Real, hi: Real) -> Real {
        self.world.rng.get_game_logic_random_value_real(lo, hi)
    }

    fn object_mut(&mut self, slot: ObjectSlot) -> Option<&mut ObjectRecord> {
        self.world.objects.get_mut(slot)
    }

    fn set_module_sidecar(&mut self, slot: ModuleSlot, sidecar: ModuleSidecar) {
        self.world.modules.set_sidecar(slot, sidecar);
    }

    fn awaken_module(&mut self, slot: ModuleSlot, when: UnsignedInt) -> bool {
        if !self.world.modules.is_alive(slot) {
            return false;
        }
        let owner_slot = self.world.modules.meta(slot).owner_slot;
        let in_world = self.world.objects.is_in_world_list(owner_slot);
        self.world.sleepy_updates.awaken_module(
            &mut self.world.modules,
            slot,
            in_world,
            self.world.frame,
            when,
        )
    }

    fn set_wake_frame(&mut self, slot: ModuleSlot, sleep: UpdateSleepTime) {
        let when = self.world.frame.saturating_add(sleep.0);
        let _ = self.awaken_module(slot, when);
    }

    fn set_module_schedule(
        &mut self,
        slot: ModuleSlot,
        schedule: crate::scheduler::UpdateModuleScheduleState,
    ) {
        if self.world.modules.is_alive(slot) {
            self.world.sleepy_updates.restore_module_schedule(
                &mut self.world.modules,
                slot,
                schedule.next_call_frame(),
            );
        }
    }

    fn spawn_object(
        &mut self,
        tmpl: ThingTemplateId,
        team: TeamId,
        pos: Coord3D,
        angle: Real,
    ) -> ObjectSlot {
        self.spawn_object_with_status(tmpl, team, pos, angle, ObjectStatusMaskType::new())
    }

    fn destroy_object(&mut self, slot: ObjectSlot) {
        self.destroy_object_now(slot);
    }

    fn destroy_object_leaving(
        &mut self,
        slot: ObjectSlot,
        leave: &mut dyn FnMut(&mut dyn SimApi),
    ) {
        self.destroy_object_now_leaving(slot, Some(leave));
    }

    fn attempt_damage(&mut self, target: ObjectSlot, dmg: &mut DamageInfo) {
        self.attempt_damage_on(target, dmg);
    }

    fn attempt_healing(&mut self, target: ObjectSlot, healing: &mut DamageInfo) {
        self.attempt_healing_on(target, healing);
    }

    fn attempt_healing_from_sole_benefactor(
        &mut self,
        target: ObjectSlot,
        amount: Real,
        source: ObjectId,
        duration: UnsignedInt,
    ) -> Bool {
        if source == ObjectId::INVALID {
            return FALSE;
        }
        let now = self.world.frame;
        let Some(obj) = self.world.objects.get_mut(target) else {
            return FALSE;
        };
        if now > obj.sole_healing_benefactor_expiration_frame
            || obj.sole_healing_benefactor_id == source
        {
            obj.sole_healing_benefactor_id = source;
            obj.sole_healing_benefactor_expiration_frame = now.saturating_add(duration);
            let mut healing = DamageInfo::default();
            healing.input.damage_type = DamageType::Healing;
            healing.input.death_type = crate::rules::combat_types::DeathType::NoneType;
            healing.input.source_id = source;
            healing.input.amount = amount;
            self.attempt_healing_on(target, &mut healing);
            TRUE
        } else {
            FALSE
        }
    }

    fn try_to_ignite(&mut self, owner: ObjectSlot) {
        let found = self.world.objects.get(owner).and_then(|obj| {
            obj.behaviors.iter().map(|&(ms, _)| ms).find(|&ms| {
                self.world
                    .modules
                    .payload(ms)
                    .is_some_and(|m| m.as_flammable().is_some())
            })
        });
        if let Some(ms) = found {
            let _ = self.dispatch_module(ms, |m, sim, ctx| {
                if let Some(f) = m.as_flammable_mut() {
                    f.try_to_ignite(sim, ctx);
                }
            });
        }
    }

    fn start_fire_spreading(&mut self, owner: ObjectSlot) {
        let slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors.iter().map(|&(ms, _)| ms).collect()
        });
        for ms in slots {
            let mut handled = false;
            let _ = self.dispatch_hook(Some("startFireSpreading"), ms, |m, sim, ctx| {
                if let Some(f) = m.as_fire_spread_mut() {
                    f.start_fire_spreading(sim, ctx);
                    handled = true;
                }
            });
            if handled {
                break;
            }
        }
    }

    fn set_body_aflame(&mut self, owner: ObjectSlot, setting: Bool) {
        // A body that is executing is skipped: the call changes nothing in the simulation.
        if let Some(body) = self.world.objects.get(owner).and_then(|o| o.body_slot) {
            let _ = self.dispatch_hook(Some("setAflame"), body, |m, sim, ctx| {
                if let Some(b) = m.as_body_mut() {
                    b.set_aflame(sim, ctx, setting);
                }
            });
        }
    }

    fn lend_module(
        &mut self,
        slot: ModuleSlot,
        module: Box<dyn BehaviorModule>,
        f: &mut dyn FnMut(&mut dyn SimApi),
    ) -> Option<Box<dyn BehaviorModule>> {
        if !self.world.modules.is_executing(slot) {
            f(self);
            return Some(module);
        }
        let generation = self.world.modules.meta(slot).generation;
        self.world.modules.restore_payload(slot, generation, module);
        f(self);
        let taken = self.world.modules.take_payload(slot).ok();
        taken.map(|(module, _, _)| module)
    }

    fn body_internal_change_health(&mut self, owner: ObjectSlot, delta: Real) {
        let Some(body_slot) = self.world.objects.get(owner).and_then(|o| o.body_slot) else {
            return;
        };
        let _ = self.dispatch_module(body_slot, |m, sim, ctx| {
            if let Some(body) = m.as_body_mut() {
                body.internal_change_health(sim, ctx, delta);
            }
        });
    }

    fn set_land_mine_scoot_parms(&mut self, owner: ObjectSlot, start: &Coord3D, end: &Coord3D) {
        for ms in self.behavior_slots(owner) {
            let mut handled = false;
            let _ = self.dispatch_module(ms, |m, sim, ctx| {
                if let Some(f) = m.as_land_mine_mut() {
                    f.set_scoot_parms(sim, ctx, start, end);
                    handled = true;
                }
            });
            if handled {
                break;
            }
        }
    }

    fn stop_auto_healing(&mut self, owner: ObjectSlot) {
        for ms in self.behavior_slots(owner) {
            let mut handled = false;
            let _ = self.dispatch_hook(Some("stopHealing"), ms, |m, sim, ctx| {
                if let Some(f) = m.as_auto_heal_mut() {
                    f.stop_healing(sim, ctx);
                    handled = true;
                }
            });
            if handled {
                break;
            }
        }
    }

    fn attempt_damage_watching(
        &mut self,
        target: ObjectSlot,
        dmg: &mut DamageInfo,
        watch: ModuleSlot,
    ) -> Option<ObjectStatusMaskType> {
        let outer = self.world.damage_watch.replace((watch, None));
        self.attempt_damage_on(target, dmg);
        std::mem::replace(&mut self.world.damage_watch, outer).and_then(|(_, status)| status)
    }

    fn dispatch_on_damage(&mut self, owner: ObjectSlot, dmg: &mut DamageInfo) {
        let slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::DAMAGE))
                .map(|&(s, _)| s)
                .collect()
        });
        for ms in slots {
            let status = self.world.objects.get(owner).map(|o| o.status.clone());
            if let Some((watch, seen)) = self.world.damage_watch.as_mut() {
                if *watch == ms {
                    *seen = status;
                }
            }
            let _ = self.dispatch_hook(Some("onDamage"), ms, |m, sim, ctx| {
                if let Some(d) = m.as_damage_mut() {
                    d.on_damage(sim, ctx, dmg);
                }
            });
        }
        if dmg.output.actual_damage_clipped != 0.0 {
            if let Some(id) = self.world.objects.id_of(owner) {
                self.client.on_damage(id, dmg.output.actual_damage_clipped);
            }
        }
    }

    fn dispatch_on_healing(&mut self, owner: ObjectSlot, dmg: &mut DamageInfo) {
        let slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::DAMAGE))
                .map(|&(s, _)| s)
                .collect()
        });
        for ms in slots {
            let _ = self.dispatch_hook(Some("onHealing"), ms, |m, sim, ctx| {
                if let Some(d) = m.as_damage_mut() {
                    d.on_healing(sim, ctx, dmg);
                }
            });
        }
    }

    fn dispatch_on_body_damage_state_change(
        &mut self,
        owner: ObjectSlot,
        dmg: &DamageInfo,
        old_state: BodyDamageType,
        new_state: BodyDamageType,
    ) {
        let slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::DAMAGE))
                .map(|&(s, _)| s)
                .collect()
        });
        for ms in slots {
            let _ = self.dispatch_hook(Some("onBodyDamageStateChange"), ms, |m, sim, ctx| {
                if let Some(d) = m.as_damage_mut() {
                    d.on_body_damage_state_change(sim, ctx, dmg, old_state, new_state);
                }
            });
        }
        if let Some(id) = self.world.objects.id_of(owner) {
            self.client.on_body_damage_state_change(id, new_state);
        }
    }

    fn dispatch_on_die(&mut self, owner: ObjectSlot, dmg: &DamageInfo) {
        // `Object::onDie` first sets off a booby trap on the dying object.
        self.detonate_booby_trap(owner, None);
        let slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::DIE))
                .map(|&(s, _)| s)
                .collect()
        });
        for ms in slots {
            if let Some(ctx) = self.flight_deck_context(ms) {
                crate::modules::behavior::flight_deck_behavior::kill_all_parked_units(self, ctx);
                continue;
            }
            if self.world.modules.is_executing(ms) {
                // The module killed its own owner: deliver `onDie` once it returns.
                let _ = self.world.modules.push_deferred_op(
                    ms,
                    DeferredSelfOp::Die {
                        damage_type: dmg.input.damage_type.as_i32() as u8,
                        death_type: dmg.input.death_type.as_i32() as u8,
                        source_id: dmg.input.source_id,
                        amount: dmg.input.amount,
                        kill: dmg.input.kill,
                        actual_damage_dealt: dmg.output.actual_damage_dealt,
                        actual_damage_clipped: dmg.output.actual_damage_clipped,
                    },
                );
                continue;
            }
            let _ = self.dispatch_module(ms, |m, sim, ctx| {
                if let Some(d) = m.as_die_mut() {
                    d.on_die(sim, ctx, dmg);
                }
            });
        }
        // An object that was spawned tells its spawner that it has died.
        if let Some((slave_id, producer_id)) = self
            .world
            .objects
            .get(owner)
            .map(|o| (o.id, o.producer_id))
        {
            if let Some(spawner) = self.find_object(producer_id) {
                self.notify_spawn_slave_died(spawner, slave_id, dmg);
            }
        }
        self.handle_partition_cell_maintenance(owner);
        self.radar_object_died(owner, dmg);
        self.reconstruction_lost(owner);
    }

    fn retaliate_after_damage(&mut self, victim: ObjectSlot, source: ObjectId) {
        self.retaliate_for(victim, source);
    }

    fn deposit_player_money(&mut self, team_id: TeamId, amount: UnsignedInt, track_income: Bool) {
        if let Some(player) = self.controlling_player(team_id) {
            self.deposit_to_player(player, amount, track_income);
        }
    }

    fn player_add_upgrade_in_production(&mut self, team_id: TeamId, upgrade: NameKeyType) {
        self.add_upgrade_in_production(team_id, upgrade);
    }

    fn player_remove_upgrade(&mut self, team_id: TeamId, upgrade: NameKeyType) {
        self.remove_player_upgrade_of(team_id, upgrade);
    }

    fn complete_production_upgrade(&mut self, owner: ObjectSlot, upgrade: NameKeyType) {
        self.complete_upgrade_of(owner, upgrade);
    }

    fn reserve_exit_door(&mut self, owner: ObjectSlot, tmpl: ThingTemplateId) -> ExitDoorType {
        self.reserve_exit_door_of(owner, tmpl)
    }

    fn try_reserve_exit_door(&mut self, owner: ObjectSlot) -> Option<ExitDoorType> {
        let es = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.exit_slot.or(o.contain_slot))?;
        if self.world.modules.is_executing(es) {
            return None;
        }
        // The callers pass no template and no particular object.
        self.dispatch_module(es, |m, sim, ctx| {
            m.as_exit_mut()
                .map(|e| e.reserve_door_for_exit(sim, ctx, ThingTemplateId(0), None))
        })
        .ok()
        .flatten()
    }

    fn unreserve_exit_door(&mut self, owner: ObjectSlot, door: ExitDoorType) {
        self.unreserve_exit_door_of(owner, door);
    }

    fn factory_new_object(&mut self, tmpl: ThingTemplateId, team_id: TeamId) -> ObjectSlot {
        self.factory_new_object_of(tmpl, team_id)
    }

    fn production_unit_created(&mut self, factory: ObjectSlot, unit: ObjectSlot) {
        self.unit_created(Some(factory), unit);
    }

    fn record_unit_production(&mut self, factory: ObjectSlot, unit: ObjectSlot) {
        self.record_production_of(factory, unit);
    }

    fn production_set_hold_door_open(&mut self, owner: ObjectSlot, door: ExitDoorType, hold: Bool) {
        self.hold_production_door(owner, door, hold);
    }

    fn dispatch_on_build_complete(&mut self, owner: ObjectSlot) {
        let slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::CREATE))
                .map(|&(s, _)| s)
                .collect()
        });
        for ms in slots {
            let _ = self.dispatch_module(ms, |m, sim, ctx| {
                if let Some(c) = m.as_create_mut() {
                    c.on_build_complete(sim, ctx);
                }
            });
        }
    }

    fn notify_object_killed(&mut self, victim: ObjectSlot, killer: ObjectId, _dmg: &DamageInfo) {
        if killer == ObjectId::INVALID {
            return;
        }
        if let Some(victim_id) = self.world.objects.id_of(victim) {
            self.world.kills_scored.push((killer, victim_id));
        }
        if let Some(killer_slot) = self.world.objects.slot_by_id(killer) {
            self.score_the_kill(killer_slot, victim);
        }
    }

    fn record_attacked_by(&mut self, victim: ObjectSlot, attacker: ObjectId) {
        if attacker == ObjectId::INVALID {
            return;
        }
        let Some(victim_team) = self.world.objects.get(victim).map(|o| o.team_id) else {
            return;
        };
        let Some(atk_slot) = self.world.objects.slot_by_id(attacker) else {
            return;
        };
        let Some(atk_team) = self.world.objects.get(atk_slot).map(|o| o.team_id) else {
            return;
        };
        // `Player::setAttackedBy`.
        let atk_player = self.player_index_for_team(atk_team);
        let frame = self.world.frame;
        let Some(victim) = self.player_of_team_mut(victim_team) else {
            return;
        };
        if let Some(by) = usize::try_from(atk_player)
            .ok()
            .and_then(|at| victim.attacked_by.get_mut(at))
        {
            *by = true;
        }
        victim.attacked_frame = frame;
    }

    fn notify_subdual_damage(&mut self, owner: ObjectSlot, amount: Real) {
        let Some(hs) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.subdual_damage_helper_slot)
        else {
            return;
        };
        let _ = self.dispatch_hook(Some("notifySubdualDamage"), hs, |m, sim, ctx| {
            if let Some(h) = m.as_helper_mut() {
                h.notify_subdual_damage(sim, ctx, amount);
            }
        });
    }

    fn set_disabled(&mut self, owner: ObjectSlot, disabled_type: DisabledType) {
        // `FOREVER` (`GameCommon.h`).
        self.set_disabled_until(owner, disabled_type, 0x3fff_ffff);
    }

    fn set_disabled_until(
        &mut self,
        owner: ObjectSlot,
        disabled_type: DisabledType,
        till_frame: UnsignedInt,
    ) {
        let now = self.world.frame;
        let idx = disabled_type.as_i32();
        if !(0..DISABLED_COUNT as Int).contains(&idx) {
            return;
        }
        let Some(obj) = self.world.objects.get(owner) else {
            return;
        };
        let was_disabled = obj.is_disabled() != FALSE;
        let slot_idx = idx as usize;
        let changed = obj.disabled_till_frame[slot_idx] != till_frame;
        // Each newly set type pauses once more; `HELD` never pauses special powers.
        if changed
            && disabled_type != DisabledType::Held
            && obj.is_disabled_by_type(disabled_type) == FALSE
        {
            self.pause_all_special_powers(owner, TRUE);
        }
        if changed {
            if let Some(obj) = self.world.objects.get_mut(owner) {
                obj.disabled_till_frame[slot_idx] = till_frame;
                obj.disabled_mask.set(idx, i32::from(till_frame > now));
            }
            // `contain->friend_getRider()` is disabled for the same time.
            let mut rider = None;
            self.with_contain(owner, &mut |m, sim, _| {
                if let Some(contain) = m.as_contain() {
                    rider = contain.get_rider_slot(sim);
                }
            });
            if let Some(rider) = rider {
                self.set_disabled_until(rider, disabled_type, till_frame);
            }
            self.with_weapon_slaves(owner, |spawn, sim| {
                spawn.order_slaves_disabled_until(sim, disabled_type, till_frame);
            });
        }
        if disabled_type == DisabledType::Unmanned
            && self.object_is_kind_of(owner, KindOfType::Drone) == FALSE
        {
            self.unmanned_vehicle_fate(owner);
        }
        // The edge runs whenever the object was not disabled on entry, even if this call
        // leaves it enabled (`till_frame` not in the future).
        if !was_disabled {
            self.on_disabled_edge(owner, TRUE);
        }
    }

    fn clear_disabled(&mut self, owner: ObjectSlot, disabled_type: DisabledType) -> Bool {
        let idx = disabled_type.as_i32();
        if !(0..DISABLED_COUNT as Int).contains(&idx) {
            return FALSE;
        }
        let Some(obj) = self.world.objects.get(owner) else {
            return FALSE;
        };
        if obj.is_disabled_by_type(disabled_type) == FALSE {
            return FALSE;
        }
        if disabled_type != DisabledType::Held {
            self.pause_all_special_powers(owner, FALSE);
        }
        // `contain->friend_getRider()` was given the type in `setDisabledUntil`; a type set
        // `FOREVER` is taken off it here (`Object.cpp:2368`).
        if self
            .world
            .objects
            .get(owner)
            .is_some_and(|o| o.disabled_till_frame[idx as usize] == 0x3fff_ffff)
        {
            let mut rider = None;
            self.with_contain(owner, &mut |m, sim, _| {
                if let Some(contain) = m.as_contain() {
                    rider = contain.get_rider_slot(sim);
                }
            });
            if let Some(rider) = rider {
                self.clear_disabled(rider, disabled_type);
            }
        }
        self.with_weapon_slaves(owner, |spawn, sim| {
            spawn.order_slaves_to_clear_disabled(sim, disabled_type);
        });
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return FALSE;
        };
        obj.disabled_till_frame[idx as usize] = 0;
        obj.disabled_mask.set(idx, 0);
        // "In case we just edged": an expired type is cleared here, which can run the edge
        // below a second time.
        crate::gamelogic::frame::check_disabled_status(self, owner);
        if self
            .world
            .objects
            .get(owner)
            .is_some_and(|o| o.is_disabled() == FALSE)
        {
            self.on_disabled_edge(owner, FALSE);
        }
        TRUE
    }

    fn grant_upgrade(&mut self, owner: ObjectSlot, upgrade_name: &str, record_stats: Bool) {
        let Some((upgrade_type, upgrade_mask, classification)) = self
            .rules
            .upgrade_center
            .find_upgrade(upgrade_name, &mut self.rules.name_keys)
            .map(|ut| {
                (
                    ut.upgrade_type(),
                    ut.upgrade_mask().clone(),
                    ut.academy_classification_type(),
                )
            })
        else {
            return;
        };
        let Some(team_id) = self.world.objects.get(owner).map(|o| o.team_id) else {
            return;
        };
        let empty_mask = UpgradeMaskType::new();
        if upgrade_type == UpgradeType::Player {
            if let Some(player_idx) = self.controlling_player(team_id) {
                self.complete_player_upgrade(player_idx, upgrade_name, &upgrade_mask);
            }
        } else {
            if let Some(obj) = self.world.objects.get_mut(owner) {
                obj.upgrades_completed
                    .clear_and_set(&empty_mask, &upgrade_mask);
            }
            self.update_upgrade_modules(owner);
        }
        if record_stats != FALSE {
            // `AcademyStats::recordUpgrade`, granted.
            if let Some(academy) = self.academy(team_id) {
                academy.record_upgrade(classification, TRUE);
            }
            self.world
                .upgrades_recorded
                .push((team_id, upgrade_name.to_owned()));
        }
    }

    fn lock_weapon_slot(
        &mut self,
        owner: ObjectSlot,
        weapon_slot: WeaponSlotType,
        lock_type: WeaponLockType,
    ) -> Bool {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return FALSE;
        };
        obj.weapon_set.set_weapon_lock(weapon_slot, lock_type)
    }

    fn set_veterancy_level(
        &mut self,
        owner: ObjectSlot,
        level: VeterancyLevel,
        min_only: Bool,
        provide_feedback: Bool,
    ) {
        let Some(tmpl_ov) = self
            .world
            .objects
            .get(owner)
            .map(|o| o.thing.template_override())
        else {
            return;
        };
        let tmpl = tmpl_ov
            .get_final(&self.rules.thing_factory)
            .cloned()
            .unwrap_or_default();
        let mut parent = ObjectExpParent {
            tmpl: &tmpl,
            killer_rel: Relationship::Neutral,
            level_change: None,
        };
        if let Some(obj) = self.world.objects.get_mut(owner) {
            if min_only != FALSE {
                obj.experience_tracker
                    .set_min_veterancy_level(&mut parent, level, provide_feedback);
            } else {
                obj.experience_tracker
                    .set_veterancy_level(&mut parent, level, provide_feedback);
            }
        }
        if let Some((old_lvl, new_lvl, fb)) = parent.level_change {
            self.veterancy_level_changed(owner, old_lvl, new_lvl, fb);
        }
    }

    fn register_supply_center(&mut self, owner: ObjectSlot) {
        if let Some(id) = self.world.objects.id_of(owner) {
            self.each_resource_manager(|p| p.supply_centers.push(id));
        }
    }

    fn register_supply_warehouse(&mut self, owner: ObjectSlot) {
        if let Some(id) = self.world.objects.id_of(owner) {
            self.each_resource_manager(|p| p.supply_warehouses.push(id));
        }
    }

    fn on_special_power_creation(&mut self, owner: ObjectSlot) {
        let slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::SPECIAL_POWER))
                .map(|&(s, _)| s)
                .collect()
        });
        for ms in slots {
            let _ = self.dispatch_module(ms, |m, sim, ctx| {
                if let Some(sp) = m.as_special_power_mut() {
                    sp.on_special_power_creation(sim, ctx);
                }
            });
        }
    }

    fn notify_bone_fx_damage_state_change(
        &mut self,
        owner: ObjectSlot,
        old_state: BodyDamageType,
        new_state: BodyDamageType,
    ) {
        let bone_fx_key = self.rules.name_keys.name_to_key("BoneFXUpdate");
        let slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::UPDATE))
                .map(|&(s, _)| s)
                .collect()
        });
        for ms in slots {
            let is_bfx = self
                .world
                .modules
                .payload(ms)
                .is_some_and(|p| p.module_name_key() == bone_fx_key);
            if is_bfx {
                let _ = self.dispatch_module(ms, |m, sim, ctx| {
                    if let Some(upd) = m.as_update_mut() {
                        upd.change_body_damage_state(sim, ctx, old_state, new_state);
                    }
                });
            }
        }
    }

    fn set_model_condition_state(&mut self, owner: ObjectSlot, flag: ModelConditionFlagType) {
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.set_model_condition_state(flag);
        }
    }

    fn clear_model_condition_state(&mut self, owner: ObjectSlot, flag: ModelConditionFlagType) {
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.clear_model_condition_state(flag);
        }
    }

    fn notify_object_count_changed(&mut self) {
        self.world.object_count_changed_frame = self.world.frame;
    }

    fn clear_and_set_model_condition_flags(
        &mut self,
        owner: ObjectSlot,
        clear: &ModelConditionFlags,
        set: &ModelConditionFlags,
    ) {
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.clear_and_set_model_condition_flags(clear, set);
        }
    }

    fn set_special_model_condition_state(
        &mut self,
        owner: ObjectSlot,
        flag: ModelConditionFlagType,
        frames: UnsignedInt,
    ) {
        let dur = if frames == 0 { 1 } else { frames };
        let until = self.world.frame.saturating_add(dur);
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.clear_special_model_condition_states();
            obj.set_model_condition_state(flag);
            obj.special_model_condition_until = until;
        }
        self.trigger_smc_helper(owner, until);
    }

    fn clear_special_model_condition_states(&mut self, owner: ObjectSlot) {
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.clear_special_model_condition_states();
        }
    }

    fn set_status(&mut self, owner: ObjectSlot, status: ObjectStatusType) {
        self.change_status(owner, status, 1);
        if status == ObjectStatusType::Repulsor {
            let until = self.world.frame.saturating_add(2 * 30);
            self.trigger_repulsor(owner, until);
        }
    }

    fn clear_status(&mut self, owner: ObjectSlot, status: ObjectStatusType) {
        self.change_status(owner, status, 0);
    }

    fn set_weapon_bonus_condition(
        &mut self,
        owner: ObjectSlot,
        cond: WeaponBonusConditionType,
    ) {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        let old = obj.weapon_bonus_condition;
        obj.set_weapon_bonus_condition(cond);
        if old != obj.weapon_bonus_condition {
            self.weapon_set_on_weapon_bonus_change(owner);
        }
    }

    fn clear_weapon_bonus_condition(
        &mut self,
        owner: ObjectSlot,
        cond: WeaponBonusConditionType,
    ) {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        let old = obj.weapon_bonus_condition;
        obj.clear_weapon_bonus_condition(cond);
        if old != obj.weapon_bonus_condition {
            self.weapon_set_on_weapon_bonus_change(owner);
        }
    }

    fn spawn_ocl(
        &mut self,
        ocl_name: &str,
        creator: ObjectSlot,
        pos: &Coord3D,
        target_pos: &Coord3D,
    ) {
        let _ = crate::object::ocl_runtime::create_ocl(
            self,
            ocl_name,
            crate::object::ocl_runtime::OclCreateArgs::position_angle(
                creator,
                *pos,
                Some(*target_pos),
                crate::object::ocl_runtime::INVALID_ANGLE,
            ),
        );
    }

    fn create_ocl(
        &mut self,
        ocl_name: &str,
        args: crate::object::ocl_runtime::OclCreateArgs,
    ) -> Option<ObjectSlot> {
        crate::object::ocl_runtime::create_ocl(self, ocl_name, args)
    }

    fn trigger_fx_list(&mut self, fx_name: &str, pos: &Coord3D) {
        self.world
            .triggered_fx_lists
            .push((fx_name.to_owned(), *pos));
    }

    fn add_scorch(&mut self, pos: &Coord3D, radius: Real) {
        self.world.scorches.push((*pos, radius));
    }

    fn temporary_shroud_reveal(&mut self, pos: &Coord3D, radius: Real, mask: UnsignedShort) {
        let count = self.partition_player_count();
        let partition = &mut self.world.partition;
        partition.do_shroud_reveal(pos.x, pos.y, radius, mask, count);
        partition.undo_shroud_reveal(pos.x, pos.y, radius, mask, count);
    }

    fn trigger_damage_fx(
        &mut self,
        damage_fx_name: &str,
        damage_type: DamageType,
        damage_amount: Real,
        source: ObjectId,
        victim: ObjectSlot,
    ) {
        let victim_id = self.world.objects.id_of(victim).unwrap_or(ObjectId::INVALID);
        self.world.triggered_damage_fx.push((
            damage_fx_name.to_owned(),
            damage_type,
            damage_amount,
            source,
            victim_id,
        ));
    }

    fn transfer_object_name(&mut self, from: ObjectSlot, to: ObjectSlot) {
        let ids = (self.world.objects.id_of(from), self.world.objects.id_of(to));
        if let (Some(from), Some(to)) = ids {
            self.world.transferred_object_names.push((from, to));
        }
    }

    fn defect_object(
        &mut self,
        owner: ObjectSlot,
        new_team: TeamId,
        detection_frames: UnsignedInt,
        with_fx: Bool,
    ) {
        let Some((old_team, contained, under_const, sold, contain_slot)) =
            self.world.objects.get(owner).map(|obj| {
                (
                    obj.team_id,
                    obj.contained_by.is_some(),
                    obj.status.test(ObjectStatusType::UnderConstruction.as_i32()) != FALSE,
                    obj.status.test(ObjectStatusType::Sold.as_i32()) != FALSE,
                    obj.contain_slot,
                )
            })
        else {
            return;
        };
        // An object without a team has no controlling player.
        if contained || under_const || sold || old_team == TeamId::INVALID {
            return;
        }
        if !self.world.player_default_teams.is_empty()
            && self.controlling_player_index(old_team).is_none()
        {
            return;
        }
        let my_team = self.player_default_team(old_team);
        if my_team == new_team {
            return;
        }
        let _ = self.with_production(owner, |p, sim, ctx| {
            p.cancel_and_refund_all_production(sim, ctx);
        });
        self.radar_object_defecting(owner, old_team, new_team);
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.set_undetected_defector(Bool::from(detection_frames > 0));
        }
        self.trigger_defection(owner, detection_frames, with_fx);
        self.set_object_team(owner, new_team);
        self.handle_partition_cell_maintenance(owner);
        // `aiIdle` only: the locomotor keeps its goal (a hunt given before the idle
        // state's first update still moves towards the old path's end).
        self.ai_idle(owner, CommandSourceType::FromAi);
        let kick_out = contain_slot.is_some_and(|cs| {
            self.world
                .modules
                .payload(cs)
                .and_then(|p| p.as_contain())
                .is_some_and(|c| {
                    let ctx = self.world.modules.meta(cs).context(cs);
                    c.is_kick_out_on_capture(self, ctx) != FALSE
                })
        });
        if kick_out {
            self.contain_remove_all(owner, TRUE);
        }
        // `Object::defect`: the new recruit flashes (the first of the flashes the helper cues).
        if let Some(id) = self.world.objects.id_of(owner) {
            self.client.on_drawable_flash(id, None);
        }
        self.defect_parked_and_mines(owner, new_team, detection_frames);
    }

    fn trigger_smc_helper(&mut self, owner: ObjectSlot, when: UnsignedInt) {
        let Some(hs) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.smc_helper_slot)
        else {
            return;
        };
        let _ = self.dispatch_module(hs, |m, sim, ctx| {
            if let Some(h) = m.as_helper_mut() {
                h.sleep_until(sim, ctx, when);
            }
        });
    }

    fn trigger_status_damage(
        &mut self,
        owner: ObjectSlot,
        status: ObjectStatusType,
        duration: Real,
    ) {
        let Some(hs) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.status_damage_helper_slot)
        else {
            return;
        };
        let _ = self.dispatch_module(hs, |m, sim, ctx| {
            if let Some(h) = m.as_helper_mut() {
                h.do_status_damage(sim, ctx, status, duration);
            }
        });
    }

    fn trigger_subdual_damage(&mut self, owner: ObjectSlot, amount: Real) {
        self.notify_subdual_damage(owner, amount);
    }

    fn trigger_defection(
        &mut self,
        owner: ObjectSlot,
        detection_frames: UnsignedInt,
        with_fx: Bool,
    ) {
        let Some(hs) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.defection_helper_slot)
        else {
            return;
        };
        let _ = self.dispatch_module(hs, |m, sim, ctx| {
            if let Some(h) = m.as_helper_mut() {
                h.start_defection_timer(sim, ctx, detection_frames, with_fx);
            }
        });
    }

    fn trigger_temp_weapon_bonus(
        &mut self,
        owner: ObjectSlot,
        bonus_type: WeaponBonusConditionType,
        duration: UnsignedInt,
    ) {
        let Some(hs) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.temp_weapon_bonus_helper_slot)
        else {
            return;
        };
        let _ = self.dispatch_module(hs, |m, sim, ctx| {
            if let Some(h) = m.as_helper_mut() {
                h.do_temp_weapon_bonus(sim, ctx, bonus_type, duration);
            }
        });
    }

    fn trigger_weapon_status(&mut self, owner: ObjectSlot) {
        let now = self.world.frame;
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.adjust_model_condition_for_weapon_status(now);
        }
    }

    fn trigger_repulsor(&mut self, owner: ObjectSlot, until_frame: UnsignedInt) {
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.status.set(ObjectStatusType::Repulsor.as_i32(), 1);
        }
        let Some(hs) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.repulsor_helper_slot)
        else {
            return;
        };
        let _ = self.dispatch_module(hs, |m, sim, ctx| {
            if let Some(h) = m.as_helper_mut() {
                h.sleep_until(sim, ctx, until_frame);
            }
        });
    }

    fn trigger_slow_death(&mut self, owner: ObjectSlot, dmg: &DamageInfo) {
        let _ = self.select_and_trigger_slow_death(owner, None, FALSE, 0, dmg);
    }

    fn add_player_money(&mut self, team_id: TeamId, amount: Int) -> Int {
        // The same `Money::deposit`; a negative amount converts as in C++.
        self.deposit_player_money(team_id, amount as UnsignedInt, TRUE);
        amount
    }

    fn withdraw_player_money(&mut self, team_id: TeamId, amount: UnsignedInt) -> UnsignedInt {
        let Some(player_idx) = self.controlling_player(team_id) else {
            return 0;
        };
        self.withdraw_from_player(player_idx, amount)
    }

    fn grant_player_science(&mut self, team_id: TeamId, science: ScienceType) -> Bool {
        // `Player::grantScience`.
        if !self.rules.science_store.is_science_grantable(science) {
            return FALSE;
        }
        let Some(player) = self.controlling_player(team_id) else {
            return FALSE;
        };
        let added = self
            .world
            .players
            .player_mut(player)
            .is_some_and(|p| p.push_science(science));
        if added {
            crate::player::science_purchase::science_added_to_world(self, player, science);
        }
        Bool::from(added)
    }

    fn add_cost_modifier(&mut self, team_id: TeamId, kindof: &KindOfMaskType, percent: Real) {
        if let Some(p) = self.player_of_team_mut(team_id) {
            p.add_production_cost_change(kindof.clone(), percent);
        }
    }

    fn remove_cost_modifier(&mut self, team_id: TeamId, kindof: &KindOfMaskType, percent: Real) {
        if let Some(p) = self.player_of_team_mut(team_id) {
            p.remove_production_cost_change(kindof, percent);
        }
    }

    fn remove_upgrade(&mut self, owner: ObjectSlot, upgrade_name: &str) {
        let Some((upgrade_key, upgrade_mask)) = self
            .rules
            .upgrade_center
            .find_upgrade(upgrade_name, &mut self.rules.name_keys)
            .map(|ut| (ut.upgrade_name_key(), ut.upgrade_mask().clone()))
        else {
            return;
        };
        if let Some(obj) = self.world.objects.get_mut(owner) {
            let empty_set = UpgradeMaskType::new();
            obj.upgrades_completed.clear_and_set(&upgrade_mask, &empty_set);
        } else {
            return;
        }
        let slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::UPGRADE))
                .map(|&(s, _)| s)
                .collect()
        });
        for ms in slots {
            if self.world.modules.is_executing(ms) {
                let _ = self
                    .world
                    .modules
                    .push_deferred_op(ms, DeferredSelfOp::UpgradeResetKey(upgrade_key));
            } else {
                let _ = self.dispatch_module(ms, |m, sim, ctx| {
                    if let Some(u) = m.as_upgrade_mut() {
                        let _ = u.reset_upgrade(sim, ctx, &upgrade_mask);
                    }
                });
            }
        }
    }

    fn set_armor_set_flag(&mut self, owner: ObjectSlot, flag: ArmorSetType, set: Bool) {
        let Some(bs) = self.world.objects.get(owner).and_then(|o| o.body_slot) else {
            return;
        };
        if self.world.modules.is_executing(bs) {
            if let ModuleSidecar::Body {
                health,
                max_health,
                prev_health,
                initial_health,
                damage_scalar,
                damage_state,
                front_crushed,
                back_crushed,
                indestructible,
                current_subdual_damage,
                subdued,
                last_damage_ts,
                last_damage_source,
                last_healing_ts,
                mut armor_set_bits,
            } = self.world.modules.sidecar(bs)
            {
                let bit = flag.as_i32();
                if (0..8).contains(&bit) {
                    if set != FALSE {
                        armor_set_bits |= 1u8 << bit;
                    } else {
                        armor_set_bits &= !(1u8 << bit);
                    }
                }
                self.world.modules.set_sidecar(
                    bs,
                    ModuleSidecar::Body {
                        health,
                        max_health,
                        prev_health,
                        initial_health,
                        damage_scalar,
                        damage_state,
                        front_crushed,
                        back_crushed,
                        indestructible,
                        current_subdual_damage,
                        subdued,
                        last_damage_ts,
                        last_damage_source,
                        last_healing_ts,
                        armor_set_bits,
                    },
                );
            }
            let _ = self
                .world
                .modules
                .push_deferred_op(bs, DeferredSelfOp::SetArmorSetFlag { flag, set });
            return;
        }
        let _ = self.dispatch_module(bs, |m, _, _| {
            if let Some(b) = m.as_body_mut() {
                if set != FALSE {
                    b.set_armor_set_flag(flag);
                } else {
                    b.clear_armor_set_flag(flag);
                }
            }
        });
    }

    fn set_weapon_set_flag(&mut self, owner: ObjectSlot, flag: WeaponSetType, set: Bool) {
        let has_drawable = self.world.objects.is_in_world_list(owner);
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.weapon_set_flags.set(flag.as_i32(), i32::from(set != FALSE));
            // `Object::setWeaponSetFlag` mirrors the flag onto the drawable.
            if let Some(condition) = weapon_set_model_condition(flag).filter(|_| has_drawable) {
                if set != FALSE {
                    obj.set_model_condition_state(condition);
                } else {
                    obj.clear_model_condition_state(condition);
                }
            }
        }
        self.update_weapon_set(owner);
    }

    fn set_max_health(
        &mut self,
        owner: ObjectSlot,
        new_max: Real,
        change_type: MaxHealthChangeType,
    ) {
        let Some(bs) = self.world.objects.get(owner).and_then(|o| o.body_slot) else {
            return;
        };
        if self.world.modules.is_executing(bs) {
            if let ModuleSidecar::Body {
                mut health,
                max_health: prev_max,
                prev_health: _,
                initial_health: _,
                damage_scalar,
                damage_state,
                front_crushed,
                back_crushed,
                indestructible,
                current_subdual_damage,
                subdued,
                last_damage_ts,
                last_damage_source,
                last_healing_ts,
                armor_set_bits,
            } = self.world.modules.sidecar(bs)
            {
                let prev_health = health;
                match change_type {
                    MaxHealthChangeType::PreserveRatio => {
                        let ratio = div_safe_f32(health, prev_max);
                        health = new_max * ratio;
                    }
                    MaxHealthChangeType::AddCurrentHealthToo => {
                        health += new_max - prev_max;
                    }
                    MaxHealthChangeType::SameCurrentHealth => {}
                    MaxHealthChangeType::FullyHeal => {
                        health = new_max;
                    }
                }
                if health > new_max {
                    health = new_max;
                }
                if health < 0.0 {
                    health = 0.0;
                }
                self.world.modules.set_sidecar(
                    bs,
                    ModuleSidecar::Body {
                        health,
                        max_health: new_max,
                        prev_health,
                        initial_health: new_max,
                        damage_scalar,
                        damage_state,
                        front_crushed,
                        back_crushed,
                        indestructible,
                        current_subdual_damage,
                        subdued,
                        last_damage_ts,
                        last_damage_source,
                        last_healing_ts,
                        armor_set_bits,
                    },
                );
            }
            let _ = self.world.modules.push_deferred_op(
                bs,
                DeferredSelfOp::SetMaxHealth {
                    new_max,
                    change_type: change_type.as_i32() as u8,
                },
            );
            return;
        }
        let _ = self.dispatch_module(bs, |m, sim, ctx| {
            if let Some(b) = m.as_body_mut() {
                b.set_max_health(sim, ctx, new_max, change_type);
            }
        });
    }

    fn set_experience_scalar(&mut self, owner: ObjectSlot, scalar: Real) {
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.experience_tracker.experience_scalar = scalar;
        }
    }

    fn add_experience_scalar(&mut self, owner: ObjectSlot, delta: Real) {
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.experience_tracker.experience_scalar += delta;
        }
    }

    fn set_command_set(&mut self, owner: ObjectSlot, command_set: &str) {
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.command_set_override = command_set.to_owned();
        }
    }

    fn set_locomotor_set(&mut self, owner: ObjectSlot, set_type: LocomotorSetType) {
        // `LocomotorSetUpgrade` calls `setLocomotorUpgrade(true)`.
        let upgraded = Bool::from(set_type == LocomotorSetType::NormalUpgraded);
        if self.call_ai(owner, &AiCall::SetLocomotorUpgrade(upgraded)) {
            return;
        }
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.cur_locomotor_set = set_type;
        }
    }

    fn set_vision_range(&mut self, owner: ObjectSlot, range: Real) {
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.vision_range = range;
        }
    }

    fn set_shroud_clearing_range(&mut self, owner: ObjectSlot, range: Real) {
        let Some(pos) = self.world.objects.get_mut(owner).and_then(|obj| {
            if range == obj.shroud_clearing_range {
                None
            } else {
                obj.shroud_clearing_range = range;
                Some(*obj.thing.get_position())
            }
        }) else {
            return;
        };
        if pos.x != 0.0 || pos.y != 0.0 || pos.z != 0.0 {
            self.handle_partition_cell_maintenance(owner);
        }
    }

    fn set_shroud_range(&mut self, owner: ObjectSlot, range: Real) {
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.shroud_range = range;
        }
    }

    fn set_vision_spied(&mut self, owner: ObjectSlot, setting: Bool, by_whom: Int) {
        if !(0..MAX_PLAYER_COUNT as Int).contains(&by_whom) {
            return;
        }
        let idx = by_whom as usize;
        let need_refresh = {
            let Some(obj) = self.world.objects.get_mut(owner) else {
                return;
            };
            let refresh = if setting != FALSE {
                obj.vision_spied_by[idx] = obj.vision_spied_by[idx].wrapping_add(1);
                obj.vision_spied_by[idx] == 1
            } else {
                obj.vision_spied_by[idx] = obj.vision_spied_by[idx].wrapping_sub(1);
                obj.vision_spied_by[idx] == 0
            };
            if refresh {
                let mut working_mask: PlayerMaskType = 0;
                for (i, &count) in obj.vision_spied_by.iter().enumerate() {
                    if count > 0 {
                        working_mask |= 1u16 << (i as u32);
                    }
                }
                obj.vision_spied_mask = working_mask;
            }
            refresh
        };
        if need_refresh {
            self.handle_partition_cell_maintenance(owner);
        }
    }

    fn handle_partition_cell_maintenance(&mut self, owner: ObjectSlot) {
        self.handle_shroud(owner);
    }

    fn set_enemy_units_vision_spied(
        &mut self,
        actor_team: TeamId,
        setting: Bool,
        which_units: &KindOfMaskType,
    ) {
        if actor_team == TeamId::INVALID {
            return;
        }
        let actor_player_idx = self.player_index_for_team(actor_team);
        let actor_def_team = self.player_default_team(actor_team);
        let players: Vec<Int> = self.world.player_default_teams.keys().copied().collect();
        for target_idx in players {
            if self.team_relationship_to_player(actor_def_team, target_idx)
                == Relationship::Enemies
            {
                for slot in self.player_object_slots(target_idx) {
                    if self.world.objects.get(slot).is_some_and(|o| {
                        o.thing
                            .template_override()
                            .get_final(&self.rules.thing_factory)
                            .is_some_and(|t| t.is_any_kind_of(which_units) != FALSE)
                    }) {
                        self.set_vision_spied(slot, setting, actor_player_idx);
                    }
                }
            }
        }
    }

    fn activate_spy_vision(&mut self, owner: ObjectSlot, duration: UnsignedInt) {
        let Some(sv_key) = self.rules.name_keys.lookup_key("SpyVisionUpdate") else {
            return;
        };
        let slot = self.world.objects.get(owner).and_then(|obj| {
            obj.behaviors.iter().find_map(|&(ms, mask)| {
                if !mask.contains(FacetMask::UPDATE) {
                    return None;
                }
                let name_key = self
                    .world
                    .modules
                    .payload(ms)
                    .map(|m| m.module_name_key());
                (name_key == Some(sv_key)).then_some(ms)
            })
        });
        if let Some(ms) = slot {
            let _ = self.dispatch_module(ms, |m, sim, ctx| {
                if let Some(sv) = m.as_any_mut().and_then(|a| a.downcast_mut::<SpyVisionUpdate>())
                {
                    sv.activate_spy_vision(sim, ctx, duration);
                }
            });
        }
    }

    fn disable_internet_center_spy_vision(&mut self, victim: ObjectSlot, until_frame: UnsignedInt) {
        let Some(victim_team) = self.world.objects.get(victim).map(|o| o.team_id) else {
            return;
        };
        if victim_team == TeamId::INVALID {
            return;
        }
        let victim_player_idx = self.player_index_for_team(victim_team);
        for slot in self.player_object_slots(victim_player_idx) {
            if self.object_is_kind_of(slot, KindOfType::FsInternetCenter) == FALSE {
                continue;
            }
            let beh_slots: Vec<ModuleSlot> = self
                .world
                .objects
                .get(slot)
                .map_or_else(Vec::new, |o| o.behaviors.iter().map(|&(ms, _)| ms).collect());
            for ms in beh_slots {
                if self.world.modules.is_alive(ms)
                    && self
                        .world
                        .modules
                        .payload(ms)
                        .and_then(|m| m.as_any())
                        .is_some_and(|a| a.is::<SpyVisionUpdate>())
                {
                    let _ = self.dispatch_module(ms, |m, sim, ctx| {
                        if let Some(sv) =
                            m.as_any_mut().and_then(|a| a.downcast_mut::<SpyVisionUpdate>())
                        {
                            sv.set_disabled_until_frame(sim, ctx, until_frame);
                        }
                    });
                }
            }
        }
    }

    fn set_deletion_lifetime(
        &mut self,
        owner: ObjectSlot,
        min_frames: UnsignedInt,
        max_frames: UnsignedInt,
    ) {
        let Some(del_key) = self.rules.name_keys.lookup_key("DeletionUpdate") else {
            return;
        };
        let slot = self.world.objects.get(owner).and_then(|obj| {
            obj.behaviors.iter().find_map(|&(ms, _)| {
                let name_key = self
                    .world
                    .modules
                    .payload(ms)
                    .map(|m| m.module_name_key());
                (name_key == Some(del_key)).then_some(ms)
            })
        });
        if let Some(ms) = slot {
            let _ = self.dispatch_module(ms, |m, sim, ctx| {
                if let Some(del) = m
                    .as_any_mut()
                    .and_then(|a| a.downcast_mut::<DeletionUpdate>())
                {
                    del.set_lifetime_range(sim, ctx, min_frames, max_frames);
                }
            });
        }
    }

    fn grant_stealth(&mut self, owner: ObjectSlot) {
        if let Some(id) = self.world.objects.id_of(owner) {
            self.world.stealth_granted.insert(id);
        }
        self.set_status(owner, ObjectStatusType::CanStealth);
    }

    fn set_passengers_allowed_to_fire(&mut self, owner: ObjectSlot, allowed: Bool) {
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.passengers_allowed_to_fire = allowed;
        }
        if let Some(cs) = self.world.objects.get(owner).and_then(|o| o.contain_slot) {
            if !self.world.modules.is_executing(cs) {
                let _ = self.dispatch_module(cs, |m, _, _| {
                    if let Some(c) = m.as_contain_mut() {
                        c.set_passenger_allowed_to_fire(allowed);
                    }
                });
            }
        }
    }

    fn add_radar(&mut self, team_id: TeamId, disable_proof: Bool) {
        if let Some(p) = self.player_of_team_mut(team_id) {
            p.add_radar(disable_proof != FALSE);
        }
    }

    fn remove_radar(&mut self, team_id: TeamId, disable_proof: Bool) {
        if let Some(p) = self.player_of_team_mut(team_id) {
            p.remove_radar(disable_proof != FALSE);
        }
    }

    fn special_power_module_ready(
        &mut self,
        owner: ObjectSlot,
        template_id: UnsignedInt,
    ) -> Option<(Bool, UnsignedInt)> {
        let module = self.find_special_power_module(owner, template_id)?;
        self.dispatch_module(module, |m, sim, ctx| {
            m.as_special_power_mut()
                .map(|sp| (sp.is_ready(sim, ctx), sp.get_ready_frame(sim, ctx)))
        })
        .ok()
        .flatten()
    }

    fn shared_special_power_ready_frame(
        &mut self,
        team_id: TeamId,
        template_id: UnsignedInt,
    ) -> UnsignedInt {
        let now = self.world.frame;
        self.player_of_team_mut(team_id).map_or(now, |p| {
            p.get_or_start_special_power_ready_frame(template_id, now)
        })
    }

    fn retract_power_plant(&mut self, owner: ObjectSlot) {
        self.extend_rods(owner, FALSE);
    }

    fn set_dock_open(&mut self, owner: ObjectSlot, open: Bool) {
        let Some(ds) = self.dock_slot(owner) else {
            return;
        };
        let _ = self.dispatch_module(ds, |m, _, _| {
            if let Some(d) = m.as_dock_mut() {
                d.set_dock_open(open);
            }
        });
    }

    fn set_dock_crippled(&mut self, owner: ObjectSlot, crippled: Bool) {
        let Some(ds) = self.dock_slot(owner) else {
            return;
        };
        let _ = self.dispatch_module(ds, |m, sim, ctx| {
            if let Some(d) = m.as_dock_mut() {
                d.set_dock_crippled(sim, ctx, crippled);
            }
        });
    }

    fn with_parking_place(
        &mut self,
        owner: ObjectSlot,
        f: &mut dyn FnMut(&mut dyn ParkingPlaceFacet, &mut dyn SimApi, ModuleContext),
    ) -> Bool {
        let Some(ps) = self.world.objects.get(owner).and_then(|o| o.parking_slot) else {
            return FALSE;
        };
        Bool::from(self.dispatch_parking(ps, |parking, sim, ctx| f(parking, sim, ctx)).is_some())
    }

    fn with_dock(
        &mut self,
        owner: ObjectSlot,
        f: &mut dyn FnMut(&mut dyn DockFacet, &mut dyn SimApi, ModuleContext),
    ) -> Bool {
        let Some(ds) = self.dock_slot(owner) else {
            return FALSE;
        };
        self.dispatch_module(ds, |m, sim, ctx| match m.as_dock_mut() {
            Some(dock) => {
                f(dock, sim, ctx);
                TRUE
            }
            None => FALSE,
        })
        .unwrap_or(FALSE)
    }

    fn live_supply_docks(&mut self, team_id: TeamId, warehouses: Bool) -> Vec<ObjectId> {
        let Some(index) = self.controlling_player(team_id) else {
            return Vec::new();
        };
        let world = &mut self.world;
        let Some(player) = world.players.player_mut(index) else {
            return Vec::new();
        };
        let list = if warehouses != FALSE {
            &mut player.supply_warehouses
        } else {
            &mut player.supply_centers
        };
        list.retain(|&id| world.objects.slot_by_id(id).is_some());
        list.clone()
    }

    fn with_supply_truck(
        &mut self,
        owner: ObjectSlot,
        f: &mut dyn FnMut(&mut dyn SupplyTruckAiFacet, &mut dyn SimApi, ModuleContext),
    ) -> Bool {
        let Some(ai) = self.world.objects.get(owner).and_then(|o| o.ai_slot) else {
            return FALSE;
        };
        self.dispatch_module(ai, |m, sim, ctx| {
            match m.as_ai_mut().and_then(|ai| ai.supply_truck()) {
                Some(truck) => {
                    f(truck, sim, ctx);
                    TRUE
                }
                None => FALSE,
            }
        })
        .unwrap_or(FALSE)
    }

    fn add_money_earned(&mut self, team_id: TeamId, amount: Int) {
        if let Some(score_keeper) = self.score_keeper(team_id) {
            score_keeper.add_money_earned(amount);
        }
    }

    fn receive_temporary_stealth_grant(&mut self, owner: ObjectSlot, frames: UnsignedInt) {
        self.receive_stealth_grant(owner, TRUE, frames);
    }

    fn extend_power_plant(&mut self, owner: ObjectSlot) {
        self.extend_rods(owner, TRUE);
    }

    fn extend_radar_update(&mut self, owner: ObjectSlot) {
        for ms in self.behavior_slots(owner) {
            let mut handled = false;
            let _ = self.dispatch_hook(Some("extendRadar"), ms, |m, sim, ctx| {
                if let Some(f) = m.as_radar_mut() {
                    f.extend_radar(sim, ctx);
                    handled = true;
                }
            });
            if handled {
                break;
            }
        }
    }

    fn add_power_bonus(&mut self, team_id: TeamId, owner: ObjectSlot) {
        let info = self.energy_object_info(owner);
        if let Some(p) = self.controlling_player(team_id) {
            self.change_energy(p, |e, now, told| e.add_power_bonus(info, now, told));
        }
    }

    fn remove_power_bonus(&mut self, team_id: TeamId, owner: ObjectSlot) {
        let info = self.energy_object_info(owner);
        if let Some(p) = self.controlling_player(team_id) {
            self.change_energy(p, |e, now, told| e.remove_power_bonus(info, now, told));
        }
    }

    fn adjust_player_power(&mut self, team_id: TeamId, delta: Int, adding: Bool) {
        if let Some(p) = self.controlling_player(team_id) {
            self.change_energy(p, |e, now, told| e.adjust_power(delta, adding, now, told));
        }
    }

    fn sabotage_power(&mut self, team_id: TeamId, frames: UnsignedInt) {
        let until = self.world.frame.wrapping_add(frames);
        if let Some(p) = self.controlling_player(team_id) {
            if let Some(player) = self.world.players.player_mut(p) {
                player.energy.set_power_sabotaged_till_frame(until);
            }
            // `SabotagePowerPlantCrateCollide::executeCrateBehavior`.
            self.on_power_brown_out_change(p, TRUE);
        }
    }

    fn pause_special_power(
        &mut self,
        owner: ObjectSlot,
        template_id: UnsignedInt,
        pause: Bool,
    ) {
        let Some(ms) = self.find_special_power_module(owner, template_id) else {
            return;
        };
        if self.world.modules.is_executing(ms) {
            let _ = self
                .world
                .modules
                .push_deferred_op(ms, DeferredSelfOp::SpecialPowerPause { pause });
        } else {
            let _ = self.dispatch_module(ms, |m, sim, ctx| {
                if let Some(sp) = m.as_special_power_mut() {
                    sp.pause_countdown(sim, ctx, pause);
                }
            });
        }
    }

    fn unpause_special_power(&mut self, owner: ObjectSlot, template_id: UnsignedInt) {
        let now = self.world.frame;
        let slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::SPECIAL_POWER))
                .map(|&(s, _)| s)
                .collect()
        });
        for ms in slots {
            let (match_ok, sidecar_starts_ready) = if let Some(p) = self.world.modules.payload(ms) {
                let ctx = self.world.modules.meta(ms).context(ms);
                let ok = p
                    .as_special_power()
                    .is_some_and(|sp| sp.is_module_for_power(self, ctx, template_id) != FALSE);
                (ok, FALSE)
            } else {
                match self.world.modules.sidecar(ms) {
                    ModuleSidecar::SpecialPower {
                        template_id: tid,
                        starts_ready,
                        ..
                    } if tid == template_id => (true, starts_ready),
                    _ => (false, FALSE),
                }
            };
            if match_ok {
                if self.world.modules.is_executing(ms) {
                    let _ = self
                        .world
                        .modules
                        .push_deferred_op(ms, DeferredSelfOp::SpecialPowerPause { pause: FALSE });
                    if sidecar_starts_ready != FALSE {
                        let _ = self.world.modules.push_deferred_op(
                            ms,
                            DeferredSelfOp::SpecialPowerSetReadyFrame(now),
                        );
                    }
                } else {
                    let _ = self.dispatch_module(ms, |m, sim, ctx| {
                        if let Some(sp) = m.as_special_power_mut() {
                            sp.pause_countdown(sim, ctx, FALSE);
                            if sp.starts_ready(sim, ctx) != FALSE {
                                let cur = sim.frame();
                                sp.set_ready_frame(sim, ctx, cur);
                            }
                        }
                    });
                }
            }
        }
    }

    fn reset_special_power_timer(&mut self, owner: ObjectSlot, template_id: UnsignedInt) {
        let slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::SPECIAL_POWER))
                .map(|&(s, _)| s)
                .collect()
        });
        for ms in slots {
            let match_ok = if template_id == 0 {
                true
            } else if let Some(p) = self.world.modules.payload(ms) {
                let ctx = self.world.modules.meta(ms).context(ms);
                p.as_special_power()
                    .is_some_and(|sp| sp.is_module_for_power(self, ctx, template_id) != FALSE)
            } else {
                matches!(
                    self.world.modules.sidecar(ms),
                    ModuleSidecar::SpecialPower { template_id: tid, .. } if tid == template_id
                )
            };
            if match_ok {
                if self.world.modules.is_executing(ms) {
                    let _ = self.world.modules.push_deferred_op(
                        ms,
                        DeferredSelfOp::SpecialPowerSetReadyFrame(u32::MAX),
                    );
                } else {
                    let _ = self.dispatch_module(ms, |m, sim, ctx| {
                        if let Some(sp) = m.as_special_power_mut() {
                            sp.start_power_recharge(sim, ctx);
                        }
                    });
                }
            }
        }
    }

    fn express_shared_special_power_ready_frame(
        &mut self,
        team_id: TeamId,
        template_id: UnsignedInt,
        frame: UnsignedInt,
    ) {
        if let Some(p) = self.player_of_team_mut(team_id) {
            p.express_special_power_ready_frame(template_id, frame);
        }
    }

    fn reset_shared_special_power_ready_frame(
        &mut self,
        team_id: TeamId,
        template_id: UnsignedInt,
    ) -> UnsignedInt {
        let reload = self
            .rules
            .special_power_store
            .find_special_power_template_by_id(template_id)
            .map_or(0, |t| t.reload_time());
        let now = self.world.frame;
        if let Some(p) = self.player_of_team_mut(team_id) {
            p.reset_or_start_special_power_ready_frame(template_id, now, reload);
        }
        self.shared_special_power_ready_frame(team_id, template_id)
    }

    fn notify_special_power_triggered(
        &mut self,
        team_id: TeamId,
        power_name: &str,
        obj_id: ObjectId,
    ) {
        self.world
            .special_power_triggered_events
            .push((team_id, power_name.to_owned(), obj_id));
    }

    fn notify_special_power_complete(&mut self, obj_id: ObjectId, sp_type: SpecialPowerType) {
        self.world
            .special_power_completed_events
            .push((obj_id, sp_type));
    }

    fn update_public_timer(
        &mut self,
        owner: ObjectSlot,
        template_id: UnsignedInt,
        ready_frame: UnsignedInt,
        add: Bool,
    ) {
        if let Some(obj_id) = self.world.objects.id_of(owner) {
            self.world
                .public_timer_events
                .push((obj_id, template_id, ready_frame, add));
        }
    }

    fn reveal_map_for_player(&mut self, team_id: TeamId) {
        let idx = self.player_index_for_team(team_id);
        if (0..MAX_PLAYER_COUNT as Int).contains(&idx) {
            self.world.partition.reveal_map_for_player(idx as usize);
        }
    }

    fn notify_firing_tracker_shot_fired(
        &mut self,
        owner: ObjectSlot,
        fired: &FiredWeaponInfo,
        victim: ObjectId,
    ) {
        let Some(ms) = self.world.objects.get(owner).and_then(|o| o.firing_tracker_slot) else {
            return;
        };
        let _ = self.dispatch_module(ms, |m, sim, ctx| {
            if let Some(tracker) = m.as_firing_tracker_mut() {
                tracker.shot_fired_by(sim, ctx, fired, victim);
            }
        });
    }

    fn disarm_weapon_victim(&mut self, source: ObjectSlot, victim: ObjectSlot) {
        let mut found = false;
        let land_mine = self.world.objects.get(victim).and_then(|o| o.land_mine_slot);
        if let Some(ms) = land_mine {
            let _ = self.dispatch_module(ms, |m, sim, ctx| {
                if let Some(mine) = m.as_land_mine_mut() {
                    mine.disarm(sim, ctx);
                }
            });
            found = true;
        }
        let is = |sim: &Self, kind| sim.object_is_kind_of(victim, kind) != FALSE;
        if (!found && is(self, KindOfType::Mine))
            || is(self, KindOfType::BoobyTrap)
            || is(self, KindOfType::Demotrap)
        {
            self.destroy_object(victim);
            found = true;
        }
        if let Some(team) = self.world.objects.get(source).map(|o| o.team_id) {
            if found {
                if let Some(academy) = self.academy(team) {
                    academy.record_mine_cleared();
                }
            }
        }
    }

    fn record_weapon_fire(
        &mut self,
        owner: ObjectSlot,
        weapon_name: &str,
        target: Option<ObjectSlot>,
        target_pos: &Coord3D,
        detonation: Option<UnsignedInt>,
    ) -> Bool {
        let owner_id = self.world.objects.id_of(owner).unwrap_or(ObjectId::INVALID);
        match detonation {
            Some(flags) => self.world.projectile_detonations.push((
                owner_id,
                weapon_name.to_owned(),
                *target_pos,
                flags,
            )),
            None => {
                let target_id = target.and_then(|s| self.world.objects.id_of(s));
                self.world.weapon_fires.push((
                    owner_id,
                    weapon_name.to_owned(),
                    target_id,
                    *target_pos,
                ));
            }
        }
        Bool::from(!self.world.weapon_templates_stubbed)
    }

    fn weapon_store_state(&mut self) -> &mut WeaponStoreState {
        &mut self.world.weapon_store_state
    }

    fn notify_special_power_completion(&mut self, owner: ObjectSlot) -> Bool {
        let die = self.world.objects.get(owner).and_then(|o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::DIE))
                .map(|&(s, _)| s)
                .find(|&s| {
                    self.world.modules.payload(s).is_some_and(|m| {
                        m.as_any()
                            .is_some_and(|a| a.is::<SpecialPowerCompletionDie>())
                    })
                })
        });
        let Some(die) = die else { return FALSE };
        let _ = self.dispatch_module(die, |m, sim, ctx| {
            if let Some(d) = m.as_die_mut() {
                d.notify_script_engine(sim, ctx);
            }
        });
        TRUE
    }

    fn add_to_projectile_stream(
        &mut self,
        stream: ObjectSlot,
        source_pos: &Coord3D,
        source_id: ObjectId,
        projectile_id: ObjectId,
        victim_id: ObjectId,
        victim_pos: &Coord3D,
    ) {
        let slots: Vec<ModuleSlot> = self.world.objects.get(stream).map_or_else(Vec::new, |o| {
            o.behaviors.iter().map(|&(s, _)| s).collect()
        });
        for ms in slots {
            let found = self.dispatch_module(ms, |m, sim, ctx| {
                let Some(update) = m
                    .as_any_mut()
                    .and_then(|a| a.downcast_mut::<ProjectileStreamUpdate>())
                else {
                    return false;
                };
                update.set_position(sim, ctx, source_pos);
                update.add_projectile(source_id, projectile_id, victim_id, Some(victim_pos));
                true
            });
            if found == Ok(true) {
                break;
            }
        }
    }

    fn create_crate_at(
        &mut self,
        crate_tmpl_name: &str,
        killer: Option<ObjectSlot>,
        victim: ObjectSlot,
    ) {
        let victim_id = self.world.objects.id_of(victim).unwrap_or(ObjectId::INVALID);
        let killer_id = killer.and_then(|s| self.world.objects.id_of(s));
        self.world
            .crate_spawns
            .push((crate_tmpl_name.to_owned(), victim_id, killer_id));
    }

    fn replace_object(&mut self, owner: ObjectSlot, new_tmpl_name: &str) -> Option<ObjectSlot> {
        let new_tmpl_id = self.rules.thing_factory.find_template_id(new_tmpl_name)?;
        let (team_id, mtx, pos, angle) = self.world.objects.get(owner).map(|o| {
            (
                o.team_id,
                *o.thing.get_transform_matrix(),
                *o.thing.get_position(),
                o.thing.get_orientation(),
            )
        })?;
        self.destroy_object_now(owner);
        let new_slot = self.spawn_object(new_tmpl_id, team_id, pos, angle);
        if let Some(new_obj) = self.world.objects.get_mut(new_slot) {
            let mut dummy = crate::object::thing::NoopTransformReactor;
            new_obj.thing.set_transform_matrix(&mtx, &mut dummy);
        }
        self.dispatch_on_build_complete(new_slot);
        Some(new_slot)
    }

    fn convert_to_car_bomb(&mut self, target: ObjectSlot, crate_owner: ObjectSlot) {
        let Some((new_team, owner_id)) = self
            .world
            .objects
            .get(crate_owner)
            .map(|o| (o.team_id, o.id))
        else {
            return;
        };
        let target_id = self.world.objects.id_of(target).unwrap_or(ObjectId::INVALID);
        self.set_weapon_set_flag(target, WeaponSetType::Carbomb, TRUE);
        self.set_status(target, ObjectStatusType::IsCarbomb);
        self.defect_object(target, new_team, 0, FALSE);
        self.world
            .car_bombed_objects
            .push((target_id, owner_id));
    }

    fn hijack_vehicle(&mut self, target: ObjectSlot, hijacker: ObjectSlot) {
        let Some((new_team, hijacker_id)) = self
            .world
            .objects
            .get(hijacker)
            .map(|o| (o.team_id, o.id))
        else {
            return;
        };
        let target_id = self.world.objects.id_of(target).unwrap_or(ObjectId::INVALID);
        self.set_weapon_set_flag(target, WeaponSetType::VehicleHijack, TRUE);
        // `other->setTeam(obj->getControllingPlayer()->getDefaultTeam())`, not
        // `Object::defect`: the capture idles the vehicle once, and the explicit
        // `aiMoveToPosition` / `aiIdle` that follow in `executeCrateBehavior` are the
        // caller's (`ConvertToHijackedVehicleCrateCollide.cpp:167-168`).
        let new_team = self.player_default_team(new_team);
        self.set_object_team(target, new_team);
        self.set_status(target, ObjectStatusType::Hijacked);
        self.world.hijacked_objects.push((target_id, hijacker_id));
    }

    fn apply_cash_bounty_percent(&mut self, team_id: TeamId, percent: Real) {
        if let Some(p) = self.player_of_team_mut(team_id) {
            p.cash_bounty_percent = percent;
        }
    }

    fn trigger_dam_break(&mut self, owner: ObjectSlot) {
        if let Some(id) = self.world.objects.id_of(owner) {
            self.world.dam_break_events.push(id);
        }
    }

    fn notify_rebuild_hole_exposed(
        &mut self,
        dead_obj: ObjectSlot,
        hole_obj: ObjectSlot,
        hole_max_health: Real,
    ) {
        let dead_id = self.world.objects.id_of(dead_obj).unwrap_or(ObjectId::INVALID);
        let hole_id = self.world.objects.id_of(hole_obj).unwrap_or(ObjectId::INVALID);
        self.world
            .rebuild_hole_events
            .push((dead_id, hole_id, hole_max_health));
        if let Some(dead_tmpl) = self
            .world
            .objects
            .get(dead_obj)
            .and_then(|o| o.thing.template_override().get_non_overloaded_key())
        {
            self.start_rebuild_hole(hole_obj, dead_tmpl, dead_id);
        }
    }

    fn trigger_special_ability(
        &mut self,
        owner: ObjectSlot,
        target: Option<ObjectSlot>,
        loc: Option<&Coord3D>,
    ) {
        let owner_id = self.world.objects.id_of(owner).unwrap_or(ObjectId::INVALID);
        let target_id = target.and_then(|s| self.world.objects.id_of(s));
        self.world
            .special_ability_events
            .push((owner_id, target_id, loc.copied()));
    }

    fn trigger_cleanup_area(&mut self, owner: ObjectSlot, loc: &Coord3D, range: Real) {
        let Some(id) = self.world.objects.id_of(owner) else {
            return;
        };
        self.world.cleanup_area_events.push((id, *loc));
        let modules: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors.iter().map(|&(m, _)| m).collect()
        });
        for ms in modules {
            let done = self.dispatch_module(ms, |m, sim, _| {
                let hazard = m.as_any_mut().and_then(|a| {
                    a.downcast_mut::<crate::modules::update::cleanup_hazard_update::CleanupHazardUpdate>()
                });
                hazard
                    .map(|h| h.set_cleanup_area_parameters(sim, owner, loc, range))
                    .is_some()
            });
            if done == Ok(true) {
                break;
            }
        }
    }

    fn trigger_baikonur_launch(&mut self, owner: ObjectSlot) {
        if let Some(id) = self.world.objects.id_of(owner) {
            self.world.baikonur_launch_events.push(id);
        }
    }

    fn update_sub_objects(&mut self, owner: ObjectSlot, shown: &[String], hidden: &[String]) {
        if let Some(obj) = self.world.objects.get_mut(owner) {
            for s in shown {
                obj.sub_objects_hidden.remove(s);
                obj.sub_objects_shown.insert(s.clone());
            }
            for h in hidden {
                obj.sub_objects_shown.remove(h);
                obj.sub_objects_hidden.insert(h.clone());
            }
        }
    }

    fn dispatch_on_collide(
        &mut self,
        owner: ObjectSlot,
        other: Option<ObjectSlot>,
        loc: Option<&Coord3D>,
        normal: Option<&Coord3D>,
    ) {
        let slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::COLLIDE))
                .map(|&(s, _)| s)
                .collect()
        });
        for ms in slots {
            // Tested before each module, in case a collide module sets it.
            if self.world.objects.get(owner).is_some_and(|o| {
                o.status.test(ObjectStatusType::NoCollisions.as_i32()) != FALSE
            }) {
                break;
            }
            // `PhysicsBehavior` keeps its members on the object, so it also answers
            // from inside its own update (the landing collision). A
            // `RailroadBehavior` has those members too but overrides `onCollide`
            // (and ignores the landing collision, which has no other object).
            if physics_update::physics(self, owner).is_some_and(|p| p.mod_slot == ms)
                && self.world.objects.get(owner).is_some_and(|o| o.railroad.is_none())
            {
                physics_update::on_collide(self, owner, other, loc, normal);
                continue;
            }
            let _ = self.dispatch_module(ms, |m, sim, ctx| {
                if let Some(c) = m.as_collide_mut() {
                    c.on_collide(sim, ctx, other, loc, normal);
                }
            });
        }
    }

    fn capture_object(&mut self, owner: ObjectSlot, new_team: TeamId) {
        // `Object::setTeam` names the new team as the original one.
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.original_team_name = None;
        }
        // The object leaves its old team's list, then
        // `Player::becomingTeamMember(obj, false)` while that team still controls it:
        // a brown-out change from the lost power no longer reaches the object.
        if let Some(old) = self.world.objects.get(owner).map(|o| o.team_id) {
            if old != new_team {
                self.world.team_member_remove(old, owner);
                self.adjust_team_power(owner, old, FALSE);
            }
        }
        let Some((old_team, beh_slots)) = self.world.objects.get_mut(owner).and_then(|obj| {
            if obj.team_id == new_team {
                return None;
            }
            let old = obj.team_id;
            obj.team_id = new_team;
            let slots: Vec<ModuleSlot> = obj.behaviors.iter().map(|&(ms, _)| ms).collect();
            Some((old, slots))
        }) else {
            return;
        };
        // `Player::becomingTeamMember(obj, false)`.
        if old_team != TeamId::INVALID {
            battle_plan_update::battle_plan_team_member(self, old_team, owner, FALSE);
        }
        // `TeamId::INVALID` is a null `Team*`: `setTeam` runs `onCapture` only between two
        // teams.
        if new_team == TeamId::INVALID {
            return;
        }
        self.world.team_member_prepend(new_team, owner);
        // `setOrRestoreTeam` takes the object off the radar and puts it back.
        self.radar_readd(owner);
        // `Player::becomingTeamMember(obj, true)`, before `onCapture`.
        self.adjust_team_power(owner, new_team, TRUE);
        self.award_capture_bonus(owner);
        battle_plan_update::battle_plan_team_member(self, new_team, owner, TRUE);
        // `setOrRestoreTeam`, before `onCapture`.
        self.adopt_team_orders(owner);
        if old_team == TeamId::INVALID {
            return;
        }
        self.idle_on_capture(owner, old_team, new_team);
        self.record_object_captured(owner, new_team);
        for ms in beh_slots {
            if self.world.modules.is_alive(ms) {
                let _ = self.dispatch_hook(Some("onCapture"), ms, |m, sim, ctx| {
                    m.on_capture(sim, ctx, old_team, new_team);
                });
            }
        }
        self.handle_partition_cell_maintenance(owner);
        self.clear_unsellable(owner);
        let old_player = self.player_index_for_team(old_team);
        let new_player = self.player_index_for_team(new_team);
        self.sell_captured_building(owner, old_player, new_player);
    }

    fn set_crushed(&mut self, owner: ObjectSlot, front: Option<Bool>, back: Option<Bool>) {
        let Some(bs) = self.world.objects.get(owner).and_then(|o| o.body_slot) else {
            return;
        };
        if self.world.modules.is_executing(bs) {
            if let ModuleSidecar::Body {
                health,
                max_health,
                prev_health,
                initial_health,
                damage_scalar,
                damage_state,
                mut front_crushed,
                mut back_crushed,
                indestructible,
                current_subdual_damage,
                subdued,
                last_damage_ts,
                last_damage_source,
                last_healing_ts,
                armor_set_bits,
            } = self.world.modules.sidecar(bs)
            {
                if let Some(f) = front {
                    front_crushed = f;
                }
                if let Some(bk) = back {
                    back_crushed = bk;
                }
                self.world.modules.set_sidecar(
                    bs,
                    ModuleSidecar::Body {
                        health,
                        max_health,
                        prev_health,
                        initial_health,
                        damage_scalar,
                        damage_state,
                        front_crushed,
                        back_crushed,
                        indestructible,
                        current_subdual_damage,
                        subdued,
                        last_damage_ts,
                        last_damage_source,
                        last_healing_ts,
                        armor_set_bits,
                    },
                );
            }
            let _ = self
                .world
                .modules
                .push_deferred_op(bs, DeferredSelfOp::SetCrushed { front, back });
            return;
        }
        let _ = self.dispatch_module(bs, |m, _, _| {
            if let Some(b) = m.as_body_mut() {
                if let Some(f) = front {
                    b.set_front_crushed(f);
                }
                if let Some(bk) = back {
                    b.set_back_crushed(bk);
                }
            }
        });
    }

    fn set_special_power_creator(&mut self, owner: ObjectSlot, creator_id: ObjectId) {
        let slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::DIE))
                .map(|&(s, _)| s)
                .collect()
        });
        for ms in slots {
            let _ = self.dispatch_module(ms, |m, _, _| {
                if let Some(d) = m.as_die_mut() {
                    d.set_creator(creator_id);
                }
            });
        }
    }

    fn set_geometry_info(&mut self, owner: ObjectSlot, geom: &GeometryInfo) {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        obj.geometry = geom.clone();
        let id = obj.id;
        // The number of cells an object may occupy is fixed per registration.
        if self.world.partition.is_registered(id) {
            self.world.partition.unregister(id);
            self.world.partition.register(id);
        }
    }

    fn set_demoralized(&mut self, owner: ObjectSlot, frames: UnsignedInt) {
        if let Some(id) = self.world.objects.id_of(owner) {
            self.world.demoralized_events.push((id, frames));
        }
    }

    fn reset_supply_dropzone_timer(&mut self, owner: ObjectSlot) {
        if let Some(id) = self.world.objects.id_of(owner) {
            self.world.supply_dropzone_resets.push(id);
        }
        // `findUpdateModule("OCLUpdate")->resetTimer()`.
        if let Some(ms) = self.module_by_name(owner, "OCLUpdate") {
            let _ = self.dispatch_module(ms, |m, sim, _| {
                if let Some(ocl) = m.as_any_mut().and_then(|a| a.downcast_mut::<OclUpdate>()) {
                    ocl.reset_timer(sim);
                }
            });
        }
    }

    fn eject_pilot_dying(&mut self, owner: ObjectSlot) {
        let slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::EJECT_PILOT_DIE))
                .map(|&(s, _)| s)
                .collect()
        });
        for ms in slots {
            let _ = self.dispatch_module(ms, |m, sim, ctx| {
                if let Some(d) = m.as_die_mut() {
                    d.eject_pilot_dying(sim, ctx);
                }
            });
        }
    }

    fn update_upgrade_modules(&mut self, owner: ObjectSlot) {
        let Some((team_id, obj_mask, under_const, destroyed)) = self.world.objects.get(owner).map(|o| {
            (
                o.team_id,
                o.upgrades_completed.clone(),
                o.status.test(ObjectStatusType::UnderConstruction.as_i32()) != FALSE,
                o.is_destroyed(),
            )
        }) else {
            return;
        };
        if under_const || destroyed {
            return;
        }
        let Some(player_idx) = self.controlling_player(team_id) else {
            return;
        };
        let empty_mask = UpgradeMaskType::new();
        let mut mask_to_check = self
            .world
            .players
            .player(player_idx)
            .map(|p| p.upgrades_completed.clone())
            .unwrap_or_default();
        mask_to_check.clear_and_set(&empty_mask, &obj_mask);
        self.dispatch_attempt_upgrade(owner, &mask_to_check);
    }

    fn dispatch_attempt_upgrade(&mut self, owner: ObjectSlot, mask: &UpgradeMaskType) {
        let slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::UPGRADE))
                .map(|&(s, _)| s)
                .collect()
        });
        for ms in slots {
            let _ = self.dispatch_module(ms, |m, sim, ctx| {
                if let Some(u) = m.as_upgrade_mut() {
                    if u.is_already_upgraded() == FALSE {
                        let _ = u.attempt_upgrade(sim, ctx, mask);
                    }
                }
            });
        }
    }

    fn dispatch_reset_upgrade(&mut self, owner: ObjectSlot, mask: &UpgradeMaskType) {
        let slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::UPGRADE))
                .map(|&(s, _)| s)
                .collect()
        });
        for ms in slots {
            let _ = self.dispatch_module(ms, |m, sim, ctx| {
                if let Some(u) = m.as_upgrade_mut() {
                    let _ = u.reset_upgrade(sim, ctx, mask);
                }
            });
        }
    }

    fn contain_add(&mut self, container: ObjectSlot, passenger: ObjectSlot) {
        let Some(cs) = self.world.objects.get(container).and_then(|o| o.contain_slot) else {
            return;
        };
        if self.world.modules.is_executing(cs) {
            let _ = self
                .world
                .modules
                .push_deferred_op(cs, DeferredSelfOp::ContainAdd(passenger));
            return;
        }
        let _ = self.dispatch_module(cs, |m, sim, ctx| {
            if let Some(c) = m.as_contain_mut() {
                c.add_to_contain(sim, ctx, passenger);
            }
        });
    }

    fn contain_remove(
        &mut self,
        container: ObjectSlot,
        passenger: ObjectSlot,
        expose_stealthed: Bool,
    ) {
        let Some(cs) = self.world.objects.get(container).and_then(|o| o.contain_slot) else {
            return;
        };
        if self.world.modules.is_executing(cs) {
            let _ = self.world.modules.push_deferred_op(
                cs,
                DeferredSelfOp::ContainRemove {
                    obj: passenger,
                    expose_stealthed,
                },
            );
            return;
        }
        let _ = self.dispatch_module(cs, |m, sim, ctx| {
            if let Some(c) = m.as_contain_mut() {
                c.remove_from_contain(sim, ctx, passenger, expose_stealthed);
            }
        });
    }

    fn contain_remove_all(&mut self, container: ObjectSlot, expose_stealthed: Bool) {
        let Some(cs) = self.world.objects.get(container).and_then(|o| o.contain_slot) else {
            return;
        };
        if self.world.modules.is_executing(cs) {
            let _ = self
                .world
                .modules
                .push_deferred_op(cs, DeferredSelfOp::ContainRemoveAll { expose_stealthed });
            return;
        }
        let _ = self.dispatch_module(cs, |m, sim, ctx| {
            if let Some(c) = m.as_contain_mut() {
                c.remove_all_contained(sim, ctx, expose_stealthed);
            }
        });
    }

    fn contain_kill_all(&mut self, container: ObjectSlot) {
        let Some(cs) = self.world.objects.get(container).and_then(|o| o.contain_slot) else {
            return;
        };
        if !self.world.modules.is_executing(cs) {
            let _ = self.dispatch_module(cs, |m, sim, ctx| {
                if let Some(c) = m.as_contain_mut() {
                    c.kill_all_contained(sim, ctx);
                }
            });
        }
    }

    fn contain_harm_and_force_exit_all(&mut self, container: ObjectSlot, dmg: &DamageInfo) {
        let Some(cs) = self.world.objects.get(container).and_then(|o| o.contain_slot) else {
            return;
        };
        if !self.world.modules.is_executing(cs) {
            let _ = self.dispatch_module(cs, |m, sim, ctx| {
                if let Some(c) = m.as_contain_mut() {
                    c.harm_and_force_exit_all_contained(sim, ctx, dmg);
                }
            });
        }
    }

    fn set_body_damage_state(&mut self, owner: ObjectSlot, new_state: BodyDamageType) {
        let Some(bs) = self.world.objects.get(owner).and_then(|o| o.body_slot) else {
            return;
        };
        if !self.world.modules.is_executing(bs) {
            let _ = self.dispatch_module(bs, |m, sim, ctx| {
                if let Some(b) = m.as_body_mut() {
                    b.set_damage_state(sim, ctx, new_state);
                }
            });
        }
    }

    fn set_contained_by(&mut self, passenger: ObjectSlot, container: Option<ObjectSlot>) {
        let frame = self.world.frame;
        if let Some(obj) = self.world.objects.get_mut(passenger) {
            obj.contained_by = container;
            obj.contained_by_frame = if container.is_some() { frame } else { 0 };
        }
    }

    fn contain_set_override_destination(&mut self, owner: ObjectSlot, pos: &Coord3D) -> Bool {
        let Some(cs) = self.world.objects.get(owner).and_then(|o| o.contain_slot) else {
            return FALSE;
        };
        let _ = self.dispatch_module(cs, |m, _, _| {
            if let Some(contain) = m.as_contain_mut() {
                contain.set_override_destination(pos);
            }
        });
        TRUE
    }

    fn set_delivered_payload_targets(&mut self, item: ObjectSlot, pos: &Coord3D) {
        use crate::modules::update::smart_bomb_target_homing_update::SmartBombTargetHomingUpdate;
        let Some(modules) = self
            .world
            .objects
            .get(item)
            .map(|o| o.behaviors.iter().map(|&(ms, _)| ms).collect::<Vec<_>>())
        else {
            return;
        };
        for ms in modules {
            let _ = self.dispatch_module(ms, |m, _, _| {
                if let Some(mines) = m.as_generate_minefield_mut() {
                    mines.set_minefield_target(Some(pos));
                } else if let Some(bomb) = m
                    .as_any_mut()
                    .and_then(|a| a.downcast_mut::<SmartBombTargetHomingUpdate>())
                {
                    bomb.set_target_position(pos);
                }
            });
        }
    }

    fn set_in_partition(&mut self, owner: ObjectSlot, present: Bool) {
        let Some(id) = self.world.objects.id_of(owner) else {
            return;
        };
        if present != FALSE {
            self.world.partition.register(id);
        } else {
            self.world.partition.unregister(id);
        }
    }

    fn set_object_position(&mut self, owner: ObjectSlot, pos: &Coord3D) {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        let old_pos = *obj.thing.get_position();
        let old_angle = obj.thing.get_orientation();
        let mut dummy = crate::object::thing::NoopTransformReactor;
        obj.thing
            .set_position(&self.rules.thing_factory, pos, self.terrain.as_ref(), &mut dummy);
        self.react_to_transform_change(owner, &old_pos, old_angle);
    }

    fn set_object_orientation(&mut self, owner: ObjectSlot, angle: Real) {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        let old_pos = *obj.thing.get_position();
        let old_angle = obj.thing.get_orientation();
        let mut dummy = crate::object::thing::NoopTransformReactor;
        obj.thing
            .set_orientation(&self.rules.thing_factory, angle, self.terrain.as_ref(), &mut dummy);
        self.react_to_transform_change(owner, &old_pos, old_angle);
    }

    fn set_object_layer(&mut self, owner: ObjectSlot, layer: PathfindLayerEnum) {
        if self.world.objects.get(owner).map_or(true, |o| o.layer == layer) {
            return;
        }
        self.remove_pathfind_position(owner);
        if let Some(obj) = self.world.objects.get_mut(owner) {
            // In the reference an AI unit's height was already read, from the old
            // layer, when it was positioned (`Pathfinder::updatePos`). The
            // cached value outlives the layer change.
            if obj.ai_slot.is_some() {
                obj.thing.get_height_above_terrain(self.terrain.as_ref());
            }
            obj.layer = layer;
            obj.thing.set_height_layer(layer);
        }
        if self.world.objects.get(owner).is_some_and(|o| o.ai_slot.is_some()) {
            self.update_pathfind_position(owner);
        }
    }

    fn set_object_transform_matrix(&mut self, owner: ObjectSlot, mtx: &Matrix3D) {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        let old_pos = *obj.thing.get_position();
        let old_angle = obj.thing.get_orientation();
        let mut dummy = crate::object::thing::NoopTransformReactor;
        obj.thing.set_transform_matrix(mtx, &mut dummy);
        let pos = *obj.thing.get_position();
        // `Object::reactToTransformChange` deletes an object at a NaN position.
        if pos.x.is_nan() || pos.y.is_nan() || pos.z.is_nan() {
            self.destroy_object_now(owner);
        }
        self.react_to_transform_change(owner, &old_pos, old_angle);
    }

    fn ai_process_collision(&mut self, owner: ObjectSlot, other: ObjectSlot) -> Bool {
        let Some(ms) = self.world.objects.get(owner).and_then(|o| o.ai_slot) else {
            return FALSE;
        };
        if let Some(entry) = self
            .world
            .modules
            .payload(ms)
            .and_then(|m| m.ai_collision_entry())
        {
            let ctx = self.world.modules.meta(ms).context(ms);
            return entry(self, ctx, other);
        }
        self.dispatch_module(ms, |m, sim, ctx| {
            m.as_ai_mut()
                .map_or(FALSE, |ai| ai.process_collision(sim, ctx, other))
        })
        .unwrap_or(FALSE)
    }

    fn projectile_handle_collision(
        &mut self,
        owner: ObjectSlot,
        other: Option<ObjectSlot>,
    ) -> Bool {
        let Some(ms) = self.world.objects.get(owner).and_then(|o| o.projectile_slot) else {
            return FALSE;
        };
        if let Some(handled) = self.call_ai_projectile(ms, &ProjectileCall::Collide(other)) {
            return handled;
        }
        self.dispatch_module(ms, |m, sim, ctx| {
            m.as_projectile_mut()
                .map_or(FALSE, |p| p.projectile_handle_collision(sim, ctx, other))
        })
        .unwrap_or(FALSE)
    }

    fn tunnel_tracker_mut(&mut self, player_index: Int) -> &mut TunnelTrackerState {
        self.world.tunnel_trackers.entry(player_index).or_default()
    }

    fn cave_register(&mut self, cave_index: Int) {
        self.world.cave_system.register_new_cave(cave_index);
    }

    fn cave_unregister(&mut self, cave_index: Int) {
        self.world.cave_system.unregister_cave(cave_index);
    }

    fn cave_set_original_team(&mut self, cave: ObjectSlot, team: TeamId) -> Bool {
        let slots: Vec<ModuleSlot> = self.world.objects.get(cave).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::CAVE_INTERFACE))
                .map(|&(s, _)| s)
                .collect()
        });
        let Some(&ms) = slots.first() else {
            return FALSE;
        };
        let mut found = FALSE;
        let _ = self.dispatch_module(ms, |m, _, _| {
            if let Some(c) = m.as_cave_mut() {
                c.set_original_team(team);
                found = TRUE;
            }
        });
        found
    }

    fn cave_tracker_mut(&mut self, cave_index: Int) -> Option<&mut TunnelTrackerState> {
        self.world
            .cave_system
            .get_tunnel_tracker_for_cave_index_mut(cave_index)
    }

    fn launch_projectile(
        &mut self,
        proj: ObjectSlot,
        victim: Option<ObjectSlot>,
        victim_pos: &Coord3D,
        launcher: ObjectSlot,
        wslot: WeaponSlotType,
        weapon_name: &str,
        barrel: Int,
        exhaust_name: &str,
    ) {
        let proj_id = self.world.objects.id_of(proj).unwrap_or(ObjectId::INVALID);
        let victim_id = victim.and_then(|v| self.world.objects.id_of(v));
        self.world
            .projectile_launches
            .push((proj_id, victim_id, *victim_pos));

        if let Some(ps) = self.world.objects.get(proj).and_then(|o| o.projectile_slot) {
            let det_name = if weapon_name.is_empty() {
                None
            } else {
                Some(weapon_name)
            };
            let call = ProjectileCall::Launch {
                victim,
                victim_pos: *victim_pos,
                launcher: Some(launcher),
                wslot,
                barrel,
                weapon: det_name,
                exhaust: exhaust_name,
            };
            if self.call_ai_projectile(ps, &call).is_some() {
                return;
            }
            let _ = self.dispatch_module(ps, |m, sim, ctx| {
                if let Some(p) = m.as_projectile_mut() {
                    p.projectile_launch_at_object_or_position(
                        sim,
                        ctx,
                        victim,
                        victim_pos,
                        Some(launcher),
                        wslot,
                        barrel,
                        det_name,
                        Some(exhaust_name),
                    );
                }
            });
        }
    }

    fn fire_projectile(
        &mut self,
        proj: ObjectSlot,
        victim: Option<ObjectSlot>,
        victim_pos: &Coord3D,
        weapon_name: &str,
        exhaust_name: &str,
    ) -> Bool {
        let Some(ps) = self.world.objects.get(proj).and_then(|o| o.projectile_slot) else {
            return FALSE;
        };
        let det_name = if weapon_name.is_empty() {
            None
        } else {
            Some(weapon_name)
        };
        let call = ProjectileCall::Fire {
            victim,
            victim_pos: *victim_pos,
            weapon: det_name,
            exhaust: exhaust_name,
        };
        if self.call_ai_projectile(ps, &call).is_some() {
            return TRUE;
        }
        let _ = self.dispatch_module(ps, |m, sim, ctx| {
            if let Some(p) = m.as_projectile_mut() {
                p.projectile_fire_at_object_or_position(
                    sim,
                    ctx,
                    victim,
                    victim_pos,
                    det_name,
                    Some(exhaust_name),
                );
            }
        });
        TRUE
    }

    fn report_missile_to_countermeasures(&mut self, target: ObjectSlot, missile: ObjectSlot) {
        let target_id = self.world.objects.id_of(target).unwrap_or(ObjectId::INVALID);
        let missile_id = self
            .world
            .objects
            .id_of(missile)
            .unwrap_or(ObjectId::INVALID);
        self.world
            .countermeasure_reports
            .push((target_id, missile_id));
        if let Some(cm_slot) = self
            .world
            .objects
            .get(target)
            .and_then(|o| o.countermeasures_slot)
        {
            if !self.world.modules.is_executing(cm_slot) {
                let _ = self.dispatch_module(cm_slot, |m, sim, ctx| {
                    if let Some(cm) = m.as_countermeasures_mut() {
                        cm.report_missile_for_countermeasures(sim, ctx, missile);
                    }
                });
            }
        }
    }

    fn divert_projectile_to_target(&mut self, missile: ObjectSlot, frames: UnsignedInt) {
        if let Some(ps) = self
            .world
            .objects
            .get(missile)
            .and_then(|o| o.projectile_slot)
        {
            if self
                .call_ai_projectile(ps, &ProjectileCall::Divert(frames))
                .is_some()
            {
                return;
            }
            let _ = self.dispatch_module(ps, |m, _, _| {
                if let Some(p) = m.as_projectile_mut() {
                    p.set_frames_till_countermeasure_diversion_occurs(frames);
                }
            });
        }
    }

    fn reload_countermeasures(&mut self, owner: ObjectSlot) {
        let slot = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.countermeasures_slot);
        if let Some(ms) = slot {
            if !self.world.modules.is_executing(ms) {
                let _ = self.dispatch_module(ms, |m, sim, ctx| {
                    if let Some(cm) = m.as_countermeasures_mut() {
                        cm.reload_countermeasures(sim, ctx);
                    }
                });
            }
        }
    }

    fn calculate_countermeasure_to_divert_to(&mut self, victim: ObjectSlot) -> ObjectId {
        let Some(ms) = self
            .world
            .objects
            .get(victim)
            .and_then(|o| o.countermeasures_slot)
        else {
            return ObjectId::INVALID;
        };
        if self.world.modules.is_executing(ms) {
            return ObjectId::INVALID;
        }
        self.dispatch_module(ms, |m, sim, ctx| {
            m.as_countermeasures_mut().map_or(ObjectId::INVALID, |cm| {
                cm.calculate_countermeasure_to_divert_to(sim, ctx, victim)
            })
        })
        .unwrap_or(ObjectId::INVALID)
    }

    fn projectile_now_jammed(&mut self, projectile: ObjectSlot) {
        let Some(ms) = self
            .world
            .objects
            .get(projectile)
            .and_then(|o| o.projectile_slot)
        else {
            return;
        };
        if self.call_ai_projectile(ms, &ProjectileCall::Jam).is_some() {
            return;
        }
        let _ = self.dispatch_module(ms, |m, _, _| {
            if let Some(p) = m.as_projectile_mut() {
                p.projectile_now_jammed();
            }
        });
    }

    fn set_bridge_passable(&mut self, bridge_id: ObjectId, passable: Bool) {
        self.world.bridge_passable.insert(bridge_id, passable);
    }

    fn notify_bridge_tower_damage(&mut self, bridge_slot: ObjectSlot, dmg: &mut DamageInfo) {
        let Some(bs) = self.world.objects.get(bridge_slot).and_then(|o| o.body_slot) else {
            return;
        };
        if self.world.modules.is_executing(bs) {
            return;
        }
        self.attempt_damage_on(bridge_slot, dmg);
    }

    fn update_bridge_damage_states(&mut self) {
        self.update_all_bridge_damage_states();
    }

    fn change_bridge_state(&mut self, layer: PathfindLayerEnum, repaired: Bool) {
        self.change_bridge_layer(layer, repaired != FALSE);
    }

    fn delete_bridge(&mut self, bridge_object: ObjectId) {
        self.delete_bridge_of(bridge_object);
    }

    fn set_body_indestructible(&mut self, owner: ObjectSlot, indestructible: Bool) {
        if let Some(body) = self.world.objects.get(owner).and_then(|o| o.body_slot) {
            let _ = self.dispatch_module(body, |m, sim, ctx| {
                if let Some(b) = m.as_body_mut() {
                    b.set_indestructible(sim, ctx, indestructible);
                }
            });
        }
    }

    fn with_bridge_scaffold(
        &mut self,
        owner: ObjectSlot,
        f: &mut dyn FnMut(&mut dyn BridgeScaffoldFacet),
    ) {
        self.with_scaffold_facet(owner, f);
    }

    fn restore_bridge_record(&mut self, pos: &Coord3D, id: ObjectId, towers: [ObjectId; 4]) {
        self.restore_bridge_links(pos, id, towers);
    }

    fn reserve_parking_space(
        &mut self,
        airfield: ObjectSlot,
        aircraft_id: ObjectId,
        offset: Real,
    ) -> Option<ParkingPlaceInfo> {
        let ps = self.world.objects.get(airfield).and_then(|o| o.parking_slot)?;
        let airfield_id = self
            .world
            .objects
            .id_of(airfield)
            .unwrap_or(ObjectId::INVALID);
        let mut info = ParkingPlaceInfo::default();
        let reserved = self
            .dispatch_parking(ps, |pp, sim, ctx| {
                pp.reserve_space(sim, ctx, aircraft_id, offset, Some(&mut info))
            })
            .unwrap_or(FALSE);
        if reserved != FALSE {
            self.world
                .parking_reservations
                .insert(aircraft_id, airfield_id);
            Some(info)
        } else {
            None
        }
    }

    fn release_parking_space(&mut self, airfield: ObjectSlot, aircraft_id: ObjectId) {
        self.world.parking_reservations.remove(&aircraft_id);
        let Some(ps) = self.world.objects.get(airfield).and_then(|o| o.parking_slot) else {
            return;
        };
        if self.world.modules.is_executing(ps) {
            let _ = self
                .world
                .modules
                .push_deferred_op(ps, DeferredSelfOp::ParkingRelease(aircraft_id));
            return;
        }
        let _ = self.dispatch_parking(ps, |pp, sim, ctx| pp.release_space(sim, ctx, aircraft_id));
    }

    fn notify_spawn_slave_died(
        &mut self,
        master: ObjectSlot,
        slave_id: ObjectId,
        dmg: &DamageInfo,
    ) {
        let Some(ss) = self.world.objects.get(master).and_then(|o| o.spawn_slot) else {
            return;
        };
        if self.world.modules.is_executing(ss) {
            let _ = self
                .world
                .modules
                .push_deferred_op(
                    ss,
                    DeferredSelfOp::SpawnNotifySlaveDied {
                        slave_id,
                        source_id: dmg.input.source_id,
                    },
                );
            return;
        }
        let _ = self.dispatch_module(ss, |m, sim, ctx| {
            if let Some(sb) = m.as_spawn_behavior_mut() {
                sb.on_spawn_death(sim, ctx, slave_id, Some(dmg));
            }
        });
    }

    fn start_rebuild_hole(
        &mut self,
        hole: ObjectSlot,
        rebuild_tmpl: ThingTemplateId,
        spawner_id: ObjectId,
    ) {
        let Some(rs) = self
            .world
            .objects
            .get(hole)
            .and_then(|o| o.rebuild_hole_slot)
        else {
            return;
        };
        if !self.world.modules.is_executing(rs) {
            let _ = self.dispatch_module(rs, |m, sim, ctx| {
                if let Some(rh) = m.as_rebuild_hole_mut() {
                    rh.start_rebuild_process(sim, ctx, rebuild_tmpl, spawner_id);
                }
            });
        }
    }

    fn record_mine_detonation(&mut self, mine_id: ObjectId, trigger_id: ObjectId) {
        self.world.mine_detonations.push((mine_id, trigger_id));
    }

    fn order_passenger(&mut self, passenger_id: ObjectId, order: &str) {
        self.world
            .passenger_orders
            .push((passenger_id, order.to_owned()));
    }

    fn ai_mark_as_dead(&mut self, owner: ObjectSlot) {
        if self.call_ai(owner, &AiCall::MarkAsDead) {
            if let Some(obj) = self.world.objects.get_mut(owner) {
                obj.ai_dead = TRUE;
            }
            return;
        }
        let ai_slot = match self.world.objects.get_mut(owner) {
            Some(obj) if obj.ai_slot.is_some() => {
                obj.ai_dead = TRUE;
                obj.ai_slot
            }
            _ => return,
        };
        if let Some(ms) = ai_slot {
            if !self.world.modules.is_executing(ms) {
                let _ = self.dispatch_module(ms, |m, _, _| {
                    if let Some(ai) = m.as_ai_mut() {
                        ai.mark_as_dead();
                    }
                });
            }
        }
    }

    fn deselect_object(
        &mut self,
        owner: ObjectSlot,
        player_mask: UnsignedShort,
        affect_drag_selection: Bool,
    ) {
        if let Some(id) = self.world.objects.id_of(owner) {
            self.world
                .deselected_objects
                .push((id, player_mask, affect_drag_selection));
            crate::gamelogic::command_target::deselect_object(self, id, player_mask);
        }
    }

    fn trigger_slow_death_with_caller(
        &mut self,
        owner: ObjectSlot,
        caller_slot: ModuleSlot,
        caller_applicable: Bool,
        caller_prob: Int,
        dmg: &DamageInfo,
    ) -> Bool {
        self.select_and_trigger_slow_death(
            owner,
            Some(caller_slot),
            caller_applicable,
            caller_prob,
            dmg,
        )
    }

    fn apply_fling_physics(&mut self, owner: ObjectSlot, force: &Coord3D, orientation: Real) {
        if physics_update::physics(self, owner).is_none() {
            return;
        }
        self.set_physics_allow_to_fall(owner, TRUE);
        physics_update::apply_force(self, owner, force);
        if let Some(p) = physics_update::physics_mut(self, owner) {
            p.extra_bounciness = -1.0;
            p.extra_friction = -3.0_f32 * (1.0_f32 / 30.0_f32);
            p.set_flag(physics_update::ALLOW_BOUNCE, TRUE);
        }
        physics_update::set_angles(self, owner, orientation, 0.0, 0.0);
    }

    fn notify_slaver_die(&mut self, owner: ObjectSlot) {
        let Some(obj) = self.world.objects.get(owner) else {
            return;
        };
        let slaved_slot = obj.slaved_slot;
        if let Some(ss) = slaved_slot {
            if !self.world.modules.is_executing(ss) {
                let _ = self.dispatch_module(ss, |m, sim, ctx| {
                    if let Some(su) = m.as_slaved_update_mut() {
                        su.on_slaver_die(sim, ctx, None);
                    }
                });
            }
        }
    }

    fn mark_stealth_detected(&mut self, owner: ObjectSlot, frames: UnsignedInt) {
        let Some(obj) = self.world.objects.get(owner) else {
            return;
        };
        let obj_id = obj.id;
        let stealth_slot = obj.stealth_slot;
        self.world.stealth_detected_events.push((obj_id, frames));
        if let Some(ss) = stealth_slot {
            if !self.world.modules.is_executing(ss) {
                let _ = self.dispatch_module(ss, |m, sim, ctx| {
                    if let Some(st) = m.as_stealth_mut() {
                        st.mark_as_detected(sim, ctx, frames);
                    }
                });
            }
        }
    }

    fn receive_stealth_grant(&mut self, owner: ObjectSlot, active: Bool, frames: UnsignedInt) {
        let Some((obj_id, Some(ss))) = self
            .world
            .objects
            .get(owner)
            .map(|o| (o.id, o.stealth_slot))
        else {
            return;
        };
        if active != FALSE {
            self.world.stealth_granted.insert(obj_id);
        }
        if !self.world.modules.is_executing(ss) {
            let _ = self.dispatch_module(ss, |m, sim, ctx| {
                if let Some(st) = m.as_stealth_mut() {
                    st.receive_grant(sim, ctx, active, frames);
                }
            });
        }
    }

    fn rng_client_real(&mut self, lo: Real, hi: Real) -> Real {
        self.world.rng.get_game_client_random_value_real(lo, hi)
    }

    fn reset_dynamic_physics(&mut self, owner: ObjectSlot) {
        physics_update::reset_dynamic_physics(self, owner);
    }

    fn record_vehicle_disguised(&mut self, owner: ObjectSlot) {
        let Some(team) = self.world.objects.get(owner).map(|o| o.team_id) else {
            return;
        };
        if let Some(academy) = self.academy(team) {
            academy.record_vehicle_disguised();
        }
    }

    fn record_unit_entered_tunnel_network(&mut self, owner: ObjectSlot) {
        let Some(team) = self.world.objects.get(owner).map(|o| o.team_id) else {
            return;
        };
        if let Some(academy) = self.academy(team) {
            academy.record_unit_entered_tunnel_network();
        }
    }

    fn record_structure_production(&mut self, structure: ObjectSlot) {
        self.record_production_of(structure, structure);
    }

    fn radar_readd_object(&mut self, owner: ObjectSlot) {
        self.radar_readd(owner);
    }

    fn radar_event(&mut self, call: RadarEventCall) -> Bool {
        self.radar_raise(call)
    }

    fn contain_recalc_apparent_controlling_player(&mut self, container: ObjectSlot) {
        let Some(cs) = self.world.objects.get(container).and_then(|o| o.contain_slot) else {
            return;
        };
        if !self.world.modules.is_executing(cs) {
            let _ = self.dispatch_module(cs, |m, sim, ctx| {
                if let Some(c) = m.as_contain_mut() {
                    c.recalc_apparent_controlling_player(sim, ctx);
                }
            });
        }
    }

    fn spawn_all_slaves_stealthed(&mut self, owner: ObjectSlot) -> Option<Bool> {
        let ss = self.world.objects.get(owner)?.spawn_slot?;
        if self.world.modules.is_executing(ss) {
            return None;
        }
        self.dispatch_module(ss, |m, sim, _| {
            m.as_spawn_behavior().map(|s| s.are_all_slaves_stealthed(sim))
        })
        .ok()
        .flatten()
    }

    fn stealth_allowed_to_stealth(&mut self, owner: ObjectSlot) -> Bool {
        let Some(ss) = self.world.objects.get(owner).and_then(|o| o.stealth_slot) else {
            return FALSE;
        };
        if self.world.modules.is_executing(ss) {
            return FALSE;
        }
        self.dispatch_module(ss, |m, sim, ctx| {
            m.as_stealth_mut()
                .map_or(FALSE, |st| st.allowed_to_stealth(sim, ctx, owner))
        })
        .unwrap_or(FALSE)
    }

    fn spawn_give_slaves_stealth_upgrade(&mut self, owner: ObjectSlot, grant_stealth: Bool) {
        let Some(ss) = self.world.objects.get(owner).and_then(|o| o.spawn_slot) else {
            return;
        };
        if !self.world.modules.is_executing(ss) {
            let _ = self.dispatch_module(ss, |m, sim, _| {
                if let Some(s) = m.as_spawn_behavior_mut() {
                    s.give_slaves_stealth_upgrade(sim, grant_stealth);
                }
            });
        }
    }

    fn new_object_from_template(&mut self, name: &str, team: TeamId) -> Option<ObjectSlot> {
        let tmpl = self.rules.thing_factory.find_template_id(name)?;
        Some(self.factory_new_object_of(tmpl, team))
    }

    fn on_unit_created(&mut self, factory: ObjectSlot, unit: ObjectSlot) {
        self.unit_created(Some(factory), unit);
    }

    fn exit_object_by_budding(
        &mut self,
        owner: ObjectSlot,
        new_obj: ObjectSlot,
        bud_host: Option<ObjectSlot>,
    ) {
        let Some(es) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.exit_slot.or(o.contain_slot))
        else {
            return;
        };
        if !self.world.modules.is_executing(es) {
            let _ = self.dispatch_module(es, |m, sim, ctx| {
                if let Some(e) = m.as_exit_mut() {
                    e.exit_object_by_budding(sim, ctx, new_obj, bud_host);
                }
            });
        }
    }

    fn slaved_on_enslave(&mut self, slave: ObjectSlot, slaver: ObjectSlot) {
        let Some(ss) = self.world.objects.get(slave).and_then(|o| o.slaved_slot) else {
            return;
        };
        if !self.world.modules.is_executing(ss) {
            let _ = self.dispatch_module(ss, |m, sim, ctx| {
                if let Some(su) = m.as_slaved_update_mut() {
                    su.on_enslave(sim, ctx, Some(slaver));
                }
            });
        }
    }

    fn slaved_on_slaver_damage(&mut self, slave: ObjectSlot, dmg: &DamageInfo) {
        let Some(ss) = self.world.objects.get(slave).and_then(|o| o.slaved_slot) else {
            return;
        };
        if !self.world.modules.is_executing(ss) {
            let _ = self.dispatch_module(ss, |m, sim, ctx| {
                if let Some(su) = m.as_slaved_update_mut() {
                    su.on_slaver_damage(sim, ctx, dmg);
                }
            });
        }
    }

    fn set_initial_health(&mut self, owner: ObjectSlot, initial_percent: Int) {
        let Some(bs) = self.world.objects.get(owner).and_then(|o| o.body_slot) else {
            return;
        };
        if !self.world.modules.is_executing(bs) {
            let _ = self.dispatch_module(bs, |m, sim, ctx| {
                if let Some(b) = m.as_body_mut() {
                    b.set_initial_health(sim, ctx, initial_percent);
                }
            });
        }
    }

    fn ai_force_attack_object(
        &mut self,
        owner: ObjectSlot,
        victim: ObjectSlot,
        max_shots_to_fire: Int,
        cmd_source: CommandSourceType,
    ) {
        if self.resident_order(owner, "aiForceAttackObject", AiCommandType::ForceAttackObject, cmd_source, |s, p| {
            p.obj = s.world.objects.id_of(victim);
            p.int_value = max_shots_to_fire;
        }) {
            return;
        }
        self.order_ai(owner, "aiForceAttackObject", |ai, sim, ctx| {
            ai.ai_force_attack_object(sim, ctx, victim, max_shots_to_fire, cmd_source);
        });
    }

    fn ai_attack_position(
        &mut self,
        owner: ObjectSlot,
        pos: &Coord3D,
        max_shots_to_fire: Int,
        cmd_source: CommandSourceType,
    ) {
        if self.resident_order(owner, "aiAttackPosition", AiCommandType::AttackPosition, cmd_source, |_, p| {
            p.pos = *pos;
            p.int_value = max_shots_to_fire;
        }) {
            return;
        }
        let pos = *pos;
        self.order_ai(owner, "aiAttackPosition", |ai, sim, ctx| {
            ai.ai_attack_position(sim, ctx, &pos, max_shots_to_fire, cmd_source);
        });
    }

    fn ai_attack_move_to_position(
        &mut self,
        owner: ObjectSlot,
        pos: &Coord3D,
        max_shots_to_fire: Int,
        cmd_source: CommandSourceType,
    ) {
        let _ = self.resident_order(owner, "aiAttackMoveToPosition", AiCommandType::AttackMoveToPosition, cmd_source, |_, p| {
            p.pos = *pos;
            p.int_value = max_shots_to_fire;
        });
    }

    fn ai_set_allowed_to_chase(&mut self, owner: ObjectSlot, allow: Bool) {
        let _ = self.call_ai(owner, &AiCall::SetAllowedToChase(allow));
    }

    fn ai_begin_assault(&mut self, owner: ObjectSlot, designated_target: Option<ObjectId>) {
        let _ = self.call_ai(owner, &AiCall::BeginAssault(designated_target));
    }

    fn ai_go_prone(&mut self, owner: ObjectSlot, dmg: &DamageInfo, _cmd_source: CommandSourceType) {
        if self.world.objects.get(owner).is_none_or(|o| o.ai_slot.is_none()) {
            return;
        }
        self.order_ai(owner, "aiGoProne", |_, _, _| {});
        // `AIUpdateInterface::isAllowedToRespondToAiCommands` drops commands to the dead
        // (its sleeping mood test is left to the AI port); `privateGoProne` then only
        // forwards to the `ProneUpdate`.
        if self
            .world
            .objects
            .get(owner)
            .is_some_and(|o| o.is_effectively_dead() != FALSE)
        {
            return;
        }
        let Some(ms) = self.module_by_name(owner, "ProneUpdate") else {
            return;
        };
        if !self.world.modules.is_executing(ms) {
            let _ = self.dispatch_module(ms, |m, sim, ctx| {
                if let Some(prone) = m
                    .as_any_mut()
                    .and_then(|a| a.downcast_mut::<ProneUpdate>())
                {
                    prone.go_prone(sim, ctx, dmg);
                }
            });
        }
    }

    fn set_locomotor_use_precise_z_pos(&mut self, owner: ObjectSlot, precise: Bool) {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        if let Some(loco) = obj.ai_locomotor.as_mut() {
            loco.set_use_precise_z_pos(precise);
        }
        let Some(ai_ms) = obj.ai_slot else {
            return;
        };
        if !self.world.modules.is_executing(ai_ms) {
            let _ = self.dispatch_module(ai_ms, |m, _, _| {
                if let Some(ai) = m.as_ai_mut() {
                    ai.set_locomotor_use_precise_z_pos(precise);
                }
            });
        }
    }

    fn spawn_reveal_slaves(&mut self, owner: ObjectSlot) {
        let Some(ss) = self.world.objects.get(owner).and_then(|o| o.spawn_slot) else {
            return;
        };
        if !self.world.modules.is_executing(ss) {
            let _ = self.dispatch_module(ss, |m, sim, _| {
                if let Some(s) = m.as_spawn_behavior_mut() {
                    s.reveal_slaves(sim);
                }
            });
        }
    }

    fn stealth_disguise_as_object(&mut self, owner: ObjectSlot, target: Option<ObjectSlot>) {
        let Some(ss) = self.world.objects.get(owner).and_then(|o| o.stealth_slot) else {
            return;
        };
        if !self.world.modules.is_executing(ss) {
            let _ = self.dispatch_module(ss, |m, sim, ctx| {
                if let Some(st) = m.as_stealth_mut() {
                    st.disguise_as_object(sim, ctx, target);
                }
            });
        }
    }

    fn set_stealth_detector_enabled(&mut self, owner: ObjectSlot, enabled: Bool) {
        for ms in self.behavior_slots(owner) {
            let found = self.dispatch_module(ms, |m, sim, ctx| {
                m.as_stealth_detector_mut()
                    .map(|f| f.set_sd_enabled(sim, ctx, enabled))
                    .is_some()
            });
            if found == Ok(true) {
                break;
            }
        }
    }

    fn with_contain(
        &mut self,
        container: ObjectSlot,
        f: &mut dyn FnMut(&mut dyn BehaviorModule, &mut dyn SimApi, ModuleContext),
    ) -> Bool {
        let Some(cs) = self.world.objects.get(container).and_then(|o| o.contain_slot) else {
            return FALSE;
        };
        if self.world.modules.is_executing(cs) {
            return FALSE;
        }
        Bool::from(self.dispatch_module(cs, |m, sim, ctx| f(m, sim, ctx)).is_ok())
    }

    fn with_behavior_named(
        &mut self,
        owner: ObjectSlot,
        name: &str,
        f: &mut dyn FnMut(&mut dyn BehaviorModule, &mut dyn SimApi, ModuleContext),
    ) -> Bool {
        let Some(key) = self.rules.name_keys.lookup_key(name) else {
            return FALSE;
        };
        let found = self.behavior_slots(owner).into_iter().find(|&ms| {
            self.world
                .modules
                .payload(ms)
                .is_some_and(|p| p.module_name_key() == key)
        });
        let Some(ms) = found else {
            return FALSE;
        };
        Bool::from(self.dispatch_module(ms, |m, sim, ctx| f(m, sim, ctx)).is_ok())
    }

    fn pathfinder_reseat_unit(&mut self, owner: ObjectSlot) {
        let Some((pos, layer)) = self.world.objects.get(owner).map(|o| {
            let pos = *o.thing.get_position();
            (pos, SimView::get_layer_for_destination(self, &pos))
        }) else {
            return;
        };
        self.remove_unit_from_pathfind_map(owner);
        self.update_pathfind_position(owner);
        SimApi::pathfinder_update_goal(self, owner, &pos, layer);
    }

    fn contain_object_wants(
        &mut self,
        container: ObjectSlot,
        obj: ObjectId,
        wants: ObjectEnterExitType,
    ) {
        let Some(cs) = self.world.objects.get(container).and_then(|o| o.contain_slot) else {
            return;
        };
        if self.world.modules.is_executing(cs) {
            let _ = self
                .world
                .modules
                .push_deferred_op(cs, DeferredSelfOp::ContainWants { obj, wants });
            return;
        }
        let mut waiting = None;
        let _ = self.dispatch_module(cs, |m, _, _| {
            if let Some(contain) = m.as_contain_mut() {
                contain.on_object_wants_to_enter_or_exit(obj, wants);
                waiting = Some(contain.has_objects_wanting_to_enter_or_exit() != FALSE);
            }
        });
        if let Some(waiting) = waiting {
            crate::modules::update::chinook_ai_update::note_passengers_waiting(
                self, container, waiting,
            );
        }
    }

    fn order_ai_exit(
        &mut self,
        rider: ObjectSlot,
        container: ObjectSlot,
        cmd_source: CommandSourceType,
    ) {
        let rider_id = self.world.objects.id_of(rider).unwrap_or(ObjectId::INVALID);
        let container_id = self
            .world
            .objects
            .id_of(container)
            .unwrap_or(ObjectId::INVALID);
        self.world
            .ai_exit_orders
            .push((rider_id, container_id, cmd_source));
        // A resident AI takes the order through its command entry.
        if self.command_ai(rider, AiCommandType::Exit, cmd_source, |s, p| {
            p.obj = s.world.objects.id_of(container)
        }) {
            return;
        }
        if let Some(ai_ms) = self.world.objects.get(rider).and_then(|o| o.ai_slot) {
            if !self.world.modules.is_executing(ai_ms) {
                let _ = self.dispatch_module(ai_ms, |m, sim, ctx| {
                    if let Some(ai) = m.as_ai_mut() {
                        ai.ai_exit(sim, ctx, container, cmd_source);
                    }
                });
            }
        }
    }

    fn contain_process_damage_to_contained(&mut self, container: ObjectSlot, percent_damage: Real) {
        let Some(cs) = self.world.objects.get(container).and_then(|o| o.contain_slot) else {
            return;
        };
        if self.world.modules.is_executing(cs) {
            let _ = self
                .world
                .modules
                .push_deferred_op(cs, DeferredSelfOp::ContainProcessDamage(percent_damage));
            return;
        }
        let _ = self.dispatch_module(cs, |m, sim, ctx| {
            if let Some(c) = m.as_contain_mut() {
                c.process_damage_to_contained(sim, ctx, percent_damage);
            }
        });
    }

    fn exit_object_via_door(&mut self, container: ObjectSlot, obj: ObjectSlot, door: ExitDoorType) {
        let Some(es) = self
            .world
            .objects
            .get(container)
            .and_then(|o| o.exit_slot.or(o.contain_slot))
        else {
            return;
        };
        if let Some(ctx) = self.flight_deck_context(es) {
            crate::modules::behavior::flight_deck_behavior::exit_object_via_door(self, ctx, obj, door);
            return;
        }
        if !self.world.modules.is_executing(es) {
            let _ = self.dispatch_module(es, |m, sim, ctx| {
                if let Some(e) = m.as_exit_mut() {
                    e.exit_object_via_door(sim, ctx, obj, door);
                }
            });
            // A jet asks its airfield about parking as soon as it is told to
            // leave, so that order waited for the airfield module to be free.
            if let Some((jet, parms)) = self.world.pending_jet_exit.take() {
                self.call_ai(jet, &AiCall::Command(parms));
            }
        }
    }

    /// `Object::setTeam`: a dead player's team is redirected to the neutral default team.
    fn set_object_team(&mut self, owner: ObjectSlot, new_team: TeamId) {
        let team = if self.player_is_active(new_team) == FALSE {
            self.player_default_team(self.neutral_team_id())
        } else {
            new_team
        };
        self.capture_object(owner, team);
    }

    fn set_physics_allow_to_fall(&mut self, owner: ObjectSlot, allow: Bool) {
        if let Some(p) = physics_update::physics_mut(self, owner) {
            p.set_flag(physics_update::ALLOW_TO_FALL, allow);
        }
    }

    fn physics_clear_acceleration(&mut self, owner: ObjectSlot) {
        if let Some(p) = physics_update::physics_mut(self, owner) {
            p.accel = Coord3D::default();
        }
    }

    fn physics_scrub_velocity_2d(&mut self, owner: ObjectSlot, desired_velocity: Real) {
        if let Some(p) = physics_update::physics_mut(self, owner) {
            p.scrub_velocity_2d(desired_velocity);
        }
    }

    fn physics_apply_force(&mut self, owner: ObjectSlot, force: &Coord3D) {
        physics_update::apply_force(self, owner, force);
    }

    fn physics_apply_shock(&mut self, owner: ObjectSlot, force: &Coord3D) {
        physics_update::apply_shock(self, owner, force);
    }

    fn physics_apply_motive_force(&mut self, owner: ObjectSlot, force: &Coord3D) {
        physics_update::apply_motive_force(self, owner, force);
    }

    fn physics_apply_random_rotation(&mut self, owner: ObjectSlot) {
        physics_update::apply_random_rotation(self, owner);
    }

    fn physics_set_roll_rate(&mut self, owner: ObjectSlot, rate: Real) {
        if let Some(p) = physics_update::physics_mut(self, owner) {
            p.set_roll_rate(rate);
        }
    }

    fn set_locomotor_max_braking(&mut self, owner: ObjectSlot, max_braking: Real) {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        obj.loco_max_braking = max_braking;
        let Some(ai_ms) = obj.ai_slot else {
            return;
        };
        if !self.world.modules.is_executing(ai_ms) {
            let _ = self.dispatch_module(ai_ms, |m, _, _| {
                if let Some(ai) = m.as_ai_mut() {
                    ai.set_locomotor_max_braking(max_braking);
                }
            });
        }
    }

    fn physics_set_yaw_rate(&mut self, owner: ObjectSlot, rate: Real) {
        if let Some(p) = physics_update::physics_mut(self, owner) {
            p.set_yaw_rate(rate);
        }
    }

    fn pathfinder_create_wall(&mut self, owner: ObjectSlot) {
        if let Some(id) = self.world.objects.id_of(owner) {
            self.world.pathfind_walls.insert(id);
        }
        self.classify_pathfind_wall(owner, true);
    }

    fn pathfinder_remove_wall(&mut self, owner: ObjectSlot) {
        if let Some(id) = self.world.objects.id_of(owner) {
            self.world.pathfind_walls.remove(&id);
        }
        self.classify_pathfind_wall(owner, false);
    }

    fn record_cleared_garrisoned_building(&mut self, owner: ObjectSlot) {
        let Some(team) = self.world.objects.get(owner).map(|o| o.team_id) else {
            return;
        };
        if let Some(academy) = self.academy(team) {
            academy.record_cleared_garrisoned_building();
        }
    }

    fn physics_set_pitch_rate(&mut self, owner: ObjectSlot, rate: Real) {
        if let Some(p) = physics_update::physics_mut(self, owner) {
            p.set_pitch_rate(rate);
        }
    }

    fn physics_set_is_in_free_fall(&mut self, owner: ObjectSlot, in_free_fall: Bool) {
        if let Some(p) = physics_update::physics_mut(self, owner) {
            p.set_flag(physics_update::IS_IN_FREEFALL, in_free_fall);
        }
    }

    fn ai_cancel_all_dozer_tasks(&mut self, owner: ObjectSlot) {
        self.call_ai(owner, &AiCall::CancelAllDozerTasks);
    }

    fn ai_idle(&mut self, owner: ObjectSlot, cmd_source: CommandSourceType) {
        if self.resident_order(owner, "aiIdle", AiCommandType::Idle, cmd_source, |_, _| {}) {
            return;
        }
        let Some((obj_id, ai_ms)) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.ai_slot.map(|ms| (o.id, ms)))
        else {
            return;
        };
        self.world.ai_commands.push((obj_id, "aiIdle".to_owned()));
        if !self.world.modules.is_executing(ai_ms) {
            let _ = self.dispatch_module(ai_ms, |m, sim, ctx| {
                if let Some(ai) = m.as_ai_mut() {
                    ai.ai_idle(sim, ctx, cmd_source);
                }
            });
        }
        // `AIUpdateInterface::privateIdle`: re-enter `AI_IDLE` (one PRNG draw), then idle
        // everything this object contains. `isAllowedToRespondToAiCommands` drops commands to
        // the dead first.
        let ready = self.world.objects.get(owner).is_some_and(|o| {
            o.ai_state_machine_ready != FALSE
                && o.is_effectively_dead() == FALSE
                && o.thing
                    .is_kind_of(&self.rules.thing_factory, KindOfType::Projectile)
                    == FALSE
        });
        if ready {
            let _ = self.rng_logic_int(0, AI_IDLE_COUNTDOWN_DELAY);
            for id in self.contain_items(owner) {
                if let Some(rider) = self.find_object(id) {
                    self.ai_idle(rider, cmd_source);
                }
            }
        }
    }

    fn ai_hunt(&mut self, owner: ObjectSlot, cmd_source: CommandSourceType) {
        if self.resident_order(owner, "aiHunt", AiCommandType::Hunt, cmd_source, |_, _| {}) {
            return;
        }
        let Some((obj_id, ai_ms)) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.ai_slot.map(|ms| (o.id, ms)))
        else {
            return;
        };
        self.world.ai_commands.push((obj_id, "aiHunt".to_owned()));
        if !self.world.modules.is_executing(ai_ms) {
            let _ = self.dispatch_module(ai_ms, |m, sim, ctx| {
                if let Some(ai) = m.as_ai_mut() {
                    ai.ai_hunt(sim, ctx, cmd_source);
                }
            });
        }
    }

    fn ai_move_to_position(
        &mut self,
        owner: ObjectSlot,
        pos: &Coord3D,
        cmd_source: CommandSourceType,
    ) {
        if self.resident_order(owner, "aiMoveToPosition", AiCommandType::MoveToPosition, cmd_source, |_, p| p.pos = *pos) {
            return;
        }
        let Some((obj_id, ai_ms)) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.ai_slot.map(|ms| (o.id, ms)))
        else {
            return;
        };
        self.world
            .ai_commands
            .push((obj_id, "aiMoveToPosition".to_owned()));
        if !self.world.modules.is_executing(ai_ms) {
            let _ = self.dispatch_module(ai_ms, |m, sim, ctx| {
                if let Some(ai) = m.as_ai_mut() {
                    ai.ai_move_to_position(sim, ctx, pos, cmd_source);
                }
            });
        }
    }

    fn ai_follow_path(
        &mut self,
        owner: ObjectSlot,
        path: &[Coord3D],
        ignore_obj: Option<ObjectSlot>,
        cmd_source: CommandSourceType,
    ) {
        if self.resident_order(owner, "aiFollowPath", AiCommandType::FollowPath, cmd_source, |s, p| {
            p.coords = path.to_vec();
            p.obj = ignore_obj.and_then(|o| s.world.objects.id_of(o));
        }) {
            return;
        }
        let Some((obj_id, ai_ms)) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.ai_slot.map(|ms| (o.id, ms)))
        else {
            return;
        };
        self.world
            .ai_commands
            .push((obj_id, "aiFollowPath".to_owned()));
        if !self.world.modules.is_executing(ai_ms) {
            let _ = self.dispatch_module(ai_ms, |m, sim, ctx| {
                if let Some(ai) = m.as_ai_mut() {
                    ai.ai_follow_path(sim, ctx, path, ignore_obj, cmd_source);
                }
            });
        }
    }

    fn ai_follow_waypoint_path(
        &mut self,
        owner: ObjectSlot,
        waypoint: UnsignedInt,
        cmd_source: CommandSourceType,
    ) {
        let Some(name) = self
            .terrain
            .terrain_logic()
            .and_then(|t| t.waypoint_by_id(waypoint))
            .map(|w| w.name.clone())
        else {
            return;
        };
        let _ = self.resident_order(
            owner,
            "aiFollowWaypointPath",
            AiCommandType::FollowWaypointPath,
            cmd_source,
            |_, p| p.waypoint = Some((waypoint, name)),
        );
    }

    fn ai_set_path_extra_distance(&mut self, owner: ObjectSlot, distance: Real) {
        let _ = self.call_ai(owner, &AiCall::SetPathExtraDistance(distance));
    }

    fn ai_set_desired_speed(&mut self, owner: ObjectSlot, speed: Real) {
        let _ = self.call_ai(owner, &AiCall::SetDesiredSpeed(speed));
    }

    fn ai_rappel_into(
        &mut self,
        owner: ObjectSlot,
        target: Option<ObjectId>,
        pos: &Coord3D,
        cmd_source: CommandSourceType,
    ) {
        let pos = *pos;
        self.resident_order(owner, "aiRappelInto", AiCommandType::RappelInto, cmd_source, |_, p| {
            p.obj = target;
            p.pos = pos;
        });
    }

    fn ai_hack_internet(&mut self, owner: ObjectSlot, cmd_source: CommandSourceType) {
        if self.resident_order(owner, "aiHackInternet", AiCommandType::HackInternet, cmd_source, |_, _| {}) {
            return;
        }
        let Some((obj_id, ai_ms)) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.ai_slot.map(|ms| (o.id, ms)))
        else {
            return;
        };
        self.world
            .ai_commands
            .push((obj_id, "aiHackInternet".to_owned()));
        if !self.world.modules.is_executing(ai_ms) {
            let _ = self.dispatch_module(ai_ms, |m, sim, ctx| {
                if let Some(ai) = m.as_ai_mut() {
                    ai.ai_hack_internet(sim, ctx, cmd_source);
                }
            });
        }
    }

    fn ai_set_attitude(&mut self, owner: ObjectSlot, attitude: AttitudeType) {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        obj.ai_attitude = attitude;
        let obj_id = obj.id;
        let Some(ai_ms) = obj.ai_slot else {
            return;
        };
        self.world
            .ai_commands
            .push((obj_id, "setAttitude".to_owned()));
        if !self.world.modules.is_executing(ai_ms) {
            let _ = self.dispatch_module(ai_ms, |m, _, _| {
                if let Some(ai) = m.as_ai_mut() {
                    ai.set_attitude(attitude);
                }
            });
        }
    }

    fn object_take_clearable_last_attacker(&mut self, owner: ObjectSlot) -> ObjectId {
        let Some(body_slot) = self.world.objects.get(owner).and_then(|o| o.body_slot) else {
            return ObjectId::INVALID;
        };
        let Some(body) = self
            .world
            .modules
            .payload_mut(body_slot)
            .and_then(|m| m.as_body_mut())
        else {
            return ObjectId::INVALID;
        };
        let attacker = body.get_clearable_last_attacker();
        if attacker != ObjectId::INVALID {
            body.clear_last_attacker();
        }
        attacker
    }

    fn set_team_common_target(&mut self, owner: ObjectSlot, target: ObjectId) {
        let Some(team) = self.world.objects.get(owner).map(|o| o.team_id) else {
            return;
        };
        if let Some(stored) = self.world.team_common_targets.get_mut(&team) {
            *stored = target;
        } else {
            self.world.team_guard_targets.insert(team, target);
        }
    }

    fn ai_wake_up_and_attempt_to_target(&mut self, owner: ObjectSlot) {
        if self.call_ai(owner, &AiCall::WakeUpAndAttemptToTarget) {
            return;
        }
        let Some((obj_id, ai_ms)) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.ai_slot.map(|ms| (o.id, ms)))
        else {
            return;
        };
        self.world
            .ai_commands
            .push((obj_id, "wakeUpAndAttemptToTarget".to_owned()));
        if !self.world.modules.is_executing(ai_ms) {
            let _ = self.dispatch_module(ai_ms, |m, sim, ctx| {
                if let Some(ai) = m.as_ai_mut() {
                    ai.wake_up_and_attempt_to_target(sim, ctx);
                }
            });
        }
    }

    fn set_locomotor_max_lift(&mut self, owner: ObjectSlot, max_lift: Real) {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        obj.loco_max_lift = max_lift;
        let Some(ai_ms) = obj.ai_slot else {
            return;
        };
        if !self.world.modules.is_executing(ai_ms) {
            let _ = self.dispatch_module(ai_ms, |m, _, _| {
                if let Some(ai) = m.as_ai_mut() {
                    ai.set_locomotor_max_lift(max_lift);
                }
            });
        }
    }

    fn set_locomotor_max_turn_rate(&mut self, owner: ObjectSlot, max_turn_rate: Real) {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        obj.loco_max_turn_rate = max_turn_rate;
        let Some(ai_ms) = obj.ai_slot else {
            return;
        };
        if !self.world.modules.is_executing(ai_ms) {
            let _ = self.dispatch_module(ai_ms, |m, _, _| {
                if let Some(ai) = m.as_ai_mut() {
                    ai.set_locomotor_max_turn_rate(max_turn_rate);
                }
            });
        }
    }

    fn set_locomotor_allow_invalid_position(&mut self, owner: ObjectSlot, allow: Bool) {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        if let Some(loco) = obj.ai_locomotor.as_mut() {
            loco.set_allow_invalid_position(allow);
        }
        let Some(ai_ms) = obj.ai_slot else {
            return;
        };
        if !self.world.modules.is_executing(ai_ms) {
            let _ = self.dispatch_module(ai_ms, |m, _, _| {
                if let Some(ai) = m.as_ai_mut() {
                    ai.set_locomotor_allow_invalid_position(allow);
                }
            });
        }
    }

    fn set_locomotor_ultra_accurate(&mut self, owner: ObjectSlot, ultra: Bool) {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        obj.loco_ultra_accurate = ultra;
        if let Some(loco) = obj.ai_locomotor.as_mut() {
            loco.set_ultra_accurate(ultra);
        }
        let Some(ai_ms) = obj.ai_slot else {
            return;
        };
        if !self.world.modules.is_executing(ai_ms) {
            let _ = self.dispatch_module(ai_ms, |m, _, _| {
                if let Some(ai) = m.as_ai_mut() {
                    ai.set_locomotor_ultra_accurate(ultra);
                }
            });
        }
    }

    fn set_locomotor_close_enough_dist(&mut self, owner: ObjectSlot, dist: Real) {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        obj.loco_close_enough_dist = dist;
        let Some(ai_ms) = obj.ai_slot else {
            return;
        };
        if !self.world.modules.is_executing(ai_ms) {
            let _ = self.dispatch_module(ai_ms, |m, _, _| {
                if let Some(ai) = m.as_ai_mut() {
                    ai.set_locomotor_close_enough_dist(dist);
                }
            });
        }
    }

    fn set_locomotor_close_enough_dist_3d(&mut self, owner: ObjectSlot, is_3d: Bool) {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        obj.loco_close_enough_dist_3d = is_3d;
        let Some(ai_ms) = obj.ai_slot else {
            return;
        };
        if !self.world.modules.is_executing(ai_ms) {
            let _ = self.dispatch_module(ai_ms, |m, _, _| {
                if let Some(ai) = m.as_ai_mut() {
                    ai.set_locomotor_close_enough_dist_3d(is_3d);
                }
            });
        }
    }

    #[cfg_attr(feature = "call-sites", track_caller)]
    fn find_position_around(
        &mut self,
        center: &Coord3D,
        options: &FindPositionOptions,
    ) -> Option<Coord3D> {
        let extent_hi = self.world.map_extent_hi;
        if center.x < 0.0 || center.x > extent_hi.x || center.y < 0.0 || center.y > extent_hi.y {
            return Some(*center);
        }
        let two_pi = zh_common::math::TWO_PI;
        let start_angle = match options.start_angle {
            Some(a) => a,
            None => self.rng_logic_real(0.0, two_pi),
        };
        // `sourceToPathToDest`: only a spot its AI has a quick path to will do.
        let path_from = options.source_to_path_to_dest.and_then(|source| {
            let o = self.world.objects.get(source)?;
            let (from, ms) = (*o.thing.get_position(), o.ai_slot?);
            let ai = self.resident_state_mut(ms)?.downcast_mut::<AiUpdate>()?;
            Some((from, ai.locomotor_set.get_valid_surfaces()))
        });
        let ring_spacing = 5.0_f32;
        let mut dist = options.min_radius;
        while dist <= options.max_radius {
            let angle_spacing = if dist == options.min_radius {
                two_pi
            } else {
                (ring_spacing / (dist + 1.0_f32)) * (two_pi / 6.0_f32)
            };
            let samples = real_to_int_ceil((two_pi / angle_spacing) / 2.0_f32);
            for i in 0..samples {
                let angle_pos = start_angle + angle_spacing * (i as Real);
                if let Some(found) = self
                    .try_find_position(center, dist, angle_pos, options)
                    .filter(|found| self.has_quick_path(path_from, found))
                {
                    return Some(found);
                }
                if i != 0 {
                    let angle_neg = start_angle - angle_spacing * (i as Real);
                    if let Some(found) = self
                        .try_find_position(center, dist, angle_neg, options)
                        .filter(|found| self.has_quick_path(path_from, found))
                    {
                        return Some(found);
                    }
                }
            }
            dist += ring_spacing;
        }
        None
    }

    fn pathfinder_add_object(&mut self, owner: ObjectSlot) {
        if let Some(id) = self.world.objects.id_of(owner) {
            self.world.pathfind_map_objects.insert(id);
        }
        self.classify_on_pathfind_map(owner, true);
    }

    fn pathfinder_adjust_destination(&mut self, owner: ObjectSlot, dest: &mut Coord3D) -> Bool {
        if let Some(found) = self.adjust_destination_on_map(owner, dest) {
            return Bool::from(found);
        }
        if self.object_is_kind_of(owner, KindOfType::Projectile) != FALSE {
            return TRUE;
        }
        let layer = self.get_layer_for_destination(dest);
        let (cell_x, cell_y, center) = self.pathfind_goal_cell(owner, dest);
        // Without a map: no spiral search, unit footprints or zones.
        if self.pathfind_cell_type(layer, cell_x, cell_y) != PathfindCellType::Clear {
            return FALSE;
        }
        self.adjust_coord_to_cell(cell_x, cell_y, center, dest, layer);
        TRUE
    }

    fn ai_follow_exit_production_path(
        &mut self,
        owner: ObjectSlot,
        path: &[Coord3D],
        ignore_obj: Option<ObjectSlot>,
        cmd_source: CommandSourceType,
    ) {
        // A resident AI takes the order; the record below is kept for both.
        let mut parms = AiCommandParms::new(AiCommandType::FollowExitProductionPath, cmd_source);
        parms.coords = path.to_vec();
        parms.obj = ignore_obj.and_then(|o| self.world.objects.id_of(o));
        let airfield_busy = ignore_obj
            .and_then(|o| self.world.objects.get(o))
            .and_then(|o| o.parking_slot)
            .is_some_and(|ps| self.world.modules.is_executing(ps));
        if airfield_busy && self.object_jet_ai(owner).is_some() {
            self.world.pending_jet_exit = Some((owner, parms));
        } else {
            self.call_ai(owner, &AiCall::Command(parms));
        }
        let Some(obj_id) = self.world.objects.id_of(owner) else {
            return;
        };
        let ignore = ignore_obj
            .and_then(|slot| self.world.objects.id_of(slot))
            .unwrap_or(ObjectId::INVALID);
        self.world
            .ai_commands
            .push((obj_id, "aiFollowExitProductionPath".to_owned()));
        self.world.exit_path_orders.push(ExitPathOrder {
            object: obj_id,
            path: path.to_vec(),
            ignore,
            cmd_source,
        });
    }

    fn pathfinder_adjust_to_possible_destination(
        &mut self,
        owner: ObjectSlot,
        dest: &mut Coord3D,
    ) -> Bool {
        if let Some(found) = self.adjust_to_possible_destination_on_map(owner, dest) {
            return Bool::from(found);
        }
        let layer = self.get_layer_for_destination(dest);
        if self.valid_movement_terrain(layer, owner, dest) != FALSE {
            return TRUE;
        }
        let opts = FindPositionOptions {
            flags: FPF_IGNORE_ALL_OBJECTS,
            min_radius: 0.0,
            max_radius: 40.0,
            start_angle: Some(0.0),
            ..FindPositionOptions::default()
        };
        if let Some(found) = self.find_position_around(dest, &opts) {
            *dest = found;
            TRUE
        } else {
            FALSE
        }
    }

    fn pathfinder_update_goal(
        &mut self,
        owner: ObjectSlot,
        pos: &Coord3D,
        layer: PathfindLayerEnum,
    ) {
        if let Some(id) = self.world.objects.id_of(owner) {
            self.world.pathfind_goals.insert(id, (*pos, layer));
        }
        self.update_goal_on_map(owner, pos, layer);
    }

    fn pathfinder_update_pos(&mut self, owner: ObjectSlot) {
        self.update_pathfind_position(owner);
    }

    fn contain_react_to_turret_change(&mut self, owner: ObjectSlot) {
        let Some(cs) = self.world.objects.get(owner).and_then(|o| o.contain_slot) else {
            return;
        };
        if !self.world.modules.is_executing(cs) {
            let _ = self.dispatch_module(cs, |m, sim, ctx| {
                if let Some(c) = m.as_contain_mut() {
                    c.contain_react_to_transform_change(sim, ctx);
                }
            });
        }
    }

    fn ai_set_turret_enabled(&mut self, owner: ObjectSlot, turret: WhichTurretType, enabled: Bool) {
        if self.call_ai(owner, &AiCall::SetTurretEnabled(turret, enabled)) {
            return;
        }
        let Some(ms) = self.world.objects.get(owner).and_then(|o| o.ai_slot) else {
            return;
        };
        let _ = self.dispatch_module(ms, |m, _, _| {
            if let Some(ai) = m.as_ai_mut() {
                ai.set_turret_enabled(turret, enabled);
            }
        });
    }

    fn ai_recenter_turret(&mut self, owner: ObjectSlot, turret: WhichTurretType) {
        if self.call_ai(owner, &AiCall::RecenterTurret(turret)) {
            return;
        }
        let Some(ms) = self.world.objects.get(owner).and_then(|o| o.ai_slot) else {
            return;
        };
        let _ = self.dispatch_module(ms, |m, _, _| {
            if let Some(ai) = m.as_ai_mut() {
                ai.recenter_turret(turret);
            }
        });
    }

    fn apply_damage_scalar(&mut self, owner: ObjectSlot, scalar: Real) {
        let Some(ms) = self.world.objects.get(owner).and_then(|o| o.body_slot) else {
            return;
        };
        if self.world.modules.is_executing(ms) {
            let _ = self
                .world
                .modules
                .push_deferred_op(ms, DeferredSelfOp::ApplyDamageScalar(scalar));
            return;
        }
        let _ = self.dispatch_module(ms, |m, _, _| {
            if let Some(body) = m.as_body_mut() {
                body.apply_damage_scalar(scalar);
            }
        });
    }

    fn player_battle_plans_mut(&mut self, player: Int) -> &mut PlayerBattlePlans {
        // Every caller names a player of the list.
        &mut self
            .world
            .players
            .player_mut(player)
            .expect("player")
            .battle_plans
    }

    fn record_battle_plan_selected(&mut self, owner: ObjectSlot) {
        let Some(team) = self.world.objects.get(owner).map(|o| o.team_id) else {
            return;
        };
        if let Some(academy) = self.academy(team) {
            academy.record_battle_plan_selected();
        }
    }

    fn with_special_power_module(
        &mut self,
        module: ModuleSlot,
        f: &mut dyn FnMut(&mut dyn SpecialPowerFacet, &mut dyn SimApi, ModuleContext),
    ) {
        let _ = self.dispatch_module(module, |m, sim, ctx| {
            if let Some(spm) = m.as_special_power_mut() {
                f(spm, sim, ctx);
            }
        });
    }

    fn initiate_special_power_update(
        &mut self,
        update: ModuleSlot,
        caller: SpecialPowerCaller<'_>,
        template_id: UnsignedInt,
        target_obj: Option<ObjectSlot>,
        target_pos: Option<&Coord3D>,
        command_options: UnsignedInt,
    ) -> Option<Bool> {
        self.dispatch_module(update, |m, sim, ctx| {
            m.as_special_power_update_mut().map(|spu| {
                if spu.does_pass_science_test(sim, ctx) == FALSE {
                    return FALSE;
                }
                spu.initiate_intent_to_do_special_power(
                    sim,
                    ctx,
                    caller,
                    template_id,
                    target_obj,
                    target_pos,
                    command_options,
                )
            })
        })
        .ok()
        .flatten()
    }

    fn select_object(&mut self, owner: ObjectSlot, create_new: Bool, player_mask: UnsignedShort) {
        let Some((id, team)) = self.world.objects.get(owner).map(|o| (o.id, o.team_id)) else {
            return;
        };
        let local = Bool::from(self.player_index(team) == self.world.local_player_index);
        self.world
            .selected_objects
            .push((id, create_new, player_mask, local));
        crate::gamelogic::command_target::select_object(self, id, create_new, player_mask);
    }

    fn ai_get_healed(
        &mut self,
        owner: ObjectSlot,
        heal_unit: ObjectSlot,
        cmd_source: CommandSourceType,
    ) {
        if self.resident_order(owner, "aiGetHealed", AiCommandType::GetHealed, cmd_source, |s, p| p.obj = s.world.objects.id_of(heal_unit)) {
            return;
        }
        let Some((obj_id, ai_ms)) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.ai_slot.map(|ms| (o.id, ms)))
        else {
            return;
        };
        self.world
            .ai_commands
            .push((obj_id, "aiGetHealed".to_owned()));
        let _ = self.dispatch_module(ai_ms, |m, sim, ctx| {
            if let Some(ai) = m.as_ai_mut() {
                ai.ai_get_healed(sim, ctx, heal_unit, cmd_source);
            }
        });
    }

    fn request_assist_from(
        &mut self,
        assistant: ObjectSlot,
        requesting: ObjectSlot,
        victim: ObjectSlot,
    ) -> Bool {
        let key = self.rules.name_keys.lookup_key("AssistedTargetingUpdate");
        let module = self.world.objects.get(assistant).and_then(|o| {
            o.behaviors.iter().map(|&(ms, _)| ms).find(|&ms| {
                self.world
                    .modules
                    .payload(ms)
                    .is_some_and(|p| Some(p.module_name_key()) == key)
            })
        });
        let Some(module) = module else {
            return FALSE;
        };
        self.dispatch_module(module, |m, sim, ctx| {
            let Some(assist) = m.as_assisted_targeting_mut() else {
                return FALSE;
            };
            if assist.is_free_to_assist(sim, ctx) == FALSE {
                return FALSE;
            }
            assist.assist_attack(sim, ctx, requesting, victim);
            TRUE
        })
        .unwrap_or(FALSE)
    }

    fn take_pathfinder(&mut self) -> Option<Box<crate::pathfinder::Pathfinder>> {
        self.world.pathfinder.take()
    }

    fn put_pathfinder(&mut self, pathfinder: Box<crate::pathfinder::Pathfinder>) {
        self.world.pathfinder = Some(pathfinder);
    }

    fn pathfinder_remove_goal(&mut self, owner: ObjectSlot) {
        self.remove_goal_on_map(owner);
    }

    fn pathfinder_adjust_to_landing_destination(&mut self, owner: ObjectSlot, dest: &mut Coord3D) {
        self.adjust_to_landing_destination_on_map(owner, dest);
    }

    fn pathfinder_snap_closest_goal_position(&mut self, owner: ObjectSlot, pos: &mut Coord3D) {
        self.snap_closest_goal_on_map(owner, pos);
    }

    fn ai_formation_speed(&mut self, owner: ObjectSlot) -> Option<Real> {
        let object = self.world.objects.get(owner)?;
        if object.formation_id == crate::ai::ai_group::NO_FORMATION_ID {
            return None;
        }
        let group = object.ai_group?;
        Some(crate::ai::ai_group::speed(self, group))
    }

    fn ai_group_speed_and_center(&mut self, owner: ObjectSlot) -> Option<(Real, Coord3D)> {
        let group = self.world.objects.get(owner)?.ai_group?;
        let speed = crate::ai::ai_group::speed(self, group);
        Some((speed, crate::ai::ai_group::center(self, group).1))
    }

    fn ai_group_recompute_speed(&mut self, owner: ObjectSlot) {
        if let Some(group) = self.world.objects.get(owner).and_then(|o| o.ai_group) {
            crate::ai::ai_group::recompute_speed(self, group);
        }
    }

    fn ai_team_waypoint(&mut self, owner: ObjectSlot) -> Option<UnsignedInt> {
        let team = self.world.objects.get(owner)?.team_id;
        self.world.team_waypoints.get(&team).copied()
    }

    fn ai_set_team_waypoint(&mut self, owner: ObjectSlot, waypoint: Option<UnsignedInt>) {
        let Some(team) = self.world.objects.get(owner).map(|o| o.team_id) else {
            return;
        };
        match waypoint {
            Some(id) => self.world.team_waypoints.insert(team, id),
            None => self.world.team_waypoints.remove(&team),
        };
    }

    fn ai_team_as_group_center(&mut self, owner: ObjectSlot) -> (Coord3D, Int) {
        let team = self.world.objects.get(owner).map(|o| o.team_id);
        let members: Vec<ObjectId> = team
            .and_then(|team| self.world.team_members.get(&team))
            .into_iter()
            .flatten()
            .filter_map(|&slot| self.world.objects.get(slot).map(|o| o.id))
            .collect();
        crate::ai::ai_group::team_group_center(self, &members)
    }

    fn queue_for_path(&mut self, id: ObjectId) -> Bool {
        match self.world.pathfinder.as_deref_mut() {
            Some(pathfinder) => Bool::from(pathfinder.queue_for_path(id)),
            None => self.paths.queue_for_path(id),
        }
    }

    fn new_locomotor(&mut self, name: &str) -> Option<Locomotor> {
        let frame = self.world.frame;
        let template = self.rules.locomotor_store.find_by_name(name)?;
        Some(Locomotor::new(template, &mut self.world.rng, frame))
    }

    fn contain_mark_all_detected(&mut self, owner: ObjectSlot) {
        let Some(ms) = self.world.objects.get(owner).and_then(|o| o.contain_slot) else {
            return;
        };
        let _ = self.dispatch_module(ms, |m, sim, ctx| {
            if let Some(contain) = m.as_contain_mut() {
                contain.mark_all_passengers_detected(sim, ctx);
            }
        });
    }

    fn contain_order_all_to_idle(&mut self, owner: ObjectSlot) {
        let Some(ms) = self.world.objects.get(owner).and_then(|o| o.contain_slot) else {
            return;
        };
        let _ = self.dispatch_module(ms, |m, sim, ctx| {
            if let Some(contain) = m.as_contain_mut() {
                contain.order_all_passengers_to_idle(sim, ctx);
            }
        });
    }

    fn contain_order_all_to_hack_internet(&mut self, owner: ObjectSlot) {
        let Some(ms) = self.world.objects.get(owner).and_then(|o| o.contain_slot) else {
            return;
        };
        let _ = self.dispatch_module(ms, |m, sim, ctx| {
            if let Some(contain) = m.as_contain_mut() {
                contain.order_all_passengers_to_hack_internet(sim, ctx);
            }
        });
    }

    /// `orderAllPassengersToExit`. The contain module does not run meanwhile: a
    /// rider's exit state calls back into it.
    fn contain_order_all_to_exit(
        &mut self,
        owner: ObjectSlot,
        cmd_source: CommandSourceType,
        instantly: Bool,
    ) {
        for id in self.contain_items(owner) {
            let Some(rider) = self.world.objects.slot_by_id(id) else {
                continue;
            };
            if self.has_ai(rider) == FALSE {
                continue;
            }
            if instantly == FALSE {
                self.order_ai_exit(rider, owner, cmd_source);
            } else {
                self.command_ai(rider, AiCommandType::ExitInstantly, cmd_source, |s, p| {
                    p.obj = s.world.objects.id_of(owner)
                });
            }
        }
    }

    fn take_deferred_ops(&mut self, module: ModuleSlot) -> Vec<crate::arena::DeferredSelfOp> {
        self.world.modules.drain_deferred_ops(module)
    }

    fn ai_evacuate_instantly(&mut self, owner: ObjectSlot, cmd_source: CommandSourceType) {
        self.command_ai(owner, AiCommandType::EvacuateInstantly, cmd_source, |_, p| {
            p.int_value = TRUE as Int;
        });
    }

    fn order_ai_exit_instantly(
        &mut self,
        rider: ObjectSlot,
        container: ObjectSlot,
        cmd_source: CommandSourceType,
    ) {
        self.command_ai(rider, AiCommandType::ExitInstantly, cmd_source, |s, p| {
            p.obj = s.world.objects.id_of(container)
        });
    }

    fn set_experience_and_level(&mut self, owner: ObjectSlot, experience: Int) {
        let Some(tmpl_ov) = self
            .world
            .objects
            .get(owner)
            .map(|o| o.thing.template_override())
        else {
            return;
        };
        let tmpl = tmpl_ov
            .get_final(&self.rules.thing_factory)
            .cloned()
            .unwrap_or_default();
        let mut parent = ObjectExpParent {
            tmpl: &tmpl,
            killer_rel: Relationship::Neutral,
            level_change: None,
        };
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.experience_tracker
                .set_experience_and_level(&mut parent, experience, FALSE);
        }
        if let Some((old_lvl, new_lvl, fb)) = parent.level_change {
            self.veterancy_level_changed(owner, old_lvl, new_lvl, fb);
        }
    }

    fn ai_clear_goal_object(&mut self, owner: ObjectSlot) {
        if self.call_ai(owner, &AiCall::SetGoalObject(None)) {
            return;
        }
        if let Some(o) = self.world.objects.get_mut(owner) {
            o.ai_goal_object = None;
        }
    }

    fn ai_construct(&mut self, owner: ObjectSlot) {
        self.ai_choose_locomotor_set(owner, LocomotorSetType::Normal);
    }

    fn rebuild_hole_construct(
        &mut self,
        worker: ObjectSlot,
        what: ThingTemplateId,
        pos: &Coord3D,
        angle: Real,
        team: TeamId,
    ) -> Option<ObjectSlot> {
        crate::player::build_assistant::dozer_construct(self, worker, what, pos, angle, team, true)
    }

    fn ai_resume_construction(&mut self, builder: ObjectSlot, target: ObjectSlot) {
        let mut parms = crate::modules::update::ai_update::AiCommandParms::new(
            crate::modules::update::ai_update::AiCommandType::ResumeConstruction,
            CommandSourceType::FromAi,
        );
        parms.obj = self.world.objects.id_of(target);
        let _ = self.deliver_ai_command(builder, parms);
    }

    fn ai_transfer_attack(&mut self, owner: ObjectSlot, from: ObjectId, to: ObjectId) {
        let _ = self.call_ai(
            owner,
            &crate::modules::update::ai_update::AiCall::TransferAttack(from, to),
        );
    }

    fn ai_init_state_machine(&mut self, owner: ObjectSlot) {
        if self.world.objects.get(owner).is_none() {
            return;
        }
        // `AIStateMachine` owns three attack-move / follow-waypoint states that each build an
        // idle sub-machine, then enters its own default state: four `AIIdleState::onEnter`.
        for _ in 0..4 {
            let _ = self.rng_logic_int(0, AI_IDLE_COUNTDOWN_DELAY);
        }
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.ai_state_machine_ready = TRUE;
        }
    }

    fn ai_locomotor_distance_to_goal(&mut self, owner: ObjectSlot) -> Real {
        let Some(ms) = self.world.objects.get(owner).and_then(|o| o.ai_slot) else {
            return 0.0;
        };
        let resident = self
            .world
            .modules
            .payload(ms)
            .and_then(|m| m.ai_call_entry())
            .is_some();
        if !resident {
            return 0.0;
        }
        let ctx = self.world.modules.meta(ms).context(ms);
        crate::modules::update::ai_update::locomotor_distance_to_goal(self, ctx)
    }

    fn ai_next_mood_target(
        &mut self,
        owner: ObjectSlot,
        called_by_ai: Bool,
        called_during_idle: Bool,
    ) -> Option<ObjectSlot> {
        let ms = self.world.objects.get(owner)?.ai_slot?;
        self.world.modules.payload(ms)?.ai_call_entry()?;
        let ctx = self.world.modules.meta(ms).context(ms);
        let id = crate::modules::update::ai_update::next_mood_target(
            self,
            ctx,
            called_by_ai,
            called_during_idle,
        )?;
        self.world.objects.slot_by_id(id)
    }

    fn ai_choose_locomotor_set(&mut self, owner: ObjectSlot, set_type: LocomotorSetType) {
        if self.call_ai(owner, &AiCall::ChooseLocomotorSet(set_type)) {
            return;
        }
        let Some(obj) = self.world.objects.get(owner) else {
            return;
        };
        if obj.ai_locomotor_set == Some(set_type) {
            return;
        }
        let names: Vec<String> = obj
            .thing
            .template_override()
            .get_final(&self.rules.thing_factory)
            .map_or_else(Vec::new, |t| t.get_locomotor_set(set_type).to_vec());
        if names.is_empty() {
            return;
        }
        let frame = self.world.frame;
        let (layer, pos) = (obj.layer, *obj.thing.get_position());
        let mut locomotors: Vec<Locomotor> = Vec::new();
        for name in &names {
            let Some(tmpl) = self.rules.locomotor_store.find_by_name(name) else {
                continue;
            };
            locomotors.push(Locomotor::new(tmpl, &mut self.world.rng, frame));
        }
        // `chooseBestLocomotorForPosition`: the first that can move on the surfaces
        // at the object's spot; without a pathfind map, the first entry.
        let best = match self.pathfinder() {
            Some(p) => {
                let mask = p.locomotor_surfaces_at(layer, &pos);
                locomotors
                    .iter()
                    .position(|l| l.get_legal_surfaces() & mask != 0)
            }
            None => (!locomotors.is_empty()).then_some(0),
        };
        let current: Option<Box<Locomotor>> =
            best.map(|i| Box::new(locomotors.swap_remove(i)));
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.ai_has_locomotor = Bool::from(current.is_some());
            obj.ai_locomotor = current;
            obj.ai_locomotor_set = Some(set_type);
            obj.cur_locomotor_set = set_type;
        }
    }

    fn client(&mut self) -> &mut dyn ClientSink {
        self.client.as_mut()
    }

    fn resident_state_mut(&mut self, module: ModuleSlot) -> Option<&mut dyn std::any::Any> {
        self.world.modules.payload_mut(module)?.as_any_mut()
    }

    fn paths(&mut self) -> &mut dyn PathServices {
        self.paths.as_mut()
    }

    fn rng_client_int(&mut self, lo: Int, hi: Int) -> Int {
        self.world.rng.get_game_client_random_value(lo, hi)
    }

    fn body_evaluate_visual_condition(&mut self, owner: ObjectSlot) {
        if let Some(body) = self.world.objects.get(owner).and_then(|o| o.body_slot) {
            let _ = self.dispatch_module(body, |m, sim, ctx| {
                if let Some(body) = m.as_body_mut() {
                    body.evaluate_visual_condition(sim, ctx);
                }
            });
        }
    }

    fn player_on_structure_construction_complete(
        &mut self,
        structure: ObjectSlot,
        is_rebuild: Bool,
    ) {
        self.world.object_count_changed_frame = self.world.frame;
        self.remove_object_from_pathfind_map(structure);
        self.add_object_to_pathfind_map(structure);
        if is_rebuild == FALSE {
            self.record_structure_built(structure);
        }
        self.friend_adjust_power_for_player(structure, TRUE);
        if let Some((team, id)) = self.world.objects.get(structure).map(|o| (o.team_id, o.id)) {
            if let Some(player) = self.controlling_player(team) {
                if let Some(ai) = self.world.ai_players.get_mut(&player) {
                    ai.team_delay = 0;
                    ai.build_delay = 0;
                    self.world.pending_structures_produced.push((player, id));
                }
            }
        }
    }

    fn object_template_id(&self, owner: ObjectSlot) -> Option<ThingTemplateId> {
        self.world
            .objects
            .get(owner)?
            .thing
            .template_override()
            .get_non_overloaded_key()
    }

    fn set_object_construction_percent(&mut self, owner: ObjectSlot, percent: Real) {
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.construction_percent = percent;
        }
    }

    fn topple_object(
        &mut self,
        owner: ObjectSlot,
        direction: &Coord3D,
        speed: Real,
        options: UnsignedInt,
    ) {
        // `findModule("ToppleUpdate")`. A running module is not entered again.
        let Some(ms) = self.module_by_name(owner, "ToppleUpdate") else {
            return;
        };
        let _ = self.dispatch_module(ms, |m, sim, ctx| {
            if let Some(t) = m.as_topple_mut() {
                if t.is_able_to_be_toppled() != FALSE {
                    t.apply_toppling_force(sim, ctx, direction, speed, options);
                }
            }
        });
    }

    fn pathfinder_remove_object(&mut self, owner: ObjectSlot) {
        if let Some(id) = self.world.objects.id_of(owner) {
            self.world.pathfind_map_objects.remove(&id);
        }
        self.classify_on_pathfind_map(owner, false);
    }

    fn pathfinder_reclassify_rubble(&mut self, owner: ObjectSlot) {
        self.reclassify_rubble_on_pathfind_map(owner);
    }

    fn leave_ai_group(&mut self, owner: ObjectSlot) {
        if let Some(id) = self.world.objects.id_of(owner) {
            crate::ai::ai_group::leave_group(self, id);
        }
    }

    fn stop_all_bone_fx(&mut self, owner: ObjectSlot) {
        let key = self.rules.name_keys.name_to_key("BoneFXUpdate");
        let has_module = self.has_module_by_name_key(owner, key);
        if let (true, Some(id)) = (has_module, self.world.objects.id_of(owner)) {
            self.world.bone_fx_stops.push(id);
        }
        let slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors.iter().map(|&(s, _)| s).collect()
        });
        for ms in slots {
            let payload = self.world.modules.payload(ms);
            if payload.is_some_and(|p| p.module_name_key() == key) {
                let _ = self.dispatch_module(ms, |m, _, _| {
                    if let Some(update) = m.as_update_mut() {
                        update.stop_all_bone_fx();
                    }
                });
            }
        }
    }

    fn add_floating_money_text(&mut self, owner: ObjectSlot, pos: &Coord3D, amount: Int) {
        if let Some(id) = self.world.objects.id_of(owner) {
            self.world.floating_money_texts.push((id, *pos, amount));
        }
    }

    fn auto_deposit_boost_upgrade(&mut self, name: &str) -> Option<UpgradeMaskType> {
        if self.world.auto_deposit_boost_upgrade.is_none() {
            let mask = self
                .rules
                .upgrade_center
                .find_upgrade(name, &mut self.rules.name_keys)
                .map(|t| t.upgrade_mask().clone());
            self.world.auto_deposit_boost_upgrade = Some(mask);
        }
        self.world.auto_deposit_boost_upgrade.clone().flatten()
    }
}

/// Lightweight [`SimApi`] wrapper used in standalone Gate V2 module tests.
pub struct MockSimApi {
    pub ctx: SimContext,
}

impl Default for MockSimApi {
    fn default() -> Self {
        Self::new()
    }
}

impl MockSimApi {
    pub fn new() -> Self {
        Self {
            ctx: SimContext::new(),
        }
    }
}

impl SimView for MockSimApi {
    fn shared_ai_seams(&self) -> SharedAiSeams {
        self.ctx.shared_ai_seams()
    }
    fn cur_locomotor(&self, owner: ObjectSlot) -> Option<&Locomotor> {
        self.ctx.cur_locomotor(owner)
    }
    fn module_owner_id(&self, module: ModuleSlot) -> Option<ObjectId> {
        self.ctx.module_owner_id(module)
    }
    fn ai_goal_of(&self, owner: ObjectSlot) -> (Option<ObjectId>, Coord3D) {
        self.ctx.ai_goal_of(owner)
    }
    fn would_like_to_collide(&self, crate_slot: ObjectSlot, other: ObjectSlot) -> bool {
        self.ctx.would_like_to_collide(crate_slot, other)
    }
    fn would_like_to_collide_as(
        &self,
        crate_slot: ObjectSlot,
        other: ObjectSlot,
        pick: fn(&dyn CollideFacet) -> Bool,
    ) -> bool {
        self.ctx.would_like_to_collide_as(crate_slot, other, pick)
    }
    fn object_shroud_status(&self, owner: ObjectSlot, player_index: Int) -> ObjectShroud {
        self.ctx.object_shroud_status(owner, player_index)
    }
    fn find_special_power_module_of_type(
        &self,
        owner: ObjectSlot,
        power: SpecialPowerType,
    ) -> Option<ModuleSlot> {
        self.ctx.find_special_power_module_of_type(owner, power)
    }
    fn team_members_of(&self, team: TeamId) -> Vec<ObjectSlot> {
        self.ctx.team_members_of(team)
    }
    fn object_jet_ai(&self, owner: ObjectSlot) -> Option<JetAiState> {
        self.ctx.object_jet_ai(owner)
    }

    fn ai_turret_for_cur_weapon(&self, owner: ObjectSlot) -> WhichTurretType {
        self.ctx.ai_turret_for_cur_weapon(owner)
    }

    fn ai_turret_in_natural_position(&self, owner: ObjectSlot, turret: WhichTurretType) -> Bool {
        self.ctx.ai_turret_in_natural_position(owner, turret)
    }

    fn player_battle_plans(&self, player: Int) -> Option<&PlayerBattlePlans> {
        self.ctx.player_battle_plans(player)
    }

    fn draw_icon_ui(&self) -> Bool {
        self.ctx.draw_icon_ui()
    }

    fn horde_member_state(&self, owner: ObjectSlot) -> Option<Bool> {
        self.ctx.horde_member_state(owner)
    }

    fn contain_apparent_controlling_player(&self, container: ObjectSlot, observer: Int) -> Option<Int> {
        self.ctx.contain_apparent_controlling_player(container, observer)
    }

    fn thing_template_exists(&self, name: &str) -> Bool {
        self.ctx.thing_template_exists(name)
    }

    fn spawn_closest_slave(&self, owner: ObjectSlot, pos: &Coord3D) -> Option<Option<ObjectSlot>> {
        self.ctx.spawn_closest_slave(owner, pos)
    }

    fn contain_closest_rider(
        &self,
        owner: ObjectSlot,
        pos: &Coord3D,
    ) -> Option<Option<ObjectSlot>> {
        self.ctx.contain_closest_rider(owner, pos)
    }

    fn slaved_is_self_tasking(&self, owner: ObjectSlot) -> Bool {
        self.ctx.slaved_is_self_tasking(owner)
    }

    fn ai_is_busy(&self, owner: ObjectSlot) -> Bool {
        self.ctx.ai_is_busy(owner)
    }

    fn ai_is_idle(&self, owner: ObjectSlot) -> Bool {
        self.ctx.ai_is_idle(owner)
    }

    fn ai_cur_locomotor_preferred_height(&self, owner: ObjectSlot) -> Option<Real> {
        self.ctx.ai_cur_locomotor_preferred_height(owner)
    }

    fn terrain_extent(&self) -> Region3D {
        self.ctx.terrain_extent()
    }

    fn ai_path_destination(&self, owner: ObjectSlot) -> Option<Coord3D> {
        self.ctx.ai_path_destination(owner)
    }

    fn object_is_able_to_attack(&self, owner: ObjectSlot) -> Bool {
        self.ctx.object_is_able_to_attack(owner)
    }

    fn object_has_client_update(&self, owner: ObjectSlot, name: &str) -> Bool {
        self.ctx.object_has_client_update(owner, name)
    }

    fn ai_is_moving(&self, owner: ObjectSlot) -> Bool {
        self.ctx.ai_is_moving(owner)
    }

    fn spawn_may_self_task_ai(&self, owner: ObjectSlot, max_self_taskers_ratio: Real) -> Option<Bool> {
        self.ctx.spawn_may_self_task_ai(owner, max_self_taskers_ratio)
    }

    fn ai_current_state_id(&self, owner: ObjectSlot) -> Int {
        self.ctx.ai_current_state_id(owner)
    }

    fn ai_attack_priority(&self, owner: ObjectSlot, victim: ObjectSlot) -> Option<Int> {
        self.ctx.ai_attack_priority(owner, victim)
    }

    fn find_special_ability_update(&self, owner: ObjectSlot, power_type: SpecialPowerType) -> Option<ModuleSlot> {
        self.ctx.find_special_ability_update(owner, power_type)
    }

    fn special_ability_is_active(&self, module: ModuleSlot) -> Bool {
        self.ctx.special_ability_is_active(module)
    }

    fn has_countermeasures(&self, object: ObjectSlot) -> Bool {
        self.ctx.has_countermeasures(object)
    }

    fn special_ability_charges(&self, module: ModuleSlot, producer: ObjectId) -> Option<(UnsignedInt, UnsignedInt, bool)> {
        self.ctx.special_ability_charges(module, producer)
    }

    fn scripted_action_answer(&self, actor: ObjectSlot, target: ObjectSlot, query: ActionQuery) -> Option<Bool> {
        self.ctx.scripted_action_answer(actor, target, query)
    }

    fn is_clear_line_of_sight(&self, owner: ObjectSlot, other: ObjectSlot) -> Bool {
        self.ctx.is_clear_line_of_sight(owner, other)
    }

    fn is_in_range_bounding_2d(&self, owner: ObjectSlot, target: ObjectSlot, radius: Real) -> Bool {
        self.ctx.is_in_range_bounding_2d(owner, target, radius)
    }

    fn find_objects_near_to_far(&self, center: &Coord3D, radius: Real) -> Vec<ObjectSlot> {
        self.ctx.find_objects_near_to_far(center, radius)
    }

    fn closest_object_from(&self, owner: ObjectSlot, radius: Real, rule: DistanceCalculationType, filter: &mut dyn FnMut(ObjectSlot) -> bool) -> Option<ObjectSlot> {
        self.ctx.closest_object_from(owner, radius, rule, filter)
    }

    fn objects_near_to_far_at(&self, pos: &Coord3D, radius: Real, rule: DistanceCalculationType, filter: &mut dyn FnMut(ObjectSlot) -> bool) -> Vec<ObjectSlot> {
        self.ctx.objects_near_to_far_at(pos, radius, rule, filter)
    }

    fn objects_from_near_to_far(&self, owner: ObjectSlot, radius: Real, rule: DistanceCalculationType, filter: &mut dyn FnMut(ObjectSlot) -> bool) -> Vec<ObjectSlot> {
        self.ctx.objects_from_near_to_far(owner, radius, rule, filter)
    }

    fn closest_object_to_position(&self, pos: &Coord3D, radius: Real, rule: DistanceCalculationType, filter: &mut dyn FnMut(ObjectSlot) -> bool) -> Option<ObjectSlot> {
        self.ctx.closest_object_to_position(pos, radius, rule, filter)
    }

    fn spawn_slaves_use_weapon_against_target(&self, owner: ObjectSlot, attack_type: UnsignedInt, victim: Option<ObjectSlot>, pos: &Coord3D, cmd_source: CommandSourceType) -> Option<CanAttackResult> {
        self.ctx.spawn_slaves_use_weapon_against_target(owner, attack_type, victim, pos, cmd_source)
    }

    fn attack_view_blocked(&self, owner: ObjectSlot, from: &Coord3D, victim: Option<ObjectSlot>, to: &Coord3D) -> bool {
        self.ctx.attack_view_blocked(owner, from, victim, to)
    }

    fn adjust_aircraft_target(&self, source: ObjectSlot, in_range: &mut dyn FnMut(&Coord3D) -> Bool, dest: &mut Coord3D) {
        self.ctx.adjust_aircraft_target(source, in_range, dest);
    }

    fn find_closest_team_object_of_kind(&self, center: &Coord3D, radius: Real, kind: KindOfType, team_id: TeamId) -> Option<ObjectSlot> {
        self.ctx.find_closest_team_object_of_kind(center, radius, kind, team_id)
    }

    fn object_has_template_module(&self, owner: ObjectSlot, name: &str) -> Bool {
        self.ctx.object_has_template_module(owner, name)
    }

    fn lifetime_die_frame(&self, owner: ObjectSlot) -> Option<UnsignedInt> {
        self.ctx.lifetime_die_frame(owner)
    }

    fn command_set_button(&self, set_name: &str, index: usize) -> Option<CommandButtonId> {
        self.ctx.command_set_button(set_name, index)
    }

    fn object_command_set_string(&self, owner: ObjectSlot) -> String {
        self.ctx.object_command_set_string(owner)
    }

    fn able_to_attack_specific_object(&self, owner: ObjectSlot, attack_type: UnsignedInt, target: ObjectSlot, cmd_source: CommandSourceType) -> CanAttackResult {
        self.ctx.able_to_attack_specific_object(owner, attack_type, target, cmd_source)
    }

    fn able_to_use_weapon_against_target(&self, owner: ObjectSlot, attack_type: UnsignedInt, victim: Option<ObjectSlot>, pos: &Coord3D, cmd_source: CommandSourceType) -> CanAttackResult {
        self.ctx.able_to_use_weapon_against_target(owner, attack_type, victim, pos, cmd_source)
    }

    fn frame(&self) -> UnsignedInt {
        self.ctx.frame()
    }

    fn frame_objects_changed_trigger_areas(&self) -> UnsignedInt {
        self.ctx.frame_objects_changed_trigger_areas()
    }

    fn rules(&self) -> &RulesRegistry {
        self.ctx.rules()
    }

    fn module_data(&self, id: ModuleDataId) -> Option<&dyn ModuleData> {
        self.ctx.module_data(id)
    }

    fn find_object(&self, id: ObjectId) -> Option<ObjectSlot> {
        self.ctx.find_object(id)
    }

    fn object(&self, slot: ObjectSlot) -> Option<&ObjectRecord> {
        self.ctx.object(slot)
    }

    fn module_sidecar(&self, slot: ModuleSlot) -> ModuleSidecar {
        self.ctx.module_sidecar(slot)
    }

    fn terrain(&self) -> &dyn ThingTerrainAccess {
        self.ctx.terrain()
    }

    fn get_wake_frame(&self, slot: ModuleSlot) -> UpdateSleepTime {
        self.ctx.get_wake_frame(slot)
    }

    fn module_schedule(&self, slot: ModuleSlot) -> Option<crate::scheduler::UpdateModuleScheduleState> {
        self.ctx.module_schedule(slot)
    }

    fn get_subdual_damage_heal_rate(&self, owner: ObjectSlot) -> UnsignedInt {
        self.ctx.get_subdual_damage_heal_rate(owner)
    }

    fn get_subdual_damage_heal_amount(&self, owner: ObjectSlot) -> Real {
        self.ctx.get_subdual_damage_heal_amount(owner)
    }

    fn has_any_subdual_damage(&self, owner: ObjectSlot) -> Bool {
        self.ctx.has_any_subdual_damage(owner)
    }

    fn player_relationship(&self, a: ObjectSlot, b: ObjectSlot) -> Relationship {
        self.ctx.player_relationship(a, b)
    }

    fn player_has_science(&self, team_id: TeamId, science: ScienceType) -> Bool {
        self.ctx.player_has_science(team_id, science)
    }

    fn player_is_preorder(&self, team_id: TeamId) -> Bool {
        self.ctx.player_is_preorder(team_id)
    }

    fn weapon_bonus_condition_flags(&self, owner: ObjectSlot) -> UnsignedInt {
        self.ctx.weapon_bonus_condition_flags(owner)
    }

    fn is_reload_time_shared(&self, owner: ObjectSlot) -> Bool {
        self.ctx.is_reload_time_shared(owner)
    }

    fn weapon_barrel_count(&self, owner: ObjectSlot, wslot: WeaponSlotType) -> Int {
        self.ctx.weapon_barrel_count(owner, wslot)
    }

    fn last_shot_fired_frame(&self, owner: ObjectSlot) -> UnsignedInt {
        self.ctx.last_shot_fired_frame(owner)
    }

    fn player_completed_upgrades(&self, team_id: TeamId) -> UpgradeMaskType {
        self.ctx.player_completed_upgrades(team_id)
    }

    fn player_has_upgrade(&self, team_id: TeamId, mask: &UpgradeMaskType) -> Bool {
        self.ctx.player_has_upgrade(team_id, mask)
    }

    fn adjust_damage_by_armor(
        &self,
        target: ObjectSlot,
        armor_set_flags: &ArmorSetFlags,
        damage_type: DamageType,
        amount: Real,
    ) -> Real {
        self.ctx
            .adjust_damage_by_armor(target, armor_set_flags, damage_type, amount)
    }

    fn ai_enable_repulsors(&self) -> Bool {
        self.ctx.ai_enable_repulsors()
    }

    fn has_module_by_name_key(&self, owner: ObjectSlot, mod_name_key: NameKeyType) -> bool {
        self.ctx.has_module_by_name_key(owner, mod_name_key)
    }

    fn object_would_ignite(&self, owner: ObjectSlot) -> Bool {
        self.ctx.object_would_ignite(owner)
    }

    fn closest_would_ignite_object(&self, owner: ObjectSlot, range: Real) -> Option<ObjectSlot> {
        self.ctx.closest_would_ignite_object(owner, range)
    }

    fn player_money(&self, team_id: TeamId) -> UnsignedInt {
        self.ctx.player_money(team_id)
    }

    fn player_is_human(&self, team_id: TeamId) -> Bool {
        self.ctx.player_is_human(team_id)
    }

    fn player_ai_base_center(&self, team_id: TeamId) -> Option<Coord3D> {
        self.ctx.player_ai_base_center(team_id)
    }

    fn is_neutral_controlled(&self, owner: ObjectSlot) -> Bool {
        self.ctx.is_neutral_controlled(owner)
    }

    fn object_is_kind_of(&self, owner: ObjectSlot, kindof: KindOfType) -> Bool {
        self.ctx.object_is_kind_of(owner, kindof)
    }

    fn object_is_kind_of_multi(
        &self,
        owner: ObjectSlot,
        must_be_set: &KindOfMaskType,
        must_be_clear: &KindOfMaskType,
    ) -> Bool {
        self.ctx
            .object_is_kind_of_multi(owner, must_be_set, must_be_clear)
    }

    fn object_veterancy_level(&self, owner: ObjectSlot) -> VeterancyLevel {
        self.ctx.object_veterancy_level(owner)
    }

    fn object_health_ratio(&self, owner: ObjectSlot) -> Real {
        self.ctx.object_health_ratio(owner)
    }

    fn object_health(&self, owner: ObjectSlot) -> Real {
        self.ctx.object_health(owner)
    }

    fn object_body_damage_state(&self, owner: ObjectSlot) -> BodyDamageType {
        self.ctx.object_body_damage_state(owner)
    }

    fn stealth_is_temporary_grant(&self, owner: ObjectSlot) -> Bool {
        self.ctx.stealth_is_temporary_grant(owner)
    }

    fn dock_is_open(&self, owner: ObjectSlot) -> Bool {
        self.ctx.dock_is_open(owner)
    }

    fn player_is_playable_side(&self, team_id: TeamId) -> Bool {
        self.ctx.player_is_playable_side(team_id)
    }

    fn object_max_health(&self, owner: ObjectSlot) -> Real {
        self.ctx.object_max_health(owner)
    }

    fn object_previous_health(&self, owner: ObjectSlot) -> Real {
        self.ctx.object_previous_health(owner)
    }

    fn object_current_subdual_damage(&self, owner: ObjectSlot) -> Real {
        self.ctx.object_current_subdual_damage(owner)
    }

    fn object_has_upgrade(&self, owner: ObjectSlot, mask: &UpgradeMaskType) -> Bool {
        self.ctx.object_has_upgrade(owner, mask)
    }

    fn object_can_crush(&self, crusher: ObjectSlot, victim: ObjectSlot) -> Bool {
        self.ctx.object_can_crush(crusher, victim)
    }

    fn object_is_above_terrain(&self, owner: ObjectSlot) -> Bool {
        self.ctx.object_is_above_terrain(owner)
    }

    fn object_has_ai(&self, owner: ObjectSlot) -> Bool {
        self.ctx.object_has_ai(owner)
    }

    fn object_ai_goal_object(&self, owner: ObjectSlot) -> Option<ObjectSlot> {
        self.ctx.object_ai_goal_object(owner)
    }

    fn find_objects_in_range(&self, center: &Coord3D, radius: Real) -> Vec<ObjectSlot> {
        self.ctx.find_objects_in_range(center, radius)
    }

    fn estimate_object_damage(&self, owner: ObjectSlot, damage: &DamageInfo) -> Real {
        self.ctx.estimate_object_damage(owner, damage)
    }

    fn spawn_slave_count(&self, owner: ObjectSlot) -> Option<Int> {
        self.ctx.spawn_slave_count(owner)
    }

    fn consecutive_shots_at_target(&self, owner: ObjectSlot, victim: Option<ObjectSlot>) -> Int {
        self.ctx.consecutive_shots_at_target(owner, victim)
    }

    fn find_potential_collisions(
        &self,
        pos: &Coord3D,
        geom: &GeometryInfo,
        angle: Real,
        use_2d: Bool,
    ) -> Vec<ObjectSlot> {
        self.ctx.find_potential_collisions(pos, geom, angle, use_2d)
    }

    fn ai_is_clearing_mines(&self, owner: ObjectSlot) -> Bool {
        self.ctx.ai_is_clearing_mines(owner)
    }

    fn find_objects_in_range_of(&self, owner: ObjectSlot, radius: Real) -> Vec<ObjectSlot> {
        self.ctx.find_objects_in_range_of(owner, radius)
    }

    fn find_objects_in_range_bounding_sphere_3d(
        &self,
        owner: ObjectSlot,
        radius: Real,
    ) -> Vec<ObjectSlot> {
        self.ctx
            .find_objects_in_range_bounding_sphere_3d(owner, radius)
    }

    fn find_objects_in_range_bounding_sphere_2d_at(
        &self,
        pos: &Coord3D,
        radius: Real,
    ) -> Vec<ObjectSlot> {
        self.ctx.find_objects_in_range_bounding_sphere_2d_at(pos, radius)
    }

    fn find_objects_in_range_bounding_sphere_3d_at(
        &self,
        pos: &Coord3D,
        radius: Real,
    ) -> Vec<ObjectSlot> {
        self.ctx.find_objects_in_range_bounding_sphere_3d_at(pos, radius)
    }

    fn find_special_power_module(
        &self,
        owner: ObjectSlot,
        template_id: UnsignedInt,
    ) -> Option<ModuleSlot> {
        self.ctx.find_special_power_module(owner, template_id)
    }

    fn special_power_uses_delay(&self) -> Bool {
        self.ctx.special_power_uses_delay()
    }

    fn player_energy_production(&self, team_id: TeamId) -> Int {
        self.ctx.player_energy_production(team_id)
    }

    fn player_radar_counts(&self, team_id: TeamId) -> (Int, Int) {
        self.ctx.player_radar_counts(team_id)
    }

    fn production_cost_change(&self, team_id: TeamId, kindof: &KindOfMaskType) -> Real {
        self.ctx.production_cost_change(team_id, kindof)
    }

    fn world_object_slots(&self) -> Vec<ObjectSlot> {
        self.ctx.world_object_slots()
    }

    fn view_party(&self, owner: ObjectSlot) -> Option<crate::pathfinder::ViewParty> {
        self.ctx.view_party(owner)
    }
    fn object_is_significantly_above_terrain(&self, owner: ObjectSlot) -> Bool {
        self.ctx.object_is_significantly_above_terrain(owner)
    }

    fn player_is_active(&self, team_id: TeamId) -> Bool {
        self.ctx.player_is_active(team_id)
    }

    fn player_bounty_percent(&self, team_id: TeamId) -> Real {
        self.ctx.player_bounty_percent(team_id)
    }

    fn object_is_trainable(&self, owner: ObjectSlot) -> Bool {
        self.ctx.object_is_trainable(owner)
    }

    fn object_crusher_level(&self, owner: ObjectSlot) -> Int {
        self.ctx.object_crusher_level(owner)
    }

    fn object_crushable_level(&self, owner: ObjectSlot) -> Int {
        self.ctx.object_crushable_level(owner)
    }

    fn contain_count(&self, owner: ObjectSlot) -> UnsignedInt {
        self.ctx.contain_count(owner)
    }

    fn contain_max(&self, owner: ObjectSlot) -> Int {
        self.ctx.contain_max(owner)
    }

    fn is_valid_container_for(
        &self,
        container: ObjectSlot,
        obj: ObjectSlot,
        check_capacity: Bool,
    ) -> Bool {
        self.ctx
            .is_valid_container_for(container, obj, check_capacity)
    }

    fn tunnel_tracker(&self, player_index: Int) -> Option<&TunnelTrackerState> {
        self.ctx.tunnel_tracker(player_index)
    }

    fn max_tunnel_capacity(&self) -> Int {
        self.ctx.max_tunnel_capacity()
    }

    fn object_last_damage(&self, owner: ObjectSlot) -> Option<(ObjectId, UnsignedInt)> {
        self.ctx.object_last_damage(owner)
    }

    fn object_last_damage_had_no_effect(&self, owner: ObjectSlot) -> Bool {
        self.ctx.object_last_damage_had_no_effect(owner)
    }

    fn team_stored_target(&self, owner: ObjectSlot) -> Option<ObjectId> {
        self.ctx.team_stored_target(owner)
    }

    fn cave_tracker(&self, cave_index: Int) -> Option<&TunnelTrackerState> {
        self.ctx.cave_tracker(cave_index)
    }

    fn cave_can_switch_index(&self, old_index: Int, new_index: Int) -> Bool {
        self.ctx.cave_can_switch_index(old_index, new_index)
    }

    fn bridge_is_passable(&self, bridge_id: ObjectId) -> Bool {
        self.ctx.bridge_is_passable(bridge_id)
    }

    fn bridge_attack_points_of(&self, bridge_id: ObjectId) -> Option<[Coord3D; 2]> {
        self.ctx.bridge_attack_points_of(bridge_id)
    }

    fn neutral_team_id(&self) -> TeamId {
        self.ctx.neutral_team_id()
    }

    fn player_index(&self, team_id: TeamId) -> Int {
        self.ctx.player_index(team_id)
    }

    fn partition_distance_squared(
        &self,
        owner: ObjectSlot,
        other: Option<ObjectSlot>,
        pos: &Coord3D,
        rule: DistanceCalculationType,
    ) -> Real {
        self.ctx.partition_distance_squared(owner, other, pos, rule)
    }

    fn damage_candidates(&self, pos: &Coord3D, radius: Real) -> Vec<(ObjectSlot, Real)> {
        self.ctx.damage_candidates(pos, radius)
    }

    fn projectile_launcher_id(&self, projectile: ObjectSlot) -> Option<ObjectId> {
        self.ctx.projectile_launcher_id(projectile)
    }

    fn team_common_target(&self, owner: ObjectSlot) -> Option<ObjectId> {
        self.ctx.team_common_target(owner)
    }

    fn attack_priority_set(&self, name: &str) -> Option<&crate::ai::ai::AttackPriorityInfo> {
        self.ctx.attack_priority_set(name)
    }

    fn team_keeps_common_target(&self, owner: ObjectSlot) -> Bool {
        self.ctx.team_keeps_common_target(owner)
    }

    fn player_units_should_hunt(&self, owner: ObjectSlot) -> Bool {
        self.ctx.player_units_should_hunt(owner)
    }

    fn player_difficulty_of(&self, owner: ObjectSlot) -> Int {
        self.ctx.player_difficulty_of(owner)
    }

    fn object_is_clear_of_shroud(&self, owner: ObjectSlot, player_index: Int) -> Bool {
        self.ctx.object_is_clear_of_shroud(owner, player_index)
    }

    fn player_mask(&self, team_id: TeamId) -> UnsignedShort {
        self.ctx.player_mask(team_id)
    }

    fn ai_is_in_dead_state(&self, owner: ObjectSlot) -> Bool {
        self.ctx.ai_is_in_dead_state(owner)
    }

    fn object_ai_enter_target(&self, owner: ObjectSlot) -> Option<ObjectSlot> {
        self.ctx.object_ai_enter_target(owner)
    }

    fn object_height_above_terrain(&self, owner: ObjectSlot) -> Real {
        self.ctx.object_height_above_terrain(owner)
    }

    fn slow_death_scale(&self) -> Real {
        self.ctx.slow_death_scale()
    }

    fn hulk_max_lifetime_override(&self) -> Int {
        self.ctx.hulk_max_lifetime_override()
    }

    fn physics_last_collidee(&self, owner: ObjectSlot) -> ObjectId {
        self.ctx.physics_last_collidee(owner)
    }

    fn object_has_drawable(&self, owner: ObjectSlot) -> Bool {
        self.ctx.object_has_drawable(owner)
    }

    fn local_player_index(&self) -> Int {
        self.ctx.local_player_index()
    }

    fn production_can_make_unit(&self, builder: ObjectSlot, tmpl: ThingTemplateId, own: Option<&dyn ProductionFacet>) -> CanMakeType {
        self.ctx.production_can_make_unit(builder, tmpl, own)
    }

    fn unit_cost_to_build(&self, team_id: TeamId, tmpl: ThingTemplateId) -> Int {
        self.ctx.unit_cost_to_build(team_id, tmpl)
    }

    fn unit_time_to_build(&self, team_id: TeamId, tmpl: ThingTemplateId) -> Int {
        self.ctx.unit_time_to_build(team_id, tmpl)
    }

    fn player_allowed_to_build(&self, team_id: TeamId, tmpl: ThingTemplateId) -> Bool {
        self.ctx.player_allowed_to_build(team_id, tmpl)
    }

    fn can_produce_upgrade(&self, owner: ObjectSlot, upgrade: NameKeyType) -> Bool {
        self.ctx.can_produce_upgrade(owner, upgrade)
    }

    fn affected_by_upgrade(&self, owner: ObjectSlot, upgrade: NameKeyType) -> Bool {
        self.ctx.affected_by_upgrade(owner, upgrade)
    }

    fn player_has_upgrade_in_production(&self, team_id: TeamId, mask: &UpgradeMaskType) -> Bool {
        self.ctx.player_has_upgrade_in_production(team_id, mask)
    }

    fn parking_door_requirement(&self, owner: ObjectSlot, tmpl: ThingTemplateId) -> (Bool, Bool) {
        self.ctx.parking_door_requirement(owner, tmpl)
    }

    fn object_has_exit_interface(&self, owner: ObjectSlot) -> Bool {
        self.ctx.object_has_exit_interface(owner)
    }

    fn player_default_team(&self, team_id: TeamId) -> TeamId {
        self.ctx.player_default_team(team_id)
    }

    fn player_is_skirmish_ai(&self, team_id: TeamId) -> Bool {
        self.ctx.player_is_skirmish_ai(team_id)
    }

    fn team_relationship_to_player(&self, team_id: TeamId, player_index: Int) -> Relationship {
        self.ctx.team_relationship_to_player(team_id, player_index)
    }

    fn team_relationship(&self, this: TeamId, that: TeamId) -> Relationship {
        self.ctx.team_relationship(this, that)
    }

    fn team_to_player_relationship(&self, this: TeamId, player_index: Int) -> Relationship {
        self.ctx.team_to_player_relationship(this, player_index)
    }

    fn player_to_team_relationship(&self, from_player: Int, that: TeamId) -> Relationship {
        self.ctx.player_to_team_relationship(from_player, that)
    }

    fn contain_is_special_zero_slot(&self, owner: ObjectSlot) -> Bool {
        self.ctx.contain_is_special_zero_slot(owner)
    }

    fn contain_is_bustable(&self, owner: ObjectSlot) -> Bool {
        self.ctx.contain_is_bustable(owner)
    }

    fn contain_is_enclosing_container_for(&self, owner: ObjectSlot, rider: ObjectSlot) -> Bool {
        self.ctx.contain_is_enclosing_container_for(owner, rider)
    }

    fn bridge_tower_id(&self, owner: ObjectSlot, tower_type: BridgeTowerType) -> Option<ObjectId> {
        self.ctx.bridge_tower_id(owner, tower_type)
    }

    fn find_bridge_at(&self, pos: &Coord3D) -> Option<crate::terrain::Bridge> {
        self.ctx.find_bridge_at(pos)
    }

    fn bridge_scaffold_motion(&self, owner: ObjectSlot) -> Option<ScaffoldTargetMotion> {
        self.ctx.bridge_scaffold_motion(owner)
    }

    fn contain_is_special_overlord_style(&self, owner: ObjectSlot) -> Bool {
        self.ctx.contain_is_special_overlord_style(owner)
    }

    fn contain_items(&self, owner: ObjectSlot) -> Vec<ObjectId> {
        self.ctx.contain_items(owner)
    }

    fn contain_module(&self, owner: ObjectSlot) -> Option<(&dyn BehaviorModule, ModuleContext)> {
        self.ctx.contain_module(owner)
    }

    fn contain_is_passenger_allowed_to_fire(&self, owner: ObjectSlot, id: ObjectId) -> Bool {
        self.ctx.contain_is_passenger_allowed_to_fire(owner, id)
    }

    fn exit_rally_point(&self, owner: ObjectSlot) -> Option<Coord3D> {
        self.ctx.exit_rally_point(owner)
    }

    fn exit_use_spawn_rally_point(&self, owner: ObjectSlot) -> Bool {
        self.ctx.exit_use_spawn_rally_point(owner)
    }

    fn has_physics(&self, owner: ObjectSlot) -> Bool {
        self.ctx.has_physics(owner)
    }

    fn physics_velocity(&self, owner: ObjectSlot) -> Coord3D {
        self.ctx.physics_velocity(owner)
    }

    fn physics_mass(&self, owner: ObjectSlot) -> Real {
        self.ctx.physics_mass(owner)
    }

    fn physics_center_of_mass_offset(&self, owner: ObjectSlot) -> Real {
        self.ctx.physics_center_of_mass_offset(owner)
    }

    fn object_crushed_ends(&self, owner: ObjectSlot) -> (Bool, Bool) {
        self.ctx.object_crushed_ends(owner)
    }

    fn contain_items_for_mass(&self, owner: ObjectSlot) -> Vec<ObjectId> {
        self.ctx.contain_items_for_mass(owner)
    }

    fn ai_ignored_obstacle_id(&self, owner: ObjectSlot) -> ObjectId {
        self.ctx.ai_ignored_obstacle_id(owner)
    }

    fn carrier_deck_height(&self, owner: ObjectSlot) -> Real {
        self.ctx.carrier_deck_height(owner)
    }

    fn has_ai(&self, owner: ObjectSlot) -> Bool {
        self.ctx.has_ai(owner)
    }

    fn ai_free_to_exit(&self, owner: ObjectSlot) -> Bool {
        self.ctx.ai_free_to_exit(owner)
    }

    fn ai_current_victim(&self, owner: ObjectSlot) -> Option<ObjectSlot> {
        self.ctx.ai_current_victim(owner)
    }

    fn ai_current_victim_pos(&self, owner: ObjectSlot) -> Option<Coord3D> {
        self.ctx.ai_current_victim_pos(owner)
    }

    fn ai_has_cur_locomotor(&self, owner: ObjectSlot) -> Bool {
        self.ctx.ai_has_cur_locomotor(owner)
    }

    fn valid_movement_terrain(
        &self,
        layer: PathfindLayerEnum,
        rider: ObjectSlot,
        pos: &Coord3D,
    ) -> Bool {
        self.ctx.valid_movement_terrain(layer, rider, pos)
    }

    fn pathfinder(&self) -> Option<&crate::pathfinder::Pathfinder> {
        self.ctx.pathfinder()
    }

    fn pathfind_cell_type(
        &self,
        layer: PathfindLayerEnum,
        cell_x: Int,
        cell_y: Int,
    ) -> PathfindCellType {
        self.ctx.pathfind_cell_type(layer, cell_x, cell_y)
    }

    fn get_layer_for_destination(&self, pos: &Coord3D) -> PathfindLayerEnum {
        self.ctx.get_layer_for_destination(pos)
    }

    fn get_layer_height(&self, x: Real, y: Real, layer: PathfindLayerEnum) -> Real {
        self.ctx.get_layer_height(x, y, layer)
    }

    fn object_transform(&self, owner: ObjectSlot) -> Option<Matrix3D> {
        self.ctx.object_transform(owner)
    }

    fn object_orientation(&self, owner: ObjectSlot) -> Option<Real> {
        self.ctx.object_orientation(owner)
    }

    fn object_layer(&self, owner: ObjectSlot) -> Option<PathfindLayerEnum> {
        self.ctx.object_layer(owner)
    }

    fn pathfinder_snap_position(&self, owner: ObjectSlot, pos: &mut Coord3D) {
        self.ctx.pathfinder_snap_position(owner, pos);
    }

    fn ai_context(&self, owner: ObjectSlot) -> Option<ModuleContext> {
        self.ctx.ai_context(owner)
    }

    fn ai_path_view(&self, owner: ObjectSlot) -> Option<crate::pathfinder::AdjustUnit> {
        self.ctx.ai_path_view(owner)
    }

    fn path_units(&self) -> &dyn crate::pathfinder::PathUnits {
        self.ctx.path_units()
    }

    fn tall_buildings(&self) -> &dyn crate::pathfinder::TallBuildings {
        self.ctx.tall_buildings()
    }

    fn ai_is_doing_ground_movement(&self, owner: ObjectSlot) -> Bool {
        self.ctx.ai_is_doing_ground_movement(owner)
    }

    fn pristine_bone_transforms(&self, owner: ObjectSlot, bone_prefix: &str) -> Vec<Matrix3D> {
        self.ctx.pristine_bone_transforms(owner, bone_prefix)
    }

    fn pristine_bone_transforms_indexed(
        &self,
        owner: ObjectSlot,
        bone_prefix: &str,
        start_index: Int,
        max_bones: usize,
    ) -> Vec<Matrix3D> {
        self.ctx
            .pristine_bone_transforms_indexed(owner, bone_prefix, start_index, max_bones)
    }

    fn garrison_fire_point_bones(
        &self,
        owner: ObjectSlot,
        damage: Option<ModelConditionFlagType>,
        max_bones: usize,
    ) -> Vec<Matrix3D> {
        self.ctx.garrison_fire_point_bones(owner, damage, max_bones)
    }

    fn garrison_station_bones(&self, owner: ObjectSlot, max_bones: usize) -> Vec<Matrix3D> {
        self.ctx.garrison_station_bones(owner, max_bones)
    }

    fn contain_best_garrison_position(
        &self,
        container: ObjectSlot,
        target: &Coord3D,
    ) -> Option<Coord3D> {
        self.ctx.contain_best_garrison_position(container, target)
    }

    fn get_highest_layer_for_destination(
        &self,
        pos: &Coord3D,
        only_healthy_bridges: Bool,
    ) -> PathfindLayerEnum {
        self.ctx
            .get_highest_layer_for_destination(pos, only_healthy_bridges)
    }

    fn object_vision_range(&self, owner: ObjectSlot) -> Real {
        self.ctx.object_vision_range(owner)
    }

    fn object_shroud_clearing_range(&self, owner: ObjectSlot) -> Real {
        self.ctx.object_shroud_clearing_range(owner)
    }

    fn object_shroud_range(&self, owner: ObjectSlot) -> Real {
        self.ctx.object_shroud_range(owner)
    }

    fn stealth_params(&self, owner: ObjectSlot) -> Option<StealthParams> {
        self.ctx.stealth_params(owner)
    }

    fn object_last_damage_timestamp(&self, owner: ObjectSlot) -> Option<UnsignedInt> {
        self.ctx.object_last_damage_timestamp(owner)
    }

    fn weapon_slot_last_shot_frame(&self, owner: ObjectSlot, slot: usize) -> Option<UnsignedInt> {
        self.ctx.weapon_slot_last_shot_frame(owner, slot)
    }

    fn object_has_contain(&self, owner: ObjectSlot) -> Bool {
        self.ctx.object_has_contain(owner)
    }

    fn contain_stealth_units_contained(&self, owner: ObjectSlot) -> UnsignedInt {
        self.ctx.contain_stealth_units_contained(owner)
    }

    fn contain_is_rider_change(&self, owner: ObjectSlot) -> Bool {
        self.ctx.contain_is_rider_change(owner)
    }

    fn ai_last_command_source(&self, owner: ObjectSlot) -> CommandSourceType {
        self.ctx.ai_last_command_source(owner)
    }

    fn controlling_player_objects(&self, team_id: TeamId) -> Vec<ObjectSlot> {
        self.ctx.controlling_player_objects(team_id)
    }

    fn enemy_player_objects(&self, team_id: TeamId) -> Vec<ObjectSlot> {
        self.ctx.enemy_player_objects(team_id)
    }

    fn estimate_highest_terrain_along_line(&self, start: &Coord3D, end: &Coord3D) -> Option<Real> {
        self.ctx.estimate_highest_terrain_along_line(start, end)
    }

    fn find_closest_object_to_position(&self, pos: &Coord3D, radius: Real) -> Option<ObjectSlot> {
        self.ctx.find_closest_object_to_position(pos, radius)
    }

    fn contain_is_immune_to_clear(&self, owner: ObjectSlot) -> Bool {
        self.ctx.contain_is_immune_to_clear(owner)
    }

    fn object_has_reserved_space(&self, airfield: ObjectSlot, id: ObjectId) -> Bool {
        self.ctx.object_has_reserved_space(airfield, id)
    }

    fn player_color(&self, team_id: TeamId) -> Int {
        self.ctx.player_color(team_id)
    }

    fn player_side(&self, team_id: TeamId) -> String {
        self.ctx.player_side(team_id)
    }

    fn contain_is_garrisonable(&self, owner: ObjectSlot) -> Bool {
        self.ctx.contain_is_garrisonable(owner)
    }

    fn object_construction_percent(&self, owner: ObjectSlot) -> Real {
        self.ctx.object_construction_percent(owner)
    }

    fn object_is_logically_visible(&self, owner: ObjectSlot) -> Bool {
        self.ctx.object_is_logically_visible(owner)
    }

    fn object_last_damage_type(&self, owner: ObjectSlot) -> Option<DamageType> {
        self.ctx.object_last_damage_type(owner)
    }

    fn adjust_topple_direction(&self, owner: ObjectSlot, direction: &mut Coord3D) {
        self.ctx.adjust_topple_direction(owner, direction);
    }
}

impl SimApi for MockSimApi {
    fn contain_set_override_destination(&mut self, owner: ObjectSlot, pos: &Coord3D) -> Bool {
        self.ctx.contain_set_override_destination(owner, pos)
    }

    fn set_delivered_payload_targets(&mut self, item: ObjectSlot, pos: &Coord3D) {
        self.ctx.set_delivered_payload_targets(item, pos);
    }

    fn with_parking_place(
        &mut self,
        _owner: ObjectSlot,
        _f: &mut dyn FnMut(&mut dyn ParkingPlaceFacet, &mut dyn SimApi, ModuleContext),
    ) -> Bool {
        FALSE
    }

    fn projectile_launch_offset(
        &mut self,
        owner: ObjectSlot,
        wslot: WeaponSlotType,
        barrel: Int,
        turret: crate::combat::WhichTurretType,
    ) -> Option<crate::object::model_bones::ProjectileLaunch> {
        self.ctx.projectile_launch_offset(owner, wslot, barrel, turret)
    }

    fn take_pathfinder(&mut self) -> Option<Box<crate::pathfinder::Pathfinder>> {
        self.ctx.take_pathfinder()
    }

    fn put_pathfinder(&mut self, pathfinder: Box<crate::pathfinder::Pathfinder>) {
        self.ctx.put_pathfinder(pathfinder);
    }

    fn pathfinder_remove_goal(&mut self, owner: ObjectSlot) {
        self.ctx.pathfinder_remove_goal(owner);
    }
    fn pathfinder_adjust_to_landing_destination(&mut self, owner: ObjectSlot, dest: &mut Coord3D) {
        self.ctx.pathfinder_adjust_to_landing_destination(owner, dest);
    }
    fn pathfinder_snap_closest_goal_position(&mut self, owner: ObjectSlot, pos: &mut Coord3D) {
        self.ctx.pathfinder_snap_closest_goal_position(owner, pos);
    }
    fn ai_formation_speed(&mut self, owner: ObjectSlot) -> Option<Real> {
        self.ctx.ai_formation_speed(owner)
    }

    fn ai_group_speed_and_center(&mut self, owner: ObjectSlot) -> Option<(Real, Coord3D)> {
        self.ctx.ai_group_speed_and_center(owner)
    }

    fn ai_group_recompute_speed(&mut self, owner: ObjectSlot) {
        self.ctx.ai_group_recompute_speed(owner)
    }

    fn ai_team_waypoint(&mut self, owner: ObjectSlot) -> Option<UnsignedInt> {
        self.ctx.ai_team_waypoint(owner)
    }

    fn ai_set_team_waypoint(&mut self, owner: ObjectSlot, waypoint: Option<UnsignedInt>) {
        self.ctx.ai_set_team_waypoint(owner, waypoint)
    }

    fn ai_team_as_group_center(&mut self, owner: ObjectSlot) -> (Coord3D, Int) {
        self.ctx.ai_team_as_group_center(owner)
    }
    fn queue_for_path(&mut self, id: ObjectId) -> Bool {
        self.ctx.queue_for_path(id)
    }
    fn new_locomotor(&mut self, name: &str) -> Option<Locomotor> {
        self.ctx.new_locomotor(name)
    }
    fn contain_mark_all_detected(&mut self, owner: ObjectSlot) {
        self.ctx.contain_mark_all_detected(owner);
    }
    fn contain_order_all_to_idle(&mut self, owner: ObjectSlot) {
        self.ctx.contain_order_all_to_idle(owner);
    }
    fn contain_order_all_to_hack_internet(&mut self, owner: ObjectSlot) {
        self.ctx.contain_order_all_to_hack_internet(owner);
    }
    fn contain_order_all_to_exit(
        &mut self,
        owner: ObjectSlot,
        cmd_source: CommandSourceType,
        instantly: Bool,
    ) {
        self.ctx.contain_order_all_to_exit(owner, cmd_source, instantly);
    }
    fn ai_clear_goal_object(&mut self, owner: ObjectSlot) {
        self.ctx.ai_clear_goal_object(owner);
    }
    fn ai_set_turret_enabled(&mut self, owner: ObjectSlot, turret: WhichTurretType, enabled: Bool) {
        self.ctx.ai_set_turret_enabled(owner, turret, enabled);
    }

    fn ai_recenter_turret(&mut self, owner: ObjectSlot, turret: WhichTurretType) {
        self.ctx.ai_recenter_turret(owner, turret);
    }

    fn contain_react_to_turret_change(&mut self, owner: ObjectSlot) {
        self.ctx.contain_react_to_turret_change(owner);
    }

    fn apply_damage_scalar(&mut self, owner: ObjectSlot, scalar: Real) {
        self.ctx.apply_damage_scalar(owner, scalar);
    }

    fn player_battle_plans_mut(&mut self, player: Int) -> &mut PlayerBattlePlans {
        self.ctx.player_battle_plans_mut(player)
    }

    fn record_battle_plan_selected(&mut self, owner: ObjectSlot) {
        self.ctx.record_battle_plan_selected(owner);
    }

    fn with_special_power_module(
        &mut self,
        module: ModuleSlot,
        f: &mut dyn FnMut(&mut dyn SpecialPowerFacet, &mut dyn SimApi, ModuleContext),
    ) {
        self.ctx.with_special_power_module(module, f);
    }

    fn initiate_special_power_update(
        &mut self,
        update: ModuleSlot,
        caller: SpecialPowerCaller<'_>,
        template_id: UnsignedInt,
        target_obj: Option<ObjectSlot>,
        target_pos: Option<&Coord3D>,
        command_options: UnsignedInt,
    ) -> Option<Bool> {
        self.ctx.initiate_special_power_update(
            update,
            caller,
            template_id,
            target_obj,
            target_pos,
            command_options,
        )
    }

    fn select_object(&mut self, owner: ObjectSlot, create_new: Bool, player_mask: UnsignedShort) {
        self.ctx.select_object(owner, create_new, player_mask);
    }

    fn ai_get_healed(
        &mut self,
        owner: ObjectSlot,
        heal_unit: ObjectSlot,
        cmd_source: CommandSourceType,
    ) {
        self.ctx.ai_get_healed(owner, heal_unit, cmd_source);
    }

    fn ai_attack_object(
        &mut self,
        owner: ObjectSlot,
        victim: ObjectSlot,
        max_shots_to_fire: Int,
        cmd_source: CommandSourceType,
    ) {
        self.ctx
            .ai_attack_object(owner, victim, max_shots_to_fire, cmd_source);
    }

    fn request_assist_from(
        &mut self,
        assistant: ObjectSlot,
        requesting: ObjectSlot,
        victim: ObjectSlot,
    ) -> Bool {
        self.ctx.request_assist_from(assistant, requesting, victim)
    }

    fn ai_busy(&mut self, owner: ObjectSlot, cmd_source: CommandSourceType) {
        self.ctx.ai_busy(owner, cmd_source);
    }

    fn ai_move_to_object(&mut self, owner: ObjectSlot, target: ObjectSlot, cmd_source: CommandSourceType) {
        self.ctx.ai_move_to_object(owner, target, cmd_source);
    }

    fn ai_face_object(&mut self, owner: ObjectSlot, target: ObjectSlot, cmd_source: CommandSourceType) {
        self.ctx.ai_face_object(owner, target, cmd_source);
    }

    fn ai_face_position(&mut self, owner: ObjectSlot, pos: &Coord3D, cmd_source: CommandSourceType) {
        self.ctx.ai_face_position(owner, pos, cmd_source);
    }

    fn ai_enter(&mut self, owner: ObjectSlot, target: ObjectSlot, cmd_source: CommandSourceType) {
        self.ctx.ai_enter(owner, target, cmd_source);
    }

    fn ai_ignore_obstacle(&mut self, owner: ObjectSlot, obstacle: ObjectId) {
        self.ctx.ai_ignore_obstacle(owner, obstacle);
    }

    fn exit_special_ability(&mut self, module: ModuleSlot, cleanup: Bool) {
        self.ctx.exit_special_ability(module, cleanup);
    }

    fn add_experience_points(&mut self, owner: ObjectSlot, gain: Int) {
        self.ctx.add_experience_points(owner, gain);
    }

    fn add_skill_points(&mut self, team_id: TeamId, points: Int) {
        self.ctx.add_skill_points(team_id, points);
    }

    fn record_special_power_used(
        &mut self,
        owner: ObjectSlot,
        classification: AcademyClassificationType,
    ) {
        self.ctx.record_special_power_used(owner, classification);
    }

    fn record_firestorm_created(&mut self, team_id: TeamId) {
        self.ctx.record_firestorm_created(team_id);
    }

    fn record_vehicle_sniped(&mut self) {
        self.ctx.record_vehicle_sniped();
    }

    fn record_building_capture(&mut self, team_id: TeamId) {
        self.ctx.record_building_capture(team_id);
    }

    fn sticky_bomb_init(&mut self, charge: ObjectSlot, target: ObjectSlot, bomber: ObjectSlot) {
        self.ctx.sticky_bomb_init(charge, target, bomber);
    }

    fn sticky_bomb_detonate(&mut self, charge: ObjectSlot) -> Bool {
        self.ctx.sticky_bomb_detonate(charge)
    }

    fn transfer_sticky_bombs(&mut self, from: ObjectId, to: ObjectId) {
        self.ctx.transfer_sticky_bombs(from, to)
    }

    fn check_and_detonate_booby_trap(&mut self, owner: ObjectSlot, victim: ObjectSlot) -> Bool {
        self.ctx.check_and_detonate_booby_trap(owner, victim)
    }

    fn do_special_power_at_object(&mut self, owner: ObjectSlot, template_id: UnsignedInt, target: ObjectSlot, command_options: UnsignedInt, forced: Bool) {
        self.ctx.do_special_power_at_object(owner, template_id, target, command_options, forced);
    }

    fn special_power_start_recharge(&mut self, owner: ObjectSlot, template_id: UnsignedInt) {
        self.ctx.special_power_start_recharge(owner, template_id);
    }

    fn special_power_mark_triggered(&mut self, owner: ObjectSlot, template_id: UnsignedInt) {
        self.ctx.special_power_mark_triggered(owner, template_id);
    }

    fn random_offset_within_footprint(&mut self, geometry: &GeometryInfo, offset: &mut Coord3D) {
        self.ctx.random_offset_within_footprint(geometry, offset);
    }

    fn set_command_button_hunt(&mut self, owner: ObjectSlot, button_name: &str) {
        self.ctx.set_command_button_hunt(owner, button_name);
    }

    fn spawn_all_slaves_stealthed(&mut self, owner: ObjectSlot) -> Option<Bool> {
        self.ctx.spawn_all_slaves_stealthed(owner)
    }

    fn stealth_allowed_to_stealth(&mut self, owner: ObjectSlot) -> Bool {
        self.ctx.stealth_allowed_to_stealth(owner)
    }

    fn spawn_give_slaves_stealth_upgrade(&mut self, owner: ObjectSlot, grant_stealth: Bool) {
        self.ctx.spawn_give_slaves_stealth_upgrade(owner, grant_stealth);
    }

    fn new_object_from_template(&mut self, name: &str, team: TeamId) -> Option<ObjectSlot> {
        self.ctx.new_object_from_template(name, team)
    }

    fn on_unit_created(&mut self, factory: ObjectSlot, unit: ObjectSlot) {
        self.ctx.on_unit_created(factory, unit);
    }

    fn reserve_exit_door(&mut self, owner: ObjectSlot, tmpl: ThingTemplateId) -> ExitDoorType {
        self.ctx.reserve_exit_door(owner, tmpl)
    }

    fn try_reserve_exit_door(&mut self, owner: ObjectSlot) -> Option<ExitDoorType> {
        self.ctx.try_reserve_exit_door(owner)
    }

    fn exit_object_by_budding(&mut self, owner: ObjectSlot, new_obj: ObjectSlot, bud_host: Option<ObjectSlot>) {
        self.ctx.exit_object_by_budding(owner, new_obj, bud_host);
    }

    fn slaved_on_enslave(&mut self, slave: ObjectSlot, slaver: ObjectSlot) {
        self.ctx.slaved_on_enslave(slave, slaver);
    }

    fn slaved_on_slaver_damage(&mut self, slave: ObjectSlot, dmg: &DamageInfo) {
        self.ctx.slaved_on_slaver_damage(slave, dmg);
    }

    fn set_initial_health(&mut self, owner: ObjectSlot, initial_percent: Int) {
        self.ctx.set_initial_health(owner, initial_percent);
    }

    fn ai_force_attack_object(&mut self, owner: ObjectSlot, victim: ObjectSlot, max_shots_to_fire: Int, cmd_source: CommandSourceType) {
        self.ctx.ai_force_attack_object(owner, victim, max_shots_to_fire, cmd_source);
    }

    fn ai_attack_position(&mut self, owner: ObjectSlot, pos: &Coord3D, max_shots_to_fire: Int, cmd_source: CommandSourceType) {
        self.ctx.ai_attack_position(owner, pos, max_shots_to_fire, cmd_source);
    }

    fn ai_attack_move_to_position(&mut self, owner: ObjectSlot, pos: &Coord3D, max_shots_to_fire: Int, cmd_source: CommandSourceType) {
        self.ctx.ai_attack_move_to_position(owner, pos, max_shots_to_fire, cmd_source);
    }

    fn ai_set_allowed_to_chase(&mut self, owner: ObjectSlot, allow: Bool) {
        self.ctx.ai_set_allowed_to_chase(owner, allow);
    }

    fn ai_begin_assault(&mut self, owner: ObjectSlot, designated_target: Option<ObjectId>) {
        self.ctx.ai_begin_assault(owner, designated_target);
    }

    fn ai_go_prone(&mut self, owner: ObjectSlot, dmg: &DamageInfo, cmd_source: CommandSourceType) {
        self.ctx.ai_go_prone(owner, dmg, cmd_source);
    }

    fn set_locomotor_use_precise_z_pos(&mut self, owner: ObjectSlot, precise: Bool) {
        self.ctx.set_locomotor_use_precise_z_pos(owner, precise);
    }

    fn share_weapon_reload(&mut self, owner: ObjectSlot, when: UnsignedInt, status: WeaponStatus) {
        self.ctx.share_weapon_reload(owner, when, status);
    }

    #[cfg_attr(feature = "call-sites", track_caller)]
    fn rng_logic_int(&mut self, lo: Int, hi: Int) -> Int {
        self.ctx.rng_logic_int(lo, hi)
    }

    #[cfg_attr(feature = "call-sites", track_caller)]
    fn rng_logic_real(&mut self, lo: Real, hi: Real) -> Real {
        self.ctx.rng_logic_real(lo, hi)
    }

    fn object_mut(&mut self, slot: ObjectSlot) -> Option<&mut ObjectRecord> {
        self.ctx.object_mut(slot)
    }

    fn set_module_sidecar(&mut self, slot: ModuleSlot, sidecar: ModuleSidecar) {
        self.ctx.set_module_sidecar(slot, sidecar);
    }

    fn awaken_module(&mut self, slot: ModuleSlot, when: UnsignedInt) -> bool {
        self.ctx.awaken_module(slot, when)
    }

    fn set_wake_frame(&mut self, slot: ModuleSlot, sleep: UpdateSleepTime) {
        self.ctx.set_wake_frame(slot, sleep);
    }

    fn set_module_schedule(
        &mut self,
        slot: ModuleSlot,
        schedule: crate::scheduler::UpdateModuleScheduleState,
    ) {
        self.ctx.set_module_schedule(slot, schedule);
    }

    fn spawn_object(
        &mut self,
        tmpl: ThingTemplateId,
        team: TeamId,
        pos: Coord3D,
        angle: Real,
    ) -> ObjectSlot {
        self.ctx.spawn_object(tmpl, team, pos, angle)
    }

    fn destroy_object(&mut self, slot: ObjectSlot) {
        self.ctx.destroy_object(slot);
    }

    fn destroy_object_leaving(
        &mut self,
        slot: ObjectSlot,
        leave: &mut dyn FnMut(&mut dyn SimApi),
    ) {
        self.ctx.destroy_object_leaving(slot, leave);
    }

    fn attempt_damage(&mut self, target: ObjectSlot, dmg: &mut DamageInfo) {
        self.ctx.attempt_damage(target, dmg);
    }

    fn attempt_healing(&mut self, target: ObjectSlot, healing: &mut DamageInfo) {
        self.ctx.attempt_healing(target, healing);
    }

    fn attempt_healing_from_sole_benefactor(
        &mut self,
        target: ObjectSlot,
        amount: Real,
        source: ObjectId,
        duration: UnsignedInt,
    ) -> Bool {
        self.ctx
            .attempt_healing_from_sole_benefactor(target, amount, source, duration)
    }

    fn try_to_ignite(&mut self, owner: ObjectSlot) {
        self.ctx.try_to_ignite(owner);
    }

    fn start_fire_spreading(&mut self, owner: ObjectSlot) {
        self.ctx.start_fire_spreading(owner);
    }

    fn set_body_aflame(&mut self, owner: ObjectSlot, setting: Bool) {
        self.ctx.set_body_aflame(owner, setting);
    }

    fn lend_module(
        &mut self,
        slot: ModuleSlot,
        module: Box<dyn BehaviorModule>,
        f: &mut dyn FnMut(&mut dyn SimApi),
    ) -> Option<Box<dyn BehaviorModule>> {
        self.ctx.lend_module(slot, module, f)
    }

    fn body_internal_change_health(&mut self, owner: ObjectSlot, delta: Real) {
        self.ctx.body_internal_change_health(owner, delta);
    }

    fn set_land_mine_scoot_parms(&mut self, owner: ObjectSlot, start: &Coord3D, end: &Coord3D) {
        self.ctx.set_land_mine_scoot_parms(owner, start, end);
    }

    fn stop_auto_healing(&mut self, owner: ObjectSlot) {
        self.ctx.stop_auto_healing(owner);
    }

    fn attempt_damage_watching(
        &mut self,
        target: ObjectSlot,
        dmg: &mut DamageInfo,
        watch: ModuleSlot,
    ) -> Option<ObjectStatusMaskType> {
        self.ctx.attempt_damage_watching(target, dmg, watch)
    }

    fn dispatch_on_damage(&mut self, owner: ObjectSlot, dmg: &mut DamageInfo) {
        self.ctx.dispatch_on_damage(owner, dmg);
    }

    fn dispatch_on_healing(&mut self, owner: ObjectSlot, dmg: &mut DamageInfo) {
        self.ctx.dispatch_on_healing(owner, dmg);
    }

    fn dispatch_on_body_damage_state_change(
        &mut self,
        owner: ObjectSlot,
        dmg: &DamageInfo,
        old_state: BodyDamageType,
        new_state: BodyDamageType,
    ) {
        self.ctx
            .dispatch_on_body_damage_state_change(owner, dmg, old_state, new_state);
    }

    fn dispatch_on_die(&mut self, owner: ObjectSlot, dmg: &DamageInfo) {
        self.ctx.dispatch_on_die(owner, dmg);
    }

    fn deposit_player_money(&mut self, team_id: TeamId, amount: UnsignedInt, track_income: Bool) {
        self.ctx.deposit_player_money(team_id, amount, track_income);
    }

    fn retaliate_after_damage(&mut self, victim: ObjectSlot, source: ObjectId) {
        self.ctx.retaliate_after_damage(victim, source);
    }

    fn player_add_upgrade_in_production(&mut self, team_id: TeamId, upgrade: NameKeyType) {
        self.ctx.player_add_upgrade_in_production(team_id, upgrade);
    }

    fn player_remove_upgrade(&mut self, team_id: TeamId, upgrade: NameKeyType) {
        self.ctx.player_remove_upgrade(team_id, upgrade);
    }

    fn complete_production_upgrade(&mut self, owner: ObjectSlot, upgrade: NameKeyType) {
        self.ctx.complete_production_upgrade(owner, upgrade);
    }

    fn unreserve_exit_door(&mut self, owner: ObjectSlot, door: ExitDoorType) {
        self.ctx.unreserve_exit_door(owner, door);
    }

    fn factory_new_object(&mut self, tmpl: ThingTemplateId, team_id: TeamId) -> ObjectSlot {
        self.ctx.factory_new_object(tmpl, team_id)
    }

    fn production_unit_created(&mut self, factory: ObjectSlot, unit: ObjectSlot) {
        self.ctx.production_unit_created(factory, unit);
    }

    fn record_unit_production(&mut self, factory: ObjectSlot, unit: ObjectSlot) {
        self.ctx.record_unit_production(factory, unit);
    }

    fn production_set_hold_door_open(&mut self, owner: ObjectSlot, door: ExitDoorType, hold: Bool) {
        self.ctx.production_set_hold_door_open(owner, door, hold);
    }

    fn dispatch_on_build_complete(&mut self, owner: ObjectSlot) {
        self.ctx.dispatch_on_build_complete(owner);
    }

    fn notify_object_killed(&mut self, victim: ObjectSlot, killer: ObjectId, dmg: &DamageInfo) {
        self.ctx.notify_object_killed(victim, killer, dmg);
    }

    fn record_attacked_by(&mut self, victim: ObjectSlot, attacker: ObjectId) {
        self.ctx.record_attacked_by(victim, attacker);
    }

    fn notify_subdual_damage(&mut self, owner: ObjectSlot, amount: Real) {
        self.ctx.notify_subdual_damage(owner, amount);
    }

    fn set_disabled(&mut self, owner: ObjectSlot, disabled_type: DisabledType) {
        self.ctx.set_disabled(owner, disabled_type);
    }

    fn set_disabled_until(
        &mut self,
        owner: ObjectSlot,
        disabled_type: DisabledType,
        till_frame: UnsignedInt,
    ) {
        self.ctx.set_disabled_until(owner, disabled_type, till_frame);
    }

    fn clear_disabled(&mut self, owner: ObjectSlot, disabled_type: DisabledType) -> Bool {
        self.ctx.clear_disabled(owner, disabled_type)
    }

    fn grant_upgrade(&mut self, owner: ObjectSlot, upgrade_name: &str, record_stats: Bool) {
        self.ctx.grant_upgrade(owner, upgrade_name, record_stats);
    }

    fn lock_weapon_slot(
        &mut self,
        owner: ObjectSlot,
        weapon_slot: WeaponSlotType,
        lock_type: WeaponLockType,
    ) -> Bool {
        self.ctx.lock_weapon_slot(owner, weapon_slot, lock_type)
    }

    fn set_veterancy_level(
        &mut self,
        owner: ObjectSlot,
        level: VeterancyLevel,
        min_only: Bool,
        provide_feedback: Bool,
    ) {
        self.ctx
            .set_veterancy_level(owner, level, min_only, provide_feedback);
    }

    fn register_supply_center(&mut self, owner: ObjectSlot) {
        self.ctx.register_supply_center(owner);
    }

    fn register_supply_warehouse(&mut self, owner: ObjectSlot) {
        self.ctx.register_supply_warehouse(owner);
    }

    fn on_special_power_creation(&mut self, owner: ObjectSlot) {
        self.ctx.on_special_power_creation(owner);
    }

    fn notify_bone_fx_damage_state_change(
        &mut self,
        owner: ObjectSlot,
        old_state: BodyDamageType,
        new_state: BodyDamageType,
    ) {
        self.ctx
            .notify_bone_fx_damage_state_change(owner, old_state, new_state);
    }

    fn set_model_condition_state(&mut self, owner: ObjectSlot, flag: ModelConditionFlagType) {
        self.ctx.set_model_condition_state(owner, flag);
    }

    fn clear_model_condition_state(&mut self, owner: ObjectSlot, flag: ModelConditionFlagType) {
        self.ctx.clear_model_condition_state(owner, flag);
    }

    fn notify_object_count_changed(&mut self) {
        self.ctx.notify_object_count_changed();
    }

    fn clear_and_set_model_condition_flags(
        &mut self,
        owner: ObjectSlot,
        clear: &ModelConditionFlags,
        set: &ModelConditionFlags,
    ) {
        self.ctx.clear_and_set_model_condition_flags(owner, clear, set);
    }

    fn set_special_model_condition_state(
        &mut self,
        owner: ObjectSlot,
        flag: ModelConditionFlagType,
        frames: UnsignedInt,
    ) {
        self.ctx
            .set_special_model_condition_state(owner, flag, frames);
    }

    fn clear_special_model_condition_states(&mut self, owner: ObjectSlot) {
        self.ctx.clear_special_model_condition_states(owner);
    }

    fn set_status(&mut self, owner: ObjectSlot, status: ObjectStatusType) {
        self.ctx.set_status(owner, status);
    }

    fn clear_status(&mut self, owner: ObjectSlot, status: ObjectStatusType) {
        self.ctx.clear_status(owner, status);
    }

    fn set_weapon_bonus_condition(
        &mut self,
        owner: ObjectSlot,
        cond: WeaponBonusConditionType,
    ) {
        self.ctx.set_weapon_bonus_condition(owner, cond);
    }

    fn clear_weapon_bonus_condition(
        &mut self,
        owner: ObjectSlot,
        cond: WeaponBonusConditionType,
    ) {
        self.ctx.clear_weapon_bonus_condition(owner, cond);
    }

    fn spawn_ocl(
        &mut self,
        ocl_name: &str,
        creator: ObjectSlot,
        pos: &Coord3D,
        target_pos: &Coord3D,
    ) {
        self.ctx.spawn_ocl(ocl_name, creator, pos, target_pos);
    }

    fn create_ocl(
        &mut self,
        ocl_name: &str,
        args: crate::object::ocl_runtime::OclCreateArgs,
    ) -> Option<ObjectSlot> {
        self.ctx.create_ocl(ocl_name, args)
    }

    fn trigger_fx_list(&mut self, fx_name: &str, pos: &Coord3D) {
        self.ctx.trigger_fx_list(fx_name, pos);
    }

    fn add_scorch(&mut self, pos: &Coord3D, radius: Real) {
        self.ctx.add_scorch(pos, radius);
    }

    fn temporary_shroud_reveal(&mut self, pos: &Coord3D, radius: Real, mask: UnsignedShort) {
        self.ctx.temporary_shroud_reveal(pos, radius, mask);
    }

    fn trigger_damage_fx(
        &mut self,
        damage_fx_name: &str,
        damage_type: DamageType,
        damage_amount: Real,
        source: ObjectId,
        victim: ObjectSlot,
    ) {
        self.ctx
            .trigger_damage_fx(damage_fx_name, damage_type, damage_amount, source, victim);
    }

    fn transfer_object_name(&mut self, from: ObjectSlot, to: ObjectSlot) {
        self.ctx.transfer_object_name(from, to);
    }

    fn defect_object(
        &mut self,
        owner: ObjectSlot,
        new_team: TeamId,
        detection_frames: UnsignedInt,
        with_fx: Bool,
    ) {
        self.ctx
            .defect_object(owner, new_team, detection_frames, with_fx);
    }

    fn trigger_smc_helper(&mut self, owner: ObjectSlot, duration: UnsignedInt) {
        self.ctx.trigger_smc_helper(owner, duration);
    }

    fn trigger_status_damage(
        &mut self,
        owner: ObjectSlot,
        status: ObjectStatusType,
        duration: Real,
    ) {
        self.ctx.trigger_status_damage(owner, status, duration);
    }

    fn trigger_subdual_damage(&mut self, owner: ObjectSlot, amount: Real) {
        self.ctx.trigger_subdual_damage(owner, amount);
    }

    fn trigger_defection(
        &mut self,
        owner: ObjectSlot,
        detection_frames: UnsignedInt,
        with_fx: Bool,
    ) {
        self.ctx.trigger_defection(owner, detection_frames, with_fx);
    }

    fn trigger_temp_weapon_bonus(
        &mut self,
        owner: ObjectSlot,
        bonus_type: WeaponBonusConditionType,
        duration: UnsignedInt,
    ) {
        self.ctx
            .trigger_temp_weapon_bonus(owner, bonus_type, duration);
    }

    fn trigger_weapon_status(&mut self, owner: ObjectSlot) {
        self.ctx.trigger_weapon_status(owner);
    }

    fn trigger_repulsor(&mut self, owner: ObjectSlot, until_frame: UnsignedInt) {
        self.ctx.trigger_repulsor(owner, until_frame);
    }

    fn trigger_slow_death(&mut self, owner: ObjectSlot, dmg: &DamageInfo) {
        self.ctx.trigger_slow_death(owner, dmg);
    }

    fn add_player_money(&mut self, team_id: TeamId, amount: Int) -> Int {
        self.ctx.add_player_money(team_id, amount)
    }

    fn withdraw_player_money(&mut self, team_id: TeamId, amount: UnsignedInt) -> UnsignedInt {
        self.ctx.withdraw_player_money(team_id, amount)
    }

    fn grant_player_science(&mut self, team_id: TeamId, science: ScienceType) -> Bool {
        self.ctx.grant_player_science(team_id, science)
    }

    fn add_cost_modifier(&mut self, team_id: TeamId, kindof: &KindOfMaskType, percent: Real) {
        self.ctx.add_cost_modifier(team_id, kindof, percent);
    }

    fn remove_cost_modifier(&mut self, team_id: TeamId, kindof: &KindOfMaskType, percent: Real) {
        self.ctx.remove_cost_modifier(team_id, kindof, percent);
    }

    fn remove_upgrade(&mut self, owner: ObjectSlot, upgrade_name: &str) {
        self.ctx.remove_upgrade(owner, upgrade_name);
    }

    fn set_armor_set_flag(&mut self, owner: ObjectSlot, flag: ArmorSetType, set: Bool) {
        self.ctx.set_armor_set_flag(owner, flag, set);
    }

    fn set_weapon_set_flag(&mut self, owner: ObjectSlot, flag: WeaponSetType, set: Bool) {
        self.ctx.set_weapon_set_flag(owner, flag, set);
    }

    fn set_max_health(
        &mut self,
        owner: ObjectSlot,
        new_max: Real,
        change_type: MaxHealthChangeType,
    ) {
        self.ctx.set_max_health(owner, new_max, change_type);
    }

    fn set_experience_scalar(&mut self, owner: ObjectSlot, scalar: Real) {
        self.ctx.set_experience_scalar(owner, scalar);
    }

    fn add_experience_scalar(&mut self, owner: ObjectSlot, delta: Real) {
        self.ctx.add_experience_scalar(owner, delta);
    }

    fn set_command_set(&mut self, owner: ObjectSlot, command_set: &str) {
        self.ctx.set_command_set(owner, command_set);
    }

    fn set_locomotor_set(&mut self, owner: ObjectSlot, set_type: LocomotorSetType) {
        self.ctx.set_locomotor_set(owner, set_type);
    }

    fn set_vision_range(&mut self, owner: ObjectSlot, range: Real) {
        self.ctx.set_vision_range(owner, range);
    }

    fn set_shroud_clearing_range(&mut self, owner: ObjectSlot, range: Real) {
        self.ctx.set_shroud_clearing_range(owner, range);
    }

    fn set_shroud_range(&mut self, owner: ObjectSlot, range: Real) {
        self.ctx.set_shroud_range(owner, range);
    }

    fn set_vision_spied(&mut self, owner: ObjectSlot, setting: Bool, by_whom: Int) {
        self.ctx.set_vision_spied(owner, setting, by_whom);
    }

    fn handle_partition_cell_maintenance(&mut self, owner: ObjectSlot) {
        self.ctx.handle_partition_cell_maintenance(owner);
    }

    fn set_enemy_units_vision_spied(
        &mut self,
        actor_team: TeamId,
        setting: Bool,
        which_units: &KindOfMaskType,
    ) {
        self.ctx
            .set_enemy_units_vision_spied(actor_team, setting, which_units);
    }

    fn activate_spy_vision(&mut self, owner: ObjectSlot, duration: UnsignedInt) {
        self.ctx.activate_spy_vision(owner, duration);
    }

    fn disable_internet_center_spy_vision(&mut self, victim: ObjectSlot, until_frame: UnsignedInt) {
        self.ctx
            .disable_internet_center_spy_vision(victim, until_frame);
    }

    fn set_deletion_lifetime(
        &mut self,
        owner: ObjectSlot,
        min_frames: UnsignedInt,
        max_frames: UnsignedInt,
    ) {
        self.ctx
            .set_deletion_lifetime(owner, min_frames, max_frames);
    }

    fn grant_stealth(&mut self, owner: ObjectSlot) {
        self.ctx.grant_stealth(owner);
    }

    fn set_passengers_allowed_to_fire(&mut self, owner: ObjectSlot, allowed: Bool) {
        self.ctx.set_passengers_allowed_to_fire(owner, allowed);
    }

    fn add_radar(&mut self, team_id: TeamId, disable_proof: Bool) {
        self.ctx.add_radar(team_id, disable_proof);
    }

    fn remove_radar(&mut self, team_id: TeamId, disable_proof: Bool) {
        self.ctx.remove_radar(team_id, disable_proof);
    }

    fn special_power_module_ready(
        &mut self,
        owner: ObjectSlot,
        template_id: UnsignedInt,
    ) -> Option<(Bool, UnsignedInt)> {
        self.ctx.special_power_module_ready(owner, template_id)
    }

    fn shared_special_power_ready_frame(
        &mut self,
        team_id: TeamId,
        template_id: UnsignedInt,
    ) -> UnsignedInt {
        self.ctx
            .shared_special_power_ready_frame(team_id, template_id)
    }

    fn retract_power_plant(&mut self, owner: ObjectSlot) {
        self.ctx.retract_power_plant(owner);
    }

    fn with_dock(
        &mut self,
        owner: ObjectSlot,
        f: &mut dyn FnMut(&mut dyn DockFacet, &mut dyn SimApi, ModuleContext),
    ) -> Bool {
        self.ctx.with_dock(owner, f)
    }

    fn live_supply_docks(&mut self, team_id: TeamId, warehouses: Bool) -> Vec<ObjectId> {
        self.ctx.live_supply_docks(team_id, warehouses)
    }

    fn with_supply_truck(
        &mut self,
        owner: ObjectSlot,
        f: &mut dyn FnMut(&mut dyn SupplyTruckAiFacet, &mut dyn SimApi, ModuleContext),
    ) -> Bool {
        self.ctx.with_supply_truck(owner, f)
    }

    fn add_money_earned(&mut self, team_id: TeamId, amount: Int) {
        self.ctx.add_money_earned(team_id, amount);
    }

    fn receive_temporary_stealth_grant(&mut self, owner: ObjectSlot, frames: UnsignedInt) {
        self.ctx.receive_temporary_stealth_grant(owner, frames);
    }

    fn set_dock_open(&mut self, owner: ObjectSlot, open: Bool) {
        self.ctx.set_dock_open(owner, open);
    }

    fn set_dock_crippled(&mut self, owner: ObjectSlot, crippled: Bool) {
        self.ctx.set_dock_crippled(owner, crippled);
    }

    fn extend_power_plant(&mut self, owner: ObjectSlot) {
        self.ctx.extend_power_plant(owner);
    }

    fn extend_radar_update(&mut self, owner: ObjectSlot) {
        self.ctx.extend_radar_update(owner);
    }

    fn add_power_bonus(&mut self, team_id: TeamId, owner: ObjectSlot) {
        self.ctx.add_power_bonus(team_id, owner);
    }

    fn remove_power_bonus(&mut self, team_id: TeamId, owner: ObjectSlot) {
        self.ctx.remove_power_bonus(team_id, owner);
    }

    fn adjust_player_power(&mut self, team_id: TeamId, delta: Int, adding: Bool) {
        self.ctx.adjust_player_power(team_id, delta, adding);
    }

    fn sabotage_power(&mut self, team_id: TeamId, frames: UnsignedInt) {
        self.ctx.sabotage_power(team_id, frames);
    }

    fn pause_special_power(
        &mut self,
        owner: ObjectSlot,
        template_id: UnsignedInt,
        pause: Bool,
    ) {
        self.ctx.pause_special_power(owner, template_id, pause);
    }

    fn unpause_special_power(&mut self, owner: ObjectSlot, template_id: UnsignedInt) {
        self.ctx.unpause_special_power(owner, template_id);
    }

    fn reset_special_power_timer(&mut self, owner: ObjectSlot, template_id: UnsignedInt) {
        self.ctx.reset_special_power_timer(owner, template_id);
    }

    fn express_shared_special_power_ready_frame(
        &mut self,
        team_id: TeamId,
        template_id: UnsignedInt,
        frame: UnsignedInt,
    ) {
        self.ctx
            .express_shared_special_power_ready_frame(team_id, template_id, frame);
    }

    fn reset_shared_special_power_ready_frame(
        &mut self,
        team_id: TeamId,
        template_id: UnsignedInt,
    ) -> UnsignedInt {
        self.ctx
            .reset_shared_special_power_ready_frame(team_id, template_id)
    }

    fn notify_special_power_triggered(
        &mut self,
        team_id: TeamId,
        power_name: &str,
        obj_id: ObjectId,
    ) {
        self.ctx
            .notify_special_power_triggered(team_id, power_name, obj_id);
    }

    fn notify_special_power_complete(&mut self, obj_id: ObjectId, sp_type: SpecialPowerType) {
        self.ctx.notify_special_power_complete(obj_id, sp_type);
    }

    fn update_public_timer(
        &mut self,
        owner: ObjectSlot,
        template_id: UnsignedInt,
        ready_frame: UnsignedInt,
        add: Bool,
    ) {
        self.ctx
            .update_public_timer(owner, template_id, ready_frame, add);
    }

    fn reveal_map_for_player(&mut self, team_id: TeamId) {
        self.ctx.reveal_map_for_player(team_id);
    }

    fn notify_firing_tracker_shot_fired(
        &mut self,
        owner: ObjectSlot,
        fired: &FiredWeaponInfo,
        victim: ObjectId,
    ) {
        self.ctx.notify_firing_tracker_shot_fired(owner, fired, victim);
    }

    fn disarm_weapon_victim(&mut self, source: ObjectSlot, victim: ObjectSlot) {
        self.ctx.disarm_weapon_victim(source, victim);
    }

    fn record_weapon_fire(
        &mut self,
        owner: ObjectSlot,
        weapon_name: &str,
        target: Option<ObjectSlot>,
        target_pos: &Coord3D,
        detonation: Option<UnsignedInt>,
    ) -> Bool {
        self.ctx
            .record_weapon_fire(owner, weapon_name, target, target_pos, detonation)
    }

    fn weapon_store_state(&mut self) -> &mut WeaponStoreState {
        self.ctx.weapon_store_state()
    }

    fn notify_special_power_completion(&mut self, owner: ObjectSlot) -> Bool {
        self.ctx.notify_special_power_completion(owner)
    }

    fn add_to_projectile_stream(
        &mut self,
        stream: ObjectSlot,
        source_pos: &Coord3D,
        source_id: ObjectId,
        projectile_id: ObjectId,
        victim_id: ObjectId,
        victim_pos: &Coord3D,
    ) {
        self.ctx.add_to_projectile_stream(
            stream,
            source_pos,
            source_id,
            projectile_id,
            victim_id,
            victim_pos,
        );
    }

    fn create_crate_at(
        &mut self,
        crate_tmpl_name: &str,
        killer: Option<ObjectSlot>,
        victim: ObjectSlot,
    ) {
        self.ctx.create_crate_at(crate_tmpl_name, killer, victim);
    }

    fn replace_object(&mut self, owner: ObjectSlot, new_tmpl_name: &str) -> Option<ObjectSlot> {
        self.ctx.replace_object(owner, new_tmpl_name)
    }

    fn convert_to_car_bomb(&mut self, target: ObjectSlot, crate_owner: ObjectSlot) {
        self.ctx.convert_to_car_bomb(target, crate_owner);
    }

    fn hijack_vehicle(&mut self, target: ObjectSlot, hijacker: ObjectSlot) {
        self.ctx.hijack_vehicle(target, hijacker);
    }

    fn apply_cash_bounty_percent(&mut self, team_id: TeamId, percent: Real) {
        self.ctx.apply_cash_bounty_percent(team_id, percent);
    }

    fn trigger_dam_break(&mut self, owner: ObjectSlot) {
        self.ctx.trigger_dam_break(owner);
    }

    fn notify_rebuild_hole_exposed(
        &mut self,
        dead_obj: ObjectSlot,
        hole_obj: ObjectSlot,
        hole_max_health: Real,
    ) {
        self.ctx
            .notify_rebuild_hole_exposed(dead_obj, hole_obj, hole_max_health);
    }

    fn trigger_special_ability(
        &mut self,
        owner: ObjectSlot,
        target: Option<ObjectSlot>,
        loc: Option<&Coord3D>,
    ) {
        self.ctx.trigger_special_ability(owner, target, loc);
    }

    fn trigger_cleanup_area(&mut self, owner: ObjectSlot, loc: &Coord3D, range: Real) {
        self.ctx.trigger_cleanup_area(owner, loc, range);
    }

    fn trigger_baikonur_launch(&mut self, owner: ObjectSlot) {
        self.ctx.trigger_baikonur_launch(owner);
    }

    fn update_sub_objects(&mut self, owner: ObjectSlot, shown: &[String], hidden: &[String]) {
        self.ctx.update_sub_objects(owner, shown, hidden);
    }

    fn dispatch_on_collide(
        &mut self,
        owner: ObjectSlot,
        other: Option<ObjectSlot>,
        loc: Option<&Coord3D>,
        normal: Option<&Coord3D>,
    ) {
        self.ctx.dispatch_on_collide(owner, other, loc, normal);
    }

    fn capture_object(&mut self, owner: ObjectSlot, new_team: TeamId) {
        self.ctx.capture_object(owner, new_team);
    }

    fn update_upgrade_modules(&mut self, owner: ObjectSlot) {
        self.ctx.update_upgrade_modules(owner);
    }

    fn set_crushed(&mut self, owner: ObjectSlot, front: Option<Bool>, back: Option<Bool>) {
        self.ctx.set_crushed(owner, front, back);
    }

    fn set_special_power_creator(&mut self, owner: ObjectSlot, creator_id: ObjectId) {
        self.ctx.set_special_power_creator(owner, creator_id);
    }

    fn set_geometry_info(&mut self, owner: ObjectSlot, geom: &GeometryInfo) {
        self.ctx.set_geometry_info(owner, geom);
    }

    fn set_demoralized(&mut self, owner: ObjectSlot, frames: UnsignedInt) {
        self.ctx.set_demoralized(owner, frames);
    }

    fn reset_supply_dropzone_timer(&mut self, owner: ObjectSlot) {
        self.ctx.reset_supply_dropzone_timer(owner);
    }

    fn eject_pilot_dying(&mut self, owner: ObjectSlot) {
        self.ctx.eject_pilot_dying(owner);
    }

    fn dispatch_attempt_upgrade(&mut self, owner: ObjectSlot, mask: &UpgradeMaskType) {
        self.ctx.dispatch_attempt_upgrade(owner, mask);
    }

    fn dispatch_reset_upgrade(&mut self, owner: ObjectSlot, mask: &UpgradeMaskType) {
        self.ctx.dispatch_reset_upgrade(owner, mask);
    }

    fn contain_add(&mut self, container: ObjectSlot, passenger: ObjectSlot) {
        self.ctx.contain_add(container, passenger);
    }

    fn contain_remove(
        &mut self,
        container: ObjectSlot,
        passenger: ObjectSlot,
        expose_stealthed: Bool,
    ) {
        self.ctx
            .contain_remove(container, passenger, expose_stealthed);
    }

    fn contain_remove_all(&mut self, container: ObjectSlot, expose_stealthed: Bool) {
        self.ctx.contain_remove_all(container, expose_stealthed);
    }

    fn contain_kill_all(&mut self, container: ObjectSlot) {
        self.ctx.contain_kill_all(container);
    }

    fn contain_harm_and_force_exit_all(&mut self, container: ObjectSlot, dmg: &DamageInfo) {
        self.ctx.contain_harm_and_force_exit_all(container, dmg);
    }

    fn set_body_damage_state(&mut self, owner: ObjectSlot, new_state: BodyDamageType) {
        self.ctx.set_body_damage_state(owner, new_state);
    }

    fn set_contained_by(&mut self, passenger: ObjectSlot, container: Option<ObjectSlot>) {
        self.ctx.set_contained_by(passenger, container);
    }

    fn set_in_partition(&mut self, owner: ObjectSlot, present: Bool) {
        self.ctx.set_in_partition(owner, present);
    }

    fn set_object_position(&mut self, owner: ObjectSlot, pos: &Coord3D) {
        self.ctx.set_object_position(owner, pos);
    }

    fn set_object_orientation(&mut self, owner: ObjectSlot, angle: Real) {
        self.ctx.set_object_orientation(owner, angle);
    }

    fn set_object_transform_matrix(&mut self, owner: ObjectSlot, mtx: &Matrix3D) {
        self.ctx.set_object_transform_matrix(owner, mtx);
    }

    fn ai_process_collision(&mut self, owner: ObjectSlot, other: ObjectSlot) -> Bool {
        self.ctx.ai_process_collision(owner, other)
    }

    fn projectile_handle_collision(
        &mut self,
        owner: ObjectSlot,
        other: Option<ObjectSlot>,
    ) -> Bool {
        self.ctx.projectile_handle_collision(owner, other)
    }

    fn set_object_layer(&mut self, owner: ObjectSlot, layer: PathfindLayerEnum) {
        self.ctx.set_object_layer(owner, layer);
    }

    fn tunnel_tracker_mut(&mut self, player_index: Int) -> &mut TunnelTrackerState {
        self.ctx.tunnel_tracker_mut(player_index)
    }

    fn cave_register(&mut self, cave_index: Int) {
        self.ctx.cave_register(cave_index);
    }

    fn cave_unregister(&mut self, cave_index: Int) {
        self.ctx.cave_unregister(cave_index);
    }

    fn cave_set_original_team(&mut self, cave: ObjectSlot, team: TeamId) -> Bool {
        self.ctx.cave_set_original_team(cave, team)
    }

    fn cave_tracker_mut(&mut self, cave_index: Int) -> Option<&mut TunnelTrackerState> {
        self.ctx.cave_tracker_mut(cave_index)
    }

    fn launch_projectile(
        &mut self,
        proj: ObjectSlot,
        victim: Option<ObjectSlot>,
        victim_pos: &Coord3D,
        launcher: ObjectSlot,
        wslot: WeaponSlotType,
        weapon_name: &str,
        barrel: Int,
        exhaust_name: &str,
    ) {
        self.ctx.launch_projectile(
            proj,
            victim,
            victim_pos,
            launcher,
            wslot,
            weapon_name,
            barrel,
            exhaust_name,
        );
    }

    fn fire_projectile(
        &mut self,
        proj: ObjectSlot,
        victim: Option<ObjectSlot>,
        victim_pos: &Coord3D,
        weapon_name: &str,
        exhaust_name: &str,
    ) -> Bool {
        self.ctx
            .fire_projectile(proj, victim, victim_pos, weapon_name, exhaust_name)
    }

    fn calculate_countermeasure_to_divert_to(&mut self, victim: ObjectSlot) -> ObjectId {
        self.ctx.calculate_countermeasure_to_divert_to(victim)
    }

    fn reload_countermeasures(&mut self, owner: ObjectSlot) {
        self.ctx.reload_countermeasures(owner);
    }

    fn projectile_now_jammed(&mut self, projectile: ObjectSlot) {
        self.ctx.projectile_now_jammed(projectile);
    }

    fn report_missile_to_countermeasures(&mut self, target: ObjectSlot, missile: ObjectSlot) {
        self.ctx
            .report_missile_to_countermeasures(target, missile);
    }

    fn divert_projectile_to_target(&mut self, missile: ObjectSlot, frames: UnsignedInt) {
        self.ctx.divert_projectile_to_target(missile, frames);
    }

    fn set_bridge_passable(&mut self, bridge_id: ObjectId, passable: Bool) {
        self.ctx.set_bridge_passable(bridge_id, passable);
    }

    fn notify_bridge_tower_damage(&mut self, bridge_slot: ObjectSlot, dmg: &mut DamageInfo) {
        self.ctx.notify_bridge_tower_damage(bridge_slot, dmg);
    }

    fn update_bridge_damage_states(&mut self) {
        self.ctx.update_bridge_damage_states();
    }

    fn change_bridge_state(&mut self, layer: PathfindLayerEnum, repaired: Bool) {
        self.ctx.change_bridge_state(layer, repaired);
    }

    fn set_body_indestructible(&mut self, owner: ObjectSlot, indestructible: Bool) {
        self.ctx.set_body_indestructible(owner, indestructible);
    }

    fn with_bridge_scaffold(
        &mut self,
        owner: ObjectSlot,
        f: &mut dyn FnMut(&mut dyn BridgeScaffoldFacet),
    ) {
        self.ctx.with_bridge_scaffold(owner, f);
    }

    fn restore_bridge_record(&mut self, pos: &Coord3D, id: ObjectId, towers: [ObjectId; 4]) {
        self.ctx.restore_bridge_record(pos, id, towers);
    }

    fn delete_bridge(&mut self, bridge_object: ObjectId) {
        self.ctx.delete_bridge(bridge_object);
    }

    fn reserve_parking_space(
        &mut self,
        airfield: ObjectSlot,
        aircraft_id: ObjectId,
        offset: Real,
    ) -> Option<ParkingPlaceInfo> {
        self.ctx
            .reserve_parking_space(airfield, aircraft_id, offset)
    }

    fn release_parking_space(&mut self, airfield: ObjectSlot, aircraft_id: ObjectId) {
        self.ctx.release_parking_space(airfield, aircraft_id);
    }

    fn notify_spawn_slave_died(
        &mut self,
        master: ObjectSlot,
        slave_id: ObjectId,
        dmg: &DamageInfo,
    ) {
        self.ctx.notify_spawn_slave_died(master, slave_id, dmg);
    }

    fn start_rebuild_hole(
        &mut self,
        hole: ObjectSlot,
        rebuild_tmpl: ThingTemplateId,
        spawner_id: ObjectId,
    ) {
        self.ctx
            .start_rebuild_hole(hole, rebuild_tmpl, spawner_id);
    }

    fn record_mine_detonation(&mut self, mine_id: ObjectId, trigger_id: ObjectId) {
        self.ctx.record_mine_detonation(mine_id, trigger_id);
    }

    fn order_passenger(&mut self, passenger_id: ObjectId, order: &str) {
        self.ctx.order_passenger(passenger_id, order);
    }

    fn ai_mark_as_dead(&mut self, owner: ObjectSlot) {
        self.ctx.ai_mark_as_dead(owner);
    }

    fn deselect_object(
        &mut self,
        owner: ObjectSlot,
        player_mask: UnsignedShort,
        affect_drag_selection: Bool,
    ) {
        self.ctx
            .deselect_object(owner, player_mask, affect_drag_selection);
    }

    fn trigger_slow_death_with_caller(
        &mut self,
        owner: ObjectSlot,
        caller_slot: ModuleSlot,
        caller_applicable: Bool,
        caller_prob: Int,
        dmg: &DamageInfo,
    ) -> Bool {
        self.ctx.trigger_slow_death_with_caller(
            owner,
            caller_slot,
            caller_applicable,
            caller_prob,
            dmg,
        )
    }

    fn apply_fling_physics(&mut self, owner: ObjectSlot, force: &Coord3D, orientation: Real) {
        self.ctx.apply_fling_physics(owner, force, orientation);
    }

    fn notify_slaver_die(&mut self, owner: ObjectSlot) {
        self.ctx.notify_slaver_die(owner);
    }

    fn mark_stealth_detected(&mut self, owner: ObjectSlot, frames: UnsignedInt) {
        self.ctx.mark_stealth_detected(owner, frames);
    }

    fn receive_stealth_grant(&mut self, owner: ObjectSlot, active: Bool, frames: UnsignedInt) {
        self.ctx.receive_stealth_grant(owner, active, frames);
    }

    fn rng_client_real(&mut self, lo: Real, hi: Real) -> Real {
        self.ctx.rng_client_real(lo, hi)
    }

    fn reset_dynamic_physics(&mut self, owner: ObjectSlot) {
        self.ctx.reset_dynamic_physics(owner);
    }

    fn record_vehicle_disguised(&mut self, owner: ObjectSlot) {
        self.ctx.record_vehicle_disguised(owner);
    }

    fn record_unit_entered_tunnel_network(&mut self, owner: ObjectSlot) {
        self.ctx.record_unit_entered_tunnel_network(owner);
    }

    fn record_structure_production(&mut self, structure: ObjectSlot) {
        self.ctx.record_structure_production(structure);
    }

    fn radar_readd_object(&mut self, owner: ObjectSlot) {
        self.ctx.radar_readd_object(owner);
    }

    fn radar_event(&mut self, call: RadarEventCall) -> Bool {
        self.ctx.radar_event(call)
    }

    fn contain_recalc_apparent_controlling_player(&mut self, container: ObjectSlot) {
        self.ctx.contain_recalc_apparent_controlling_player(container);
    }

    fn spawn_reveal_slaves(&mut self, owner: ObjectSlot) {
        self.ctx.spawn_reveal_slaves(owner);
    }

    fn stealth_disguise_as_object(&mut self, owner: ObjectSlot, target: Option<ObjectSlot>) {
        self.ctx.stealth_disguise_as_object(owner, target);
    }

    fn set_stealth_detector_enabled(&mut self, owner: ObjectSlot, enabled: Bool) {
        self.ctx.set_stealth_detector_enabled(owner, enabled);
    }

    fn with_contain(
        &mut self,
        container: ObjectSlot,
        f: &mut dyn FnMut(&mut dyn BehaviorModule, &mut dyn SimApi, ModuleContext),
    ) -> Bool {
        self.ctx.with_contain(container, f)
    }

    fn with_behavior_named(
        &mut self,
        owner: ObjectSlot,
        name: &str,
        f: &mut dyn FnMut(&mut dyn BehaviorModule, &mut dyn SimApi, ModuleContext),
    ) -> Bool {
        self.ctx.with_behavior_named(owner, name, f)
    }

    fn pathfinder_reseat_unit(&mut self, owner: ObjectSlot) {
        self.ctx.pathfinder_reseat_unit(owner);
    }

    fn contain_object_wants(
        &mut self,
        container: ObjectSlot,
        obj: ObjectId,
        wants: ObjectEnterExitType,
    ) {
        self.ctx.contain_object_wants(container, obj, wants);
    }

    fn order_ai_exit(
        &mut self,
        rider: ObjectSlot,
        container: ObjectSlot,
        cmd_source: CommandSourceType,
    ) {
        self.ctx.order_ai_exit(rider, container, cmd_source);
    }

    fn take_deferred_ops(&mut self, module: ModuleSlot) -> Vec<crate::arena::DeferredSelfOp> {
        self.ctx.take_deferred_ops(module)
    }

    fn ai_evacuate_instantly(&mut self, owner: ObjectSlot, cmd_source: CommandSourceType) {
        self.ctx.ai_evacuate_instantly(owner, cmd_source);
    }

    fn order_ai_exit_instantly(
        &mut self,
        rider: ObjectSlot,
        container: ObjectSlot,
        cmd_source: CommandSourceType,
    ) {
        self.ctx.order_ai_exit_instantly(rider, container, cmd_source);
    }

    fn set_experience_and_level(&mut self, owner: ObjectSlot, experience: Int) {
        self.ctx.set_experience_and_level(owner, experience);
    }

    fn contain_process_damage_to_contained(&mut self, container: ObjectSlot, percent_damage: Real) {
        self.ctx
            .contain_process_damage_to_contained(container, percent_damage);
    }

    fn exit_object_via_door(&mut self, container: ObjectSlot, obj: ObjectSlot, door: ExitDoorType) {
        self.ctx.exit_object_via_door(container, obj, door);
    }

    fn set_object_team(&mut self, owner: ObjectSlot, new_team: TeamId) {
        self.ctx.set_object_team(owner, new_team);
    }

    fn set_physics_allow_to_fall(&mut self, owner: ObjectSlot, allow: Bool) {
        self.ctx.set_physics_allow_to_fall(owner, allow);
    }

    fn physics_clear_acceleration(&mut self, owner: ObjectSlot) {
        self.ctx.physics_clear_acceleration(owner);
    }

    fn physics_scrub_velocity_2d(&mut self, owner: ObjectSlot, desired_velocity: Real) {
        self.ctx
            .physics_scrub_velocity_2d(owner, desired_velocity);
    }

    fn physics_apply_force(&mut self, owner: ObjectSlot, force: &Coord3D) {
        self.ctx.physics_apply_force(owner, force);
    }

    fn physics_apply_shock(&mut self, owner: ObjectSlot, force: &Coord3D) {
        self.ctx.physics_apply_shock(owner, force);
    }

    fn physics_apply_motive_force(&mut self, owner: ObjectSlot, force: &Coord3D) {
        self.ctx.physics_apply_motive_force(owner, force);
    }

    fn physics_apply_random_rotation(&mut self, owner: ObjectSlot) {
        self.ctx.physics_apply_random_rotation(owner);
    }

    fn physics_set_roll_rate(&mut self, owner: ObjectSlot, rate: Real) {
        self.ctx.physics_set_roll_rate(owner, rate);
    }

    fn set_locomotor_max_braking(&mut self, owner: ObjectSlot, max_braking: Real) {
        self.ctx.set_locomotor_max_braking(owner, max_braking);
    }

    fn physics_set_yaw_rate(&mut self, owner: ObjectSlot, rate: Real) {
        self.ctx.physics_set_yaw_rate(owner, rate);
    }

    fn pathfinder_create_wall(&mut self, owner: ObjectSlot) {
        self.ctx.pathfinder_create_wall(owner);
    }

    fn pathfinder_remove_wall(&mut self, owner: ObjectSlot) {
        self.ctx.pathfinder_remove_wall(owner);
    }

    fn record_cleared_garrisoned_building(&mut self, owner: ObjectSlot) {
        self.ctx.record_cleared_garrisoned_building(owner);
    }

    fn physics_set_pitch_rate(&mut self, owner: ObjectSlot, rate: Real) {
        self.ctx.physics_set_pitch_rate(owner, rate);
    }

    fn physics_set_is_in_free_fall(&mut self, owner: ObjectSlot, in_free_fall: Bool) {
        self.ctx.physics_set_is_in_free_fall(owner, in_free_fall);
    }

    fn ai_idle(&mut self, owner: ObjectSlot, cmd_source: CommandSourceType) {
        self.ctx.ai_idle(owner, cmd_source);
    }

    fn ai_cancel_all_dozer_tasks(&mut self, owner: ObjectSlot) {
        self.ctx.ai_cancel_all_dozer_tasks(owner);
    }

    fn ai_hunt(&mut self, owner: ObjectSlot, cmd_source: CommandSourceType) {
        self.ctx.ai_hunt(owner, cmd_source);
    }

    fn ai_move_to_position(
        &mut self,
        owner: ObjectSlot,
        pos: &Coord3D,
        cmd_source: CommandSourceType,
    ) {
        self.ctx.ai_move_to_position(owner, pos, cmd_source);
    }

    fn ai_follow_path(
        &mut self,
        owner: ObjectSlot,
        path: &[Coord3D],
        ignore_obj: Option<ObjectSlot>,
        cmd_source: CommandSourceType,
    ) {
        self.ctx
            .ai_follow_path(owner, path, ignore_obj, cmd_source);
    }

    fn ai_hack_internet(&mut self, owner: ObjectSlot, cmd_source: CommandSourceType) {
        self.ctx.ai_hack_internet(owner, cmd_source);
    }

    fn ai_follow_waypoint_path(
        &mut self,
        owner: ObjectSlot,
        waypoint: UnsignedInt,
        cmd_source: CommandSourceType,
    ) {
        self.ctx.ai_follow_waypoint_path(owner, waypoint, cmd_source);
    }

    fn ai_set_path_extra_distance(&mut self, owner: ObjectSlot, distance: Real) {
        self.ctx.ai_set_path_extra_distance(owner, distance);
    }

    fn ai_set_desired_speed(&mut self, owner: ObjectSlot, speed: Real) {
        self.ctx.ai_set_desired_speed(owner, speed);
    }

    fn ai_rappel_into(
        &mut self,
        owner: ObjectSlot,
        target: Option<ObjectId>,
        pos: &Coord3D,
        cmd_source: CommandSourceType,
    ) {
        self.ctx.ai_rappel_into(owner, target, pos, cmd_source);
    }

    fn ai_set_attitude(&mut self, owner: ObjectSlot, attitude: AttitudeType) {
        self.ctx.ai_set_attitude(owner, attitude);
    }

    fn set_team_common_target(&mut self, owner: ObjectSlot, target: ObjectId) {
        self.ctx.set_team_common_target(owner, target);
    }

    fn object_take_clearable_last_attacker(&mut self, owner: ObjectSlot) -> ObjectId {
        self.ctx.object_take_clearable_last_attacker(owner)
    }

    fn ai_wake_up_and_attempt_to_target(&mut self, owner: ObjectSlot) {
        self.ctx.ai_wake_up_and_attempt_to_target(owner);
    }

    fn set_locomotor_max_lift(&mut self, owner: ObjectSlot, max_lift: Real) {
        self.ctx.set_locomotor_max_lift(owner, max_lift);
    }

    fn set_locomotor_max_turn_rate(&mut self, owner: ObjectSlot, max_turn_rate: Real) {
        self.ctx.set_locomotor_max_turn_rate(owner, max_turn_rate);
    }

    fn set_locomotor_allow_invalid_position(&mut self, owner: ObjectSlot, allow: Bool) {
        self.ctx.set_locomotor_allow_invalid_position(owner, allow);
    }

    fn set_locomotor_ultra_accurate(&mut self, owner: ObjectSlot, ultra: Bool) {
        self.ctx.set_locomotor_ultra_accurate(owner, ultra);
    }

    fn set_locomotor_close_enough_dist(&mut self, owner: ObjectSlot, dist: Real) {
        self.ctx.set_locomotor_close_enough_dist(owner, dist);
    }

    fn set_locomotor_close_enough_dist_3d(&mut self, owner: ObjectSlot, is_3d: Bool) {
        self.ctx.set_locomotor_close_enough_dist_3d(owner, is_3d);
    }

    #[cfg_attr(feature = "call-sites", track_caller)]
    fn find_position_around(
        &mut self,
        center: &Coord3D,
        options: &FindPositionOptions,
    ) -> Option<Coord3D> {
        self.ctx.find_position_around(center, options)
    }

    fn pathfinder_add_object(&mut self, owner: ObjectSlot) {
        self.ctx.pathfinder_add_object(owner);
    }

    fn pathfinder_adjust_destination(&mut self, owner: ObjectSlot, dest: &mut Coord3D) -> Bool {
        self.ctx.pathfinder_adjust_destination(owner, dest)
    }

    fn ai_follow_exit_production_path(
        &mut self,
        owner: ObjectSlot,
        path: &[Coord3D],
        ignore_obj: Option<ObjectSlot>,
        cmd_source: CommandSourceType,
    ) {
        self.ctx
            .ai_follow_exit_production_path(owner, path, ignore_obj, cmd_source);
    }

    fn pathfinder_adjust_to_possible_destination(
        &mut self,
        owner: ObjectSlot,
        dest: &mut Coord3D,
    ) -> Bool {
        self.ctx
            .pathfinder_adjust_to_possible_destination(owner, dest)
    }

    fn pathfinder_update_goal(
        &mut self,
        owner: ObjectSlot,
        pos: &Coord3D,
        layer: PathfindLayerEnum,
    ) {
        self.ctx.pathfinder_update_goal(owner, pos, layer);
    }

    fn pathfinder_update_pos(&mut self, owner: ObjectSlot) {
        self.ctx.pathfinder_update_pos(owner);
    }

    fn ai_construct(&mut self, owner: ObjectSlot) {
        self.ctx.ai_construct(owner);
    }

    fn rebuild_hole_construct(
        &mut self,
        worker: ObjectSlot,
        what: ThingTemplateId,
        pos: &Coord3D,
        angle: Real,
        team: TeamId,
    ) -> Option<ObjectSlot> {
        self.ctx
            .rebuild_hole_construct(worker, what, pos, angle, team)
    }

    fn ai_resume_construction(&mut self, builder: ObjectSlot, target: ObjectSlot) {
        self.ctx.ai_resume_construction(builder, target);
    }

    fn ai_transfer_attack(&mut self, owner: ObjectSlot, from: ObjectId, to: ObjectId) {
        self.ctx.ai_transfer_attack(owner, from, to);
    }

    fn ai_init_state_machine(&mut self, owner: ObjectSlot) {
        self.ctx.ai_init_state_machine(owner);
    }

    fn ai_choose_locomotor_set(&mut self, owner: ObjectSlot, set_type: LocomotorSetType) {
        self.ctx.ai_choose_locomotor_set(owner, set_type);
    }

    fn ai_locomotor_distance_to_goal(&mut self, owner: ObjectSlot) -> Real {
        self.ctx.ai_locomotor_distance_to_goal(owner)
    }

    fn ai_next_mood_target(
        &mut self,
        owner: ObjectSlot,
        called_by_ai: Bool,
        called_during_idle: Bool,
    ) -> Option<ObjectSlot> {
        self.ctx
            .ai_next_mood_target(owner, called_by_ai, called_during_idle)
    }

    fn client(&mut self) -> &mut dyn ClientSink {
        self.ctx.client()
    }

    fn resident_state_mut(&mut self, module: ModuleSlot) -> Option<&mut dyn std::any::Any> {
        self.ctx.resident_state_mut(module)
    }

    fn paths(&mut self) -> &mut dyn PathServices {
        self.ctx.paths()
    }

    fn rng_client_int(&mut self, lo: Int, hi: Int) -> Int {
        self.ctx.rng_client_int(lo, hi)
    }

    fn set_object_construction_percent(&mut self, owner: ObjectSlot, percent: Real) {
        self.ctx.set_object_construction_percent(owner, percent);
    }

    fn body_evaluate_visual_condition(&mut self, owner: ObjectSlot) {
        self.ctx.body_evaluate_visual_condition(owner);
    }

    fn player_on_structure_construction_complete(
        &mut self,
        structure: ObjectSlot,
        is_rebuild: Bool,
    ) {
        self.ctx
            .player_on_structure_construction_complete(structure, is_rebuild);
    }

    fn object_template_id(&self, owner: ObjectSlot) -> Option<ThingTemplateId> {
        self.ctx.object_template_id(owner)
    }

    fn topple_object(
        &mut self,
        owner: ObjectSlot,
        direction: &Coord3D,
        speed: Real,
        options: UnsignedInt,
    ) {
        self.ctx.topple_object(owner, direction, speed, options);
    }

    fn pathfinder_remove_object(&mut self, owner: ObjectSlot) {
        self.ctx.pathfinder_remove_object(owner)
    }

    fn pathfinder_reclassify_rubble(&mut self, owner: ObjectSlot) {
        self.ctx.pathfinder_reclassify_rubble(owner);
    }

    fn leave_ai_group(&mut self, owner: ObjectSlot) {
        self.ctx.leave_ai_group(owner);
    }

    fn stop_all_bone_fx(&mut self, owner: ObjectSlot) {
        self.ctx.stop_all_bone_fx(owner);
    }

    fn add_floating_money_text(&mut self, owner: ObjectSlot, pos: &Coord3D, amount: Int) {
        self.ctx.add_floating_money_text(owner, pos, amount);
    }

    fn auto_deposit_boost_upgrade(&mut self, name: &str) -> Option<UpgradeMaskType> {
        self.ctx.auto_deposit_boost_upgrade(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_position_around_ignores_dirty_objects_after_partition_update() {
        let mut sim = SimContext::new();
        sim.init_partition(
            20.0,
            Region3D {
                lo: Coord3D::new(0.0, 0.0, 0.0),
                hi: Coord3D::new(200.0, 200.0, 100.0),
            },
        );
        let center_a = Coord3D::new(50.0, 50.0, 0.0);
        let center_b = Coord3D::new(100.0, 100.0, 0.0);
        let opts = FindPositionOptions {
            flags: FPF_NONE,
            min_radius: 0.0,
            max_radius: 0.0,
            start_angle: Some(0.0),
            ..FindPositionOptions::default()
        };
        let geom = GeometryInfo::new(GeometryType::Sphere, TRUE, 10.0, 10.0, 10.0);

        // Before `update_partition()` has ever run, the synthetic fallback detects objects.
        let early = sim.spawn_object_with_status(
            ThingTemplateId(1),
            TeamId(1),
            center_a,
            0.0,
            ObjectStatusMaskType::new(),
        );
        SimApi::set_geometry_info(&mut sim, early, &geom);
        assert!(!sim.world.partition.updated_since_last_reset());
        assert_eq!(sim.find_position_around(&center_a, &opts), None);

        // Once `update_partition()` runs, newly spawned dirty objects are ignored until updated.
        sim.update_partition();
        assert!(sim.world.partition.updated_since_last_reset());
        let late = sim.spawn_object_with_status(
            ThingTemplateId(1),
            TeamId(1),
            center_b,
            0.0,
            ObjectStatusMaskType::new(),
        );
        SimApi::set_geometry_info(&mut sim, late, &geom);
        assert_eq!(sim.find_position_around(&center_b, &opts), Some(center_b));

        sim.update_partition();
        assert_eq!(sim.find_position_around(&center_b, &opts), None);
    }

    /// `PartitionManager::tryPosition` (PartitionManager.cpp:3862) has no `isDestroyed` test:
    /// an object waiting in the destroy list still blocks a spot. A dying vehicle's hulk
    /// that is already marked destroyed made a salvage crate land on its own spot.
    #[test]
    fn find_position_around_is_blocked_by_destroyed_object() {
        let mut sim = SimContext::new();
        sim.init_partition(
            20.0,
            Region3D {
                lo: Coord3D::new(0.0, 0.0, 0.0),
                hi: Coord3D::new(200.0, 200.0, 100.0),
            },
        );
        let center = Coord3D::new(100.0, 100.0, 0.0);
        let opts = FindPositionOptions {
            flags: FPF_NONE,
            min_radius: 0.0,
            max_radius: 0.0,
            start_angle: Some(0.0),
            ..FindPositionOptions::default()
        };
        let geom = GeometryInfo::new(GeometryType::Sphere, TRUE, 10.0, 10.0, 10.0);
        let mut status = ObjectStatusMaskType::new();
        status.set(ObjectStatusType::Destroyed.as_i32(), 1);
        let hulk =
            sim.spawn_object_with_status(ThingTemplateId(1), TeamId(1), center, 0.0, status);
        SimApi::set_geometry_info(&mut sim, hulk, &geom);
        sim.update_partition();
        assert!(sim.world.objects.get(hulk).is_some_and(ObjectRecord::is_destroyed));
        assert_eq!(sim.find_position_around(&center, &opts), None);
    }

    /// `PartitionManager::tryPosition` has no test for containment: a rider still in the
    /// partition (a parachute's, `ParachuteContain::isEnclosingContainerFor` is FALSE)
    /// blocks the spot, as a tank dropped by a parachute blocks a salvage crate in
    /// generated game g1_015. An enclosed rider left the partition and does not.
    #[test]
    fn find_position_around_is_blocked_by_a_rider_still_in_the_partition() {
        for (registered, want_blocked) in [(TRUE, true), (FALSE, false)] {
            let mut sim = SimContext::new();
            sim.init_partition(
                20.0,
                Region3D {
                    lo: Coord3D::new(0.0, 0.0, 0.0),
                    hi: Coord3D::new(200.0, 200.0, 100.0),
                },
            );
            let center = Coord3D::new(100.0, 100.0, 0.0);
            let opts = FindPositionOptions {
                flags: FPF_NONE,
                min_radius: 0.0,
                max_radius: 0.0,
                start_angle: Some(0.0),
                ..FindPositionOptions::default()
            };
            let geom = GeometryInfo::new(GeometryType::Sphere, TRUE, 10.0, 10.0, 10.0);
            let status = ObjectStatusMaskType::new();
            let chute = sim.spawn_object_with_status(
                ThingTemplateId(1),
                TeamId(1),
                Coord3D::new(10.0, 10.0, 0.0),
                0.0,
                status.clone(),
            );
            let rider =
                sim.spawn_object_with_status(ThingTemplateId(1), TeamId(1), center, 0.0, status);
            SimApi::set_geometry_info(&mut sim, rider, &geom);
            SimApi::set_contained_by(&mut sim, rider, Some(chute));
            SimApi::set_in_partition(&mut sim, rider, registered);
            sim.update_partition();
            assert_eq!(
                sim.find_position_around(&center, &opts).is_none(),
                want_blocked,
                "rider in the partition: {registered}"
            );
        }
    }
}
