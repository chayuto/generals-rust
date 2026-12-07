//! `PKT-340`: `MissileAIUpdate`: a missile from launch to detonation.
//!
//! Packet doc: `packets/phase5/PKT-340_MissileAIUpdate.md`. Golden test:
//! `tests/ai/golden_s17_missile_ai.rs`.
//!
//! The module is an `AIUpdateInterface` with [`DerivedAi::Missile`] that is also
//! its object's `ProjectileUpdateInterface`. It stays in the arena while it runs,
//! so what acts on it arrives through [`projectile_call`].
//!
//! Not here: the exhaust particle system, whose id is client state and stays 0,
//! and hiding the drawable on detonation.

use std::any::Any;
use std::sync::Arc;

use crate::arena::{ModuleContext, ObjectSlot};
use crate::combat::damage::DamageInfo;
use crate::combat::locomotor::Locomotor;
use crate::gamelogic::global_data::BodyDamageType;
use crate::modules::behavior::dumb_projectile_behavior::build_transform_matrix;
use crate::modules::contain::open_contain::kill_object;
use crate::modules::module::{BehaviorModule, CommandSourceType, ModuleData};
use crate::modules::module_data::module_data;
use crate::modules::module_data::parse::{
    boolean, duration, duration_int, fx_list, kind_of, real, uint_int, velocity,
};
use crate::modules::update::ai_update::{
    self, AiCommandParms, AiCommandType, AiUpdate, AiUpdateModuleData, DerivedAi, ProjectileCall,
};
use crate::modules::update::physics_update;
use crate::object::weapon_set::WeaponSlotType;
use crate::object::{weapon_effects, weapon_fire};
use crate::pathfinder::pathfind_constants::{PathfindLayerEnum, PATHFIND_CELL_SIZE_F};
use crate::rules::combat_types::{DamageType, DeathType};
use crate::rules::kind_of::KindOfMaskType;
use crate::rules::model_state::ModelConditionFlagType;
use crate::rules::object_status_types::ObjectStatusType;
use crate::sim::SimApi;
use crate::spatial::partition_query::DistanceCalculationType;
use zh_common::math::{gm_sqrtf, Coord3D};
use zh_common::types::{Bool, Int, ObjectId, Real, UnsignedInt, UpdateSleepTime, FALSE, TRUE};
use zh_common::xfer::{Xfer, XferError};

module_data! {
    /// `MissileAIUpdateModuleData`.
    MissileAIUpdateModuleData = "MissileAIUpdate";
    part ai: AiUpdateModuleData = AiUpdateModuleData::new;
    "TryToFollowTarget" => try_to_follow_target: Bool = TRUE, boolean;
    "FuelLifetime" => fuel_lifetime: UnsignedInt = 0, duration;
    "IgnitionDelay" => ignition_delay: UnsignedInt = 0, duration;
    "InitialVelocity" => initial_vel: Real = 0.0, velocity;
    "DistanceToTravelBeforeTurning" => initial_dist: Real = 0.0, real;
    "DistanceToTargetBeforeDiving" => dive_distance: Real = 0.0, real;
    "DistanceToTargetForLock" => lock_distance: Real = 75.0, real;
    "IgnitionFX" => ignition_fx: Option<String> = None, fx_list;
    "UseWeaponSpeed" => use_weapon_speed: Bool = FALSE, boolean;
    "DetonateOnNoFuel" => detonate_on_no_fuel: Bool = FALSE, boolean;
    "DistanceScatterWhenJammed" => distance_scatter_when_jammed: Real = 75.0, real;
    "GarrisonHitKillRequiredKindOf" =>
        garrison_hit_kill_kind_of: KindOfMaskType = KindOfMaskType::new(), kind_of;
    "GarrisonHitKillForbiddenKindOf" =>
        garrison_hit_kill_kind_of_not: KindOfMaskType = KindOfMaskType::new(), kind_of;
    "GarrisonHitKillCount" => garrison_hit_kill_count: Int = 0, uint_int;
    "GarrisonHitKillFX" => garrison_hit_kill_fx: Option<String> = None, fx_list;
    "DetonateCallsKill" => detonate_calls_kill: Bool = FALSE, boolean;
    "KillSelfDelay" => kill_self_delay: Int = 3, duration_int;
}

