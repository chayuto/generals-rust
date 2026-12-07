//! `PKT-324`: `EMPUpdate` and `LeafletDropBehavior` (`EMPUpdate.h`, `EMPUpdate.cpp`):
//! the pulse that disables vehicles and structures and drops aircraft, and the leaflet
//! bomb that disables enemies.
//!
//! Golden test: `crates/zh_logic/tests/updates/golden_emp_update.rs`.
//!
//! Left out because nothing in the simulation reads them: the tints, the drawable's
//! scale and the particle systems. The logic draws that place the disable sparks are
//! kept, made whenever the particle system template resolves.
//!
//! Neither class chains to `UpdateModule`'s `crc`, `xfer` or `loadPostProcess`, so a
//! loaded module keeps the schedule and timers its constructor chose.

use crate::ai::ai_player::FACTION_STRUCTURE_KINDS;
use crate::arena::{ModuleContext, ObjectSlot};
use crate::combat::damage::DamageInfo;
use crate::modules::behavior::behavior_module::xfer_module_version;
use crate::modules::contain::open_contain::kill_object;
use crate::modules::module::{BehaviorModule, DieFacet, ModuleData, UpdateFacet};
use crate::modules::module_data::parse::{boolean, duration, kind_of, particle_system, real, rgb};
use crate::modules::module_data::{module_data, parse_data};
use crate::modules::module_factory::ModuleParseContext;
use crate::rules::combat_types::{DamageType, DeathType};
use crate::rules::disabled_types::DisabledType;
use crate::rules::kind_of::{KindOfMaskType, KindOfType};
use crate::rules::object_status_types::ObjectStatusType;
use crate::sim::{SimApi, SimView};
use std::any::Any;
use zh_common::ini::{IniError, IniReader};
use zh_common::math::gamemath::PI;
use zh_common::math::{gm_ceilf, Coord3D, RGBColor};
use zh_common::types::{
    Bool, Int, NameKeyType, ObjectId, Real, Relationship, UnsignedInt, UpdateSleepTime, FALSE, TRUE,
};
use zh_common::xfer::{Xfer, XferError};

/// `WEAPON_AFFECTS_ALLIES`.
const WEAPON_AFFECTS_ALLIES: UnsignedInt = 0x02;

/// `parseBitString32` with `TheWeaponAffectsMaskNames`.
fn weapon_affects(
    v: &mut UnsignedInt,
    r: &mut IniReader<'_>,
    _: &ModuleParseContext<'_>,
) -> Result<(), IniError> {
    const NAMES: [&str; 7] = [
        "SELF",
        "ALLIES",
        "ENEMIES",
        "NEUTRALS",
        "SUICIDE",
        "NOT_SIMILAR",
        "NOT_AIRBORNE",
    ];
    r.parse_bit_string32(v, &NAMES)
}

module_data! {
    /// `EMPUpdateModuleData`.
    EMPUpdateModuleData = "EMPUpdate";
    "Lifetime" => life_frames: UnsignedInt = 1, duration;
    "StartFadeTime" => start_fade_frame: UnsignedInt = 0, duration;
    "StartScale" => start_scale: Real = 1.0, real;
    "DisabledDuration" => disabled_duration: UnsignedInt = 0, duration;
    "TargetScaleMax" => target_scale_max: Real = 1.0, real;
    "TargetScaleMin" => target_scale_min: Real = 1.0, real;
    "StartColor" => start_color: RGBColor = RGBColor { red: 1.0, green: 1.0, blue: 1.0 }, rgb;
    "EndColor" => end_color: RGBColor = RGBColor { red: 0.0, green: 0.0, blue: 0.0 }, rgb;
    "DisableFXParticleSystem" => disable_fx_particle_system: Option<String> = None,
        particle_system;
    "SparksPerCubicFoot" => sparks_per_cubic_foot: Real = 0.001, real;
    "EffectRadius" => effect_radius: Real = 200.0, real;
    "DoesNotAffect" => reject_mask: UnsignedInt = 0, weapon_affects;
    "DoesNotAffectMyOwnBuildings" => does_not_affect_my_own_buildings: Bool = FALSE, boolean;
    "VictimRequiredKindOf" => victim_kind_of: KindOfMaskType = KindOfMaskType::new(), kind_of;
    "VictimForbiddenKindOf" => victim_kind_of_not: KindOfMaskType = KindOfMaskType::new(),
        kind_of;
}

