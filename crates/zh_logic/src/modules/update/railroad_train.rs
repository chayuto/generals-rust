//! `PKT-362`: what a `RailroadBehavior` does to the world. It reads the track from
//! the map's waypoints, makes and hitches the cars, and runs the train.
//!
//! Every function takes the car by slot: a car reaches the next one down the train
//! through the members on its object.

use crate::arena::ObjectSlot;
use crate::combat::damage::DamageInfo;
use crate::combat::turret_ai::normalize_angle_cpp;
use crate::modules::contain::open_contain::kill_object;
use crate::modules::update::physics_update::{
    physics, physics_mut, velocity_magnitude, ALLOW_BOUNCE, ALLOW_TO_FALL,
    APPLY_FRICTION2D_WHEN_AIRBORNE,
};
use crate::modules::update::railroad_guide_ai_update::{
    railroad, PullInfo, RailroadBehaviorModuleData, RailroadState, TrackPoint, TrainTrack,
    ACCELERATE, APPLY_BRAKES, COAST, INVALID_WAYPOINT_ID, WAIT_AT_STATION,
};
use crate::modules::CommandSourceType;
use crate::rules::combat_types::{DamageType, DeathType};
use crate::rules::kind_of::KindOfType;
use crate::rules::object_status_types::ObjectStatusType;
use crate::sim::{SimApi, SimView};
use crate::spatial::partition_query::DistanceCalculationType;
use crate::terrain::terrain_logic::{TerrainLogic, Waypoint};
use std::sync::Arc;
use zh_common::math::{gm_atan2f, gm_fabsf, Coord3D, Matrix3D};
use zh_common::types::{Bool, Int, ObjectId, Real, Relationship, FALSE, TRUE};

/// How far a waypoint may be and still anchor a track.
const ANCHOR_RANGE: Real = 99999.9;
/// `FRAMES_UNPULLED_LONG_ENOUGH_TO_UNHITCH`.
const FRAMES_UNPULLED_TO_UNHITCH: Int = 2;

fn railroad_mut(sim: &mut dyn SimApi, car: ObjectSlot) -> Option<&mut RailroadState> {
    sim.object_mut(car)?.railroad.as_deref_mut()
}

fn distance(a: &Coord3D, b: &Coord3D) -> Real {
    let mut d = *a;
    d.sub(b);
    d.length()
}

/// The waypoint the train at `pos` takes its track from: the closest, the first in
/// list order on a tie.
pub fn find_anchor<'a>(terrain: &'a TerrainLogic, pos: &Coord3D) -> Option<&'a Waypoint> {
    let mut closest = ANCHOR_RANGE;
    let mut anchor = None;
    for way in terrain.waypoints() {
        let d = distance(pos, &way.location);
        if closest > d {
            closest = d;
            anchor = Some(way);
        }
    }
    anchor
}

/// The track of `loadTrackData`: the first links from `anchor`, until one leads
/// nowhere or back to it.
pub fn build_track(terrain: &TerrainLogic, anchor: &Waypoint) -> TrainTrack {
    let mut track = TrainTrack::default();
    let flags = |name: &str, suffix: &str| Bool::from(name.ends_with(suffix));
    track.points.push(TrackPoint {
        position: anchor.location,
        distance_from_prev: 0.0,
        distance_from_first: 0.0,
        handle: anchor.id as i32,
        is_first_point: TRUE,
        is_last_point: FALSE,
        is_tunnel_or_bridge: flags(&anchor.name, "Tunnel"),
        is_station: flags(&anchor.name, "Station"),
        is_disembark: flags(&anchor.name, "Disembark"),
        is_ping_pong: FALSE,
    });
    let mut scanner = anchor;
    while let Some(next) = terrain.waypoint_links(scanner).next() {
        let length = distance(&scanner.location, &next.location);
        track.length += length;
        track.points.push(TrackPoint {
            position: next.location,
            distance_from_prev: length,
            distance_from_first: track.length,
            // The handle and two of the flags are the segment's start.
            handle: scanner.id as i32,
            is_first_point: FALSE,
            is_last_point: Bool::from(terrain.waypoint_links(next).next().is_none()),
            is_tunnel_or_bridge: flags(&next.name, "Tunnel"),
            is_station: flags(&next.name, "Station"),
            is_disembark: flags(&scanner.name, "Disembark"),
            is_ping_pong: flags(&scanner.name, "PingPong"),
        });
        scanner = next;
        if std::ptr::eq(scanner, anchor) {
            track.is_looping = TRUE;
            break;
        }
    }
    track
}

