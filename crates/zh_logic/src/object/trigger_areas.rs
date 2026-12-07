//! `Object`'s trigger area tracking (`m_triggerInfo`, `m_iPos`,
//! `m_enteredOrExitedFrame`). Reference: `GameLogic/Object/Object.cpp`
//! (`setTriggerAreaFlagsForChangeInPosition`, `updateTriggerAreaFlags`,
//! `didEnter`, `didExit`, `isInside`). Packet `PKT-432` (the script conditions
//! that read it). Golden test: `tests/scripts/golden_script_areas.rs`.
//!
//! A trigger area is known by its index in the map's list, which does not change
//! after loading. Kept quirks: leaving is tested at the position before the
//! move, so it is seen one move late, and the clean-up of old flags stops at the
//! first entry that is no longer inside.

use zh_common::math::{Coord3D, ICoord3D};
use zh_common::types::{Int, Real, UnsignedInt};
use zh_common::xfer::{Xfer, XferError};

use crate::arena::ObjectSlot;
use crate::rules::kind_of::KindOfType;
use crate::sim::SimContext;
use crate::spatial::PolygonTrigger;
use crate::sim::prelude::*;

/// `Object::MAX_TRIGGER_AREA_INFOS`.
pub const MAX_TRIGGER_AREA_INFOS: usize = 5;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct TriggerInfo {
    trigger: usize,
    entered: bool,
    exited: bool,
    inside: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TriggerState {
    info: [TriggerInfo; MAX_TRIGGER_AREA_INFOS],
    active: usize,
    entered_or_exited_frame: UnsignedInt,
    i_pos: (Int, Int),
}

impl TriggerState {
    /// `updateTriggerAreaFlags`.
    fn clear_old_flags(&mut self) {
        let mut j = 0;
        for i in 0..self.active {
            if !self.info[j].inside {
                continue;
            }
            self.info[j] = TriggerInfo {
                trigger: self.info[i].trigger,
                inside: self.info[i].inside,
                entered: false,
                exited: false,
            };
            j += 1;
        }
        self.active = j;
    }

    /// `setTriggerAreaFlagsForChangeInPosition`, after its projectile and inert
    /// test. `true` if something was entered or left, which marks the team.
    pub fn move_to(
        &mut self,
        pos: &Coord3D,
        triggers: &[PolygonTrigger],
        now: UnsignedInt,
    ) -> bool {
        // `REAL_TO_INT` of each axis.
        let i_pos = (pos.x as Real as Int, pos.y as Real as Int);
        if self.i_pos == i_pos {
            return false;
        }
        if self.entered_or_exited_frame != 0 && self.entered_or_exited_frame != now {
            self.clear_old_flags();
        }
        let mut changed = false;
        let before = ICoord3D {
            x: self.i_pos.0,
            y: self.i_pos.1,
            z: 0,
        };
        for info in &mut self.info[..self.active] {
            let inside = triggers
                .get(info.trigger)
                .is_some_and(|t| t.contains_point(before) != 0);
            if !inside {
                info.inside = false;
                info.exited = true;
                changed = true;
            }
        }
        self.i_pos = i_pos;
        let at = ICoord3D {
            x: i_pos.0,
            y: i_pos.1,
            z: 0,
        };
        for (index, trigger) in triggers.iter().enumerate() {
            if self.info[..self.active].iter().any(|i| i.trigger == index) {
                continue;
            }
            if trigger.contains_point(at) != 0 && self.active < MAX_TRIGGER_AREA_INFOS {
                self.info[self.active] = TriggerInfo {
                    trigger: index,
                    inside: true,
                    entered: true,
                    exited: false,
                };
                self.active += 1;
                changed = true;
            }
        }
        if changed {
            self.entered_or_exited_frame = now;
        }
        changed
    }

    /// The trigger members of `Object::xfer`, saving; `triggers` names the areas.
    /// The loading half of `Object::xfer`: areas are found again by name.
    pub(crate) fn xfer_load(
        &mut self,
        triggers: &[PolygonTrigger],
        xfer: &mut dyn Xfer,
    ) -> Result<(), XferError> {
        *self = Self::default();
        let mut active = 0;
        xfer.xfer_byte(&mut active)?;
        xfer.xfer_unsigned_int(&mut self.entered_or_exited_frame)?;
        let mut position = ICoord3D { x: 0, y: 0, z: 0 };
        xfer.xfer_icoord3d(&mut position)?;
        self.i_pos = (position.x, position.y);
        self.active = usize::try_from(active).map_err(|_| XferError::InvalidData)?;
        let info = self
            .info
            .get_mut(..self.active)
            .ok_or(XferError::InvalidData)?;
        for info in info {
            let mut name = String::new();
            xfer.xfer_ascii_string(&mut name)?;
            // `getTriggerAreaByName`.
            info.trigger = triggers
                .iter()
                .position(|t| t.trigger_name == name)
                .ok_or(XferError::InvalidData)?;
            for flag in [&mut info.entered, &mut info.exited, &mut info.inside] {
                let mut raw = 0;
                xfer.xfer_byte(&mut raw)?;
                *flag = raw != 0;
            }
        }
        Ok(())
    }

    pub(crate) fn xfer_save(
        &self,
        triggers: &[PolygonTrigger],
        xfer: &mut dyn Xfer,
    ) -> Result<(), XferError> {
        let mut active = self.active as i8;
        xfer.xfer_byte(&mut active)?;
        let mut frame = self.entered_or_exited_frame;
        xfer.xfer_unsigned_int(&mut frame)?;
        let mut position = ICoord3D {
            x: self.i_pos.0,
            y: self.i_pos.1,
            z: 0,
        };
        xfer.xfer_icoord3d(&mut position)?;
        for info in &self.info[..self.active] {
            let mut name = triggers
                .get(info.trigger)
                .map(|t| t.trigger_name.clone())
                .unwrap_or_default();
            xfer.xfer_ascii_string(&mut name)?;
            for flag in [info.entered, info.exited, info.inside] {
                xfer.xfer_byte(&mut i8::from(flag))?;
            }
        }
        Ok(())
    }

    /// `didEnterOrExit` of an object that is not inert: this frame or the one
    /// before.
    pub fn did_enter_or_exit(&self, now: UnsignedInt) -> bool {
        self.entered_or_exited_frame == now || self.entered_or_exited_frame == now.wrapping_sub(1)
    }

    fn any(&self, trigger: usize, test: impl Fn(&TriggerInfo) -> bool) -> bool {
        self.info[..self.active]
            .iter()
            .any(|i| i.trigger == trigger && test(i))
    }

    pub fn did_enter(&self, trigger: usize, now: UnsignedInt) -> bool {
        self.did_enter_or_exit(now) && self.any(trigger, |i| i.entered)
    }

    pub fn did_exit(&self, trigger: usize, now: UnsignedInt) -> bool {
        self.did_enter_or_exit(now) && self.any(trigger, |i| i.exited)
    }

    pub fn is_inside(&self, trigger: usize) -> bool {
        self.any(trigger, |i| i.inside)
    }
}

impl SimContext {
    /// `initObject` and `~Object` (`Object.cpp:585`, `:612`) call
    /// `ScriptEngine::notifyOfObjectCreationOrDestruction` and
    /// `updateObjectsChangedTriggerAreas` for anything but a projectile or an inert
    /// thing, area or no area. A guard of an area only looks for targets for a while
    /// after it (`AIGuardMachine::lookForInnerTarget`). The count conditions of the
    /// scripts keep their answer until the frame the first one records.
    pub(crate) fn note_object_count_for_trigger_areas(&mut self, slot: ObjectSlot) {
        if self.object_is_kind_of(slot, KindOfType::Projectile) == 0
            && self.object_is_kind_of(slot, KindOfType::Inert) == 0
        {
            self.world.trigger_areas_changed_frame = self.world.frame;
            self.world.object_count_changed_frame = self.world.frame;
        }
    }

    /// `setTriggerAreaFlagsForChangeInPosition` for the trigger areas, after a
    /// move. The pathfinder's half is `update_pathfind_position_after_move`.
    pub(crate) fn update_trigger_areas(&mut self, slot: ObjectSlot) {
        if self.object_is_kind_of(slot, KindOfType::Projectile) != 0
            || self.object_is_kind_of(slot, KindOfType::Inert) != 0
        {
            return;
        }
        let now = self.world.frame;
        let Some(logic) = self.terrain.terrain_logic() else {
            return;
        };
        let triggers = logic.triggers().triggers();
        let Some(object) = self.world.objects.get_mut(slot) else {
            return;
        };
        let pos = *object.thing.get_position();
        if object.trigger_state.move_to(&pos, triggers, now) {
            let team = object.team_id;
            self.world.trigger_areas_changed_frame = now;
            // `Team::setEnteredExited`; the team records live outside the sim.
            if !self.world.teams_entered_exited.contains(&team) {
                self.world.teams_entered_exited.push(team);
            }
        }
    }
}
