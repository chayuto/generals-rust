//! `PKT-362`: `RailroadBehavior`, the trains.
//!
//! Packet: `packets/phase5/PKT-362_RailroadGuideAIUpdate.md`; golden test:
//! `crates/zh_logic/tests/modules_pkt/golden_pkt362_railroad.rs`.
//!
//! `RailroadBehavior` extends `PhysicsBehavior`, so the module wraps one and takes
//! its construction, save layout and physics state from it. It replaces `update`
//! and `onCollide`, so the physics never moves a train. The members live on the
//! object (`ObjectRecord::railroad`), where the cars of a train reach each other.
//! Sounds and the drawable's hidden and over-water state are the client's.

use crate::arena::{ModuleContext, ObjectSlot};
use crate::modules::behavior::behavior_module::xfer_module_version;
use crate::modules::module::{BehaviorModule, CollideFacet, ModuleData, PhysicsFacet, UpdateFacet};
use crate::modules::module_data::module_data;
use crate::modules::module_data::parse::{
    ascii, audio, boolean, duration, real, string_vec_append,
};
use crate::modules::update::physics_update::{PhysicsBehavior, PhysicsBehaviorModuleData};
use crate::modules::update::railroad_train;
use crate::rules::disabled_types::DisabledMaskType;
use crate::scheduler::SleepyUpdatePhase;
use crate::sim::{SimApi, SimView};
use std::any::Any;
use std::sync::Arc;
use zh_common::math::Coord3D;
use zh_common::types::{
    Bool, Int, NameKeyType, ObjectId, Real, UnsignedInt, UpdateSleepTime, FALSE, TRUE,
};
use zh_common::xfer::{Xfer, XferError, XferMode};

module_data! {
    /// `RailroadBehaviorModuleData`.
    RailroadBehaviorModuleData = "RailroadBehavior";
    part physics: PhysicsBehaviorModuleData = PhysicsBehaviorModuleData::new;
    "PathPrefixName" => path_prefix_name: String = String::new(), ascii;
    "CrashFXTemplateName" => crash_fx_template_name: String = String::new(), ascii;
    "IsLocomotive" => is_locomotive: Bool = FALSE, boolean;
    "CarriageTemplateName" => carriage_template_names: Vec<String> = Vec::new(),
        string_vec_append;
    "BigMetalBounceSound" => big_metal_impact_sound: String = String::new(), audio;
    "SmallMetalBounceSound" => small_metal_impact_sound: String = String::new(), audio;
    "MeatyBounceSound" => meaty_impact_sound: String = String::new(), audio;
    "RunningGarrisonSpeedMax" => running_garrison_speed_max: Real = 1.0, real;
    "KillSpeedMin" => kill_speed_min: Real = 1.0, real;
    "SpeedMax" => speed_max: Real = 4.0, real;
    "Acceleration" => acceleration: Real = 1.01, real;
    "Braking" => braking: Real = 0.99, real;
    "WaitAtStationTime" => wait_at_station_time: UnsignedInt = 150, duration;
    "RunningSound" => running_sound: String = String::new(), audio;
    "ClicketyClackSound" => clickety_clack_sound: String = String::new(), audio;
    "WhistleSound" => whistle_sound: String = String::new(), audio;
    "Friction" => friction: Real = 0.97, real;
}

/// The handle, and waypoint, that stands for none.
const NO_HANDLE: Int = 0x00fa_cade;
/// `INVALID_WAYPOINT_ID`.
pub(crate) const INVALID_WAYPOINT_ID: UnsignedInt = 0x7fff_ffff;

/// `ConductorState`.
pub const APPLY_BRAKES: Int = 0;
pub const WAIT_AT_STATION: Int = 1;
pub const ACCELERATE: Int = 2;
pub const COAST: Int = 3;
/// `StationTask`.
pub const DO_NOTHING: Int = 0;

/// `RailroadBehavior::PullInfo`: what a car tells the one it pulls.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PullInfo {
    /// 1 forwards, -1 backwards.
    pub direction: Real,
    pub speed: Real,
    pub track_distance: Real,
    pub tow_hitch_position: Coord3D,
    pub most_recent_special_point_handle: Int,
    pub previous_waypoint: UnsignedInt,
    pub current_waypoint: UnsignedInt,
}

impl Default for PullInfo {
    fn default() -> Self {
        Self {
            direction: 1.0,
            speed: 0.0,
            track_distance: 0.0,
            tow_hitch_position: Coord3D::default(),
            most_recent_special_point_handle: NO_HANDLE,
            previous_waypoint: NO_HANDLE as UnsignedInt,
            current_waypoint: NO_HANDLE as UnsignedInt,
        }
    }
}

