//! `WP-5.0` / `WP-5.1`: Core simulation spine (`SimContext`, `RulesRegistry`, `SimWorld`,
//! `ObjectRecord`, `SimView`, `SimApi`, `ClientSink`).
//!
//! Enforces strict three-layer separation (`docs/ARCHITECTURE_SPEC.md` §1.2–§1.5):
//! 1. [`RulesRegistry`] (immutable during a match; reset truncates map overrides)
//! 2. [`SimWorld`] (all mutable state hashed by `GameLogic::getCRC`)
//! 3. [`ClientSink`] (write-only visual/audio notifications, no-op in headless simulation)

mod bridges;
pub mod hidden_gaps;
mod client_events;
mod kill_scoring;
mod load_support;
mod pathfind_map;
mod player_commands;
mod player_update;
mod production;
mod rules_registry;
mod object_record;
mod world_methods;
mod object_lifecycle;
mod module_dispatch;
mod players_teams;
mod veterancy_upgrades;
mod special_powers;
mod combat;
mod ai_orders;
mod containers;
mod partition_queries;
mod shroud_vision;
mod radar_objects;
pub use radar_objects::{
    create_event_at as radar_create_event_at, is_locally_controlled, RadarEventCall, RadarFeedback,
    UnderAttackKind,
};
pub mod relations;
mod script_queries;
mod core_access;

/// The sub-traits that make up [`SimView`] and [`SimApi`], one per topic file. A
/// `&dyn SimView` / `&mut dyn SimApi` reaches every method; a concrete `SimContext`
/// reaches a method only with its sub-trait in scope: `use crate::sim::prelude::*;`.
pub mod prelude {
    pub use super::ai_orders::{AiOrderApi, AiOrderView};
    pub use super::bridges::{BridgeApi, BridgeView};
    pub use super::combat::{CombatApi, CombatView};
    pub use super::containers::{ContainApi, ContainView};
    pub use super::core_access::{CoreApi, CoreView};
    pub use super::module_dispatch::{ModuleDispatchApi, ModuleDispatchView};
    pub use super::object_lifecycle::{LifecycleApi, LifecycleView};
    pub use super::partition_queries::{PartitionApi, PartitionView};
    pub use super::pathfind_map::{PathfindMapApi, PathfindMapView};
    pub use super::player_commands::PlayerCommandApi;
    pub use super::players_teams::{PlayerTeamApi, PlayerTeamView};
    pub use super::production::{ProductionApi, ProductionView};
    pub use super::radar_objects::RadarApi;
    pub use super::shroud_vision::{ShroudApi, ShroudView};
    pub use super::special_powers::{SpecialPowerApi, SpecialPowerView};
    pub use super::veterancy_upgrades::{VeterancyApi, VeterancyView};
}
pub use prelude::*;

use std::collections::{BTreeMap, BTreeSet};

use crate::arena::{
    DeferredSelfOp, FacetMask, ModuleArena, ModuleContext, ModuleSidecar, ModuleSlot, ObjectArena, ObjectSlot, TakeError, ThingTemplateId,
};
use crate::combat::armor::ArmorStore;
use crate::combat::damage::PlayerMaskType;
use crate::combat::damage_fx::DamageFXStore;
use crate::combat::locomotor::{Locomotor, LocomotorStore};
use crate::combat::locomotor_set::LocomotorSetType;
use crate::economy::MAX_PLAYER_COUNT;
use crate::gamelogic::global_data::{
    BodyDamageType, GlobalData,
};
use crate::modules::update::physics_update::PhysicsState;
use crate::modules::{
    AttitudeType, BehaviorModule, CommandSourceType, ModuleDataStore, ModuleRegistry, ParkingPlaceFacet,
};
use crate::ai::seams::{NoPathServices, PathServices, SharedAiSeams};
use crate::modules::update::ai_update::{AiCommandParms, AiCommandType, AiUpdate};
use crate::rules::special_power::{SpecialPowerObjectAccess, SpecialPowerTemplate};
use crate::modules::update::special_ability_update::AbilityFeedback;
use crate::rules::command_button::{CommandButtonId, CommandStore, ControlBarOverrideKey};
use crate::object::experience_tracker::{ExperienceParentAccess, ExperienceTrackerState};
use crate::object::thing::{make_align_to_normal_matrix, Thing, ThingTerrainAccess};
use crate::object::thing_factory::ThingFactory;
use crate::object::thing_template::{
    GameTextLookup, ThingTemplate, };
