//! `PKT-342`: `MobMemberSlavedUpdateModuleData` and `MobMemberSlavedUpdate`
//! (`MobMemberSlavedUpdate.h`, `MobMemberSlavedUpdate.cpp`).
//!
//! No golden vector yet; the guards are the unit tests below and the generated games
//! of `tests/cpp_harness/gen_games.py` (Angry Mob members).
//!
//! A member of an Angry Mob stays near its nexus. The reference's drawable tint (commented
//! out there) and its `DEBUG_ASSERTCRASH` for a nexus without a spawner do nothing in a
//! release build, so they have no counterpart here.

use crate::arena::{ModuleContext, ObjectSlot};
use crate::combat::damage::DamageInfo;
use crate::combat::locomotor_set::LocomotorSetType;
use crate::modules::behavior::behavior_module::{xfer_module_version, UpdateScheduleTracker};
use crate::modules::contain::open_contain::kill_object;
use crate::modules::module::{
    BehaviorModule, CommandSourceType, ModuleData, SlavedUpdateFacet, UpdateFacet,
};
use crate::modules::module_data::module_data;
use crate::modules::module_data::parse::{int, real, uint};
use crate::rules::combat_types::{DamageType, DeathType};
use crate::rules::disabled_types::DisabledType;
use crate::rules::model_state::{ModelConditionFlagType, ModelConditionFlags};
use crate::rules::object_status_types::ObjectStatusType;
use crate::sim::{SimApi, SimView};
use crate::spatial::DistanceCalculationType;
use std::any::Any;
use zh_common::math::{gm_cosf, gm_sinf, Coord3D, RGBColor, PI};
use zh_common::types::{
    Bool, Int, NameKeyType, ObjectId, Real, UnsignedInt, UpdateSleepTime, FALSE, TRUE,
};
use zh_common::xfer::{Xfer, XferError};

module_data! {
    /// `MobMemberSlavedUpdateModuleData`.
    MobMemberSlavedUpdateModuleData = "MobMemberSlavedUpdate";
    "MustCatchUpRadius" => must_catch_up_radius: Int = 50, int;
    "CatchUpCrisisBailTime" => catch_up_crisis_bail_time: UnsignedInt = 999_999, uint;
    "NoNeedToCatchUpRadius" => no_need_to_catch_up_radius: Int = 25, int;
    "Squirrelliness" => squirrelliness_ratio: Real = 0.0, real;
}

const MAX_SQUIRRELLINESS: Real = 1.0;
/// `PATHFIND_CELL_SIZE_F`.
const PATHFIND_CELL_SIZE_F: Real = 10.0;

/// `MobStates`.
pub const MOB_STATE_NONE: Int = 0;
pub const MOB_STATE_IDLE: Int = 1;
pub const MOB_STATE_CATCHUP_NOW: Int = 2;
pub const MOB_STATE_CATCHING_UP: Int = 3;
pub const MOB_STATE_ATTACK: Int = 4;

/// `sqr(Int)`, compared against a `Real`.
fn sqr_int(v: Int) -> Real {
    v.wrapping_mul(v) as Real
}

/// Runtime instance of `MobMemberSlavedUpdate`. The fields are in `xfer` order.
pub struct MobMemberSlavedUpdate {
    pub data: MobMemberSlavedUpdateModuleData,
    pub schedule: UpdateScheduleTracker,
    pub slaver: ObjectId,
    pub frames_to_wait: Int,
    pub mob_state: Int,
    pub personal_color: RGBColor,
    pub primary_victim_id: ObjectId,
    pub squirrelliness_ratio: Real,
    pub is_self_tasking: Bool,
    /// How many consecutive frames the member stayed outside the catch-up radius.
    pub catch_up_crisis_timer: UnsignedInt,
}

impl MobMemberSlavedUpdate {
    pub fn new(data: MobMemberSlavedUpdateModuleData) -> Self {
        Self {
            data,
            schedule: UpdateScheduleTracker::new(),
            slaver: ObjectId::INVALID,
            frames_to_wait: 0,
            mob_state: MOB_STATE_NONE,
            personal_color: RGBColor::default(),
            primary_victim_id: ObjectId::INVALID,
            squirrelliness_ratio: 0.0,
            is_self_tasking: FALSE,
            catch_up_crisis_timer: 0,
        }
    }

    /// `setMobState`.
    pub fn set_mob_state(&mut self, state: Int) {
        self.mob_state = state;
    }

    /// `stopSlavedEffects`.
    fn stop_slaved_effects(&mut self, sim: &mut dyn SimApi, owner: ObjectSlot) {
        self.slaver = ObjectId::INVALID;
        sim.clear_status(owner, ObjectStatusType::Unselectable);
        sim.clear_disabled(owner, DisabledType::Held);
    }