const BIGNUM: Real = 99999.0;
const APPROACH_HEIGHT: Real = 10.0;
/// `INVALID_PARTICLE_SYSTEM_ID`.
const NO_PARTICLE_SYSTEM: UnsignedInt = 0;

/// `MissileStateType`. Stored in save files.
pub mod missile_state {
    use zh_common::types::UnsignedInt;
    pub const PRELAUNCH: UnsignedInt = 0;
    pub const LAUNCH: UnsignedInt = 1;
    pub const IGNITION: UnsignedInt = 2;
    pub const ATTACK_NOTURN: UnsignedInt = 3;
    pub const ATTACK: UnsignedInt = 4;
    pub const DEAD: UnsignedInt = 5;
    pub const KILL: UnsignedInt = 6;
    pub const KILL_SELF: UnsignedInt = 7;
}
use missile_state as st;

/// The members `MissileAIUpdate` adds.
#[derive(Debug, Clone)]
pub struct MissileAi {
    pub data: Arc<MissileAIUpdateModuleData>,
    pub state: UnsignedInt,
    pub state_timestamp: UnsignedInt,
    pub next_target_track_time: UnsignedInt,
    pub launcher_id: ObjectId,
    pub victim_id: ObjectId,
    pub fuel_expiration_date: UnsignedInt,
    pub no_turn_dist_left: Real,
    pub max_accel: Real,
    pub original_target_pos: Coord3D,
    pub prev_pos: Coord3D,
    pub extra_bonus_flags: UnsignedInt,
    /// `m_detonationWeaponTmpl`, by name.
    pub detonation_weapon: Option<String>,
    /// The name of `m_exhaustSysTmpl`; empty for none.
    pub exhaust_name: String,
    pub exhaust_id: UnsignedInt,
    pub frames_till_decoyed: UnsignedInt,
    pub is_tracking_target: Bool,
    pub is_armed: Bool,
    pub no_damage: Bool,
    pub is_jammed: Bool,
}

impl MissileAi {
    pub fn new(data: Arc<MissileAIUpdateModuleData>) -> Self {
        let no_turn = data.initial_dist;
        Self {
            data,
            state: st::PRELAUNCH,
            state_timestamp: 0,
            next_target_track_time: 0x7fff_ffff,
            launcher_id: ObjectId::INVALID,
            victim_id: ObjectId::INVALID,
            fuel_expiration_date: 0,
            no_turn_dist_left: no_turn,
            max_accel: BIGNUM,
            original_target_pos: Coord3D::default(),
            prev_pos: Coord3D::default(),
            extra_bonus_flags: 0,
            detonation_weapon: None,
            exhaust_name: String::new(),
            exhaust_id: NO_PARTICLE_SYSTEM,
            frames_till_decoyed: 0,
            is_tracking_target: FALSE,
            is_armed: FALSE,
            no_damage: FALSE,
            is_jammed: FALSE,
        }
    }

    /// The part of the constructor that asks the world.
    pub(crate) fn on_construct(&mut self, frame: UnsignedInt, pos: Coord3D) {
        self.state_timestamp = frame;
        self.prev_pos = pos;
    }

    /// The derived part of `xfer`, after the base's.
    pub(crate) fn xfer(&mut self, xfer: &mut dyn Xfer) -> Result<(), XferError> {
        xfer.xfer_coord3d(&mut self.original_target_pos)?;
        let mut state = self.state.to_le_bytes();
        xfer.xfer_user(&mut state)?;
        self.state = UnsignedInt::from_le_bytes(state);
        xfer.xfer_unsigned_int(&mut self.state_timestamp)?;
        xfer.xfer_unsigned_int(&mut self.next_target_track_time)?;
        xfer.xfer_object_id(&mut self.launcher_id)?;
        xfer.xfer_object_id(&mut self.victim_id)?;
        xfer.xfer_bool(&mut self.is_armed)?;
        xfer.xfer_unsigned_int(&mut self.fuel_expiration_date)?;
        xfer.xfer_real(&mut self.no_turn_dist_left)?;
        xfer.xfer_real(&mut self.max_accel)?;
        let mut weapon = self.detonation_weapon.clone().unwrap_or_default();
        xfer.xfer_ascii_string(&mut weapon)?;
        if xfer.mode() == zh_common::xfer::XferMode::Load {
            self.detonation_weapon = Some(weapon).filter(|name| !name.is_empty());
        }
        xfer.xfer_ascii_string(&mut self.exhaust_name)?;
        xfer.xfer_bool(&mut self.is_tracking_target)?;
        xfer.xfer_coord3d(&mut self.prev_pos)?;
        xfer.xfer_unsigned_int(&mut self.extra_bonus_flags)?;
        let mut id = self.exhaust_id.to_le_bytes();
        xfer.xfer_user(&mut id)?;
        self.exhaust_id = UnsignedInt::from_le_bytes(id);
        xfer.xfer_unsigned_int(&mut self.frames_till_decoyed)?;
        xfer.xfer_bool(&mut self.no_damage)?;
        xfer.xfer_bool(&mut self.is_jammed)
    }

