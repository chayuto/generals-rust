//! `PKT-328`: `FirestormDynamicGeometryInfoUpdate`
//! (`FirestormDynamicGeometryInfoUpdate.h`, `FirestormDynamicGeometryInfoUpdate.cpp`):
//! a growing firestorm that burns what it covers.
//!
//! Golden test: `crates/zh_logic/tests/data/golden_firestorm_geometry.rs`.
//!
//! The particle systems are client side. Their sixteen saved IDs are carried and never
//! assigned here, which is what headless retail does with no particle templates loaded.

use crate::arena::{ModuleContext, ObjectSlot};
use crate::combat::damage::DamageInfo;
use crate::modules::behavior::behavior_module::xfer_module_version;
use crate::modules::module::{BehaviorModule, ModuleData, UpdateFacet};
use crate::modules::module_data::parse::{duration_real, fx_list, real};
use crate::modules::module_data::{module_data, parse, parse_data, push, DataPart, FieldList};
use crate::modules::module_factory::ModuleParseContext;
use crate::modules::update::dynamic_geometry_info_update::{
    DynamicGeometryInfoUpdate, DynamicGeometryInfoUpdateModuleData,
};
use crate::rules::combat_types::{DamageType, DeathType};
use crate::sim::{SimApi, SimView};
use std::any::Any;
use zh_common::ini::{IniError, IniReader};
use zh_common::types::{Bool, NameKeyType, Real, UnsignedInt, UpdateSleepTime, FALSE, TRUE};
use zh_common::xfer::{Xfer, XferError};

pub const MAX_FIRESTORM_SYSTEMS: usize = 16;

/// `ParticleSystem1` to `ParticleSystem16`.
#[derive(Debug, Clone, Default)]
pub struct FirestormSystems(pub [Option<String>; MAX_FIRESTORM_SYSTEMS]);

fn system_index(field: &str) -> Option<usize> {
    let number = field.strip_prefix("ParticleSystem")?;
    (0..MAX_FIRESTORM_SYSTEMS).find(|i| number == (i + 1).to_string())
}

impl DataPart for FirestormSystems {
    fn parse_part(
        &mut self,
        field: &str,
        reader: &mut IniReader<'_>,
        ctx: &ModuleParseContext<'_>,
    ) -> Option<Result<(), IniError>> {
        let index = system_index(field)?;
        Some(parse::particle_system(&mut self.0[index], reader, ctx))
    }

    fn part_fields(&self, _: Real, out: &mut FieldList) {
        for (i, system) in self.0.iter().enumerate() {
            push(out, &format!("ParticleSystem{}", i + 1), system);
        }
    }
}

module_data! {
    /// `FirestormDynamicGeometryInfoUpdateModuleData`.
    FirestormDynamicGeometryInfoUpdateModuleData = "FirestormDynamicGeometryInfoUpdate";
    part particles: FirestormSystems = |_, _| FirestormSystems::default();
    part geometry: DynamicGeometryInfoUpdateModuleData =
        DynamicGeometryInfoUpdateModuleData::new;
    "DelayBetweenDamageFrames" => delay_between_damage_frames: Real = 0.0, duration_real;
    "DamageAmount" => damage_amount: Real = 0.0, real;
    "MaxHeightForDamage" => max_height_for_damage: Real = 20.0, real;
    "FXList" => fx_list_name: Option<String> = None, fx_list;
    "ParticleOffsetZ" => particle_offset_z: Real = 0.0, real;
    "ScorchSize" => scorch_size: Real = 0.0, real;
}

/// Runtime instance of `FirestormDynamicGeometryInfoUpdate`.
pub struct FirestormDynamicGeometryInfoUpdate {
    pub data: FirestormDynamicGeometryInfoUpdateModuleData,
    pub base: DynamicGeometryInfoUpdate,
    pub particle_system_ids: [UnsignedInt; MAX_FIRESTORM_SYSTEMS],
    pub effects_fired: Bool,
    pub scorch_placed: Bool,
    pub last_damage_frame: UnsignedInt,
}

impl FirestormDynamicGeometryInfoUpdate {
    pub fn new(data: FirestormDynamicGeometryInfoUpdateModuleData) -> Self {
        Self {
            base: DynamicGeometryInfoUpdate::new(data.geometry.clone()),
            particle_system_ids: [0; MAX_FIRESTORM_SYSTEMS],
            effects_fired: FALSE,
            scorch_placed: FALSE,
            last_damage_frame: 0,
            data,
        }
    }