    /// `doCatchUpLogic`: wander to a random point around `pos`.
    pub fn do_catch_up_logic(&mut self, sim: &mut dyn SimApi, owner: ObjectSlot, pos: &Coord3D) {
        // `GameLogicRandomValue(0, 2*PI)`: the bounds are `Int`.
        let direction = sim.rng_logic_int(0, (2.0 * PI) as Int) as Real;
        let radius = sim.rng_logic_int(0, self.data.no_need_to_catch_up_radius) as Real;
        let mut target = *pos;
        target.x += radius * gm_cosf(direction);
        target.y += radius * gm_sinf(direction);
        target.z = sim.terrain().get_ground_height(target.x, target.y, None);
        if sim.has_ai(owner) != FALSE {
            sim.ai_move_to_position(owner, &target, CommandSourceType::FromAi);
        }
        self.set_mob_state(MOB_STATE_CATCHING_UP);
    }
}

impl SlavedUpdateFacet for MobMemberSlavedUpdate {
    fn get_slaver_id(&self) -> ObjectId {
        self.slaver
    }

    fn on_enslave(
        &mut self,
        sim: &mut dyn SimApi,
        _ctx: ModuleContext,
        slaver: Option<ObjectSlot>,
    ) {
        if let Some(id) = slaver.and_then(|s| sim.object(s).map(|o| o.id)) {
            self.slaver = id;
        }
    }

    fn on_slaver_die(
        &mut self,
        sim: &mut dyn SimApi,
        ctx: ModuleContext,
        _dmg: Option<&DamageInfo>,
    ) {
        self.stop_slaved_effects(sim, ctx.owner_slot);
    }

    fn on_slaver_damage(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext, dmg: &DamageInfo) {
        sim.ai_go_prone(ctx.owner_slot, dmg, CommandSourceType::FromAi);
    }

    fn is_self_tasking(&self) -> Bool {
        self.is_self_tasking
    }
}

fn position(sim: &dyn SimView, obj: ObjectSlot) -> Coord3D {
    sim.object(obj)
        .map_or_else(Coord3D::default, |o| *o.thing.get_position())
}

fn id_of(sim: &dyn SimView, obj: Option<ObjectSlot>) -> Option<ObjectId> {
    obj.and_then(|s| sim.object(s).map(|o| o.id))
}