/// `loadTrackData`.
fn load_track_data(sim: &mut dyn SimApi, car: ObjectSlot) {
    let Some(state) = railroad(sim, car) else {
        return;
    };
    if state.track.is_some() {
        return;
    }
    let saved = state.anchor_waypoint_id;
    let Some(pos) = sim.object(car).map(|o| *o.thing.get_position()) else {
        return;
    };
    let Some(terrain) = sim.terrain().terrain_logic() else {
        return;
    };
    let anchor = if saved == INVALID_WAYPOINT_ID {
        find_anchor(terrain, &pos)
    } else {
        terrain.waypoint_by_id(saved)
    };
    let Some(anchor) = anchor else {
        return;
    };
    let id = anchor.id;
    let track = Arc::new(build_track(terrain, anchor));
    if let Some(state) = railroad_mut(sim, car) {
        state.anchor_waypoint_id = id;
        state.track = Some(track);
    }
}

/// `PartitionFilterIsValidCarriage`: a car of this player's side that nobody has
/// hitched.
fn is_valid_carriage(sim: &dyn SimView, car: ObjectSlot, other: ObjectSlot) -> bool {
    car != other
        && railroad(sim, other).is_some_and(|r| r.has_ever_been_hitched == FALSE)
        && sim.player_relationship(car, other) == Relationship::Allies
}

/// The car to couple: the one already coupled, else the closest free one at the
/// rear hitch.
fn find_close_carriage(sim: &dyn SimView, car: ObjectSlot) -> Option<ObjectSlot> {
    let trailer = railroad(sim, car)?.trailer_id;
    if trailer != ObjectId::INVALID {
        if let Some(slot) = sim.find_object(trailer) {
            return Some(slot);
        }
    }
    let object = sim.object(car)?;
    let reach = object.geometry.get_major_radius() * 2.0;
    let mut hitch = *object.thing.get_position();
    let mut offset = object.thing.get_unit_direction_vector_2d();
    offset.scale(-reach);
    hitch.add(&offset);
    sim.closest_object_to_position(
        &hitch,
        reach,
        DistanceCalculationType::FromCenter2d,
        &mut |other| is_valid_carriage(sim, car, other),
    )
}

fn make_carriage(sim: &mut dyn SimApi, name: &str, owner: ObjectSlot) -> Option<ObjectSlot> {
    let template = sim.rules().thing_factory.find_template_id(name)?;
    let team = sim.object(owner)?.team_id;
    let made = sim.factory_new_object(template, team);
    sim.object(made).map(|_| made)
}

/// Records `trailer` as the car `car` pulls, and `producer` as what made it.
fn couple(sim: &mut dyn SimApi, car: ObjectSlot, trailer: ObjectSlot, producer: ObjectSlot) {
    let producer = sim.object(producer).map_or(ObjectId::INVALID, |o| o.id);
    let Some(id) = sim.object_mut(trailer).map(|o| {
        o.producer_id = producer;
        o.id
    }) else {
        return;
    };
    if let Some(state) = railroad_mut(sim, car) {
        state.trailer_id = id;
    }
}

