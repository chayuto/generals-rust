//! `PKT-246`: `SquishCollide` (`SquishCollide.h` / `SquishCollide.cpp`).

use crate::arena::{ModuleContext, ObjectSlot};
use crate::combat::damage::{DamageInfo, HUGE_DAMAGE_AMOUNT};
use crate::modules::collide::collide_module::{
    impl_collide_behavior, parse_collide_module_data, CollideBehaviorImpl, CollideModule,
    CollideModuleData,
};
use crate::modules::module::{BehaviorModule, ModuleData};
use crate::modules::module_factory::ModuleParseContext;
use crate::rules::combat_types::{DamageType, DeathType};
use crate::rules::special_power_types::SpecialPowerType;
use crate::sim::SimApi;
use crate::spatial::partition_collide::{geom_collides_with_geom, CollideInfo};
use zh_common::ini::{IniError, IniReader};
use zh_common::math::Coord3D;
use zh_common::types::{NameKeyType, Relationship, FALSE};

pub type SquishCollideModuleData = CollideModuleData;

pub fn parse_squish_collide_data(
    ini: &mut IniReader<'_>,
    tag_key: NameKeyType,
    module_name_key: NameKeyType,
    parse_ctx: &mut ModuleParseContext<'_>,
) -> Result<Box<dyn ModuleData>, IniError> {
    parse_collide_module_data(ini, tag_key, module_name_key, parse_ctx)
}

#[derive(Debug, Clone)]
pub struct SquishCollide {
    base: CollideModule,
}

impl SquishCollide {
    pub fn create(data: &dyn ModuleData, _ctx: ModuleContext) -> Box<dyn BehaviorModule> {
        let typed = data
            .as_any()
            .downcast_ref::<SquishCollideModuleData>()
            .expect("SquishCollideModuleData mismatch");
        Box::new(Self {
            base: CollideModule::new(typed.module_name_key),
        })
    }
}

impl CollideBehaviorImpl for SquishCollide {
    fn collide_base(&self) -> &CollideModule {
        &self.base
    }

    fn collide_base_mut(&mut self) -> &mut CollideModule {
        &mut self.base
    }

    fn on_collide(
        &mut self,
        sim: &mut dyn SimApi,
        ctx: ModuleContext,
        other: Option<ObjectSlot>,
        _loc: Option<&Coord3D>,
        _normal: Option<&Coord3D>,
    ) {
        let Some(other_slot) = other else {
            return;
        };

        if sim.object_has_ai(ctx.owner_slot) != FALSE
            && sim.object_ai_goal_object(ctx.owner_slot) == Some(other_slot)
        {
            let has_hijacker = sim
                .rules()
                .name_keys
                .lookup_key("HijackerUpdate")
                .is_some_and(|k| sim.has_module_by_name_key(ctx.owner_slot, k));
            if has_hijacker {
                return;
            }
            // A Tank Hunter placing a charge.
            let placing_charge = sim
                .find_special_ability_update(
                    ctx.owner_slot,
                    SpecialPowerType::TankHunterTntAttack,
                )
                .is_some_and(|ability| sim.special_ability_is_active(ability) != FALSE);
            if placing_charge {
                return;
            }
        }

        let Some(self_obj) = sim.object(ctx.owner_slot) else {
            return;
        };
        if self_obj.is_undetected_defector() != FALSE {
            return;
        }
        let self_pos = *self_obj.thing.get_position();
        let self_angle = self_obj.thing.get_orientation();
        let mut my_geom = self_obj.geometry.clone();
        my_geom.set_major_radius(1.0);
        my_geom.set_minor_radius(1.0);

        if sim.object_crusher_level(other_slot) <= 0
            || sim.player_relationship(other_slot, ctx.owner_slot) == Relationship::Allies
        {
            return;
        }

        let Some(other_obj) = sim.object(other_slot) else {
            return;
        };
        if other_obj.physics_slot.is_none() {
            return;
        }
        let velocity = sim.physics_velocity(other_slot);
        let other_id = other_obj.id;
        let other_pos = *other_obj.thing.get_position();
        let other_angle = other_obj.thing.get_orientation();
        let other_geom = other_obj.geometry.clone();

        let theirs = CollideInfo {
            pos: other_pos,
            geometry: other_geom,
            angle: other_angle,
        };
        let mine = CollideInfo {
            pos: self_pos,
            geometry: my_geom,
            angle: self_angle,
        };
        if !geom_collides_with_geom(&theirs, &mine) {
            return;
        }

        let to_x = self_pos.x - other_pos.x;
        let to_y = self_pos.y - other_pos.y;
        if (to_x * velocity.x + to_y * velocity.y) > 0.0_f32 {
            let mut dmg = DamageInfo::default();
            dmg.input.damage_type = DamageType::Crush;
            dmg.input.death_type = DeathType::Crushed;
            dmg.input.source_id = other_id;
            dmg.input.amount = HUGE_DAMAGE_AMOUNT;
            sim.attempt_damage(ctx.owner_slot, &mut dmg);
            if let Some(self_mut) = sim.object_mut(ctx.owner_slot) {
                self_mut.set_undetected_defector(FALSE);
            }
        }
    }
}

impl_collide_behavior!(SquishCollide);