impl UpdateFacet for MobMemberSlavedUpdate {
    fn update(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
        let me = ctx.owner_slot;
        let next = UpdateSleepTime::NONE;

        let Some(master) = sim.find_object(self.slaver) else {
            self.stop_slaved_effects(sim, me);
            kill_object(sim, me, DamageType::Unresistable, DeathType::Normal);
            return next;
        };

        if sim.has_ai(me) == FALSE || sim.has_ai(master) == FALSE {
            return next;
        }
        if sim.object_has_drawable(me) == FALSE || sim.object_has_drawable(master) == FALSE {
            return next;
        }

        let upgraded = sim.object(me).is_some_and(|o| {
            o.model_condition
                .test(ModelConditionFlagType::WeaponSetPlayerUpgrade.as_i32())
                != FALSE
        });
        if upgraded {
            let mut clear = ModelConditionFlags::new();
            for flag in [
                ModelConditionFlagType::ReloadingA,
                ModelConditionFlagType::BetweenFiringShotsA,
                ModelConditionFlagType::PreAttackA,
                ModelConditionFlagType::FiringA,
                ModelConditionFlagType::UsingWeaponA,
            ] {
                clear.set(flag.as_i32(), 1);
            }
            sim.clear_and_set_model_condition_flags(me, &clear, &ModelConditionFlags::new());
        }

        self.frames_to_wait += 1;
        if self.frames_to_wait < 16 {
            return next;
        }
        self.frames_to_wait = 0;

        if sim.ai_has_cur_locomotor(me) == FALSE {
            return next;
        }

        let mut victim = sim.ai_current_victim(me);
        let master_victim = sim.ai_current_victim(master);
        if let Some(id) = id_of(sim, master_victim) {
            self.primary_victim_id = id;
        }
        let primary_victim = sim.find_object(self.primary_victim_id);

        // The master may be standing still or on its way somewhere.
        let master_path_dist_to_goal = sim.ai_locomotor_distance_to_goal(master);
        let my_path_dist_to_goal = sim.ai_locomotor_distance_to_goal(me);

        let master_pos = position(sim, master);
        let catch_up_radius_squared = sim.partition_distance_squared(
            me,
            Some(master),
            &master_pos,
            DistanceCalculationType::FromCenter3d,
        );
        let must_catch_up = self.data.must_catch_up_radius;
        if catch_up_radius_squared > sqr_int(must_catch_up) {
            // Too far from the nexus: catch up now.
            if sim.ai_is_moving(master) != FALSE {
                if master_path_dist_to_goal > my_path_dist_to_goal {
                    // Getting ahead of the master.
                    sim.ai_choose_locomotor_set(me, LocomotorSetType::Wander);
                } else {
                    sim.ai_choose_locomotor_set(me, LocomotorSetType::Panic);
                }
                let goal = sim.ai_goal_of(master).1;
                if goal.length() < 1.0 {
                    // An error has sent the master to the map origin.
                    sim.ai_move_to_position(me, &master_pos, CommandSourceType::FromAi);
                } else {
                    let mut delta = sim.ai_goal_of(me).1;
                    delta.sub(&goal);
                    // Only if not headed there already.
                    if delta.length() > 5.0 * PATHFIND_CELL_SIZE_F {
                        sim.ai_move_to_position(me, &goal, CommandSourceType::FromAi);
                    }
                }
            } else {
                // The master is still: regroup in a hurry.
                sim.ai_choose_locomotor_set(me, LocomotorSetType::Panic);
                sim.ai_move_to_position(me, &master_pos, CommandSourceType::FromAi);
            }

            if catch_up_radius_squared > sqr_int(must_catch_up.wrapping_mul(3)) {
                // Critically far this frame.
                self.catch_up_crisis_timer = self.catch_up_crisis_timer.wrapping_add(1);
                let bail = self.data.catch_up_crisis_bail_time;
                if self.catch_up_crisis_timer > bail {
                    kill_object(sim, me, DamageType::Unresistable, DeathType::Normal);
                    return next;
                } else if self.catch_up_crisis_timer > bail / 3 {
                    sim.ai_move_to_position(me, &master_pos, CommandSourceType::FromAi);
                }
            }
        } else if sim.ai_is_moving(me) != FALSE {
            // On a trip together.
            self.catch_up_crisis_timer = 0;
            match sim.rng_logic_int(0, 10) {
                1 => sim.ai_choose_locomotor_set(me, LocomotorSetType::Wander),
                2 => sim.ai_choose_locomotor_set(me, LocomotorSetType::Panic),
                3 => sim.ai_choose_locomotor_set(me, LocomotorSetType::Normal),
                _ => {}
            }
        } else {
            // Something to do while standing here.
            self.catch_up_crisis_timer = 0;
            let ratio = self.squirrelliness_ratio;
            if let Some(may) = sim.spawn_may_self_task_ai(master, ratio) {
                if sim.ai_is_idle(master) != FALSE {
                    // The player told the nexus to stop: so do we.
                    sim.ai_idle(me, CommandSourceType::FromAi);
                    self.primary_victim_id = ObjectId::INVALID;
                    return next;
                }
                if may != FALSE && sim.ai_last_command_source(me) != CommandSourceType::FromAi {
                    // Not directly ordered to attack more recently.
                    if let Some(target) = sim.ai_next_mood_target(me, FALSE, FALSE) {
                        if Some(target) != victim {
                            victim = Some(target);
                            sim.ai_attack_object(me, target, 999, CommandSourceType::FromAi);
                            self.is_self_tasking = TRUE;
                        }
                    }
                }
                if victim.is_none() {
                    if let Some(remembered) = primary_victim {
                        sim.ai_attack_object(me, remembered, 999, CommandSourceType::FromAi);
                    }
                    self.is_self_tasking = FALSE;
                }
            }
        }
        next
    }
}

impl BehaviorModule for MobMemberSlavedUpdate {
    fn module_name_key(&self) -> NameKeyType {
        self.data.module_name_key
    }

    fn on_construct(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.schedule.bind(ctx);
        // The constructor's draws, in order. The colour is not needed to be in sync, but
        // the reference draws it from the logic stream.
        self.frames_to_wait = sim.rng_logic_int(0, 20);
        self.personal_color.red = sim.rng_logic_real(0.2, 0.4);
        self.personal_color.green = sim.rng_logic_real(0.2, 0.4);
        self.personal_color.blue = sim.rng_logic_real(0.2, 0.4);
    }

    fn on_object_created(&mut self, _sim: &mut dyn SimApi, _ctx: ModuleContext) {
        let ratio = self.data.squirrelliness_ratio;
        let at_least_zero = if 0.0 > ratio { 0.0 } else { ratio };
        self.squirrelliness_ratio = if MAX_SQUIRRELLINESS < at_least_zero {
            MAX_SQUIRRELLINESS
        } else {
            at_least_zero
        };
    }

    fn crc(&self, xfer: &mut dyn Xfer) {
        self.schedule.crc(xfer);
    }