/// `createCarriages`.
fn create_carriages(sim: &mut dyn SimApi, car: ObjectSlot, data: &RailroadBehaviorModuleData) {
    let Some(state) = railroad(sim, car) else {
        return;
    };
    if state.is_locomotive == FALSE {
        return;
    }
    let track = state.track.clone();
    // The producers of the cars a loaded train already pulls, put back afterwards on a
    // load of the port's own file (`RailroadState::keeps_producers`).
    let mut kept = Vec::new();
    if state.keeps_producers != FALSE {
        let mut next = state.trailer_id;
        while let Some(trailer) = sim.find_object(next).filter(|_| kept.len() < 64) {
            let Some(object) = sim.object(trailer) else {
                break;
            };
            kept.push((trailer, object.producer_id));
            next = railroad(sim, trailer).map_or(ObjectId::INVALID, |s| s.trailer_id);
        }
    }
    let close = find_close_carriage(sim, car);
    let names = &data.carriage_template_names;
    if let (Some(track), Some(first_name)) = (track, names.first()) {
        if sim
            .rules()
            .thing_factory
            .find_template_id(first_name)
            .is_some()
        {
            let first = close.or_else(|| make_carriage(sim, first_name, car));
            if let Some(first) = first {
                couple(sim, car, first, car);
                if close.is_some() {
                    hitch_by_proximity(sim, first, car, &track);
                } else {
                    hitch_by_template(sim, first, car, names, 1, &track);
                }
            }
        }
    }
    for (trailer, producer) in kept {
        if let Some(object) = sim.object_mut(trailer) {
            object.producer_id = producer;
        }
    }
    if let Some(state) = railroad_mut(sim, car) {
        state.carriages_created = TRUE;
        state.keeps_producers = FALSE;
    }
}

/// The start of both `hitchNewCarriageby...`: takes the track from the locomotive.
/// `false` when this car may not be hitched.
fn take_track(
    sim: &mut dyn SimApi,
    car: ObjectSlot,
    locomotive: ObjectSlot,
    track: &Arc<TrainTrack>,
) -> bool {
    if sim.object(locomotive).is_none() {
        return false;
    }
    match railroad_mut(sim, car) {
        Some(state) if state.is_locomotive == FALSE => {
            state.track = Some(track.clone());
            state.has_ever_been_hitched = TRUE;
            true
        }
        _ => false,
    }
}

/// `hitchNewCarriagebyTemplate`: makes the cars the locomotive's list still names.
fn hitch_by_template(
    sim: &mut dyn SimApi,
    car: ObjectSlot,
    locomotive: ObjectSlot,
    names: &[String],
    next: usize,
    track: &Arc<TrainTrack>,
) {
    if !take_track(sim, car, locomotive, track) {
        return;
    }
    let Some(name) = names.get(next) else {
        return;
    };
    let Some(made) = make_carriage(sim, name, locomotive) else {
        return;
    };
    couple(sim, car, made, locomotive);
    if railroad(sim, made).is_some() {
        hitch_by_template(sim, made, locomotive, names, next + 1, track);
    }
}

/// `hitchNewCarriagebyProximity`: couples the cars the map placed behind this one.
fn hitch_by_proximity(
    sim: &mut dyn SimApi,
    car: ObjectSlot,
    locomotive: ObjectSlot,
    track: &Arc<TrainTrack>,
) {
    if !take_track(sim, car, locomotive, track) {
        return;
    }
    if let Some(close) = find_close_carriage(sim, car) {
        couple(sim, car, close, car);
        if railroad(sim, close).is_some() {
            hitch_by_proximity(sim, close, car, track);
        }
    }
}

/// `RailroadBehavior::update`.
pub fn update(sim: &mut dyn SimApi, car: ObjectSlot, data: &RailroadBehaviorModuleData) {
    let Some(state) = railroad(sim, car) else {
        return;
    };
    if state.track_data_loaded == FALSE && state.is_locomotive != FALSE {
        load_track_data(sim, car);
        if railroad(sim, car).is_some_and(|s| s.track.is_some()) {
            create_carriages(sim, car, data);
        }
        if let Some(state) = railroad_mut(sim, car) {
            state.track_data_loaded = TRUE;
        }
    }
    drive(sim, car, data);
}

