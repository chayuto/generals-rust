//! `PKT-375`: `StickyBombUpdateModuleData` and `StickyBombUpdate`
//! (`StickyBombUpdate.h`, `StickyBombUpdate.cpp`).
//!
//! Packet: `packets/phase5/PKT-375_StickyBombUpdate.md`.
//! Golden test: `crates/zh_logic/tests/updates/golden_sticky_bomb_update.rs`.
//!
//! The creation and ping sounds are client audio and are not modelled.

use std::any::Any;

use zh_common::math::Coord3D;
use zh_common::types::{Bool, NameKeyType, ObjectId, Real, UnsignedInt, UpdateSleepTime, FALSE};
use zh_common::xfer::{Xfer, XferError};

use crate::arena::{ModuleContext, ObjectSlot};
use crate::combat::damage::DamageInfo;
use crate::gamelogic::global_data::WeaponBonus;
use crate::modules::behavior::behavior_module::{lend_self, UpdateScheduleTracker};
use crate::modules::contain::open_contain::kill_object;
use crate::modules::module::{BehaviorModule, StickyBombFacet, UpdateFacet};
use crate::modules::module_data::module_data;
use crate::modules::module_data::parse::{ascii, fx_list, real, weapon};
use crate::rules::combat_types::{DamageType, DeathType};
use crate::rules::kind_of::KindOfType;
use crate::rules::object_status_types::ObjectStatusType;
use crate::sim::{SimApi, SimView};

module_data! {
    /// `StickyBombUpdateModuleData`.
    StickyBombUpdateModuleData = "StickyBombUpdate";
    "AttachToTargetBone" => attach_to_bone: String = String::new(), ascii;
    "OffsetZ" => offset_z: Real = 10.0, real;
    "GeometryBasedDamageWeapon" => geometry_based_damage_weapon: Option<String> = None, weapon;
    "GeometryBasedDamageFX" => geometry_based_damage_fx: Option<String> = None, fx_list;
}

/// `LOGICFRAMES_PER_SECOND`.
const FRAMES_PER_SECOND: UnsignedInt = 30;

/// `StickyBombUpdate`.
#[derive(Clone)]
pub struct StickyBombUpdate {
    pub data: StickyBombUpdateModuleData,
    pub schedule: UpdateScheduleTracker,
    pub target_id: ObjectId,
    /// 0 for a bomb that is set off by its owner.
    pub die_frame: UnsignedInt,
    pub next_ping_frame: UnsignedInt,
}

fn position_of(sim: &dyn SimView, slot: ObjectSlot) -> Coord3D {
    sim.object(slot)
        .map_or_else(Coord3D::default, |o| *o.thing.get_position())
}

fn is_kind(sim: &dyn SimView, slot: ObjectSlot, kind: KindOfType) -> bool {
    sim.object_is_kind_of(slot, kind) != FALSE
}

/// What `detonate` reads from the weapon of the module data.
#[derive(Clone, Copy)]
struct Blast {
    primary: Real,
    secondary: Real,
    primary_radius: Real,
    secondary_radius: Real,
    damage_type: DamageType,
    death_type: DeathType,
    damage_status_type: ObjectStatusType,
}

impl StickyBombUpdate {
    pub fn new(data: StickyBombUpdateModuleData) -> Self {
        Self {
            data,
            schedule: UpdateScheduleTracker::new(),
            target_id: ObjectId::INVALID,
            die_frame: 0,
            next_ping_frame: 0,
        }
    }