    fn do_damage_scan(&self, sim: &mut dyn SimApi, owner: ObjectSlot) {
        let Some((position, id, radius)) = sim.object(owner).map(|o| {
            (
                *o.thing.get_position(),
                o.id,
                o.geometry.get_bounding_circle_radius(),
            )
        }) else {
            return;
        };
        if radius == 0.0 {
            return;
        }
        let mut damage = DamageInfo::default();
        damage.input.damage_type = DamageType::Flame;
        damage.input.death_type = DeathType::Burned;
        damage.input.source_id = id;
        damage.input.amount = self.data.damage_amount;
        // The search is from a position, so the firestorm itself is among the victims.
        for other in sim.find_objects_in_range_bounding_sphere_2d_at(&position, radius) {
            let Some(height) = sim.object(other).map(|o| o.thing.get_position().z) else {
                continue;
            };
            let Some(top) = sim
                .object(owner)
                .map(|o| o.thing.get_position().z + self.data.max_height_for_damage)
            else {
                continue;
            };
            if height > top {
                continue;
            }
            // One `DamageInfo` is reused, outputs and all.
            sim.attempt_damage(other, &mut damage);
        }
    }
}

impl UpdateFacet for FirestormDynamicGeometryInfoUpdate {
    fn update(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
        let _ = self.base.update(sim, ctx);
        if self.base.starting_delay_countdown > 0 {
            return UpdateSleepTime::NONE;
        }
        let owner = ctx.owner_slot;
        if self.effects_fired == FALSE {
            if let Some(fx) = &self.data.fx_list_name {
                if let Some(position) = sim.object(owner).map(|o| *o.thing.get_position()) {
                    sim.trigger_fx_list(fx, &position);
                }
            }
            self.effects_fired = TRUE;
            if let Some(team) = sim.object(owner).map(|o| o.team_id) {
                sim.record_firestorm_created(team);
            }
        }
        if self.base.switched_directions == TRUE && self.scorch_placed == FALSE {
            if let Some(position) = sim.object(owner).map(|o| *o.thing.get_position()) {
                sim.add_scorch(&position, self.data.scorch_size);
            }
            self.scorch_placed = TRUE;
        }
        let elapsed = sim.frame().wrapping_sub(self.last_damage_frame);
        if elapsed as Real >= self.data.delay_between_damage_frames {
            self.do_damage_scan(sim, owner);
            self.last_damage_frame = sim.frame();
        }
        UpdateSleepTime::NONE
    }
}

impl BehaviorModule for FirestormDynamicGeometryInfoUpdate {
    fn module_name_key(&self) -> NameKeyType {
        self.data.module_name_key
    }

    fn on_construct(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.base.on_construct(sim, ctx);
    }

    fn crc(&self, xfer: &mut dyn Xfer) {
        self.base.crc(xfer);
    }

    fn xfer(&mut self, xfer: &mut dyn Xfer, sim: &dyn SimView) -> Result<(), XferError> {
        let _ = xfer_module_version(xfer, 1)?;
        self.base.xfer(xfer, sim)?;
        let mut ids = [0u8; 4 * MAX_FIRESTORM_SYSTEMS];
        for (bytes, id) in ids.chunks_exact_mut(4).zip(self.particle_system_ids) {
            bytes.copy_from_slice(&id.to_le_bytes());
        }
        xfer.xfer_user(&mut ids)?;
        for (bytes, id) in ids.chunks_exact(4).zip(&mut self.particle_system_ids) {
            *id = UnsignedInt::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        }
        xfer.xfer_bool(&mut self.effects_fired)?;
        xfer.xfer_bool(&mut self.scorch_placed)?;
        xfer.xfer_unsigned_int(&mut self.last_damage_frame)
    }

    fn load_post_process(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.base.load_post_process(sim, ctx);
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
}

pub fn parse_firestorm_data(
    reader: &mut IniReader<'_>,
    tag_key: NameKeyType,
    module_name_key: NameKeyType,
    ctx: &mut ModuleParseContext<'_>,
) -> Result<Box<dyn ModuleData>, IniError> {
    parse_data::<FirestormDynamicGeometryInfoUpdateModuleData>(
        reader,
        tag_key,
        module_name_key,
        ctx,
    )
}

pub fn create_firestorm(data: &dyn ModuleData, _ctx: ModuleContext) -> Box<dyn BehaviorModule> {
    let typed = data
        .as_any()
        .downcast_ref::<FirestormDynamicGeometryInfoUpdateModuleData>()
        .expect("FirestormDynamicGeometryInfoUpdate data type mismatch")
        .clone();
    Box::new(FirestormDynamicGeometryInfoUpdate::new(typed))
}
