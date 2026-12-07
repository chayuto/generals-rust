//! What the script area and skirmish conditions read from the world
//! (`scripts/script_area.rs`). Reference:
//! `GameLogic/ScriptEngine/ScriptConditions.cpp`. Packet `PKT-432`. Golden
//! test of the decisions: `tests/scripts/golden_script_areas.rs`.

use super::*;
use crate::player::seams::PlayerIndex;
use crate::scripts::script_area::{AreaUnit, PowerModuleState, UnitArea};
use crate::scripts::script_condition_state::Sighting;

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

    /// `evaluateSkirmishCommandButtonIsReady` over a team's members: whether all,
    /// or any, of those that have the button's power or upgrade are ready by
    /// `CommandButton::isReady`. All of none are ready.
    pub(crate) fn script_command_button_ready(
        &mut self,
        members: &[ObjectId],
        name: &str,
        all: bool,
    ) -> bool {
        let store = &self.rules.command_store;
        let Some(button) = store
            .find_command_button(name)
            .and_then(|id| store.button(id))
        else {
            return false;
        };
        let power = button.special_power_id.and_then(|id| {
            let template = self.rules.special_power_store.find_special_power_template_by_id(id)?;
            Some((id, template.special_power_type()))
        });
        let wanted = button.upgrade.clone();
        let upgrade = self
            .rules
            .upgrade_center
            .find_upgrade(&wanted, &mut self.rules.name_keys)
            .map(|u| (u.upgrade_name_key(), u.upgrade_mask().clone()));
        for &id in members {
            let Some(slot) = self.world.objects.slot_by_id(id) else {
                continue;
            };
            let counts = match power {
                Some((_, kind)) => self.find_special_power_module_of_type(slot, kind).is_some(),
                None => upgrade.is_some(),
            };
            if !counts {
                continue;
            }
            let charged = power
                .and_then(|(id, _)| self.find_special_power_module(slot, id))
                .and_then(|module| {
                    self.dispatch_hook(Some("getPercentReady"), module, |m, sim, ctx| {
                        m.as_special_power_mut()
                            .map(|sp| sp.get_percent_ready(sim, ctx))
                    })
                    .ok()
                    .flatten()
                })
                == Some(1.0);
            let ready = charged
                || upgrade.as_ref().is_some_and(|(key, mask)| {
                    self.affected_by_upgrade(slot, *key) != FALSE
                        && self.object_has_upgrade(slot, mask) == FALSE
                });
            if ready != all {
                return ready;
            }
        }
        all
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

    /// Stealthed, and neither detected nor disguised.
    fn script_hidden(&self, status: &ObjectStatusMaskType) -> bool {
        let has = |bit: ObjectStatusType| status.test(bit.as_i32()) != FALSE;
        has(ObjectStatusType::Stealthed)
            && !has(ObjectStatusType::Detected)
            && !has(ObjectStatusType::Disguised)
    }

    /// The test of `evaluateNamedDiscovered`: not held, not hidden, and
    /// `Object::getShroudedStatus` clear or partly clear.
    pub(crate) fn script_discovered(&self, id: ObjectId, player: PlayerIndex) -> bool {
        let Some(slot) = self.world.objects.slot_by_id(id) else {
            return false;
        };
        let Some(obj) = self.world.objects.get(slot) else {
            return false;
        };
        if obj.is_disabled_by_type(DisabledType::Held) != FALSE || self.script_hidden(&obj.status) {
            return false;
        }
        let partition = &self.world.partition;
        if self.object_is_kind_of(slot, KindOfType::AlwaysVisible) != FALSE
            || !partition.is_registered(id)
        {
            return true;
        }
        // The status is invalid until the partition has been updated. Clear in
        // any cell is clear or partly clear; no cell at all is shrouded.
        partition.updated_since_last_reset()
            && partition.object_cells(id).iter().any(|&cell| {
                partition
                    .shroud_cell(cell)
                    .is_some_and(|c| c.status(player as usize) == CellShroudStatus::Clear)
            })
    }

    /// The range search of `evaluateEnemySighted` and `evaluateTypeSighted`:
    /// from the object, over its vision range, between centres in 2D.
    pub(crate) fn script_sighted(
        &self,
        id: ObjectId,
        player: PlayerIndex,
        wanted: &Sighting<'_>,
    ) -> bool {
        let objects = &self.world.objects;
        let factory = &self.rules.thing_factory;
        let Some(slot) = objects.slot_by_id(id) else {
            return false;
        };
        let Some(off_map) = objects
            .get(slot)
            .map(|o| o.private_status & PRIVATE_STATUS_OFF_MAP)
        else {
            return false;
        };
        let Some(center) = partition_object(objects, factory, id) else {
            return false;
        };
        !self
            .world
            .partition
            .iterate_objects_in_range(
                QueryCenter::Object(&center),
                self.object_vision_range(slot),
                DistanceCalculationType::FromCenter2d,
                IterOrderType::Fastest,
                &|id| partition_object(objects, factory, id),
                &mut |other| {
                    let Some(them) = objects.slot_by_id(other) else {
                        return false;
                    };
                    let Some(obj) = objects.get(them) else {
                        return false;
                    };
                    // The filters in array order, then the player and the type.
                    if let Sighting::Alliance(alliance) = *wanted {
                        if self.player_relationship(slot, them) as Int != alliance {
                            return false;
                        }
                    }
                    obj.is_effectively_dead() == FALSE
                        && !self.script_hidden(&obj.status)
                        && obj.private_status & PRIVATE_STATUS_OFF_MAP == off_map
                        && self.player_index_for_team(obj.team_id) == player
                        && match *wanted {
                            Sighting::Alliance(_) => true,
                            Sighting::Types(types) => obj
                                .thing
                                .template_override()
                                .get_final(factory)
                                .is_some_and(|t| types.iter().any(|n| n == t.get_name())),
                        }
                },
            )
            .is_empty()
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::command_button::{CommandButton, GuiCommandType};
    use zh_common::ini::{IniLoadType, IniReader};

    const POWER: &str = "SpecialPower Strike\n  Enum = SPECIAL_DAISY_CUTTER\n  \
                         ReloadTime = 3000\nEnd\n";
    const OBJECTS: &str = "Object Silo\n  Behavior = SpecialAbility ModuleTag_SP\n    \
                           SpecialPowerTemplate = Strike\n  End\nEnd\n\
                           Object Hut\n  KindOf = IMMOBILE\nEnd\n";

    fn reader(text: &str) -> IniReader<'_> {
        IniReader::new("test.ini", text.as_bytes(), IniLoadType::Overwrite)
    }

    /// A power button is ready once the power has recharged; members without the
    /// power are left out, and all of none are ready.
    #[test]
    fn a_command_button_waits_for_its_power() {
        let mut sim = SimContext::new();
        let rules = &mut sim.rules;
        rules
            .special_power_store
            .load_from_ini(&mut reader(POWER), &rules.science_store, &mut rules.name_keys)
            .expect("power");
        rules
            .load_thing_templates_from_ini(&mut reader(OBJECTS))
            .expect("objects");
        let template = rules.special_power_store.find_special_power_template("Strike");
        let power = template.expect("template").id();
        let mut button = CommandButton::new("Fire", GuiCommandType::SpecialPower);
        button.special_power_id = Some(power);
        rules.command_store.add_button(button);
        let ids: Vec<ObjectId> = ["Silo", "Hut"]
            .map(|name| {
                let slot = sim.new_object_from_template(name, TeamId(0)).expect(name);
                sim.world.objects.get(slot).expect(name).id
            })
            .to_vec();
        for (frame, silo_ready) in [(0, false), (100_000, true)] {
            sim.world.frame = frame;
            for all in [false, true] {
                let ready = sim.script_command_button_ready(&ids, "Fire", all);
                assert_eq!(ready, silo_ready, "frame {frame} all {all}");
                let none = sim.script_command_button_ready(&ids[1..], "Fire", all);
                assert_eq!(none, all, "no member has the power");
                assert!(!sim.script_command_button_ready(&ids, "Missing", all));
            }
        }
    }
}
