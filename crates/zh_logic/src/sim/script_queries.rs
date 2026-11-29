//! What the script area and skirmish conditions read from the world
//! (`scripts/script_area.rs`). Reference:
//! `GameLogic/ScriptEngine/ScriptConditions.cpp`. Packet `PKT-432`. Golden
//! test of the decisions: `tests/golden_script_areas.rs`.

use super::*;
use crate::player::seams::PlayerIndex;
use crate::scripts::script_area::{AreaUnit, PowerModuleState, UnitArea};

/// `REALLY_FAR`.
const REALLY_FAR: Real = 1_000_000.0;

impl SimContext {
    /// The first trigger area of the name, and where it stands in the list.
    fn script_trigger(&self, name: &str) -> Option<(usize, &crate::spatial::PolygonTrigger)> {
        self.terrain
            .terrain_logic()?
            .triggers()
            .triggers()
            .iter()
            .enumerate()
            .find(|(_, t)| t.trigger_name == name)
    }

    /// One object against the area `name`; no area for the empty name.
    pub(crate) fn script_area_unit(&self, id: ObjectId, name: &str) -> Option<AreaUnit> {
        let slot = self.world.objects.slot_by_id(id)?;
        let obj = self.world.objects.get(slot)?;
        let template = obj
            .thing
            .template_override()
            .get_final(&self.rules.thing_factory);
        let surfaces = obj.ai_slot.and_then(|ms| {
            self.world
                .modules
                .payload(ms)
                .and_then(|m| m.as_any())
                .and_then(|a| a.downcast_ref::<AiUpdate>())
                .map(|ai| ai.locomotor_set.get_valid_surfaces() as u32)
        });
        let kind = |k| self.object_is_kind_of(slot, k) != 0;
        let now = self.world.frame;
        let area = self.script_trigger(name).map(|(index, _)| index);
        Some(AreaUnit {
            id,
            template_name: template.map_or_else(String::new, |t| t.get_name().to_string()),
            surfaces,
            effectively_dead: obj.is_effectively_dead() != 0,
            inert: kind(KindOfType::Inert),
            projectile: kind(KindOfType::Projectile),
            is_crate: kind(KindOfType::Crate),
            build_cost: template.map_or(0, |t| Int::from(t.get_build_cost())),
            unmanned: obj.is_disabled_by_type(DisabledType::Unmanned) != 0,
            entered: area.is_some_and(|a| obj.trigger_state.did_enter(a, now)),
            exited: area.is_some_and(|a| obj.trigger_state.did_exit(a, now)),
            inside: area.is_some_and(|a| obj.trigger_state.is_inside(a)),
        })
    }

    pub(crate) fn script_unit_area(&self, id: ObjectId, name: &str) -> UnitArea {
        let Some(unit) = self.script_area_unit(id, name) else {
            return UnitArea::default();
        };
        let position = self
            .world
            .objects
            .slot_by_id(id)
            .and_then(|slot| self.world.objects.get(slot))
            .map(|o| *o.thing.get_position());
        let position_inside = match (position, self.script_trigger(name)) {
            (Some(p), Some((_, trigger))) => {
                trigger.contains_point(zh_common::math::ICoord3D {
                    x: p.x as Int,
                    y: p.y as Int,
                    z: p.z as Int,
                }) != 0
            }
            _ => false,
        };
        UnitArea {
            position_inside,
            entered: unit.entered,
            exited: unit.exited,
        }
    }

