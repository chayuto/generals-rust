//! `PKT-344`: `NeutronMissileSlowDeathBehavior` (`NeutronMissileSlowDeathUpdate.h`,
//! `NeutronMissileSlowDeathUpdate.cpp`): the nuke's dying missile, which sends out
//! timed blasts that damage and topple, and rings that scorch.
//!
//! Packet: `packets/phase5/PKT-344_NeutronMissileSlowDeathUpdate.md`.
//! Golden test: `crates/zh_logic/tests/ai/golden_s17_neutron_missile.rs`.
//!
//! Left out because nothing in the simulation reads them: the scrub of a shrub's
//! shadow and the debug circles of the radii. The scorch mark is only recorded.

use crate::arena::{ModuleContext, ObjectSlot};
use crate::combat::damage::DamageInfo;
use crate::modules::behavior::behavior_module::xfer_module_version;
use crate::modules::behavior::slow_death_behavior::{SlowDeathBehaviorModuleData, SlowDeathCore};
use crate::modules::module::{
    BehaviorModule, DieFacet, ModuleData, SlowDeathFacet, UpdateFacet,
};
use crate::modules::module_data::module_data;
use crate::modules::module_data::parse::{fx_list, real};
use crate::modules::module_data::{push, DataPart, FieldList};
use crate::modules::module_factory::ModuleParseContext;
use crate::modules::update::topple_update::{TOPPLE_OPTIONS_NO_BOUNCE, TOPPLE_OPTIONS_NO_FX};
use crate::object::weapon_queries::vector_to_position_bounding_sphere_3d;
use crate::rules::combat_types::{DamageType, DeathType};
use crate::rules::disabled_types::{disabled_mask_all, DisabledMaskType};
use crate::rules::model_state::ModelConditionFlagType;
use crate::sim::{SimApi, SimView};
use std::any::Any;
use zh_common::ini::{IniError, IniReader};
use zh_common::math::Coord3D;
use zh_common::types::{
    Bool, Int, NameKeyType, ObjectId, Real, UnsignedInt, UpdateSleepTime, FALSE, TRUE,
};
use zh_common::xfer::{Xfer, XferError};

pub const MAX_NEUTRON_BLASTS: usize = 9;

/// `BlastInfo`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct BlastInfo {
    pub enabled: Bool,
    pub delay: Real,
    pub scorch_delay: Real,
    pub inner_radius: Real,
    pub outer_radius: Real,
    pub max_damage: Real,
    pub min_damage: Real,
    pub topple_speed: Real,
    pub push_force: Real,
}

/// `Blast1...` to `Blast9...`.
#[derive(Debug, Clone, Default)]
pub struct NeutronBlasts(pub [BlastInfo; MAX_NEUTRON_BLASTS]);

fn blast_field(field: &str) -> Option<(usize, &str)> {
    let rest = field.strip_prefix("Blast")?;
    let digit = rest.chars().next()?.to_digit(10)?;
    let index = (digit as usize).checked_sub(1)?;
    Some((index, rest.get(1..)?))
}

impl DataPart for NeutronBlasts {
    fn parse_part(
        &mut self,
        field: &str,
        reader: &mut IniReader<'_>,
        _: &ModuleParseContext<'_>,
    ) -> Option<Result<(), IniError>> {
        let (index, member) = blast_field(field)?;
        let blast = &mut self.0[index];
        Some(match member {
            "Enabled" => reader.parse_bool(&mut blast.enabled),
            "Delay" => reader.parse_duration_real(&mut blast.delay),
            "ScorchDelay" => reader.parse_duration_real(&mut blast.scorch_delay),
            "InnerRadius" => reader.parse_real(&mut blast.inner_radius),
            "OuterRadius" => reader.parse_real(&mut blast.outer_radius),
            "MaxDamage" => reader.parse_real(&mut blast.max_damage),
            "MinDamage" => reader.parse_real(&mut blast.min_damage),
            "ToppleSpeed" => reader.parse_real(&mut blast.topple_speed),
            "PushForce" => reader.parse_real(&mut blast.push_force),
            _ => return None,
        })
    }

    fn part_fields(&self, _: Real, out: &mut FieldList) {
        for (i, blast) in self.0.iter().enumerate() {
            let name = |member: &str| format!("Blast{}{member}", i + 1);
            push(out, &name("Enabled"), &blast.enabled);
            push(out, &name("Delay"), &blast.delay);
            push(out, &name("ScorchDelay"), &blast.scorch_delay);
            push(out, &name("InnerRadius"), &blast.inner_radius);
            push(out, &name("OuterRadius"), &blast.outer_radius);
            push(out, &name("MaxDamage"), &blast.max_damage);
            push(out, &name("MinDamage"), &blast.min_damage);
            push(out, &name("ToppleSpeed"), &blast.topple_speed);
            push(out, &name("PushForce"), &blast.push_force);
        }
    }
}