module_data! {
    /// `LeafletDropBehaviorModuleData`.
    LeafletDropBehaviorModuleData = "LeafletDropBehavior";
    "Delay" => delay_frames: UnsignedInt = 1, duration;
    "DisabledDuration" => disabled_duration: UnsignedInt = 0, duration;
    "AffectRadius" => radius: Real = 60.0, real;
    "LeafletFXParticleSystem" => leaflet_fx_particle_system: Option<String> = None,
        particle_system;
}

fn kind(sim: &dyn SimView, slot: ObjectSlot, k: KindOfType) -> bool {
    sim.object_is_kind_of(slot, k) != FALSE
}

fn airborne_target(sim: &dyn SimView, slot: ObjectSlot) -> bool {
    sim.object(slot)
        .is_some_and(|o| o.status.test(ObjectStatusType::AirborneTarget.as_i32()) != FALSE)
}

fn position_of(sim: &dyn SimView, slot: ObjectSlot) -> Coord3D {
    sim.object(slot)
        .map_or_else(Coord3D::default, |o| *o.thing.get_position())
}

fn controlling_player(sim: &dyn SimView, slot: ObjectSlot) -> Option<Int> {
    sim.object(slot).map(|o| sim.player_index(o.team_id))
}

fn disable_until(sim: &mut dyn SimApi, victim: ObjectSlot, duration: UnsignedInt) {
    let till = sim.frame().wrapping_add(duration);
    sim.set_disabled_until(victim, DisabledType::Emp, till);
}

/// The victims of a position search; the module's own object is skipped.
fn victims(sim: &dyn SimView, owner: ObjectSlot, radius: Real) -> Vec<ObjectSlot> {
    if radius > 0.0 {
        let pos = position_of(sim, owner);
        let mut found = sim.find_objects_in_range_bounding_sphere_3d_at(&pos, radius);
        found.retain(|&v| v != owner);
        found
    } else {
        Vec::new()
    }
}

/// Runtime instance of `EMPUpdate`. None of its members is saved.
#[derive(Debug, Clone)]
pub struct EMPUpdate {
    pub data: EMPUpdateModuleData,
    pub die_frame: UnsignedInt,
    pub tint_env_play_frame: UnsignedInt,
    pub target_scale: Real,
    /// Reaches only the drawable.
    pub current_scale: Real,
}

impl EMPUpdate {
    pub fn new(data: EMPUpdateModuleData) -> Self {
        Self {
            data,
            die_frame: 0,
            tint_env_play_frame: 0,
            target_scale: 1.0,
            current_scale: 1.0,
        }
    }

    /// The sparks over one victim: only their logic draws reach the simulation.
    fn disable_sparks(&self, sim: &mut dyn SimApi, victim: ObjectSlot) {
        if sim.object_has_drawable(victim) == FALSE
            || self.data.disable_fx_particle_system.is_none()
            || sim.rules().global_data.headless != FALSE
        {
            return;
        }
        let Some(geometry) = sim.object(victim).map(|o| o.geometry.clone()) else {
            return;
        };
        let height = geometry.get_max_height_above_position();
        let volume = geometry.get_footprint_area() * if height < 10.0 { height } else { 10.0 };
        let wanted = gm_ceilf(self.data.sparks_per_cubic_foot * volume) as Int;
        for _ in 0..wanted.max(15) {
            let mut offset = Coord3D::new(0.0, 0.0, 0.0);
            sim.random_offset_within_footprint(&geometry, &mut offset);
            let _ = sim.rng_logic_int(3, height as Int);
            let _ = sim.rng_logic_int(1, 100);
        }
    }