    /// `initStickyBomb`.
    fn init(
        &mut self,
        sim: &mut dyn SimApi,
        ctx: ModuleContext,
        target: Option<ObjectSlot>,
        bomber: Option<ObjectSlot>,
        specific_pos: Option<Coord3D>,
    ) {
        let bomb = ctx.owner_slot;
        self.target_id = target
            .and_then(|t| sim.object(t).map(|o| o.id))
            .unwrap_or(ObjectId::INVALID);
        let producer = self.target_id;
        if let Some(o) = sim.object_mut(bomb) {
            o.producer_id = producer;
        }
        let now = sim.frame();
        if let Some(die_frame) = sim.lifetime_die_frame(bomb) {
            self.die_frame = die_frame;
            let pings = die_frame.wrapping_sub(now) / FRAMES_PER_SECOND;
            self.next_ping_frame = die_frame.wrapping_sub(pings.wrapping_mul(FRAMES_PER_SECOND));
        } else {
            self.die_frame = 0;
            self.next_ping_frame = now.wrapping_add(FRAMES_PER_SECOND);
        }
        sim.set_wake_frame(ctx.mod_slot, UpdateSleepTime::NONE);

        let Some(target) = target else {
            return;
        };
        let mut pos = position_of(sim, target);
        if let Some(specific) = specific_pos {
            pos = specific;
            pos.z = sim.terrain().get_ground_height(pos.x, pos.y, None);
        } else if let Some(bomber) = bomber.filter(|_| is_kind(sim, target, KindOfType::Immobile)) {
            // A charge on a structure stays where it was put.
            pos = position_of(sim, bomber);
            pos.z = sim.terrain().get_ground_height(pos.x, pos.y, None);
        } else {
            pos.z += self.data.offset_z;
        }
        sim.set_object_position(bomb, &pos);
        if is_kind(sim, bomb, KindOfType::BoobyTrap) {
            sim.set_status(target, ObjectStatusType::BoobyTrapped);
        }
    }

    fn blast(&self, sim: &dyn SimView) -> Option<Blast> {
        let name = self.data.geometry_based_damage_weapon.as_deref()?;
        let weapon = sim.rules().weapon_store.find_weapon_template(name)?;
        let bonus = WeaponBonus::new();
        Some(Blast {
            primary: weapon.get_primary_damage(&bonus),
            secondary: weapon.get_secondary_damage(&bonus),
            primary_radius: weapon.get_primary_damage_radius(&bonus),
            secondary_radius: weapon.get_secondary_damage_radius(&bonus),
            damage_type: weapon.damage_type,
            death_type: weapon.death_type,
            damage_status_type: weapon.damage_status_type,
        })
    }
}

/// The damage sized by the geometry of what the bomb is on.
fn geometry_blast(
    sim: &mut dyn SimApi,
    bomb: ObjectSlot,
    on: ObjectSlot,
    blast: Blast,
    fx: Option<&str>,
) {
    let Some(bounding) = sim
        .object(on)
        .map(|o| o.geometry.get_bounding_circle_radius())
    else {
        return;
    };
    let primary_range = blast.primary_radius + bounding;
    let secondary_range = blast.secondary_radius + bounding;
    let primary_range_sqr = primary_range * primary_range;
    // `max` of the reference.
    let radius = if primary_range < secondary_range {
        secondary_range
    } else {
        primary_range
    };
    let center = position_of(sim, on);
    let victims = sim.damage_candidates(&center, radius);

    let Some((source_id, team_id)) = sim.object(bomb).map(|o| (o.id, o.team_id)) else {
        return;
    };
    let mut info = DamageInfo::default();
    info.input.damage_type = blast.damage_type;
    info.input.death_type = blast.death_type;
    info.input.source_id = source_id;
    info.input.source_player_mask = sim.player_mask(team_id);
    info.input.damage_status_type = blast.damage_status_type;
    for (victim, dist_sqr) in victims {
        info.input.amount = if dist_sqr <= primary_range_sqr {
            blast.primary
        } else {
            blast.secondary
        };
        sim.attempt_damage(victim, &mut info);
    }
    if let Some(fx) = fx {
        let center = position_of(sim, on);
        sim.trigger_fx_list(fx, &center);
    }
}

impl UpdateFacet for StickyBombUpdate {
    fn update(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
        let bomb = ctx.owner_slot;
        if let Some(target) = sim.find_object(self.target_id) {
            if sim
                .object(target)
                .is_some_and(|o| o.is_effectively_dead() != FALSE)
            {
                sim.destroy_object(bomb);
                return UpdateSleepTime::NONE;
            }
            let pos = if is_kind(sim, target, KindOfType::Immobile) {
                let mut pos = position_of(sim, bomb);
                pos.z = sim.terrain().get_ground_height(pos.x, pos.y, None);
                pos
            } else {
                let mut pos = position_of(sim, target);
                pos.z += self.data.offset_z;
                pos
            };
            sim.set_object_position(bomb, &pos);
        }
        if sim.frame() >= self.next_ping_frame {
            self.next_ping_frame = self.next_ping_frame.wrapping_add(FRAMES_PER_SECOND);
        }
        UpdateSleepTime::NONE
    }
}