/// The distance `FindPosByPathDistance` looks up for `dist`, and whether the car
/// is then still waiting off the track, or has run off its end.
pub fn track_distance(track: &TrainTrack, dist: Real, length: Real) -> (Real, bool, bool) {
    let mut actual = dist;
    if track.is_looping != FALSE {
        while actual < 0.0 {
            actual += length;
        }
        while actual > length {
            actual -= length;
        }
        return (actual, false, false);
    }
    let waiting = dist < 0.0;
    let ended = !waiting && dist >= length;
    let low = if length < dist { length } else { dist };
    (if low > 0.0 { low } else { 0.0 }, waiting, ended)
}

/// The place `actual` along the track, and the index of the point that starts the
/// segment holding it, if one does.
pub fn track_position(track: &TrainTrack, actual: Real) -> (Coord3D, Option<usize>) {
    let mut pos = Coord3D::default();
    for (index, point) in track.points.iter().enumerate() {
        if point.distance_from_first < actual {
            if let Some(next) = track.points.get(index + 1) {
                if next.distance_from_first > actual {
                    let mut delta = next.position;
                    delta.sub(&point.position);
                    delta.normalize();
                    delta.scale(actual - point.distance_from_first);
                    let mut found = point.position;
                    found.add(&delta);
                    return (found, Some(index));
                }
            }
            pos = point.position;
        }
    }
    (pos, None)
}

/// What entering the segment starting at `point` does to a car (`setState`).
pub fn enter_segment(state: &mut RailroadState, point: &TrackPoint) {
    let edge = state.current_point_handle != point.handle;
    state.in_tunnel = point.is_tunnel_or_bridge;
    if state.is_locomotive == FALSE || !edge {
        return;
    }
    state.current_point_handle = point.handle;
    if point.is_station != FALSE {
        state.conductor_state = APPLY_BRAKES;
        state.disembark = FALSE;
    } else if point.is_disembark != FALSE {
        state.conductor_state = APPLY_BRAKES;
        state.disembark = TRUE;
    } else if point.is_ping_pong != FALSE
        && state.conductor.most_recent_special_point_handle != point.handle
    {
        state.conductor.most_recent_special_point_handle = point.handle;
        state.conductor_state = APPLY_BRAKES;
        state.disembark = FALSE;
        state.conductor.direction = -state.conductor.direction;
    }
}

/// `FindPosByPathDistance`; `None` for a car with no track.
fn find_position(
    sim: &mut dyn SimApi,
    car: ObjectSlot,
    dist: Real,
    length: Real,
    set_state: bool,
) -> Option<Coord3D> {
    let state = railroad_mut(sim, car)?;
    let track = state.track.clone()?;
    let (actual, waiting, ended) = track_distance(&track, dist, length);
    state.waiting_in_wings = Bool::from(waiting);
    if ended {
        state.end_of_line = TRUE;
    }
    let (pos, segment) = track_position(&track, actual);
    if let (true, Some(index)) = (set_state, segment) {
        enter_segment(state, &track.points[index]);
    }
    Some(pos)
}