    fn do_disable_attack(&self, sim: &mut dyn SimApi, owner: ObjectSlot) {
        let radius = self.data.effect_radius;
        let pos = position_of(sim, owner);

        // A hit on an airborne target leaves the ground alone.
        let producer = sim
            .object(owner)
            .map(|o| o.producer_id)
            .filter(|&id| id != ObjectId::INVALID)
            .and_then(|id| sim.find_object(id));
        let intended = producer.and_then(|p| sim.ai_current_victim(p));
        let only_airborne = intended.is_some_and(|v| airborne_target(sim, v));
        let mut intended_processed = false;

        for victim in victims(sim, owner, radius) {
            if only_airborne && !airborne_target(sim, victim) {
                continue;
            }
            if self.data.does_not_affect_my_own_buildings != FALSE
                && kind(sim, victim, KindOfType::Structure)
                && controlling_player(sim, victim) == controlling_player(sim, owner)
            {
                continue;
            }
            if !kind(sim, victim, KindOfType::Vehicle)
                && !kind(sim, victim, KindOfType::Structure)
                && !kind(sim, victim, KindOfType::SpawnsAreTheWeapons)
            {
                continue;
            } else if kind(sim, victim, KindOfType::Aircraft) && airborne_target(sim, victim) {
                if !kind(sim, victim, KindOfType::EmpHardened) {
                    kill_object(sim, victim, DamageType::Unresistable, DeathType::Normal);
                }
                continue;
            } else if kind(sim, victim, KindOfType::Structure) {
                if !FACTION_STRUCTURE_KINDS
                    .iter()
                    .any(|&k| kind(sim, victim, k))
                {
                    continue;
                }
            } else if self.data.reject_mask & WEAPON_AFFECTS_ALLIES != 0
                && sim.player_relationship(victim, owner) == Relationship::Allies
            {
                continue;
            }

            disable_until(sim, victim, self.data.disabled_duration);
            if intended == Some(victim) {
                intended_processed = true;
            }
            self.disable_sparks(sim, victim);
        }

        // A pulse that misses the aircraft it was aimed at still disables a near one.
        let Some(target) = intended else { return };
        if !intended_processed
            && kind(sim, target, KindOfType::Aircraft)
            && !kind(sim, target, KindOfType::EmpHardened)
        {
            let other = position_of(sim, target);
            let (x, y, z) = (other.x - pos.x, other.y - pos.y, other.z - pos.z);
            let length_sqr = x * x + y * y + z * z;
            if length_sqr <= radius * 2.0 || length_sqr <= 40.0 * 40.0 {
                disable_until(sim, target, self.data.disabled_duration);
            }
        }
    }
}

impl UpdateFacet for EMPUpdate {
    fn update(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
        let now = sim.frame();
        self.current_scale += (self.target_scale - self.current_scale) * 0.05;
        if now == self.tint_env_play_frame {
            self.do_disable_attack(sim, ctx.owner_slot);
        }
        if now >= self.die_frame {
            kill_object(sim, ctx.owner_slot, DamageType::Unresistable, DeathType::Normal);
        }
        UpdateSleepTime::NONE
    }
}

impl BehaviorModule for EMPUpdate {
    fn module_name_key(&self) -> NameKeyType {
        self.data.module_name_key
    }

    fn on_construct(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        let now = sim.frame();
        self.current_scale = self.data.start_scale;
        self.die_frame = now.wrapping_add(self.data.life_frames);
        self.tint_env_play_frame = now.wrapping_add(self.data.start_fade_frame);
        self.target_scale =
            sim.rng_logic_real(self.data.target_scale_min, self.data.target_scale_max);
        let angle = sim.rng_logic_real(-PI, PI);
        sim.set_object_orientation(ctx.owner_slot, angle);
    }

    fn crc(&self, _xfer: &mut dyn Xfer) {}

    fn xfer(&mut self, xfer: &mut dyn Xfer, _sim: &dyn SimView) -> Result<(), XferError> {
        let _ = xfer_module_version(xfer, 1)?;
        Ok(())
    }

    fn load_post_process(&mut self, _sim: &mut dyn SimApi, _ctx: ModuleContext) {}

    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        Some(self)
    }

    fn as_update(&self) -> Option<&dyn UpdateFacet> {
        Some(self)
    }

    fn as_update_mut(&mut self) -> Option<&mut dyn UpdateFacet> {
        Some(self)
    }
}