    fn switch_to(&mut self, state: UnsignedInt, now: UnsignedInt) {
        if self.state != state {
            self.state = state;
            self.state_timestamp = now;
        }
    }
}

/// The module's own members, borrowed for one statement.
pub fn missile(sim: &mut dyn SimApi, ctx: ModuleContext) -> &mut MissileAi {
    match &mut ai_update::ai(sim, ctx).derived {
        DerivedAi::Missile(m) => m,
        _ => panic!("a module that is not a missile"),
    }
}

fn data(sim: &mut dyn SimApi, ctx: ModuleContext) -> Arc<MissileAIUpdateModuleData> {
    missile(sim, ctx).data.clone()
}

fn switch_to_state(sim: &mut dyn SimApi, ctx: ModuleContext, state: UnsignedInt) {
    let now = sim.frame();
    missile(sim, ctx).switch_to(state, now);
}

fn position_of(sim: &mut dyn SimApi, slot: ObjectSlot) -> Coord3D {
    sim.object(slot)
        .map(|o| *o.thing.get_position())
        .unwrap_or_default()
}

fn goal_object(sim: &mut dyn SimApi, ctx: ModuleContext) -> Option<ObjectSlot> {
    let id = ai_update::ai(sim, ctx).machine.goal_object_id;
    sim.find_object(id)
}

fn goal_position(sim: &mut dyn SimApi, ctx: ModuleContext) -> Coord3D {
    ai_update::ai(sim, ctx).machine.goal_position
}

fn with_loco(sim: &mut dyn SimApi, ctx: ModuleContext, body: impl FnOnce(&mut Locomotor)) {
    if let Some(l) = ai_update::ai(sim, ctx).cur_locomotor_mut() {
        body(l);
    }
}

fn set_loco_limits(sim: &mut dyn SimApi, ctx: ModuleContext, accel: Real, turn: Real) {
    with_loco(sim, ctx, |l| {
        l.set_max_acceleration(accel);
        l.set_max_turn_rate(turn);
    });
}

fn move_to_object(sim: &mut dyn SimApi, ctx: ModuleContext, target: ObjectSlot) {
    let mut parms = AiCommandParms::new(AiCommandType::MoveToObject, CommandSourceType::FromAi);
    parms.obj = sim.object(target).map(|o| o.id);
    ai_update::execute_command(sim, ctx, &parms);
}

fn move_to_position(sim: &mut dyn SimApi, ctx: ModuleContext, pos: Coord3D) {
    let mut parms = AiCommandParms::new(AiCommandType::MoveToPosition, CommandSourceType::FromAi);
    parms.pos = pos;
    ai_update::execute_command(sim, ctx, &parms);
}

/// What the projectile interface is asked to do. The answer is only that of
/// `projectileHandleCollision`.
pub fn projectile_call(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    call: &ProjectileCall<'_>,
) -> Bool {
    match *call {
        ProjectileCall::Launch {
            victim,
            victim_pos,
            launcher,
            wslot,
            barrel,
            weapon,
            exhaust,
        } => launch(
            sim,
            ctx,
            victim,
            &victim_pos,
            launcher,
            wslot,
            barrel,
            weapon,
            exhaust,
        ),
        ProjectileCall::Fire {
            victim,
            victim_pos,
            weapon,
            exhaust,
        } => {
            let weapon = weapon
                .filter(|n| sim.rules().weapon_store.find_weapon_template(n).is_some())
                .map(str::to_owned);
            missile(sim, ctx).detonation_weapon = weapon;
            fire_at(sim, ctx, victim, &victim_pos, exhaust);
        }
        ProjectileCall::Collide(other) => return handle_collision(sim, ctx, other),
        ProjectileCall::Divert(frames) => {
            let now = sim.frame();
            missile(sim, ctx).frames_till_decoyed = now.wrapping_add(frames);
        }
        ProjectileCall::Jam => now_jammed(sim, ctx),
    }
    FALSE
}

