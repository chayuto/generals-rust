//! `PKT-431`: the actions that create one object: `createUnitOnTeamAt` and
//! `doCreateObject`. Reinforcement teams are not here: they need the transport
//! partition solver and payload delivery, which are not ported.
//! Golden test: `tests/golden_script_create.rs`.

use super::script_engine::{parm, ScriptEngine, ScriptWorld};
use super::script_types::action_type as at;
use super::scripts::ScriptAction;
use zh_common::math::Coord3D;
use zh_common::types::Real;

/// Where the new object goes.
enum Place {
    /// A waypoint's location, if the map has it.
    Waypoint(String),
    /// An orientation and a position.
    At(Real, Coord3D),
}

impl ScriptEngine {
    /// `false` if the type does not create an object.
    pub(crate) fn execute_create_action(
        &mut self,
        world: &mut dyn ScriptWorld,
        a: &ScriptAction,
    ) -> bool {
        let text = |i: usize| parm(&a.parms, i).string_val;
        match a.action_type {
            at::CREATE_NAMED_ON_TEAM_AT_WAYPOINT => self.create_scripted_object(
                world,
                &text(0),
                &text(1),
                &text(2),
                Place::Waypoint(text(3)),
            ),
            at::CREATE_UNNAMED_ON_TEAM_AT_WAYPOINT => {
                self.create_scripted_object(world, "", &text(0), &text(1), Place::Waypoint(text(2)))
            }
            at::CREATE_OBJECT => {
                let place = Place::At(parm(&a.parms, 3).real_val, parm(&a.parms, 2).get_coord3d());
                self.create_scripted_object(world, "", &text(0), &text(1), place);
            }
            at::UNIT_SPAWN_NAMED_LOCATION_ORIENTATION => {
                let place = Place::At(parm(&a.parms, 4).real_val, parm(&a.parms, 3).get_coord3d());
                self.create_scripted_object(world, &text(0), &text(1), &text(2), place);
            }
            _ => return false,
        }
        true
    }

    /// A name still on a living object stops the creation. A team that cannot
    /// be found is created, even when the template then turns out unknown.
    fn create_scripted_object(
        &mut self,
        world: &mut dyn ScriptWorld,
        name: &str,
        template: &str,
        team: &str,
        place: Place,
    ) {
        let old = Some(name)
            .filter(|n| !n.is_empty())
            .and_then(|n| self.unit_named(n))
            .filter(|&id| world.object_exists(id));
        if old.is_some_and(|id| !world.object_is_effectively_dead(id)) {
            return;
        }
        let Some(team) = self
            .team_named(world, team)
            .or_else(|| world.create_team(team))
        else {
            return;
        };
        if !world.has_thing_template(template) {
            return;
        }
        let Some(id) = world.create_object(template, team) else {
            return;
        };
        self.notify_of_object_creation_or_destruction(world.frame());
        if !name.is_empty() {
            world.set_object_name(id, name);
            if old.is_some() || self.did_unit_exist(name) {
                self.transfer_object_name(world, name, id);
            } else {
                self.add_object_to_cache(name, id);
            }
        }
        match place {
            Place::Waypoint(way) => {
                if let Some(to) = world.waypoint_location(&way) {
                    world.place_object(id, None, &to);
                }
            }
            Place::At(angle, to) => world.place_object(id, Some(angle), &to),
        }
    }
}