/// `updatePositionTrackDistance`: puts the car a car's length behind `puller`.
fn follow(sim: &mut dyn SimApi, car: ObjectSlot, puller: &PullInfo) {
    let Some(length) = railroad(sim, car).and_then(|s| s.track.as_ref().map(|t| t.length)) else {
        return;
    };
    let Some(hitch_radius) = sim.object(car).map(|o| o.geometry.get_major_radius()) else {
        return;
    };
    let distance = puller.track_distance - (hitch_radius * 2.0);
    if let Some(state) = railroad_mut(sim, car) {
        state.pull.track_distance = distance;
        state.pull.speed = puller.speed;
        state.pull.direction = puller.direction;
    }
    let Some(hitch) = find_position(sim, car, distance, length, false) else {
        return;
    };
    if let Some(state) = railroad_mut(sim, car) {
        state.pull.tow_hitch_position = hitch;
    }
    let Some(position) = find_position(sim, car, distance, length, true) else {
        return;
    };
    let in_tunnel = railroad(sim, car).is_some_and(|s| s.in_tunnel != FALSE);
    let Some((mut turn, dir)) = sim.object(car).map(|o| {
        (
            *o.thing.get_position(),
            o.thing.get_unit_direction_vector_2d(),
        )
    }) else {
        return;
    };
    let Some(transform) = sim.object_transform(car) else {
        return;
    };
    if !in_tunnel {
        turn.z = sim.terrain().get_ground_height(turn.x, turn.y, None);
    }
    turn.x += dir.x * -hitch_radius;
    turn.y += dir.y * -hitch_radius;
    let matrix = pulled_transform(&transform, &turn, &position, &puller.tow_hitch_position);
    let elevation = sim.terrain().get_ground_height(turn.x, turn.y, None);
    sim.set_object_transform_matrix(car, &matrix);
    if !in_tunnel {
        if let Some(mut at) = sim.object(car).map(|o| *o.thing.get_position()) {
            at.z = elevation;
            sim.set_object_position(car, &at);
        }
    }
    sim.handle_partition_cell_maintenance(car);
}

/// The transform of a car whose rear hitch is at `turn`, moved so that hitch is at
/// `position` and turned about it towards the puller's `hitch`.
pub fn pulled_transform(
    transform: &Matrix3D,
    turn: &Coord3D,
    position: &Coord3D,
    hitch: &Coord3D,
) -> Matrix3D {
    let dx = hitch.x - turn.x;
    let dy = hitch.y - turn.y;
    let desired = gm_atan2f(dy, dx);
    let relative = normalize_angle_cpp(desired - transform.get_z_rotation());
    let mut tmp = Matrix3D::identity();
    tmp.translate(turn.x, turn.y, 0.0);
    tmp.translate(position.x - turn.x, position.y - turn.y, 0.0);
    tmp.in_place_pre_rotate_z(relative);
    tmp.translate(-turn.x, -turn.y, 0.0);
    Matrix3D::mul(&tmp, transform)
}

/// The car `car` pulls. Forgets a car that is gone, and then removes a car that
/// has run off the end of its line.
fn trailer_or_end(sim: &mut dyn SimApi, car: ObjectSlot) -> Option<ObjectSlot> {
    let state = railroad(sim, car)?;
    let (trailer, ended) = (state.trailer_id, state.end_of_line != FALSE);
    if trailer != ObjectId::INVALID {
        if let Some(slot) = sim.find_object(trailer) {
            return Some(slot);
        }
    }
    if let Some(state) = railroad_mut(sim, car) {
        state.trailer_id = ObjectId::INVALID;
    }
    if ended {
        sim.destroy_object(car);
    }
    None
}

/// The car after `car` in the train, without forgetting a lost one.
fn trailer_of(sim: &dyn SimView, car: ObjectSlot) -> Option<ObjectSlot> {
    let trailer = railroad(sim, car)?.trailer_id;
    if trailer == ObjectId::INVALID {
        return None;
    }
    sim.find_object(trailer)
        .filter(|&slot| railroad(sim, slot).is_some())
}

/// `getPulled`, by the car `puller`, with what it holds for the car behind it.
fn get_pulled(sim: &mut dyn SimApi, car: ObjectSlot, puller: ObjectSlot) {
    let Some(state) = railroad_mut(sim, car) else {
        return;
    };
    state.wants_to_be_lead_carriage = 0;
    if state.track.is_none() {
        return;
    }
    let Some(mut info) = railroad(sim, puller).map(|s| s.pull) else {
        return;
    };
    if let Some(state) = railroad_mut(sim, car) {
        state.conductor = info;
    }
    info.previous_waypoint = info.current_waypoint;
    if let Some(state) = railroad_mut(sim, puller) {
        state.pull.previous_waypoint = info.previous_waypoint;
    }
    follow(sim, car, &info);
    if let Some(trailer) = trailer_or_end(sim, car) {
        get_pulled(sim, trailer, car);
    }
}