/// `projectileLaunchAtObjectOrPosition`.
#[allow(clippy::too_many_arguments)]
fn launch(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    victim: Option<ObjectSlot>,
    victim_pos: &Coord3D,
    launcher: Option<ObjectSlot>,
    wslot: WeaponSlotType,
    barrel: Int,
    weapon: Option<&str>,
    exhaust: &str,
) {
    let (launcher_id, flags) = launcher
        .and_then(|l| sim.object(l))
        .map_or((ObjectId::INVALID, 0), |o| (o.id, o.weapon_bonus_condition));
    let weapon = weapon
        .filter(|n| sim.rules().weapon_store.find_weapon_template(n).is_some())
        .map(str::to_owned);
    let m = missile(sim, ctx);
    m.launcher_id = launcher_id;
    m.detonation_weapon = weapon;
    m.extra_bonus_flags = flags;

    weapon_fire::position_projectile_for_launch(sim, ctx.owner_slot, launcher, wslot, barrel);

    fire_at(sim, ctx, victim, victim_pos, exhaust);
}

/// `projectileFireAtObjectOrPosition`.
fn fire_at(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    victim: Option<ObjectSlot>,
    victim_pos: &Coord3D,
    exhaust: &str,
) {
    let us = ctx.owner_slot;
    let d = data(sim, ctx);
    missile(sim, ctx).exhaust_name = exhaust.to_owned();
    let mut initial_vel = d.initial_vel;
    if d.use_weapon_speed != FALSE {
        let speed = missile(sim, ctx)
            .detonation_weapon
            .clone()
            .and_then(|n| {
                sim.rules()
                    .weapon_store
                    .find_weapon_template(&n)
                    .map(|w| w.weapon_speed)
            })
            .unwrap_or(0.0);
        initial_vel = speed;
        if ai_update::ai(sim, ctx).cur_locomotor().is_some() {
            missile(sim, ctx).max_accel = speed;
            with_loco(sim, ctx, |l| {
                l.set_max_speed(speed);
                l.set_max_acceleration(speed);
            });
        }
    }

    let here = position_of(sim, us);
    let delta_z = victim_pos.z - here.z;
    let dx = victim_pos.x - here.x;
    let dy = victim_pos.y - here.y;
    let mut xy_dist = gm_sqrtf(dx * dx + dy * dy);
    if xy_dist < 1.0 {
        xy_dist = 1.0;
    }
    let mut z_factor = 0.0;
    if delta_z > 0.0 {
        z_factor = delta_z / xy_dist;
    }

    let mut dir = sim
        .object(us)
        .map(|o| o.thing.get_transform_matrix().get_x_vector())
        .unwrap_or_default();
    dir.normalize_ww_vector3();
    dir.z += 2.0 * z_factor;
    dir.normalize_ww_vector3();
    if sim.has_physics(us) != FALSE && initial_vel > 0.0 {
        let force_mag = sim.physics_mass(us) * initial_vel;
        let force = Coord3D::new(force_mag * dir.x, force_mag * dir.y, force_mag * dir.z);
        physics_update::apply_motive_force(sim, us, &force);
    }

    let obj_pos = position_of(sim, us);
    let mtx = build_transform_matrix(&obj_pos, &dir);
    sim.set_object_transform_matrix(us, &mtx);

    switch_to_state(sim, ctx, st::LAUNCH);
    missile(sim, ctx).is_tracking_target = FALSE;
    // Missiles collide with something and explode, so they move to the target
    // instead of attacking it.
    match victim.filter(|_| d.try_to_follow_target != FALSE) {
        Some(victim) => {
            let target = position_of(sim, victim);
            ai_update::ai(sim, ctx)
                .machine
                .set_goal_position(Some(&target));
            move_to_object(sim, ctx, victim);
            let target = position_of(sim, victim);
            let id = sim.object(victim).map_or(ObjectId::INVALID, |o| o.id);
            let m = missile(sim, ctx);
            m.original_target_pos = target;
            m.is_tracking_target = TRUE;
            m.victim_id = id;
        }
        None => {
            // Otherwise it is a coordinate shot.
            let mut initial = *victim_pos;
            missile(sim, ctx).original_target_pos = *victim_pos;
            if d.lock_distance > 0.0 {
                initial.z += APPROACH_HEIGHT;
            }
            move_to_position(sim, ctx, initial);
            missile(sim, ctx).victim_id = ObjectId::INVALID;
        }
    }

    let current = victim.and_then(|v| sim.object(v)).map(|o| o.id);
    ai_update::set_current_victim(sim, ctx, current);
    let pos = position_of(sim, us);
    missile(sim, ctx).prev_pos = pos;
}

