//! What loading a saved game changes in the world (`PKT-440`, see
//! `gamelogic::load_logic`).

use zh_common::types::{TeamId, FALSE, TRUE};

use crate::arena::{FacetMask, ModuleSlot, ObjectSlot};
use crate::sim::SimContext;

impl SimContext {
    /// `GameLogic::prepareLogicForObjectLoad`: the started game is emptied of its
    /// objects. (The reference starts the saved map without them.)
    pub fn remove_all_objects_for_load(&mut self) {
        for _ in 0..8 {
            let slots: Vec<ObjectSlot> = self.world.objects.world_iter().collect();
            if slots.is_empty() {
                break;
            }
            for slot in slots {
                self.destroy_object_now(slot);
            }
            self.process_destroy_list();
        }
        self.world.pending_team_member_moves.clear();
    }

    /// `Object::setOrRestoreTeam` with `restoring`: the member lists and the power
    /// move, and nothing else happens.
    pub fn restore_object_team(&mut self, slot: ObjectSlot, team: TeamId) {
        let Some(old) = self.world.objects.get(slot).map(|o| o.team_id) else {
            return;
        };
        if old == team {
            return;
        }
        self.world.team_member_remove(old, slot);
        self.adjust_team_power(slot, old, FALSE);
        if let Some(object) = self.world.objects.get_mut(slot) {
            object.team_id = team;
        }
        self.world.team_member_prepend(team, slot);
        self.adjust_team_power(slot, team, TRUE);
    }

    /// The end of `GameLogic::loadPostProcess`: the sleepy update heap is made
    /// again from the object list.
    pub fn rebuild_sleepy_updates_after_load(&mut self) {
        let now = self.world.frame.max(1);
        let mut updates: Vec<ModuleSlot> = Vec::new();
        for slot in self.world.objects.world_iter() {
            if let Some(object) = self.world.objects.get(slot) {
                updates.extend(
                    object
                        .behaviors
                        .iter()
                        .filter(|(_, mask)| mask.contains(FacetMask::UPDATE))
                        .map(|&(ms, _)| ms),
                );
            }
        }
        let world = &mut self.world;
        world.sleepy_updates.clear(&mut world.modules);
        for ms in updates {
            if !world.modules.is_alive(ms) {
                continue;
            }
            let schedule = &mut world.modules.meta_mut(ms).schedule;
            if schedule.next_call_frame() == 0 {
                schedule.set_next_call_frame(now);
            }
            world
                .sleepy_updates
                .push_raw_for_load(&mut world.modules, ms);
        }
        world.sleepy_updates.remake(&mut world.modules);
    }
}