impl StickyBombFacet for StickyBombUpdate {
    fn init_sticky_bomb(
        &mut self,
        sim: &mut dyn SimApi,
        ctx: ModuleContext,
        target: ObjectSlot,
        bomber: ObjectSlot,
    ) {
        self.init(sim, ctx, Some(target), Some(bomber), None);
    }

    fn init_sticky_bomb_with(
        &mut self,
        sim: &mut dyn SimApi,
        ctx: ModuleContext,
        target: ObjectSlot,
        bomber: Option<ObjectSlot>,
        specific_pos: Option<Coord3D>,
    ) {
        self.init(sim, ctx, Some(target), bomber, specific_pos);
    }

    fn detonate(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        let bomb = ctx.owner_slot;
        let trapped = sim.find_object(self.target_id);
        let blast = self.blast(sim);
        let fx = self.data.geometry_based_damage_fx.clone();
        // The damage and the kill reach this module again, `onDelete` above all.
        lend_self(self, sim, ctx, |sim| {
            if let (Some(blast), Some(on)) = (blast, trapped) {
                geometry_blast(sim, bomb, on, blast, fx.as_deref());
            }
            #[cfg(feature = "retail-crc")]
            if let Some(on) = trapped {
                if is_kind(sim, bomb, KindOfType::BoobyTrap) {
                    sim.clear_status(on, ObjectStatusType::BoobyTrapped);
                }
            }
            kill_object(sim, bomb, DamageType::Unresistable, DeathType::Normal);
        });
    }

    fn retarget(&mut self, from: ObjectId, to: ObjectId) -> Bool {
        let matches = Bool::from(from != ObjectId::INVALID && self.target_id == from);
        if matches != FALSE {
            self.target_id = to;
        }
        matches
    }
}

impl BehaviorModule for StickyBombUpdate {
    fn module_name_key(&self) -> NameKeyType {
        self.data.module_name_key
    }

    fn on_construct(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.schedule.bind(ctx);
        sim.set_wake_frame(ctx.mod_slot, UpdateSleepTime::FOREVER);
    }

    fn on_object_created(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        let shooter = sim
            .object(ctx.owner_slot)
            .map(|o| o.producer_id)
            .and_then(|id| sim.find_object(id));
        let target = shooter
            .and_then(|s| sim.ai_goal_of(s).0)
            .and_then(|id| sim.find_object(id));
        if let Some(target) = target {
            self.init(sim, ctx, Some(target), None, None);
        }
    }

    #[cfg(not(feature = "retail-crc"))]
    fn on_delete(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        if is_kind(sim, ctx.owner_slot, KindOfType::BoobyTrap) {
            if let Some(on) = sim.find_object(self.target_id) {
                sim.clear_status(on, ObjectStatusType::BoobyTrapped);
            }
        }
    }

    fn crc(&self, xfer: &mut dyn Xfer) {
        self.schedule.crc(xfer);
    }

    fn xfer(&mut self, xfer: &mut dyn Xfer, sim: &dyn SimView) -> Result<(), XferError> {
        let mut version: u8 = 1;
        xfer.xfer_version(&mut version, 1)?;
        self.schedule.xfer_update_header(xfer, sim)?;
        xfer.xfer_object_id(&mut self.target_id)?;
        xfer.xfer_unsigned_int(&mut self.die_frame)?;
        xfer.xfer_unsigned_int(&mut self.next_ping_frame)
    }

    fn load_post_process(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.schedule.load_post_process(sim, ctx);
    }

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

    fn as_sticky_bomb_mut(&mut self) -> Option<&mut dyn StickyBombFacet> {
        Some(self)
    }
}

pub fn create_sticky_bomb_update(
    data: &dyn crate::modules::module::ModuleData,
    _ctx: ModuleContext,
) -> Box<dyn BehaviorModule> {
    let typed = data
        .as_any()
        .downcast_ref::<StickyBombUpdateModuleData>()
        .expect("StickyBombUpdate data type mismatch")
        .clone();
    Box::new(StickyBombUpdate::new(typed))
}