/// `makeAWallOutOfThisTrain`.
pub fn make_wall(sim: &mut dyn SimApi, car: ObjectSlot, on: bool) {
    if on {
        sim.pathfinder_create_wall(car);
    } else {
        sim.pathfinder_remove_wall(car);
    }
    if let Some(trailer) = trailer_of(sim, car) {
        make_wall(sim, trailer, on);
    }
}

/// `disembark`: every car puts its passengers out.
pub fn disembark(sim: &mut dyn SimApi, car: ObjectSlot) {
    sim.with_contain(car, &mut |module, sim, ctx| {
        if let Some(contain) = module.as_contain_mut() {
            contain.order_all_passengers_to_exit(sim, ctx, CommandSourceType::FromAi, FALSE);
        }
    });
    if let Some(trailer) = trailer_of(sim, car) {
        disembark(sim, trailer);
    }
}

/// `destroyTheWholeTrainNow`.
pub fn destroy_whole_train(sim: &mut dyn SimApi, car: ObjectSlot) {
    sim.destroy_object(car);
    if let Some(trailer) = trailer_of(sim, car) {
        destroy_whole_train(sim, trailer);
    }
}

/// What a locomotive's conductor did in a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConductorEvent {
    None,
    /// Came to a stand: the train becomes a wall, and may put its passengers out.
    Stopped,
    /// Set off again.
    Departed,
}

/// The locomotive's part of `update` that changes only its own members.
pub fn conduct(state: &mut RailroadState, data: &RailroadBehaviorModuleData) -> ConductorEvent {
    match state.conductor_state {
        APPLY_BRAKES => {
            state.conductor.speed *= data.braking;
            if gm_fabsf(state.conductor.speed) < 0.1 {
                state.conductor.speed = 0.0;
                state.wait_at_station_timer = data.wait_at_station_time as Int;
                state.conductor_state = WAIT_AT_STATION;
                return ConductorEvent::Stopped;
            }
        }
        WAIT_AT_STATION => {
            state.wait_at_station_timer = state.wait_at_station_timer.wrapping_sub(1);
            if state.wait_at_station_timer <= 0 && state.held == FALSE {
                state.conductor_state = ACCELERATE;
                state.conductor.speed = 0.05 * state.conductor.direction;
                return ConductorEvent::Departed;
            }
        }
        ACCELERATE => {
            state.conductor.speed += 0.02 * state.conductor.direction;
            state.conductor.speed *= data.acceleration;
            if state.conductor.speed > data.speed_max {
                state.conductor.speed = data.speed_max;
            } else if state.conductor.speed < -data.speed_max {
                state.conductor.speed = -data.speed_max;
            }
        }
        _ => {}
    }
    ConductorEvent::None
}

/// The leading car's step along the track.
pub fn advance(state: &mut RailroadState, data: &RailroadBehaviorModuleData, track: &TrainTrack) {
    if state.conductor_state == COAST {
        state.conductor.speed *= data.friction;
    }
    state.conductor.track_distance += state.conductor.speed;
    while state.conductor.track_distance > track.length && track.is_looping != FALSE {
        state.conductor.track_distance -= track.length;
    }
    while state.conductor.track_distance < 0.0 && track.is_looping != FALSE {
        state.conductor.track_distance += track.length;
    }
}