/// Runtime instance of `LeafletDropBehavior`.
#[derive(Debug, Clone)]
pub struct LeafletDropBehavior {
    pub data: LeafletDropBehaviorModuleData,
    pub start_frame: UnsignedInt,
    /// Not saved.
    pub fx_fired: Bool,
}

impl LeafletDropBehavior {
    pub fn new(data: LeafletDropBehaviorModuleData) -> Self {
        Self {
            data,
            start_frame: 0,
            fx_fired: FALSE,
        }
    }

    fn do_disable_attack(&self, sim: &mut dyn SimApi, owner: ObjectSlot) {
        for victim in victims(sim, owner, self.data.radius) {
            if !(kind(sim, victim, KindOfType::Infantry) || kind(sim, victim, KindOfType::Vehicle))
            {
                continue;
            }
            if sim.player_relationship(victim, owner) != Relationship::Enemies {
                continue;
            }
            disable_until(sim, victim, self.data.disabled_duration);
        }
    }
}

impl UpdateFacet for LeafletDropBehavior {
    fn update(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
        self.fx_fired = TRUE;
        if sim.frame() < self.start_frame {
            return UpdateSleepTime::FOREVER;
        }
        self.do_disable_attack(sim, ctx.owner_slot);
        UpdateSleepTime::NONE
    }
}

impl DieFacet for LeafletDropBehavior {
    fn on_die(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext, _dmg: &DamageInfo) {
        self.do_disable_attack(sim, ctx.owner_slot);
    }
}

impl BehaviorModule for LeafletDropBehavior {
    fn module_name_key(&self) -> NameKeyType {
        self.data.module_name_key
    }

    fn on_construct(&mut self, sim: &mut dyn SimApi, _ctx: ModuleContext) {
        self.start_frame = sim.frame().wrapping_add(self.data.delay_frames);
    }

    fn crc(&self, _xfer: &mut dyn Xfer) {}

    fn xfer(&mut self, xfer: &mut dyn Xfer, _sim: &dyn SimView) -> Result<(), XferError> {
        let _ = xfer_module_version(xfer, 1)?;
        xfer.xfer_unsigned_int(&mut self.start_frame)
    }

    fn load_post_process(&mut self, _sim: &mut dyn SimApi, _ctx: ModuleContext) {}

    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        Some(self)
    }

    fn as_update(&self) -> Option<&dyn UpdateFacet> {
        Some(self)
    }

    fn as_update_mut(&mut self) -> Option<&mut dyn UpdateFacet> {
        Some(self)
    }

    fn as_die(&self) -> Option<&dyn DieFacet> {
        Some(self)
    }

    fn as_die_mut(&mut self) -> Option<&mut dyn DieFacet> {
        Some(self)
    }
}

pub fn parse_emp_update_data(
    reader: &mut IniReader<'_>,
    tag_key: NameKeyType,
    module_name_key: NameKeyType,
    ctx: &mut ModuleParseContext<'_>,
) -> Result<Box<dyn ModuleData>, IniError> {
    parse_data::<EMPUpdateModuleData>(reader, tag_key, module_name_key, ctx)
}

pub fn create_emp_update(data: &dyn ModuleData, _ctx: ModuleContext) -> Box<dyn BehaviorModule> {
    let typed = data
        .as_any()
        .downcast_ref::<EMPUpdateModuleData>()
        .expect("EMPUpdate data type mismatch")
        .clone();
    Box::new(EMPUpdate::new(typed))
}

pub fn parse_leaflet_drop_behavior_data(
    reader: &mut IniReader<'_>,
    tag_key: NameKeyType,
    module_name_key: NameKeyType,
    ctx: &mut ModuleParseContext<'_>,
) -> Result<Box<dyn ModuleData>, IniError> {
    parse_data::<LeafletDropBehaviorModuleData>(reader, tag_key, module_name_key, ctx)
}

pub fn create_leaflet_drop_behavior(
    data: &dyn ModuleData,
    _ctx: ModuleContext,
) -> Box<dyn BehaviorModule> {
    let typed = data
        .as_any()
        .downcast_ref::<LeafletDropBehaviorModuleData>()
        .expect("LeafletDropBehavior data type mismatch")
        .clone();
    Box::new(LeafletDropBehavior::new(typed))
}