module_data! {
    /// `NeutronMissileSlowDeathBehaviorModuleData`.
    NeutronMissileSlowDeathBehaviorModuleData = "NeutronMissileSlowDeathBehavior";
    part blasts: NeutronBlasts = |_, _| NeutronBlasts::default();
    part slow_death: SlowDeathBehaviorModuleData = SlowDeathBehaviorModuleData::new;
    "ScorchMarkSize" => scorch_size: Real = 0.0, real;
    "FXList" => fx_list_name: Option<String> = None, fx_list;
}

/// `NeutronMissileSlowDeathBehavior`.
pub struct NeutronMissileSlowDeathBehavior {
    pub data: NeutronMissileSlowDeathBehaviorModuleData,
    pub core: SlowDeathCore,
    pub activation_frame: UnsignedInt,
    pub completed_blasts: [Bool; MAX_NEUTRON_BLASTS],
    pub completed_scorch_blasts: [Bool; MAX_NEUTRON_BLASTS],
    pub scorch_placed: Bool,
}

impl NeutronMissileSlowDeathBehavior {
    pub fn new(data: NeutronMissileSlowDeathBehaviorModuleData) -> Self {
        Self {
            data,
            core: SlowDeathCore::new(),
            activation_frame: 0,
            completed_blasts: [FALSE; MAX_NEUTRON_BLASTS],
            completed_scorch_blasts: [FALSE; MAX_NEUTRON_BLASTS],
            scorch_placed: FALSE,
        }
    }

    /// `update`.
    fn tick(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
        self.core.update_core(&self.data.slow_death, sim, ctx);

        if self.core.is_slow_death_activated() == FALSE {
            return UpdateSleepTime::NONE;
        }

        let frame = sim.frame();
        if self.activation_frame == 0 {
            let mut pos = position_of(sim, ctx.owner_slot);
            pos.z = sim.terrain().get_ground_height(pos.x, pos.y, None);
            self.activation_frame = frame;
            if let Some(fx) = &self.data.fx_list_name {
                sim.trigger_fx_list(fx, &pos);
            }
        }

        for i in 0..MAX_NEUTRON_BLASTS {
            let blast = self.data.blasts.0[i];
            if blast.enabled == FALSE {
                continue;
            }
            let elapsed = frame.wrapping_sub(self.activation_frame) as Real;
            if self.completed_blasts[i] == FALSE && elapsed > blast.delay {
                self.do_blast(sim, ctx, &blast);
                self.completed_blasts[i] = TRUE;
            }
            if self.completed_scorch_blasts[i] == FALSE && elapsed > blast.scorch_delay {
                do_scorch_blast(sim, ctx, &blast);
                self.completed_scorch_blasts[i] = TRUE;
            }
        }

        UpdateSleepTime::NONE
    }

    /// `doBlast`.
    fn do_blast(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext, blast: &BlastInfo) {
        let missile = ctx.owner_slot;
        let mut damage = DamageInfo::default();
        damage.input.damage_type = DamageType::Explosion;
        damage.input.death_type = DeathType::Exploded;
        damage.input.source_id = sim.object(missile).map_or(ObjectId::INVALID, |o| o.id);
        damage.input.amount = blast.min_damage;

        if blast.outer_radius == 0.0 {
            return;
        }

        // The defines that keep retail's 2D search and centre distance are off
        // unless the build keeps retail CRCs.
        let missile_pos = position_of(sim, missile);
        let victims: Vec<ObjectSlot> = if cfg!(feature = "retail-crc") {
            sim.find_objects_in_range(&missile_pos, blast.outer_radius)
        } else {
            sim.damage_candidates(&missile_pos, blast.outer_radius)
                .into_iter()
                .map(|(slot, _)| slot)
                .collect()
        };

        for other in victims {
            let missile_pos = position_of(sim, missile);
            let other_pos = position_of(sim, other);
            let to_center = Coord3D::new(
                other_pos.x - missile_pos.x,
                other_pos.y - missile_pos.y,
                other_pos.z - missile_pos.z,
            );
            let force = if cfg!(feature = "retail-crc") {
                to_center
            } else {
                let edge = vector_to_position_bounding_sphere_3d(sim, other, &missile_pos);
                Coord3D::new(
                    (-edge.x + to_center.x) * 0.5,
                    (-edge.y + to_center.y) * 0.5,
                    (-edge.z + to_center.z) * 0.5,
                )
            };

            sim.topple_object(
                other,
                &force,
                blast.topple_speed,
                TOPPLE_OPTIONS_NO_BOUNCE | TOPPLE_OPTIONS_NO_FX,
            );

            let dist = force.length();
            if dist <= blast.inner_radius {
                damage.input.amount = blast.max_damage;
            } else {
                let percent = 1.0
                    - ((dist - blast.inner_radius)
                        / (blast.outer_radius - blast.inner_radius + 0.01));
                damage.input.amount = blast.max_damage * percent;
                if damage.input.amount < blast.min_damage {
                    damage.input.amount = blast.min_damage;
                }
            }

            if damage.input.amount != 0.0 {
                sim.attempt_damage(other, &mut damage);

                if self.scorch_placed == FALSE {
                    let at = position_of(sim, missile);
                    sim.add_scorch(&at, self.data.scorch_size);
                    self.scorch_placed = TRUE;
                }
            }
        }
    }
}