/// `update` after the track is read: run the train.
fn drive(sim: &mut dyn SimApi, car: ObjectSlot, data: &RailroadBehaviorModuleData) {
    let Some(state) = railroad_mut(sim, car) else {
        return;
    };
    let Some(track) = state.track.clone() else {
        return;
    };
    let event = if state.is_locomotive != FALSE {
        conduct(state, data)
    } else {
        ConductorEvent::None
    };
    match event {
        ConductorEvent::Stopped => {
            make_wall(sim, car, true);
            if railroad(sim, car).is_some_and(|s| s.disembark != FALSE) {
                disembark(sim, car);
                if let Some(state) = railroad_mut(sim, car) {
                    state.disembark = FALSE;
                }
            }
        }
        ConductorEvent::Departed => make_wall(sim, car, false),
        ConductorEvent::None => {}
    }
    let Some(state) = railroad_mut(sim, car) else {
        return;
    };
    if state.wants_to_be_lead_carriage > FRAMES_UNPULLED_TO_UNHITCH {
        state.is_lead_carriage = TRUE;
    }
    if state.is_lead_carriage != FALSE {
        advance(state, data, &track);
        let distance = state.conductor.track_distance;
        let Some(hitch) = find_position(sim, car, distance, track.length, false) else {
            return;
        };
        let Some(conductor) = railroad_mut(sim, car).map(|s| {
            s.conductor.tow_hitch_position = hitch;
            s.conductor
        }) else {
            return;
        };
        follow(sim, car, &conductor);
        if let Some(trailer) = trailer_or_end(sim, car) {
            get_pulled(sim, trailer, car);
        }
    } else if state.wants_to_be_lead_carriage <= FRAMES_UNPULLED_TO_UNHITCH {
        state.wants_to_be_lead_carriage += 1;
    }
}

/// `RailroadBehavior::isRailroad`.
pub fn is_railroad(sim: &dyn SimView, car: ObjectSlot) -> bool {
    railroad(sim, car).is_some_and(|s| {
        s.track.is_some()
            && s.waiting_in_wings == FALSE
            && s.end_of_line == FALSE
            && (s.is_lead_carriage != FALSE || s.trailer_id == ObjectId::INVALID)
    })
}

fn kill(sim: &mut dyn SimApi, victim: ObjectSlot) {
    kill_object(sim, victim, DamageType::Unresistable, DeathType::Normal);
}

fn position_of(sim: &dyn SimView, object: ObjectSlot) -> Coord3D {
    sim.object(object)
        .map(|o| *o.thing.get_position())
        .unwrap_or_default()
}

fn difference(to: &Coord3D, from: &Coord3D) -> Coord3D {
    let mut d = *to;
    d.sub(from);
    d
}