impl PullInfo {
    fn xfer(&mut self, xfer: &mut dyn Xfer) -> Result<(), XferError> {
        xfer_module_version(xfer, 1)?;
        xfer.xfer_real(&mut self.direction)?;
        xfer.xfer_real(&mut self.speed)?;
        xfer.xfer_real(&mut self.track_distance)?;
        xfer.xfer_coord3d(&mut self.tow_hitch_position)?;
        xfer.xfer_int(&mut self.most_recent_special_point_handle)?;
        xfer.xfer_unsigned_int(&mut self.previous_waypoint)?;
        xfer.xfer_unsigned_int(&mut self.current_waypoint)
    }
}

/// `TrackPoint`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackPoint {
    pub position: Coord3D,
    pub distance_from_prev: Real,
    pub distance_from_first: Real,
    pub handle: Int,
    pub is_first_point: Bool,
    pub is_last_point: Bool,
    pub is_tunnel_or_bridge: Bool,
    pub is_station: Bool,
    pub is_disembark: Bool,
    pub is_ping_pong: Bool,
}

/// `TrainTrack`: the cars of a train share one, which nothing changes once built.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TrainTrack {
    pub points: Vec<TrackPoint>,
    pub is_looping: Bool,
    pub length: Real,
}

/// The members of a `RailroadBehavior` beyond its physics.
#[derive(Debug, Clone)]
pub struct RailroadState {
    pub next_station_task: Int,
    /// The car this one pulls.
    pub trailer_id: ObjectId,
    pub conductor: PullInfo,
    pub pull: PullInfo,
    /// Not saved.
    pub track: Option<Arc<TrainTrack>>,
    pub current_point_handle: Int,
    pub wait_at_station_timer: Int,
    pub carriages_created: Bool,
    pub has_ever_been_hitched: Bool,
    /// Not saved.
    pub track_data_loaded: Bool,
    pub waiting_in_wings: Bool,
    pub end_of_line: Bool,
    pub is_locomotive: Bool,
    pub is_lead_carriage: Bool,
    pub wants_to_be_lead_carriage: Int,
    pub disembark: Bool,
    pub in_tunnel: Bool,
    pub held: Bool,
    pub conductor_state: Int,
    pub anchor_waypoint_id: UnsignedInt,
    /// Not saved, and not the reference's: a load of the port's own file sets it so
    /// that the locomotive's first update, which couples the loaded cars again
    /// (`m_trackDataLoaded` is not saved), keeps each car's producer as it was.
    pub keeps_producers: Bool,
}

impl RailroadState {
    pub fn new(is_locomotive: Bool) -> Self {
        Self {
            next_station_task: DO_NOTHING,
            trailer_id: ObjectId::INVALID,
            conductor: PullInfo::default(),
            pull: PullInfo::default(),
            track: None,
            current_point_handle: NO_HANDLE,
            wait_at_station_timer: 0,
            carriages_created: FALSE,
            has_ever_been_hitched: FALSE,
            track_data_loaded: FALSE,
            waiting_in_wings: TRUE,
            end_of_line: FALSE,
            is_locomotive,
            is_lead_carriage: is_locomotive,
            wants_to_be_lead_carriage: 0,
            disembark: FALSE,
            in_tunnel: FALSE,
            held: FALSE,
            keeps_producers: FALSE,
            conductor_state: if is_locomotive != FALSE {
                ACCELERATE
            } else {
                COAST
            },
            anchor_waypoint_id: INVALID_WAYPOINT_ID,
        }
    }

    /// The members `RailroadBehavior::xfer` writes after the physics.
    fn xfer_members(&mut self, xfer: &mut dyn Xfer, version: u8) -> Result<(), XferError> {
        xfer_int_user(xfer, &mut self.next_station_task)?;
        xfer.xfer_object_id(&mut self.trailer_id)?;
        xfer.xfer_int(&mut self.current_point_handle)?;
        xfer.xfer_int(&mut self.wait_at_station_timer)?;
        xfer.xfer_bool(&mut self.carriages_created)?;
        xfer.xfer_bool(&mut self.has_ever_been_hitched)?;
        xfer.xfer_bool(&mut self.waiting_in_wings)?;
        xfer.xfer_bool(&mut self.end_of_line)?;
        xfer.xfer_bool(&mut self.is_locomotive)?;
        xfer.xfer_bool(&mut self.is_lead_carriage)?;
        xfer.xfer_int(&mut self.wants_to_be_lead_carriage)?;
        xfer.xfer_bool(&mut self.disembark)?;
        xfer.xfer_bool(&mut self.in_tunnel)?;
        xfer_int_user(xfer, &mut self.conductor_state)?;
        let mut anchor = self.anchor_waypoint_id as Int;
        xfer_int_user(xfer, &mut anchor)?;
        self.anchor_waypoint_id = anchor as UnsignedInt;
        self.pull.xfer(xfer)?;
        self.conductor.xfer(xfer)?;
        if version >= 3 {
            xfer.xfer_bool(&mut self.held)?;
        }
        Ok(())
    }
}