/// `doScorchBlast`: no damage, only the burned look (the shadows are drawing).
fn do_scorch_blast(sim: &mut dyn SimApi, ctx: ModuleContext, blast: &BlastInfo) {
    if blast.outer_radius == 0.0 {
        return;
    }
    let missile_pos = position_of(sim, ctx.owner_slot);
    for other in sim.find_objects_in_range(&missile_pos, blast.outer_radius) {
        sim.set_model_condition_state(other, ModelConditionFlagType::Burned);
    }
}

fn position_of(sim: &dyn SimApi, owner: ObjectSlot) -> Coord3D {
    sim.object(owner)
        .map(|o| *o.thing.get_position())
        .unwrap_or_default()
}

impl BehaviorModule for NeutronMissileSlowDeathBehavior {
    fn module_name_key(&self) -> NameKeyType {
        self.data.module_name_key
    }

    fn on_object_created(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.core.on_object_created(sim, ctx);
    }

    fn crc(&self, xfer: &mut dyn Xfer) {
        self.core.crc(xfer);
    }

    fn xfer(&mut self, xfer: &mut dyn Xfer, sim: &dyn SimView) -> Result<(), XferError> {
        xfer_module_version(xfer, 1)?;
        self.core.xfer(xfer, sim)?;
        xfer.xfer_unsigned_int(&mut self.activation_frame)?;

        let mut count = MAX_NEUTRON_BLASTS as u8;
        xfer.xfer_unsigned_byte(&mut count)?;
        if usize::from(count) != MAX_NEUTRON_BLASTS {
            return Err(XferError::InvalidData);
        }
        for done in &mut self.completed_blasts {
            xfer.xfer_bool(done)?;
        }
        for done in &mut self.completed_scorch_blasts {
            xfer.xfer_bool(done)?;
        }
        xfer.xfer_bool(&mut self.scorch_placed)
    }

    fn load_post_process(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.core.load_post_process(sim, ctx);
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

    fn as_die(&self) -> Option<&dyn DieFacet> {
        Some(self)
    }

    fn as_die_mut(&mut self) -> Option<&mut dyn DieFacet> {
        Some(self)
    }

    fn as_slow_death(&self) -> Option<&dyn SlowDeathFacet> {
        Some(self)
    }

    fn as_slow_death_mut(&mut self) -> Option<&mut dyn SlowDeathFacet> {
        Some(self)
    }
}

impl DieFacet for NeutronMissileSlowDeathBehavior {
    fn is_die_applicable(&self, sim: &dyn SimView, ctx: ModuleContext, dmg: &DamageInfo) -> Bool {
        self.core
            .is_die_applicable(&self.data.slow_death, sim, ctx.owner_slot, dmg)
    }

    fn on_die(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext, dmg: &DamageInfo) {
        if self.core.on_die(&self.data.slow_death, sim, ctx, dmg) != FALSE {
            self.core
                .begin_slow_death(&self.data.slow_death, sim, ctx, dmg);
        }
    }
}

impl SlowDeathFacet for NeutronMissileSlowDeathBehavior {
    fn is_die_applicable(&self, sim: &dyn SimView, ctx: ModuleContext, dmg: &DamageInfo) -> Bool {
        self.core
            .is_die_applicable(&self.data.slow_death, sim, ctx.owner_slot, dmg)
    }

    fn get_probability_modifier(
        &self,
        sim: &dyn SimView,
        ctx: ModuleContext,
        dmg: &DamageInfo,
    ) -> Int {
        self.core
            .get_probability_modifier(&self.data.slow_death, sim, ctx.owner_slot, dmg)
    }

    fn begin_slow_death(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext, dmg: &DamageInfo) {
        self.core
            .begin_slow_death(&self.data.slow_death, sim, ctx, dmg);
    }

    fn is_slow_death_in_progress(&self) -> Bool {
        self.core.is_slow_death_activated()
    }
}

impl UpdateFacet for NeutronMissileSlowDeathBehavior {
    fn update(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
        self.tick(sim, ctx)
    }

    fn disabled_types_to_process(&self) -> DisabledMaskType {
        disabled_mask_all()
    }
}

pub fn create_neutron_missile_slow_death_behavior(
    data: &dyn ModuleData,
    _ctx: ModuleContext,
) -> Box<dyn BehaviorModule> {
    let typed = data
        .as_any()
        .downcast_ref::<NeutronMissileSlowDeathBehaviorModuleData>()
        .expect("NeutronMissileSlowDeathBehavior data type mismatch")
        .clone();
    Box::new(NeutronMissileSlowDeathBehavior::new(typed))
}