/// The garrison-clearing hit. `true` when somebody inside was killed.
fn clear_garrison(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    launcher: Option<ObjectSlot>,
    other: ObjectSlot,
) -> bool {
    if sim.contain_count(other) == 0
        || sim.contain_is_garrisonable(other) == FALSE
        || sim.contain_is_immune_to_clear(other) != FALSE
    {
        return false;
    }
    let d = data(sim, ctx);
    let launcher_id = launcher
        .and_then(|l| sim.object(l))
        .map_or(ObjectId::INVALID, |o| o.id);
    let mut killed: UnsignedInt = 0;
    for id in sim.contain_items(other) {
        if killed >= d.garrison_hit_kill_count as UnsignedInt {
            break;
        }
        let Some(victim) = sim.find_object(id) else {
            continue;
        };
        if sim
            .object(victim)
            .is_none_or(|o| o.is_effectively_dead() != FALSE)
            || sim.object_is_kind_of_multi(
                victim,
                &d.garrison_hit_kill_kind_of,
                &d.garrison_hit_kill_kind_of_not,
            ) == FALSE
        {
            continue;
        }
        if launcher.is_some() {
            sim.notify_object_killed(victim, launcher_id, &DamageInfo::default());
        }
        kill_object(sim, victim, DamageType::Unresistable, DeathType::Normal);
        killed += 1;
    }
    if killed == 0 {
        return false;
    }
    if let Some(fx) = &d.garrison_hit_kill_fx {
        let pos = position_of(sim, other);
        sim.trigger_fx_list(fx, &pos);
    }
    sim.destroy_object(ctx.owner_slot);
    true
}

/// `projectileHandleCollision`.
fn handle_collision(sim: &mut dyn SimApi, ctx: ModuleContext, other: Option<ObjectSlot>) -> Bool {
    let us = ctx.owner_slot;
    // An unarmed warhead is inert.
    if missile(sim, ctx).is_armed == FALSE {
        return TRUE;
    }
    match other {
        None => {
            // The ground. Is this something unexpected?
            let goal = goal_position(sim, ctx);
            let pos = position_of(sim, us);
            let delta = Coord3D::new(pos.x - goal.x, pos.y - goal.y, pos.z - goal.z);
            if delta.z > PATHFIND_CELL_SIZE_F && delta.length() > 3.0 * PATHFIND_CELL_SIZE_F {
                return TRUE;
            }
        }
        Some(other) => {
            let m = missile(sim, ctx);
            let (launcher_id, victim_id) = (m.launcher_id, m.victim_id);
            let weapon = m.detonation_weapon.clone();
            let launcher = sim.find_object(launcher_id);
            if !weapon_fire::should_projectile_collide_with(
                sim,
                weapon.as_deref(),
                launcher,
                us,
                other,
                victim_id,
            ) {
                return TRUE;
            }
            if data(sim, ctx).garrison_hit_kill_count != 0
                && clear_garrison(sim, ctx, launcher, other)
            {
                return TRUE;
            }
        }
    }
    detonate(sim, ctx);
    // No collisions from here on: the object may live on in a slow death.
    sim.set_status(us, ObjectStatusType::NoCollisions);
    TRUE
}

fn unresistable_detonation_damage(sim: &mut dyn SimApi, owner: ObjectSlot) {
    let mut damage = DamageInfo::default();
    damage.input.damage_type = DamageType::Unresistable;
    damage.input.death_type = DeathType::Detonated;
    damage.input.source_id = ObjectId::INVALID;
    damage.input.amount = sim.object_max_health(owner);
    sim.attempt_damage(owner, &mut damage);
}