/// `RailroadBehavior::onCollide`.
pub fn on_collide(
    sim: &mut dyn SimApi,
    car: ObjectSlot,
    data: &RailroadBehaviorModuleData,
    other: ObjectSlot,
) {
    let Some(state) = railroad(sim, car) else {
        return;
    };
    if state.waiting_in_wings != FALSE || state.end_of_line != FALSE {
        return;
    }
    let (is_locomotive, is_lead, conductor_state, speed) = (
        state.is_locomotive != FALSE,
        state.is_lead_carriage != FALSE,
        state.conductor_state,
        state.pull.speed,
    );
    if sim.object(car).is_none() || sim.object(other).is_none() {
        return;
    }
    if is_railroad(sim, other) {
        // A locomotive rear-ends a stranded train; a coasting car hits another.
        if is_locomotive {
            kill(sim, other);
        } else if is_lead {
            kill(sim, other);
            kill(sim, car);
        }
        return;
    }
    if sim.object_is_kind_of(other, KindOfType::Structure) != FALSE {
        let hostile = [
            KindOfType::FsPower,
            KindOfType::FsFactory,
            KindOfType::FsBaseDefense,
            KindOfType::FsTechnology,
            KindOfType::RebuildHole,
        ];
        if hostile
            .iter()
            .any(|&k| sim.object_is_kind_of(other, k) != FALSE)
        {
            kill(sim, other);
            return;
        }
        if sim.object_has_template_module(other, "DemoTrapUpdate") != FALSE {
            let building = sim.object(other).is_some_and(|o| {
                o.status.test(ObjectStatusType::UnderConstruction as Int) != FALSE
            });
            // It can only go off on the train once it is finished.
            if !building {
                kill(sim, car);
            }
            kill(sim, other);
            return;
        }
    }
    // `Object::m_physics` is only a module named `PhysicsBehavior`: a train car,
    // whose physics members are here too, has none.
    if physics(sim, other).is_none() || sim.object(other).is_some_and(|o| o.railroad.is_some()) {
        return;
    }
    if conductor_state == WAIT_AT_STATION
        && speed < data.running_garrison_speed_max
        && sim.object_ai_enter_target(other) == Some(car)
    {
        return;
    }
    if sim
        .object(other)
        .is_some_and(|o| o.container(|c| sim.object_generation(c)) == Some(car))
    {
        return;
    }
    let infantry = sim.object_is_kind_of(other, KindOfType::Infantry) != FALSE;
    let Some((my_dir, my_radius)) = sim.object(car).map(|o| {
        (
            o.thing.get_unit_direction_vector_2d(),
            o.geometry.get_major_radius(),
        )
    }) else {
        return;
    };
    let their_radius = sim
        .object(other)
        .map_or(0.0, |o| o.geometry.get_major_radius());
    let mut apart = difference(&position_of(sim, other), &position_of(sim, car));
    let overlap = ((my_radius + their_radius) - apart.length()) + 1.0;
    apart.normalize();
    if !infantry {
        apart.scale(overlap / 4.0);
        let mut moved = position_of(sim, other);
        moved.add(&apart);
        sim.set_object_position(other, &moved);
    }
    if conductor_state == WAIT_AT_STATION
        || (conductor_state == COAST && speed < data.running_garrison_speed_max)
        || !is_locomotive
    {
        return;
    }
    let mut delta = difference(&position_of(sim, other), &position_of(sim, car));
    delta.normalize();
    let dot = delta.x * my_dir.x + delta.y * my_dir.y + delta.z * my_dir.z;
    let scaled = speed * 0.66;
    if sim
        .object(other)
        .is_some_and(|o| o.is_effectively_dead() != FALSE)
    {
        delta.scale(if 0.3 < scaled { 0.3 } else { scaled });
    } else {
        delta.scale(if 1.4 < scaled { 1.4 } else { scaled });
        if speed >= data.kill_speed_min {
            kill(sim, other);
            let pitch = sim.rng_logic_real(-0.03, 0.03);
            if let Some(p) = physics_mut(sim, other) {
                p.set_pitch_rate(pitch);
            }
            let roll = sim.rng_logic_real(-0.03, 0.03);
            if let Some(p) = physics_mut(sim, other) {
                p.set_roll_rate(roll);
            }
        } else {
            let mut damage = DamageInfo::default();
            damage.input.damage_type = DamageType::Crush;
            damage.input.death_type = DeathType::Crushed;
            damage.input.source_id = sim.object(car).map_or(ObjectId::INVALID, |o| o.id);
            damage.input.amount = speed * 10.0;
            sim.attempt_damage(other, &mut damage);
        }
    }
    // Lift it off the ground.
    let mut heft = position_of(sim, other);
    let floor = sim.terrain().get_ground_height(heft.x, heft.y, None) + 2.0;
    heft.z = if heft.z > floor { heft.z } else { floor };
    sim.set_object_position(other, &heft);
    delta.z = sim.rng_logic_real(0.05, speed / 10.0);
    delta.scale(dot);
    if !(infantry && velocity_magnitude(sim, other) > 5.0) {
        if let Some(p) = physics_mut(sim, other) {
            p.add_velocity(&delta);
        }
    }
    let Some(p) = physics_mut(sim, other) else {
        return;
    };
    p.set_flag(ALLOW_TO_FALL, TRUE);
    p.set_flag(ALLOW_BOUNCE, TRUE);
    p.set_flag(APPLY_FRICTION2D_WHEN_AIRBORNE, TRUE);
    // `myDir` crossed with up.
    let cross = Coord3D::new(
        my_dir.y * 1.0 - my_dir.z * 0.0,
        my_dir.z * 0.0 - my_dir.x * 1.0,
        my_dir.x * 0.0 - my_dir.y * 0.0,
    );
    delta.normalize();
    let deviation = cross.x * delta.x + cross.y * delta.y + cross.z * delta.z;
    if dot > 0.0 {
        p.set_yaw_rate(deviation * -0.06 * speed);
    }
}
