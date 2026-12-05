//! `PKT-302`: `AnimationSteeringUpdateModuleData` and `AnimationSteeringUpdate`
//! (`AnimationSteeringUpdate.h`, `AnimationSteeringUpdate.cpp` in
//! `vendor/GeneralsX/GeneralsMD/Code/GameEngine`).
//!
//! The module watches the physics' turning direction and sets the drawable's
//! turn animation states (`CENTER_TO_LEFT` and the others). It needs the
//! physics and a drawable; the states it keeps (`m_currentTurnAnim`,
//! `m_nextTransitionFrame`) are not part of the CRC or the reference's saved game;
//! the port's save keeps them in `CHUNK_ZhExtra` (`gamelogic::save_extra`).
//!
//! Packet doc: none. Checked against the generated games
//! (`tests/cpp_harness/gen_games.py compare`) and `golden_game_crc_long.rs`.

use std::any::Any;

use zh_common::types::{Int, NameKeyType, UnsignedInt, UpdateSleepTime, TRUE};
use zh_common::xfer::{Xfer, XferError};

use crate::arena::ModuleContext;
use crate::modules::behavior::behavior_module::{xfer_module_version, UpdateScheduleTracker};
use crate::modules::module::{BehaviorModule, ModuleData, UpdateFacet};
use crate::modules::module_data::module_data;
use crate::modules::module_data::parse::duration;
use crate::modules::update::physics_update::{TURN_NEGATIVE, TURN_POSITIVE};
use crate::rules::model_state::{ModelConditionFlagType, ModelConditionFlags};
use crate::sim::{SimApi, SimView};

module_data! {
    /// `AnimationSteeringUpdateModuleData`.
    AnimationSteeringUpdateModuleData = "AnimationSteeringUpdate";
    "MinTransitionTime" => transition_frames: UnsignedInt = 0, duration;
}

fn flags(of: &[ModelConditionFlagType]) -> ModelConditionFlags {
    let mut mask = ModelConditionFlags::new();
    for kind in of {
        mask.set(kind.as_i32() as Int, TRUE as Int);
    }
    mask
}

/// `AnimationSteeringUpdate`.
#[derive(Clone)]
pub struct AnimationSteeringUpdate {
    pub data: AnimationSteeringUpdateModuleData,
    pub schedule: UpdateScheduleTracker,
    /// `m_currentTurnAnim`.
    pub current_turn_anim: ModelConditionFlagType,
    /// `m_nextTransitionFrame`.
    pub next_transition_frame: UnsignedInt,
}

impl AnimationSteeringUpdate {
    pub fn new(data: AnimationSteeringUpdateModuleData) -> Self {
        Self {
            data,
            schedule: UpdateScheduleTracker::new(),
            current_turn_anim: ModelConditionFlagType::Invalid,
            next_transition_frame: 0,
        }
    }
}

impl UpdateFacet for AnimationSteeringUpdate {
    /// `AnimationSteeringUpdate::update`.
    fn update(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
        use ModelConditionFlagType as Mc;
        let owner = ctx.owner_slot;
        let now = sim.frame();
        let turning = sim
            .object(owner)
            .and_then(|o| o.physics.as_ref().map(|p| p.turning));
        let (Some(turning), true) = (turning, sim.object_has_drawable(owner) != 0) else {
            return UpdateSleepTime::NONE;
        };
        if now < self.next_transition_frame {
            return UpdateSleepTime::NONE;
        }
        let frames = self.data.transition_frames;
        let none = ModelConditionFlags::new();
        match self.current_turn_anim {
            Mc::Invalid => {
                // Going straight: initiate a turn.
                if turning == TURN_NEGATIVE {
                    sim.set_model_condition_state(owner, Mc::CenterToRight);
                    self.next_transition_frame = now.wrapping_add(frames);
                    self.current_turn_anim = Mc::CenterToRight;
                } else if turning == TURN_POSITIVE {
                    sim.set_model_condition_state(owner, Mc::CenterToLeft);
                    self.next_transition_frame = now.wrapping_add(frames);
                    self.current_turn_anim = Mc::CenterToLeft;
                }
            }
            Mc::CenterToRight => {
                if turning != TURN_NEGATIVE {
                    sim.clear_and_set_model_condition_flags(
                        owner,
                        &flags(&[Mc::CenterToRight]),
                        &flags(&[Mc::RightToCenter]),
                    );
                    self.next_transition_frame = now.wrapping_add(frames);
                    self.current_turn_anim = Mc::RightToCenter;
                }
            }
            Mc::CenterToLeft => {
                if turning != TURN_POSITIVE {
                    sim.clear_and_set_model_condition_flags(
                        owner,
                        &flags(&[Mc::CenterToLeft]),
                        &flags(&[Mc::LeftToCenter]),
                    );
                    self.next_transition_frame = now.wrapping_add(frames);
                    self.current_turn_anim = Mc::LeftToCenter;
                }
            }
            Mc::LeftToCenter | Mc::RightToCenter => {
                if turning == 0 {
                    // Finish the turn.
                    sim.clear_and_set_model_condition_flags(
                        owner,
                        &flags(&[Mc::LeftToCenter, Mc::RightToCenter]),
                        &none,
                    );
                    self.next_transition_frame = now;
                    self.current_turn_anim = Mc::Invalid;
                }
            }
            _ => {}
        }
        UpdateSleepTime::NONE
    }
}

impl BehaviorModule for AnimationSteeringUpdate {
    fn module_name_key(&self) -> NameKeyType {
        self.data.module_name_key
    }

    fn on_object_created(&mut self, _sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.schedule.bind(ctx);
    }

    /// `UpdateModule::crc`.
    fn crc(&self, xfer: &mut dyn Xfer) {
        self.schedule.crc(xfer);
    }

    /// Version 1, then `UpdateModule::xfer`.
    fn xfer(&mut self, xfer: &mut dyn Xfer, sim: &dyn SimView) -> Result<(), XferError> {
        let _ = xfer_module_version(xfer, 1)?;
        self.schedule.xfer_update_header(xfer, sim)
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
}

pub fn create_animation_steering_update(
    data: &dyn ModuleData,
    _ctx: ModuleContext,
) -> Box<dyn BehaviorModule> {
    let typed = data
        .as_any()
        .downcast_ref::<AnimationSteeringUpdateModuleData>()
        .expect("AnimationSteeringUpdate data type mismatch")
        .clone();
    Box::new(AnimationSteeringUpdate::new(typed))
}