/// `detonate`.
fn detonate(sim: &mut dyn SimApi, ctx: ModuleContext) {
    let us = ctx.owner_slot;
    let m = missile(sim, ctx);
    let (weapon, flags, launcher_id, no_damage) = (
        m.detonation_weapon.clone(),
        m.extra_bonus_flags,
        m.launcher_id,
        m.no_damage,
    );
    match weapon {
        Some(weapon) => {
            let pos = position_of(sim, us);
            let inflict = Bool::from(no_damage == FALSE);
            weapon_effects::while_detonating(sim, us, launcher_id, |sim| {
                weapon_fire::handle_projectile_detonation_with(
                    sim, us, &weapon, &pos, flags, inflict,
                );
            });
            let calls_on_die = sim
                .rules()
                .weapon_store
                .find_weapon_template(&weapon)
                .is_some_and(|w| w.missile_calls_on_die != FALSE);
            if calls_on_die {
                unresistable_detonation_damage(sim, us);
            }
        }
        None => {
            if no_damage == FALSE {
                unresistable_detonation_damage(sim, us);
            }
        }
    }
    switch_to_state(sim, ctx, st::KILL_SELF);
    sim.set_status(us, ObjectStatusType::MissileKillingSelf);
}

fn do_kill_self_state(sim: &mut dyn SimApi, ctx: ModuleContext) {
    let d = data(sim, ctx);
    let now = sim.frame();
    // Hold here a few frames to let the contrail catch up.
    if missile(sim, ctx).state_timestamp > now.wrapping_sub(d.kill_self_delay as UnsignedInt) {
        return;
    }
    if missile(sim, ctx).detonation_weapon.is_some() {
        if d.detonate_calls_kill != FALSE {
            kill_object(
                sim,
                ctx.owner_slot,
                DamageType::Unresistable,
                DeathType::Normal,
            );
        } else {
            sim.destroy_object(ctx.owner_slot);
        }
    }
    switch_to_state(sim, ctx, st::DEAD);
}

fn do_launch_state(sim: &mut dyn SimApi, ctx: ModuleContext) {
    set_loco_limits(sim, ctx, 0.0, 0.0);
    let delay = data(sim, ctx).ignition_delay;
    if sim.frame().wrapping_sub(missile(sim, ctx).state_timestamp) >= delay {
        switch_to_state(sim, ctx, st::IGNITION);
    }
}

fn do_ignition_state(sim: &mut dyn SimApi, ctx: ModuleContext) {
    let d = data(sim, ctx);
    let accel = missile(sim, ctx).max_accel;
    set_loco_limits(sim, ctx, accel, 0.0);
    if let Some(fx) = &d.ignition_fx {
        let pos = position_of(sim, ctx.owner_slot);
        sim.trigger_fx_list(fx, &pos);
    }
    // Arm the warhead.
    let now = sim.frame();
    let m = missile(sim, ctx);
    m.is_armed = TRUE;
    m.fuel_expiration_date = if d.fuel_lifetime != 0 {
        now.wrapping_add(d.fuel_lifetime)
    } else {
        0x7fff_ffff
    };
    switch_to_state(sim, ctx, st::ATTACK_NOTURN);
}

fn distance_to_goal_sqr(sim: &mut dyn SimApi, ctx: ModuleContext, use_object: bool) -> Real {
    let us = ctx.owner_slot;
    let target = if use_object {
        goal_object(sim, ctx)
    } else {
        None
    };
    let pos = goal_position(sim, ctx);
    sim.partition_distance_squared(us, target, &pos, DistanceCalculationType::FromCenter2d)
}

