//! `PKT-362`: what a `RailroadBehavior` does to the world. It reads the track from
//! the map's waypoints, makes and hitches the cars, and runs the train.
//!
//! Every function takes the car by slot: a car reaches the next one down the train
//! through the members on its object.

use crate::arena::ObjectSlot;
use crate::modules::update::railroad_guide_ai_update::{
    railroad, RailroadBehaviorModuleData, RailroadState, TrackPoint, TrainTrack,
};
use crate::sim::{SimApi, SimView};
use crate::spatial::partition_query::DistanceCalculationType;
use crate::terrain::terrain_logic::{TerrainLogic, Waypoint};
use std::sync::Arc;
use zh_common::math::Coord3D;
use zh_common::types::{Bool, ObjectId, Real, Relationship, FALSE, TRUE};

/// How far a waypoint may be and still anchor a track.
const ANCHOR_RANGE: Real = 99999.9;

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
    let anchor = if saved == crate::modules::update::railroad_guide_ai_update::INVALID_WAYPOINT_ID {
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
    if let Some(state) = railroad_mut(sim, car) {
        state.carriages_created = TRUE;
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
}