    fn xfer(&mut self, xfer: &mut dyn Xfer, sim: &dyn SimView) -> Result<(), XferError> {
        let _ = xfer_module_version(xfer, 1)?;
        self.schedule.xfer_update_header(xfer, sim)?;
        xfer.xfer_object_id(&mut self.slaver)?;
        xfer.xfer_int(&mut self.frames_to_wait)?;
        let mut state = self.mob_state.to_le_bytes();
        xfer.xfer_user(&mut state)?;
        self.mob_state = Int::from_le_bytes(state);
        xfer.xfer_rgb_color(&mut self.personal_color)?;
        xfer.xfer_object_id(&mut self.primary_victim_id)?;
        xfer.xfer_real(&mut self.squirrelliness_ratio)?;
        xfer.xfer_bool(&mut self.is_self_tasking)?;
        xfer.xfer_unsigned_int(&mut self.catch_up_crisis_timer)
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

    fn as_slaved_update(&self) -> Option<&dyn SlavedUpdateFacet> {
        Some(self)
    }

    fn as_slaved_update_mut(&mut self) -> Option<&mut dyn SlavedUpdateFacet> {
        Some(self)
    }
}

pub fn create_mob_member_slaved_update(
    data: &dyn ModuleData,
    _ctx: ModuleContext,
) -> Box<dyn BehaviorModule> {
    let data = data
        .as_any()
        .downcast_ref::<MobMemberSlavedUpdateModuleData>()
        .expect("MobMemberSlavedUpdateModuleData")
        .clone();
    Box::new(MobMemberSlavedUpdate::new(data))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arena::{ModuleDataId, ModuleSlot};
    use crate::modules::module_data::DataOnly;
    use crate::sim::MockSimApi;
    use zh_common::xfer::{XferLoad, XferSave};

    fn data() -> MobMemberSlavedUpdateModuleData {
        MobMemberSlavedUpdateModuleData::new(NameKeyType(0), NameKeyType(0))
    }

    fn context() -> ModuleContext {
        ModuleContext {
            mod_slot: ModuleSlot(0),
            owner_slot: ObjectSlot(0),
            owner_id: ObjectId(1),
            tag_key: NameKeyType(0),
            template_data_id: ModuleDataId(0),
        }
    }

    #[test]
    fn the_data_defaults_are_those_of_the_reference() {
        let d = data();
        assert_eq!(d.must_catch_up_radius, 50);
        assert_eq!(d.no_need_to_catch_up_radius, 25);
        assert_eq!(d.catch_up_crisis_bail_time, 999_999);
        assert_eq!(d.squirrelliness_ratio, 0.0);
    }

    #[test]
    fn xfer_round_trips_every_field() {
        let sim = MockSimApi::new();
        let mut m = MobMemberSlavedUpdate::new(data());
        m.slaver = ObjectId(12);
        m.frames_to_wait = 9;
        m.mob_state = MOB_STATE_CATCHING_UP;
        m.personal_color = RGBColor {
            red: 0.25,
            green: 0.5,
            blue: 0.75,
        };
        m.primary_victim_id = ObjectId(77);
        m.squirrelliness_ratio = 0.5;
        m.is_self_tasking = TRUE;
        m.catch_up_crisis_timer = 4;

        let mut save = XferSave::new();
        m.xfer(&mut save, &sim).unwrap();
        let mut load = XferLoad::new(save.as_bytes());
        let mut back = MobMemberSlavedUpdate::new(data());
        back.xfer(&mut load, &sim).unwrap();
        assert_eq!(back.slaver, ObjectId(12));
        assert_eq!(back.frames_to_wait, 9);
        assert_eq!(back.mob_state, MOB_STATE_CATCHING_UP);
        assert_eq!(back.personal_color, m.personal_color);
        assert_eq!(back.primary_victim_id, ObjectId(77));
        assert_eq!(back.squirrelliness_ratio, 0.5);
        assert_eq!(back.is_self_tasking, TRUE);
        assert_eq!(back.catch_up_crisis_timer, 4);
        assert_eq!(back.get_slaver_id(), ObjectId(12));
        assert_eq!(SlavedUpdateFacet::is_self_tasking(&back), TRUE);
    }

    #[test]
    fn the_squirrelliness_is_clamped_when_the_object_is_created() {
        let mut sim = MockSimApi::new();
        for (set, kept) in [(-3.0, 0.0), (0.4, 0.4), (7.0, 1.0)] {
            let mut d = data();
            d.squirrelliness_ratio = set;
            let mut m = MobMemberSlavedUpdate::new(d);
            m.on_object_created(&mut sim, context());
            assert_eq!(m.squirrelliness_ratio, kept);
        }
    }

    #[test]
    fn the_constructor_draws_the_wait_and_three_colours_from_the_logic_stream() {
        let mut sim = MockSimApi::new();
        let mut m = MobMemberSlavedUpdate::new(data());
        m.on_construct(&mut sim, context());
        assert!((0..=20).contains(&m.frames_to_wait));
        for c in [
            m.personal_color.red,
            m.personal_color.green,
            m.personal_color.blue,
        ] {
            assert!((0.2..=0.4).contains(&c));
        }
    }
}