fn do_attack_state(sim: &mut dyn SimApi, ctx: ModuleContext, turn_ok: bool) {
    let d = data(sim, ctx);
    if sim.frame() >= missile(sim, ctx).fuel_expiration_date {
        if d.detonate_on_no_fuel != FALSE {
            detonate(sim, ctx);
            return;
        }
        set_loco_limits(sim, ctx, 0.0, 0.0);
        missile(sim, ctx).exhaust_id = NO_PARTICLE_SYSTEM;
    } else {
        let accel = missile(sim, ctx).max_accel;
        set_loco_limits(sim, ctx, accel, if turn_ok { BIGNUM } else { 0.0 });
    }

    let tracking = missile(sim, ctx).is_tracking_target != FALSE;
    if d.lock_distance > 0.0 {
        let mut lock = d.lock_distance;
        let to_object = tracking && goal_object(sim, ctx).is_some();
        let dist_sqr = distance_to_goal_sqr(sim, ctx, to_object);
        if !tracking {
            // An immobile or ground target: half the lock distance.
            lock *= 0.5;
        }
        lock *= lock;
        if dist_sqr < lock {
            if !tracking {
                // A ground position: back to the original goal.
                let original = missile(sim, ctx).original_target_pos;
                move_to_position(sim, ctx, original);
            }
            switch_to_state(sim, ctx, st::KILL);
            return;
        }
    }

    let height = ai_update::ai(sim, ctx)
        .cur_locomotor()
        .map_or(0.0, |l| l.preferred_height);
    if height > 0.0 {
        // Close enough to ignore the preferred height? The reference's retail
        // build measures to the goal position even for a moving target.
        let to_object =
            !cfg!(feature = "retail-crc") && tracking && goal_object(sim, ctx).is_some();
        let dist_sqr = distance_to_goal_sqr(sim, ctx, to_object);
        let dive = d.dive_distance * d.dive_distance;
        if dist_sqr < dive {
            with_loco(sim, ctx, |l| l.set_use_precise_z_pos(TRUE));
        }
    }

    if missile(sim, ctx).no_turn_dist_left <= 0.0 {
        switch_to_state(sim, ctx, st::ATTACK);
    }

    // Fired at a flyer that is gone: run out of gas rather than circle.
    if missile(sim, ctx).is_tracking_target != FALSE && goal_object(sim, ctx).is_none() {
        airborne_target_gone(sim, ctx);
    }
}

fn do_kill_state(sim: &mut dyn SimApi, ctx: ModuleContext) {
    let us = ctx.owner_slot;
    if sim.frame() >= missile(sim, ctx).fuel_expiration_date {
        if data(sim, ctx).detonate_on_no_fuel != FALSE {
            detonate(sim, ctx);
            return;
        }
        airborne_target_gone(sim, ctx);
        return;
    }

    // A braking object moves straight to its destination, so the missile hits.
    sim.set_status(us, ObjectStatusType::Braking);
    let accel = missile(sim, ctx).max_accel;
    set_loco_limits(sim, ctx, accel, BIGNUM);
    if ai_update::ai(sim, ctx).is_idle() != FALSE {
        // The move is finished.
        match goal_object(sim, ctx) {
            Some(target) => {
                let penalty = sim.rules().global_data.movement_penalty_damage_state;
                let close = ai_update::ai(sim, ctx).cur_locomotor().map_or(1.0, |l| {
                    l.get_max_speed_for_condition(BodyDamageType::Pristine, penalty)
                });
                let at = goal_position(sim, ctx);
                let dist_sqr = sim.partition_distance_squared(
                    us,
                    Some(target),
                    &at,
                    DistanceCalculationType::FromBoundingSphere3d,
                );
                if dist_sqr < close * close {
                    let pos = position_of(sim, target);
                    sim.set_object_position(us, &pos);
                    detonate(sim, ctx);
                } else {
                    move_to_object(sim, ctx, target);
                }
            }
            None => detonate(sim, ctx),
        }
    }
    if missile(sim, ctx).is_tracking_target != FALSE && goal_object(sim, ctx).is_none() {
        airborne_target_gone(sim, ctx);
    }
}

fn airborne_target_gone(sim: &mut dyn SimApi, ctx: ModuleContext) {
    let now = sim.frame();
    missile(sim, ctx).fuel_expiration_date = now;
    switch_to_state(sim, ctx, st::KILL_SELF);
}

/// `projectileNowJammed`: lose the target and scatter to the ground.
fn now_jammed(sim: &mut dyn SimApi, ctx: ModuleContext) {
    let us = ctx.owner_slot;
    if missile(sim, ctx).is_jammed != FALSE {
        return;
    }
    // The reference never sets `m_isJammed`.
    let d = data(sim, ctx);
    sim.set_model_condition_state(us, ModelConditionFlagType::Jammed);

    let tracking = missile(sim, ctx).is_tracking_target != FALSE;
    let mut target = match goal_object(sim, ctx).filter(|_| tracking) {
        Some(goal) => position_of(sim, goal),
        None => goal_position(sim, ctx),
    };

    let scatter = d.distance_scatter_when_jammed;
    target.x += sim.rng_logic_int((-scatter) as Int, scatter as Int) as Real;
    target.y += sim.rng_logic_int((-scatter) as Int, scatter as Int) as Real;
    let layer = sim.get_highest_layer_for_destination(&target, FALSE);
    target.z = sim.get_layer_height(target.x, target.y, layer);

    ai_update::ai(sim, ctx).machine.set_goal_object(None);
    move_to_position(sim, ctx, target);

    let m = missile(sim, ctx);
    m.is_tracking_target = FALSE;
    m.original_target_pos = target;
    m.victim_id = ObjectId::INVALID;
}