use crate::object::weapon::WeaponStore;
use crate::player::player_list::PlayerList;
use crate::object::weapon_effects::WeaponStoreState;
use crate::object::weapon_set::{
    CanAttackResult, WeaponSet, WeaponSetConditionType, WeaponSlotType,
    WEAPONSLOT_COUNT,
};
use crate::pathfinder::pathfind_cell::CellType as PathfindCellType;
use crate::pathfinder::pathfind_constants::PathfindLayerEnum;
use crate::rules::combat_types::{
    ArmorSetFlags, DamageType, WeaponSetFlags, WeaponSetType,
    ARMORSET_COUNT,
};
use crate::rules::disabled_types::{DisabledMaskType, DisabledType, DISABLED_COUNT};
use crate::rules::kind_of::KindOfType;
use crate::rules::model_state::{ModelConditionFlagType, ModelConditionFlags};
use crate::rules::object_status_types::{ObjectStatusMaskType, ObjectStatusType};
use crate::rules::science::{ScienceStore, ScienceType};
use crate::rules::special_power::SpecialPowerStore;
use crate::rules::special_power_types::SpecialPowerType;
use crate::rules::upgrade::{UpgradeCenter, UpgradeMaskType, };
use crate::scheduler::SleepyUpdateHeap;
use crate::spatial::cave_system::{CaveSystem, CaveTunnelTracker};
use crate::spatial::crate_system::CrateSystem;
use crate::spatial::partition_collide::CollisionHost;
use crate::spatial::partition_grid::{PartitionGrid, PartitionObject};
use crate::modules::update::horde_update::TerrainDecalType;
use crate::spatial::partition_query::{
    DistanceCalculationType, IterOrderType, QueryCenter,
};
use crate::spatial::partition_shroud::{CellShroudStatus, SightingInfo};
use zh_common::core::name_key_generator::NameKeyGenerator;
use zh_common::math::geometry::GeometryInfo;
use zh_common::math::{
    real_to_int_floor, Coord3D, Matrix3D,
};
use zh_common::random_value::PrngState;
use zh_common::types::{
    Bool, Int, NameKeyType, ObjectId, Real, Relationship, TeamId, UnsignedInt, UnsignedShort,
    VeterancyLevel, XferVersion, FALSE, TRUE,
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
    pub ai_dead: Bool,
    /// `Object::m_physics`: the members of the object's `PhysicsBehavior`.
    pub physics: Option<Box<PhysicsState>>,
    /// The members of the object's `RailroadBehavior`.
    pub railroad: Option<Box<crate::modules::update::railroad_guide_ai_update::RailroadState>>,
    pub ai_attitude: AttitudeType,
    pub ai_free_to_exit: Bool,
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

/// Read-only simulation view passed to `Snapshot::xfer` and const module queries.
///
/// A union: its methods are declared in per-topic sub-traits, each in the topic file
/// that implements it for `SimContext` (`combat.rs` holds `CombatView`, ...), and every
/// type that implements them all is a `SimView`. A new query goes into its topic's
/// sub-trait; a new topic adds its sub-trait here, below and in [`prelude`].
pub trait SimView:
    AiOrderView
    + BridgeView
    + CombatView
    + ContainView
    + CoreView
    + ModuleDispatchView
    + LifecycleView
    + PartitionView
    + PathfindMapView
    + PlayerTeamView
    + ProductionView
    + ShroudView
    + SpecialPowerView
    + VeterancyView
{
}

impl<T> SimView for T where
    T: AiOrderView
        + BridgeView
        + CombatView
        + ContainView
        + CoreView
        + ModuleDispatchView
        + LifecycleView
        + PartitionView
        + PathfindMapView
        + PlayerTeamView
        + ProductionView
        + ShroudView
        + SpecialPowerView
        + VeterancyView
{
}

/// Mutable simulation interface passed into all [`BehaviorModule`] facet callbacks.
///
/// A union of `SimView` and the per-topic `*Api` sub-traits, as `SimView` is of the
/// `*View` ones.
pub trait SimApi:
    SimView
    + AiOrderApi
    + BridgeApi
    + CombatApi
    + ContainApi
    + CoreApi
    + ModuleDispatchApi
    + LifecycleApi
    + PartitionApi
    + PathfindMapApi
    + PlayerCommandApi
    + PlayerTeamApi
    + ProductionApi
    + RadarApi
    + ShroudApi
    + SpecialPowerApi
    + VeterancyApi
{
}

impl<T> SimApi for T where
    T: SimView
        + AiOrderApi
        + BridgeApi
        + CombatApi
        + ContainApi
        + CoreApi
        + ModuleDispatchApi
        + LifecycleApi
        + PartitionApi
        + PathfindMapApi
        + PlayerCommandApi
        + PlayerTeamApi
        + ProductionApi
        + RadarApi
        + ShroudApi
        + SpecialPowerApi
        + VeterancyApi
{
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
        // frame, which the update's return replaces. GarrisonContain::onDamage
        // (GarrisonContain.cpp:1101) has an empty body.
        "onDamage" => {
            matches!(module, "PoisonedBehavior" | "FlammableUpdate" | "AutoHealBehavior" | "GarrisonContain")
                || OPEN_CONTAIN.contains(&module)
        }
        // OpenContain.h:104 is empty and a body has none; TechBuildingBehavior's own
        // wake-up is applied by its `onDie`, which made the capture.
        // Any other module keeps `BehaviorModule::onCapture`, which is empty: only the modules
        // below override it (GameLogic/Module/*.h), so a refusal of any other changes nothing.
        // `OPEN_CONTAIN` is not a shortcut here: `TransportContain` overrides `onCapture`
        // (TransportContain.h:81) to empty itself.
        "onCapture" => {
            const OVERRIDES: [&str; 12] = [
                "BattlePlanUpdate",
                "TunnelContain",
                "HelixContain",
                "RiderChangeContain",
                "SpyVisionUpdate",
                "CostModifierUpgrade",
                "TransportContain",
                "PropagandaTowerBehavior",
                "OverchargeBehavior",
                "OverlordContain",
                "RadarUpgrade",
                "PowerPlantUpgrade",
            ];
            module == "TechBuildingBehavior"
                || module == "GarrisonContain"
                || module.ends_with("Body")
                || !OVERRIDES.contains(&module)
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
    /// Set while the port's own file loads (it has `CHUNK_ZhExtra`): each object's
    /// disabled state, its special powers' pause and each player's power are in the file,
    /// so the brownouts the load passes through on the way to them change nothing.
    pub exact_load: bool,
    /// `AIPlayer::onUnitProduced` calls (factory, unit), as logged; the AI player's own
    /// work is `ai::ai_team_queue::on_unit_produced_in_sim`.
    pub units_produced: Vec<(ObjectId, ObjectId)>,
    /// `(obj_id, old_team, new_team)` from same-player team transfers in `SimContext`.
    pub pending_team_member_moves: Vec<(ObjectId, TeamId, TeamId)>,
    /// `Team::setActive` calls made where the team factory is out of reach (an AI state's
    /// `obj->getTeam()->setActive()`), in order: `flush_pending_team_member_moves` applies
    /// them, at the latest when the AI players update in the same frame, so none is
    /// pending at a CRC or a save.
    pub pending_team_activations: Vec<TeamId>,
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
        self.dispatch_hook(Some("dispatchParking"), mod_slot, |m, sim, ctx| {
            m.as_parking_place_mut().map(|p| f(p, sim, ctx))
        })
        .ok()
        .flatten()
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

#[cfg(test)]
mod tests;