    /// The modules of the power that the objects could fire.
    pub(crate) fn script_special_power_modules(
        &mut self,
        objects: &[ObjectId],
        name: &str,
    ) -> Vec<PowerModuleState> {
        let Some(template_id) = self
            .rules
            .special_power_store
            .find_special_power_template(name)
            .map(|t| t.id())
        else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for &id in objects {
            let Some(slot) = self.world.objects.slot_by_id(id) else {
                continue;
            };
            let Some(obj) = self.world.objects.get(slot) else {
                continue;
            };
            if obj
                .status
                .test(ObjectStatusType::UnderConstruction.as_i32())
                != 0
                || obj.is_disabled() != 0
            {
                continue;
            }
            let team_id = obj.team_id;
            let user = PowerUser {
                sim: self,
                team_id,
                has_module: self.find_special_power_module(slot, template_id).is_some(),
            };
            let store = &self.rules.special_power_store;
            let template = store.find_special_power_template_by_id(template_id);
            if store.can_use_special_power(Some(&user), template) == 0 {
                continue;
            }
            if let Some((ready, ready_frame)) = self.special_power_module_ready(slot, template_id) {
                found.push(PowerModuleState {
                    ready: ready != 0,
                    ready_frame,
                });
            }
        }
        found
    }

    /// `getClosestObject` of `doMoveTeamTowardsNearest` for one template: the
    /// closest equivalent object from `from` that is inside the area `name` and
    /// shares the map status of `probe`, with its distance.
    pub(crate) fn script_nearest_of_template(
        &self,
        probe: ObjectId,
        from: &Coord3D,
        template: &str,
        name: &str,
    ) -> Option<(ObjectId, Real)> {
        let factory = &self.rules.thing_factory;
        let wanted = factory.find_template(template)?;
        let (_, trigger) = self.script_trigger(name)?;
        let objects = &self.world.objects;
        let status = |id| {
            objects
                .slot_by_id(id)
                .and_then(|slot| objects.get(slot))
                .map_or(0, |o| o.private_status & PRIVATE_STATUS_OFF_MAP)
        };
        let mine = status(probe);
        let found = self.world.partition.get_closest_object(
            QueryCenter::Position(*from),
            REALLY_FAR,
            DistanceCalculationType::FromCenter2d,
            &|id| partition_object(objects, factory, id),
            &mut |id| {
                let Some(obj) = objects.slot_by_id(id).and_then(|slot| objects.get(slot)) else {
                    return false;
                };
                let p = obj.thing.get_position();
                obj.thing
                    .template_override()
                    .get_final(factory)
                    .is_some_and(|t| wanted.is_equivalent_to(t) != 0)
                    && trigger.contains_point(zh_common::math::ICoord3D {
                        x: p.x as Int,
                        y: p.y as Int,
                        z: p.z as Int,
                    }) != 0
                    && status(id) == mine
            },
        );
        found.id.map(|id| (id, found.dist))
    }

    /// `getClosestObject` from the area's centre with the filters of
    /// `evaluateSkirmishPlayerTechBuildingWithinDistancePerimeter`.
    pub(crate) fn script_tech_building_within(
        &self,
        player: PlayerIndex,
        name: &str,
        distance: Real,
    ) -> bool {
        let Some((_, trigger)) = self.script_trigger(name) else {
            return false;
        };
        let mut trigger = trigger.clone();
        let center = trigger.get_center_point(|_, _| 0.0);
        let radius = trigger.get_radius() + distance;
        let objects = &self.world.objects;
        let factory = &self.rules.thing_factory;
        let Some(record) = self.world.players.player(player) else {
            return false;
        };
        !self
            .world
            .partition
            .iterate_objects_in_range(
                QueryCenter::Position(center),
                radius,
                DistanceCalculationType::FromCenter2d,
                IterOrderType::Fastest,
                &|id| partition_object(objects, factory, id),
                &mut |id| {
                    let Some(slot) = objects.slot_by_id(id) else {
                        return false;
                    };
                    let Some(obj) = objects.get(slot) else {
                        return false;
                    };
                    let owner = self.player_index_for_team(obj.team_id);
                    self.object_is_kind_of(slot, KindOfType::TechBuilding) != 0
                        && owner != player
                        && record.relationship(Some(obj.team_id), Some(owner))
                            != Relationship::Allies
                        && obj.private_status & PRIVATE_STATUS_OFF_MAP == 0
                },
            )
            .is_empty()
    }
}