/// A countermeasure the missile was told to chase instead of its victim.
fn divert_to_countermeasure(sim: &mut dyn SimApi, ctx: ModuleContext) {
    let m = missile(sim, ctx);
    m.frames_till_decoyed = 0;
    m.no_damage = TRUE;
    let victim_id = m.victim_id;
    let Some(victim) = sim.find_object(victim_id) else {
        return;
    };
    let target_id = sim.calculate_countermeasure_to_divert_to(victim);
    let Some(target) = sim.find_object(target_id) else {
        return;
    };
    let pos = position_of(sim, target);
    ai_update::ai(sim, ctx)
        .machine
        .set_goal_position(Some(&pos));
    move_to_object(sim, ctx, target);
    let pos = position_of(sim, target);
    let m = missile(sim, ctx);
    m.original_target_pos = pos;
    m.is_tracking_target = TRUE;
    m.victim_id = target_id;
}

/// `MissileAIUpdate::update`.
pub fn update(sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
    let us = ctx.owner_slot;
    let new_pos = position_of(sim, us);
    let m = missile(sim, ctx);
    if m.no_turn_dist_left > 0.0 && m.state >= st::IGNITION {
        let dx = new_pos.x - m.prev_pos.x;
        let dy = new_pos.y - m.prev_pos.y;
        let dz = new_pos.z - m.prev_pos.z;
        m.no_turn_dist_left -= gm_sqrtf(dx * dx + dy * dy + dz * dz);
        m.prev_pos = new_pos;
    }

    let frames_till_decoyed = m.frames_till_decoyed;
    if frames_till_decoyed != 0 && frames_till_decoyed <= sim.frame() {
        divert_to_countermeasure(sim, ctx);
    }

    if new_pos.z < 0.0 {
        // Under the world: go away.
        sim.destroy_object(us);
        return UpdateSleepTime::FOREVER;
    }
    match missile(sim, ctx).state {
        st::PRELAUNCH | st::DEAD => set_loco_limits(sim, ctx, 0.0, 0.0),
        st::LAUNCH => {
            do_launch_state(sim, ctx);
            if missile(sim, ctx).state == st::IGNITION {
                do_ignition_state(sim, ctx);
            }
        }
        st::IGNITION => do_ignition_state(sim, ctx),
        st::ATTACK_NOTURN => do_attack_state(sim, ctx, false),
        st::ATTACK => do_attack_state(sim, ctx, true),
        st::KILL => do_kill_state(sim, ctx),
        st::KILL_SELF => do_kill_self_state(sim, ctx),
        _ => {}
    }

    let _ = ai_update::update(sim, ctx);

    // A missile heading down onto a bridge detonates on its deck.
    let old_layer = sim.object_layer(us).unwrap_or(PathfindLayerEnum::Ground);
    let pos = position_of(sim, us);
    let new_layer = sim.get_highest_layer_for_destination(&pos, FALSE);
    sim.set_object_layer(us, new_layer);
    if missile(sim, ctx).is_armed != FALSE
        && old_layer != PathfindLayerEnum::Ground
        && new_layer == PathfindLayerEnum::Ground
    {
        let mut tmp = position_of(sim, us);
        tmp.z = 9999.0;
        if sim.get_highest_layer_for_destination(&tmp, FALSE) == old_layer {
            const FUDGE: Real = 2.0;
            tmp.z = sim.get_layer_height(tmp.x, tmp.y, old_layer) + FUDGE;
            sim.set_object_position(us, &tmp);
            detonate(sim, ctx);
            return UpdateSleepTime::NONE;
        }
    }
    UpdateSleepTime::NONE
}

pub fn create_missile_ai_update(
    data: &dyn ModuleData,
    _ctx: ModuleContext,
) -> Box<dyn BehaviorModule> {
    let data: &dyn Any = data.as_any();
    let typed = data
        .downcast_ref::<MissileAIUpdateModuleData>()
        .expect("MissileAIUpdate data type mismatch");
    let mut ai = AiUpdate::new(Arc::new(typed.ai.clone()));
    ai.derived = DerivedAi::Missile(Box::new(MissileAi::new(Arc::new(typed.clone()))));
    Box::new(ai)
}