/// `xferUser` of a four byte enum.
fn xfer_int_user(xfer: &mut dyn Xfer, value: &mut Int) -> Result<(), XferError> {
    let mut bytes = value.to_le_bytes();
    xfer.xfer_user(&mut bytes)?;
    *value = Int::from_le_bytes(bytes);
    Ok(())
}

/// The railroad members of an object, `None` if it has no `RailroadBehavior`.
pub fn railroad<'a>(sim: &'a dyn SimView, owner: ObjectSlot) -> Option<&'a RailroadState> {
    sim.object(owner)?.railroad.as_deref()
}

/// Runtime instance of `RailroadBehavior`.
pub struct RailroadBehavior {
    pub data: RailroadBehaviorModuleData,
    physics: PhysicsBehavior,
    owner: ObjectSlot,
    /// Members read by `xfer` in load mode, handed to the object in `load_post_process`.
    loaded: Option<Box<RailroadState>>,
}

impl RailroadBehavior {
    pub fn new(data: RailroadBehaviorModuleData, owner: ObjectSlot) -> Self {
        let physics = PhysicsBehavior::new(data.physics.clone(), owner);
        Self {
            data,
            physics,
            owner,
            loaded: None,
        }
    }
}

impl UpdateFacet for RailroadBehavior {
    fn update(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
        railroad_train::update(sim, ctx.owner_slot, &self.data);
        UpdateSleepTime::NONE
    }

    fn disabled_types_to_process(&self) -> DisabledMaskType {
        self.physics.disabled_types_to_process()
    }

    fn get_update_phase(&self) -> SleepyUpdatePhase {
        self.physics.get_update_phase()
    }
}

impl CollideFacet for RailroadBehavior {
    fn on_collide(
        &mut self,
        sim: &mut dyn SimApi,
        ctx: ModuleContext,
        other: Option<ObjectSlot>,
        loc: Option<&Coord3D>,
        normal: Option<&Coord3D>,
    ) {
        if let (Some(other), Some(_), Some(_)) = (other, loc, normal) {
            railroad_train::on_collide(sim, ctx.owner_slot, &self.data, other);
        }
    }
}

impl PhysicsFacet for RailroadBehavior {}

impl BehaviorModule for RailroadBehavior {
    fn module_name_key(&self) -> NameKeyType {
        self.data.module_name_key
    }

    fn on_construct(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.owner = ctx.owner_slot;
        self.physics.on_construct(sim, ctx);
        let state = RailroadState::new(self.data.is_locomotive);
        if let Some(obj) = sim.object_mut(ctx.owner_slot) {
            obj.railroad = Some(Box::new(state));
        }
    }

    fn on_object_created(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.physics.on_object_created(sim, ctx);
    }

    /// `RailroadBehavior::crc` is `UpdateModule::crc`, as the physics one is.
    fn crc(&self, xfer: &mut dyn Xfer) {
        self.physics.crc(xfer);
    }

    fn xfer(&mut self, xfer: &mut dyn Xfer, sim: &dyn SimView) -> Result<(), XferError> {
        let version = xfer_module_version(xfer, 3)?;
        if version < 2 {
            return Ok(());
        }
        self.physics.xfer(xfer, sim)?;
        let mut state = match (&self.loaded, railroad(sim, self.owner)) {
            (Some(loaded), _) => (**loaded).clone(),
            (None, Some(live)) => live.clone(),
            (None, None) => RailroadState::new(self.data.is_locomotive),
        };
        state.xfer_members(xfer, version)?;
        if xfer.mode() == XferMode::Load {
            self.loaded = Some(Box::new(state));
        }
        Ok(())
    }

    fn load_post_process(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.physics.load_post_process(sim, ctx);
        let loaded = self.loaded.take();
        if let Some(live) = sim
            .object_mut(ctx.owner_slot)
            .and_then(|obj| obj.railroad.as_deref_mut())
        {
            if let Some(mut loaded) = loaded {
                // The track is not saved: a new object has none.
                loaded.track = live.track.take();
                *live = *loaded;
            }
            live.track_data_loaded = FALSE;
        }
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

    fn as_collide(&self) -> Option<&dyn CollideFacet> {
        Some(self)
    }

    fn as_collide_mut(&mut self) -> Option<&mut dyn CollideFacet> {
        Some(self)
    }

    fn as_physics(&self) -> Option<&dyn PhysicsFacet> {
        Some(self)
    }

    fn as_physics_mut(&mut self) -> Option<&mut dyn PhysicsFacet> {
        Some(self)
    }
}

pub fn create_railroad_behavior(
    data: &dyn ModuleData,
    ctx: ModuleContext,
) -> Box<dyn BehaviorModule> {
    let typed = data
        .as_any()
        .downcast_ref::<RailroadBehaviorModuleData>()
        .expect("RailroadBehavior data type mismatch")
        .clone();
    Box::new(RailroadBehavior::new(typed, ctx.owner_slot))
}
