//! `PKT-270`: `FlightDeckBehavior` (`FlightDeckBehavior.h`, `FlightDeckBehavior.cpp`),
//! the aircraft carrier.
//!
//! Packet: `packets/phase5/PKT-270_FlightDeckBehavior.md`.
//! Golden test: `crates/zh_logic/tests/ai/golden_s17_flight_deck.rs`.
//!
//! The module is an `AIUpdateInterface` with [`DerivedAi::FlightDeck`]. It stays in
//! the arena while it runs, so callers of its parking interface reach it through
//! [`DeckParking`]. The healing, parking cleanup, replacement and launches of
//! `update` are not ported.

use crate::arena::{ModuleContext, ObjectSlot, ThingTemplateId};
use crate::modules::behavior::parking_place_behavior::{single_logical_bone, Healing};
use crate::modules::contain::open_contain::kill_object;
use crate::modules::module::{
    BehaviorModule, CommandSourceType, ExitDoorType, ModuleData, ParkingPlaceFacet,
    ParkingPlaceInfo, RunwayReservationType,
};
use crate::modules::module_data::module_data;
use crate::modules::module_data::parse::{ascii, duration, int, real};
use crate::modules::module_data::{parse, push, DataPart, FieldList};
use crate::modules::module_factory::ModuleParseContext;
use crate::modules::update::ai_update::{
    self, ai, AiCommandParms, AiCommandType, AiUpdate, AiUpdateModuleData, DerivedAi,
};
use crate::modules::update::hack_internet_ai_update::command_number;
use crate::modules::update::jet_ai_update::{state_id as jet_state, HAS_PENDING_COMMAND};
use crate::object::weapon::NO_MAX_SHOTS_LIMIT;
use crate::rules::combat_types::{DamageType, DeathType};
use crate::rules::object_status_types::ObjectStatusType;
use crate::sim::{SimApi, SimView};
use std::sync::Arc;
use zh_common::ini::{IniError, IniReader, SEPS_DEFAULT};
use zh_common::math::{gm_cosf, gm_sinf, Coord3D, Matrix3D};
use zh_common::types::{
    Bool, Int, ObjectId, Real, TeamId, UnsignedByte, UnsignedInt, UpdateSleepTime, FALSE, TRUE,
};
use zh_common::xfer::{Xfer, XferError, XferMode};

pub const MAX_RUNWAYS: usize = 2;
/// `LOGICFRAMES_PER_SECOND / 5`.
const HEAL_RATE_FRAMES: UnsignedInt = 30 / 5;
const FOREVER: UnsignedInt = 0x3fff_ffff;
/// `ParkingPlaceBehaviorInterface::InvalidRunway`.
const INVALID_RUNWAY: Int = -1;

/// `RunwayDefinition`.
#[derive(Debug, Clone, Default)]
pub struct RunwayDefinition {
    pub spaces_bone_names: Vec<String>,
    pub taxi_bone_names: Vec<String>,
    pub creation_bone_names: Vec<String>,
    /// Start and end.
    pub takeoff_bone_names: [String; 2],
    pub landing_bone_names: [String; 2],
    pub catapult_particle_system: Option<String>,
}

/// The `Runway1...` and `Runway2...` fields.
#[derive(Debug, Clone, Default)]
pub struct Runways(pub [RunwayDefinition; MAX_RUNWAYS]);

fn runway_field(field: &str) -> Option<(usize, &str)> {
    if let Some(member) = field.strip_prefix("Runway1") {
        Some((0, member))
    } else {
        field.strip_prefix("Runway2").map(|member| (1, member))
    }
}

/// `parseRunwayStrip`: up to two names; what is missing keeps its value.
fn strip(names: &mut [String; 2], r: &mut IniReader<'_>) -> Result<(), IniError> {
    for name in names {
        match r.next_token_or_null(SEPS_DEFAULT) {
            Some(token) => *name = token.to_owned(),
            None => break,
        }
    }
    Ok(())
}

impl DataPart for Runways {
    fn parse_part(
        &mut self,
        field: &str,
        reader: &mut IniReader<'_>,
        ctx: &ModuleParseContext<'_>,
    ) -> Option<Result<(), IniError>> {
        let (index, member) = runway_field(field)?;
        let runway = &mut self.0[index];
        Some(match member {
            "Spaces" => reader.parse_ascii_string_vector(&mut runway.spaces_bone_names),
            "Takeoff" => strip(&mut runway.takeoff_bone_names, reader),
            "Landing" => strip(&mut runway.landing_bone_names, reader),
            "Taxi" => reader.parse_ascii_string_vector(&mut runway.taxi_bone_names),
            "Creation" => reader.parse_ascii_string_vector(&mut runway.creation_bone_names),
            "CatapultSystem" => {
                parse::particle_system(&mut runway.catapult_particle_system, reader, ctx)
            }
            _ => return None,
        })
    }

    fn part_fields(&self, _: Real, out: &mut FieldList) {
        for (i, runway) in self.0.iter().enumerate() {
            let name = |member: &str| format!("Runway{}{member}", i + 1);
            push(out, &name("Spaces"), &runway.spaces_bone_names);
            push(out, &name("Takeoff"), &runway.takeoff_bone_names.join(","));
            push(out, &name("Landing"), &runway.landing_bone_names.join(","));
            push(out, &name("Taxi"), &runway.taxi_bone_names);
            push(out, &name("Creation"), &runway.creation_bone_names);
            push(
                out,
                &name("CatapultSystem"),
                &runway.catapult_particle_system,
            );
        }
    }
}

module_data! {
    /// `FlightDeckBehaviorModuleData`. Members the constructor leaves alone are zero
    /// from the reference's allocator.
    FlightDeckBehaviorModuleData = "FlightDeckBehavior";
    part runways: Runways = |_, _| Runways::default();
    part ai: AiUpdateModuleData = AiUpdateModuleData::new;
    /// The reference stores `NumRunways` in `m_numCols`.
    "NumRunways" => num_cols: Int = 0, int;
    /// The reference stores `NumSpacesPerRunway` in `m_numRows`.
    "NumSpacesPerRunway" => num_rows: Int = 0, int;
    "ApproachHeight" => approach_height: Real = 0.0, real;
    "LandingDeckHeightOffset" => landing_deck_height_offset: Real = 0.0, real;
    "HealAmountPerSecond" => heal_amount: Real = 0.0, real;
    "ParkingCleanupPeriod" => cleanup_frames: UnsignedInt = 0, duration;
    "HumanFollowPeriod" => human_follow_frames: UnsignedInt = 0, duration;
    "PayloadTemplate" => thing_template_name: String = String::new(), ascii;
    "ReplacementDelay" => replacement_frames: UnsignedInt = 0, duration;
    "DockAnimationDelay" => dock_animation_frames: UnsignedInt = 0, duration;
    "LaunchWaveDelay" => launch_wave_frames: UnsignedInt = 0, duration;
    "LaunchRampDelay" => launch_ramp_frames: UnsignedInt = 0, duration;
    "LowerRampDelay" => lower_ramp_frames: UnsignedInt = 0, duration;
    "CatapultFireDelay" => catapult_fire_frames: UnsignedInt = 0, duration;
}

// -----------------------------------------------------------------------------
// The behaviour
// -----------------------------------------------------------------------------

/// `FlightDeckInfo`.
#[derive(Debug, Clone, Copy, Default)]
pub struct DeckSpace {
    pub prep: Coord3D,
    pub orientation: Real,
    pub runway: Int,
    pub object_in_space: ObjectId,
}

/// `RunwayInfo`. Without creation bones the C++ leaves the start orientation as the
/// previous runway had it.
#[derive(Debug, Clone, Default)]
pub struct DeckRunway {
    pub start: Coord3D,
    pub end: Coord3D,
    pub landing_start: Coord3D,
    pub landing_end: Coord3D,
    pub taxi: Vec<Coord3D>,
    pub creation: Vec<Coord3D>,
    pub start_orient: Real,
    pub in_use_for_takeoff: ObjectId,
    pub in_use_for_landing: ObjectId,
}

/// The members of `FlightDeckBehavior` beside its `AIUpdateInterface`.
#[derive(Debug, Clone)]
pub struct FlightDeck {
    pub data: Arc<FlightDeckBehaviorModuleData>,
    pub spaces: Vec<DeckSpace>,
    pub runways: Vec<DeckRunway>,
    pub healing: Vec<Healing>,
    pub next_heal_frame: UnsignedInt,
    pub next_cleanup_frame: UnsignedInt,
    pub started_production_frame: UnsignedInt,
    pub next_allowed_production_frame: UnsignedInt,
    pub next_launch_wave_frame: [UnsignedInt; MAX_RUNWAYS],
    pub ramp_up_frame: [UnsignedInt; MAX_RUNWAYS],
    pub catapult_system_frame: [UnsignedInt; MAX_RUNWAYS],
    pub lower_ramp_frame: [UnsignedInt; MAX_RUNWAYS],
    pub designated_target: ObjectId,
    /// `None` is `AICMD_NO_COMMAND`.
    pub designated_command: Option<AiCommandType>,
    pub designated_position: Coord3D,
    pub got_info: bool,
    pub ramp_up: [Bool; MAX_RUNWAYS],
}

impl FlightDeck {
    pub fn new(data: Arc<FlightDeckBehaviorModuleData>) -> Self {
        Self {
            data,
            spaces: Vec::new(),
            runways: Vec::new(),
            healing: Vec::new(),
            next_heal_frame: FOREVER,
            next_cleanup_frame: 0,
            started_production_frame: FOREVER,
            next_allowed_production_frame: 0,
            next_launch_wave_frame: [0; MAX_RUNWAYS],
            ramp_up_frame: [0; MAX_RUNWAYS],
            catapult_system_frame: [0; MAX_RUNWAYS],
            lower_ramp_frame: [0; MAX_RUNWAYS],
            designated_target: ObjectId::INVALID,
            designated_command: None,
            designated_position: Coord3D::default(),
            got_info: false,
            ramp_up: [FALSE; MAX_RUNWAYS],
        }
    }

    fn space_of(&self, id: ObjectId) -> Option<usize> {
        self.spaces.iter().position(|s| s.object_in_space == id)
    }

    /// `findPPI`.
    fn find_ppi(&self, id: ObjectId) -> Option<usize> {
        if !self.got_info || id == ObjectId::INVALID {
            return None;
        }
        self.space_of(id)
    }

    /// `hasReservedSpace`.
    pub fn has_reserved(&self, id: ObjectId) -> Bool {
        Bool::from(self.find_ppi(id).is_some())
    }

    /// `getSpaceIndex`.
    pub fn space_index(&self, id: ObjectId) -> Int {
        if id == ObjectId::INVALID {
            return -1;
        }
        self.space_of(id).map_or(-1, |i| i as Int)
    }

    /// `hasAvailableSpaceFor`: an empty space, or one whose aircraft is dead.
    pub fn has_available_space(&self, sim: &dyn SimView) -> Bool {
        let free = self.spaces.iter().any(|s| {
            s.object_in_space == ObjectId::INVALID || living(sim, s.object_in_space).is_none()
        });
        Bool::from(self.got_info && free)
    }

    /// `calcPPInfo`.
    pub fn pp_info(&self, id: ObjectId, info: &mut ParkingPlaceInfo) {
        let Some(space) = self.find_ppi(id).map(|i| self.spaces[i]) else {
            return;
        };
        let Some(rr) = self.runways.get(space.runway as usize) else {
            return;
        };
        const APPROACH_DIST: Real = 0.75;
        let data = &self.data;
        info.parking_space = space.prep;
        info.runway_prep = space.prep;
        info.parking_orientation = space.orientation;
        info.runway_start = rr.start;
        info.runway_end = rr.end;
        info.runway_exit = rr.end;
        info.runway_exit.x += (rr.end.x - rr.start.x) * APPROACH_DIST;
        info.runway_exit.y += (rr.end.y - rr.start.y) * APPROACH_DIST;
        info.runway_exit.z = rr.end.z + data.approach_height + data.landing_deck_height_offset;
        info.runway_landing_start = rr.landing_start;
        info.runway_landing_end = rr.landing_end;
        info.runway_approach = rr.landing_start;
        info.runway_approach.x += (rr.landing_start.x - rr.landing_end.x) * APPROACH_DIST;
        info.runway_approach.y += (rr.landing_start.y - rr.landing_end.y) * APPROACH_DIST;
        info.runway_approach.z =
            rr.landing_start.z + data.approach_height + data.landing_deck_height_offset;
        let mut vector = info.runway_start;
        vector.sub(&info.runway_end);
        info.runway_takeoff_dist = vector.length();
        if self.runways.iter().any(|r| r.in_use_for_takeoff == id) {
            info.runway_start = info.runway_prep;
        }
    }

    /// `getTaxiLocations` and `getCreationLocations`.
    pub fn locations(&self, id: ObjectId, creation: bool) -> Option<Vec<Coord3D>> {
        let space = self.spaces.get(self.space_of(id)?)?;
        let runway = self.runways.get(space.runway as usize)?;
        Some(if creation {
            runway.creation.clone()
        } else {
            runway.taxi.clone()
        })
    }

    /// What `xfer` writes after its base. The C++ writes the entries of the spaces,
    /// runways and healees only when saving or loading: the checksum has the counts.
    pub fn xfer(&mut self, xfer: &mut dyn Xfer) -> Result<(), XferError> {
        let entries = usize::from(xfer.mode() != XferMode::Crc);
        let mut count = self.spaces.len() as UnsignedByte;
        xfer.xfer_unsigned_byte(&mut count)?;
        for space in self.spaces.iter_mut().take(entries * 255) {
            xfer.xfer_object_id(&mut space.object_in_space)?;
        }
        let mut count = self.runways.len() as UnsignedByte;
        xfer.xfer_unsigned_byte(&mut count)?;
        for runway in self.runways.iter_mut().take(entries * 255) {
            xfer.xfer_object_id(&mut runway.in_use_for_takeoff)?;
            xfer.xfer_object_id(&mut runway.in_use_for_landing)?;
        }
        let mut count = self.healing.len() as UnsignedByte;
        xfer.xfer_unsigned_byte(&mut count)?;
        for healee in self.healing.iter_mut().take(entries * 255) {
            xfer.xfer_object_id(&mut healee.getting_healed_id)?;
            xfer.xfer_unsigned_int(&mut healee.heal_start_frame)?;
        }
        xfer.xfer_unsigned_int(&mut self.next_heal_frame)?;
        xfer.xfer_unsigned_int(&mut self.next_cleanup_frame)?;
        xfer.xfer_unsigned_int(&mut self.started_production_frame)?;
        xfer.xfer_unsigned_int(&mut self.next_allowed_production_frame)?;
        xfer.xfer_object_id(&mut self.designated_target)?;
        let mut command = self.designated_command.map_or(-1, command_number);
        xfer.xfer_int(&mut command)?;
        xfer.xfer_coord3d(&mut self.designated_position)?;
        let mut max_runways = MAX_RUNWAYS as UnsignedInt;
        xfer.xfer_unsigned_int(&mut max_runways)?;
        for i in 0..MAX_RUNWAYS {
            xfer.xfer_unsigned_int(&mut self.next_launch_wave_frame[i])?;
            xfer.xfer_unsigned_int(&mut self.ramp_up_frame[i])?;
            xfer.xfer_unsigned_int(&mut self.catapult_system_frame[i])?;
            xfer.xfer_unsigned_int(&mut self.lower_ramp_frame[i])?;
            xfer.xfer_bool(&mut self.ramp_up[i])?;
        }
        Ok(())
    }
}

fn living(sim: &dyn SimView, id: ObjectId) -> Option<ObjectSlot> {
    let slot = sim.find_object(id)?;
    (sim.object(slot)?.is_effectively_dead() == FALSE).then_some(slot)
}

/// The module's members, which stay in the arena while it runs.
pub fn deck(sim: &mut dyn SimApi, ctx: ModuleContext) -> &mut FlightDeck {
    match &mut ai(sim, ctx).derived {
        DerivedAi::FlightDeck(deck) => deck,
        _ => panic!("a module without a flight deck"),
    }
}

/// `buildInfo`.
fn build_info(sim: &mut dyn SimApi, ctx: ModuleContext) {
    if deck(sim, ctx).got_info {
        return;
    }
    let data = deck(sim, ctx).data.clone();
    let owner = ctx.owner_slot;
    let Some((status, team)) = sim.object(owner).map(|o| (o.status.clone(), o.team_id)) else {
        return;
    };
    let is = |s: ObjectStatusType| status.test(s.as_i32()) != FALSE;
    if is(ObjectStatusType::UnderConstruction) || is(ObjectStatusType::Sold) {
        return;
    }
    let mut spaces = Vec::new();
    for row in 0..data.num_rows.max(0) {
        for col in 0..data.num_cols.max(0) {
            // The C++ indexes past the runways and names it was given.
            let name = data
                .runways
                .0
                .get(col as usize)
                .and_then(|r| r.spaces_bone_names.get(row as usize))
                .map_or("", String::as_str);
            let (_, prep, mtx) = single_logical_bone(&*sim, owner, name);
            let mut space = DeckSpace {
                prep,
                orientation: mtx.get_z_rotation(),
                runway: col,
                object_in_space: ObjectId::INVALID,
            };
            if !data.thing_template_name.is_empty() {
                let team = sim.player_default_team(team);
                if let Some(jet) = sim.new_object_from_template(&data.thing_template_name, team) {
                    if let Some(o) = sim.object_mut(jet) {
                        o.producer_id = ctx.owner_id;
                    }
                    sim.set_status(jet, ObjectStatusType::DeckHeightOffset);
                    sim.set_object_position(jet, &space.prep);
                    sim.set_object_orientation(jet, space.orientation);
                    space.object_in_space = sim.object(jet).map_or(ObjectId::INVALID, |o| o.id);
                }
            }
            spaces.push(space);
        }
    }
    let mut runways = Vec::new();
    let mut info = DeckRunway::default();
    for col in 0..data.num_cols.max(0) as usize {
        let Some(names) = data.runways.0.get(col) else {
            break;
        };
        let at = |sim: &dyn SimView, name: &str| single_logical_bone(sim, owner, name).1;
        info.start = at(&*sim, &names.takeoff_bone_names[0]);
        info.end = at(&*sim, &names.takeoff_bone_names[1]);
        info.landing_start = at(&*sim, &names.landing_bone_names[0]);
        info.landing_end = at(&*sim, &names.landing_bone_names[1]);
        info.taxi = names.taxi_bone_names.iter().map(|n| at(&*sim, n)).collect();
        info.creation.clear();
        for (i, name) in names.creation_bone_names.iter().enumerate() {
            let (_, position, mtx): (Bool, Coord3D, Matrix3D) =
                single_logical_bone(&*sim, owner, name);
            if i == 0 {
                info.start_orient = mtx.get_z_rotation();
            }
            info.creation.push(position);
        }
        runways.push(info.clone());
    }
    let deck = deck(sim, ctx);
    deck.spaces = spaces;
    deck.runways = runways;
    deck.got_info = true;
}

/// `purgeDead`.
fn purge_dead(sim: &mut dyn SimApi, ctx: ModuleContext) {
    build_info(sim, ctx);
    let mut copy = deck(sim, ctx).clone();
    let view: &dyn SimView = &*sim;
    let gone = |id: ObjectId| id != ObjectId::INVALID && living(view, id).is_none();
    for space in &mut copy.spaces {
        if gone(space.object_in_space) {
            space.object_in_space = ObjectId::INVALID;
        }
    }
    for runway in &mut copy.runways {
        if gone(runway.in_use_for_takeoff) {
            runway.in_use_for_takeoff = ObjectId::INVALID;
        }
        if gone(runway.in_use_for_landing) {
            runway.in_use_for_landing = ObjectId::INVALID;
        }
    }
    let before = copy.healing.len();
    copy.healing.retain(|h| !gone(h.getting_healed_id));
    let purged = copy.healing.len() != before;
    *deck(sim, ctx) = copy;
    if purged {
        reset_wake_frame(sim, ctx);
    }
}

/// `resetWakeFrame`.
fn reset_wake_frame(sim: &mut dyn SimApi, ctx: ModuleContext) {
    let now = sim.frame();
    let deck = deck(sim, ctx);
    deck.next_heal_frame = if deck.healing.is_empty() {
        FOREVER
    } else {
        now.wrapping_add(HEAL_RATE_FRAMES)
    };
}

/// `reserveSpace`.
pub fn reserve_space(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    id: ObjectId,
    parking_offset: Real,
    info: Option<&mut ParkingPlaceInfo>,
) -> Bool {
    purge_dead(sim, ctx);
    let space = {
        let deck = deck(sim, ctx);
        let found = deck.find_ppi(id).or_else(|| {
            deck.got_info
                .then(|| deck.space_of(ObjectId::INVALID))
                .flatten()
        });
        let Some(i) = found else {
            return FALSE;
        };
        deck.spaces[i].object_in_space = id;
        i
    };
    if deck(sim, ctx).data.landing_deck_height_offset != 0.0 {
        if let Some(obj) = sim.find_object(id) {
            sim.set_status(obj, ObjectStatusType::DeckHeightOffset);
        }
    }
    if let Some(info) = info {
        let deck = deck(sim, ctx);
        deck.pp_info(id, info);
        if parking_offset != 0.0 {
            let orientation = deck.spaces[space].orientation;
            info.parking_space.x += parking_offset * gm_cosf(orientation);
            info.parking_space.y += parking_offset * gm_sinf(orientation);
        }
    }
    TRUE
}

/// `releaseSpace`.
pub fn release_space(sim: &mut dyn SimApi, ctx: ModuleContext, id: ObjectId) {
    purge_dead(sim, ctx);
    let deck = deck(sim, ctx);
    if let Some(i) = deck.space_of(id) {
        deck.spaces[i].object_in_space = ObjectId::INVALID;
    }
    if let Some(obj) = sim.find_object(id) {
        sim.clear_status(obj, ObjectStatusType::DeckHeightOffset);
    }
}

/// `getRunwayIndex`.
pub fn runway_index(sim: &mut dyn SimApi, ctx: ModuleContext, id: ObjectId) -> Int {
    purge_dead(sim, ctx);
    let deck = deck(sim, ctx);
    deck.space_of(id)
        .map_or(INVALID_RUNWAY, |i| deck.spaces[i].runway)
}

/// `getRunwayReservation`.
pub fn runway_reservation(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    runway: Int,
    kind: RunwayReservationType,
) -> ObjectId {
    purge_dead(sim, ctx);
    let deck = deck(sim, ctx);
    let Some(runway) = deck.runways.get(runway as usize) else {
        return ObjectId::INVALID;
    };
    match kind {
        RunwayReservationType::Takeoff => runway.in_use_for_takeoff,
        RunwayReservationType::Landing => runway.in_use_for_landing,
    }
}

/// `reserveRunway`.
pub fn reserve_runway(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    id: ObjectId,
    for_landing: bool,
) -> Bool {
    purge_dead(sim, ctx);
    let deck = deck(sim, ctx);
    // A takeoff is only for the front spaces.
    let count = if for_landing {
        deck.spaces.len()
    } else {
        (deck.data.num_cols.max(0) as usize).min(deck.spaces.len())
    };
    let Some(runway) = deck.spaces[..count]
        .iter()
        .find(|s| s.object_in_space == id)
        .map(|s| s.runway as usize)
    else {
        return FALSE;
    };
    let Some(runway) = deck.runways.get_mut(runway) else {
        return FALSE;
    };
    let user = if for_landing {
        &mut runway.in_use_for_landing
    } else {
        &mut runway.in_use_for_takeoff
    };
    if *user == id {
        TRUE
    } else if *user == ObjectId::INVALID {
        *user = id;
        TRUE
    } else {
        FALSE
    }
}

/// `releaseRunway`.
pub fn release_runway(sim: &mut dyn SimApi, ctx: ModuleContext, id: ObjectId) {
    purge_dead(sim, ctx);
    for runway in &mut deck(sim, ctx).runways {
        if runway.in_use_for_takeoff == id {
            runway.in_use_for_takeoff = ObjectId::INVALID;
        }
        if runway.in_use_for_landing == id {
            runway.in_use_for_landing = ObjectId::INVALID;
        }
    }
}

/// The jet's own AI, if it is one.
fn jet_of(sim: &mut dyn SimApi, jet: ObjectSlot) -> Option<&mut AiUpdate> {
    let jc = sim.ai_context(jet)?;
    Some(ai(sim, jc))
}

/// `isAbleToGiveUpParkingSpace`.
fn can_give_up_space(sim: &mut dyn SimApi, ctx: ModuleContext, jet: Option<ObjectSlot>) -> bool {
    let Some(jet) = jet else {
        return true;
    };
    let Some((id, status)) = sim.object(jet).map(|o| (o.id, o.status.clone())) else {
        return true;
    };
    if status.test(ObjectStatusType::AirborneTarget.as_i32()) != FALSE {
        return true;
    }
    if sim.ai_context(jet).is_none() {
        return false;
    }
    let idle = sim.ai_is_idle(jet) != FALSE;
    let Some(other) = jet_of(sim, jet) else {
        return false;
    };
    use jet_state as s;
    let taxiing = [
        s::TAXI_FROM_HANGAR,
        s::TAXI_FROM_LANDING,
        s::ORIENT_FOR_PARKING_PLACE,
        s::RELOAD_AMMO,
        s::TAKING_OFF_AWAIT_CLEARANCE,
        s::TAXI_TO_TAKEOFF,
        s::PAUSE_BEFORE_TAKEOFF,
        s::TAKING_OFF,
    ]
    .contains(&other.machine.current_state_id());
    if idle || taxiing {
        return false;
    }
    let pending = match &other.derived {
        DerivedAi::Jet(j) if j.flag(HAS_PENDING_COMMAND) => Some(j.most_recent_command.cmd),
        _ => None,
    };
    let recall = deck(sim, ctx).designated_command == Some(AiCommandType::Idle);
    if pending == Some(AiCommandType::Enter) || recall {
        if let Some(other) = jet_of(sim, jet) {
            if let DerivedAi::Jet(j) = &mut other.derived {
                j.set_flag(HAS_PENDING_COMMAND, false);
            }
        }
        return false;
    }
    !deck(sim, ctx)
        .runways
        .iter()
        .any(|r| r.in_use_for_takeoff == id)
}

/// `calcBestParkingAssignment`: moves this aircraft to a free space further forward.
pub fn calc_best_parking_assignment(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    id: ObjectId,
    mut pos: Option<&mut Coord3D>,
    old_index: Option<&mut Int>,
    new_index: Option<&mut Int>,
) -> Bool {
    let spaces = deck(sim, ctx).spaces.clone();
    let mine = spaces.iter().position(|s| s.object_in_space == id);
    let (runway, my_prep) = match mine {
        Some(i) => (spaces[i].runway, spaces[i].prep),
        None => (-1, Coord3D::default()),
    };
    if let (Some(_), Some(pos)) = (mine, pos.as_deref_mut()) {
        *pos = my_prep;
    }
    if let Some(old) = old_index {
        *old = mine.unwrap_or(spaces.len()) as Int;
    }
    let mut check_for_plane_in_way = false;
    let mut best: Option<(usize, Option<ObjectSlot>)> = None;
    for (index, that) in spaces.iter().enumerate() {
        let jet = sim.find_object(that.object_in_space);
        if mine == Some(index) {
            let Some((best_index, best_jet)) = best else {
                return FALSE;
            };
            let moved = best_jet
                .and_then(|j| sim.object(j))
                .map_or(ObjectId::INVALID, |o| o.id);
            let deck = deck(sim, ctx);
            deck.spaces[index].object_in_space = moved;
            deck.spaces[best_index].object_in_space = id;
            if let Some(new) = new_index {
                *new = best_index as Int;
            }
            return TRUE;
        }
        if that.runway != runway {
            continue;
        }
        if jet.is_none() || can_give_up_space(sim, ctx, jet) {
            if !check_for_plane_in_way {
                best = Some((index, jet));
                check_for_plane_in_way = true;
                if let Some(pos) = pos.as_deref_mut() {
                    *pos = that.prep;
                }
            }
        } else if check_for_plane_in_way {
            check_for_plane_in_way = false;
            // The best space is only given up when a position was asked for.
            if let Some(pos) = pos.as_deref_mut() {
                *pos = my_prep;
                best = None;
            }
        }
    }
    FALSE
}

/// `setHealee`.
pub fn set_healee(sim: &mut dyn SimApi, ctx: ModuleContext, healee: ObjectSlot, add: bool) {
    let Some(id) = sim.object(healee).map(|o| o.id) else {
        return;
    };
    let now = sim.frame();
    let deck = deck(sim, ctx);
    let known = deck.healing.iter().any(|h| h.getting_healed_id == id);
    if add {
        if known {
            return;
        }
        deck.healing.push(Healing {
            getting_healed_id: id,
            heal_start_frame: now,
        });
    } else {
        if !known {
            return;
        }
        deck.healing.retain(|h| h.getting_healed_id != id);
    }
    reset_wake_frame(sim, ctx);
}

fn takeoff_or_landing(sim: &dyn SimView, slot: ObjectSlot) -> bool {
    sim.object_jet_ai(slot)
        .is_some_and(|j| j.takeoff_or_landing_in_progress != FALSE)
}

/// `killAllParkedUnits`, which is also `onDie`.
pub fn kill_all_parked_units(sim: &mut dyn SimApi, ctx: ModuleContext) {
    purge_dead(sim, ctx);
    for i in 0..deck(sim, ctx).spaces.len() {
        let id = deck(sim, ctx).spaces[i].object_in_space;
        let Some(unit) = living(&*sim, id) else {
            continue;
        };
        if sim.object_is_above_terrain(unit) != FALSE && !takeoff_or_landing(&*sim, unit) {
            continue;
        }
        kill_object(sim, unit, DamageType::Unresistable, DeathType::Normal);
    }
    purge_dead(sim, ctx);
}

/// `defectAllParkedUnits`.
pub fn defect_all_parked_units(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    new_team: TeamId,
    detection_time: UnsignedInt,
) {
    purge_dead(sim, ctx);
    for i in 0..deck(sim, ctx).spaces.len() {
        let id = deck(sim, ctx).spaces[i].object_in_space;
        let Some(unit) = living(&*sim, id) else {
            continue;
        };
        if sim.object_is_above_terrain(unit) != FALSE && !takeoff_or_landing(&*sim, unit) {
            let Some((team, producer)) = sim.object(unit).map(|o| (o.team_id, o.producer_id))
            else {
                continue;
            };
            if sim.player_index(new_team) != sim.player_index(team) {
                release_space(sim, ctx, id);
                if producer == ctx.owner_id {
                    if let Some(o) = sim.object_mut(unit) {
                        o.producer_id = ObjectId::INVALID;
                    }
                }
            }
        } else {
            sim.defect_object(unit, new_team, detection_time, TRUE);
        }
    }
    purge_dead(sim, ctx);
}

/// `exitObjectViaDoor`.
pub fn exit_object_via_door(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    new_obj: ObjectSlot,
    exit_door: ExitDoorType,
) {
    let owner = ctx.owner_slot;
    if exit_door == ExitDoorType::DoorNoneNeeded {
        return;
    }
    let Some(new_id) = sim.object(new_obj).map(|o| o.id) else {
        return;
    };
    let space = {
        let deck = deck(sim, ctx);
        let Some(i) = deck.space_of(ObjectId::INVALID) else {
            return;
        };
        deck.spaces[i].object_in_space = new_id;
        i
    };
    let parking_offset = sim.object_jet_ai(new_obj).map_or(0.0, |j| j.parking_offset);
    let mut info = ParkingPlaceInfo::default();
    // The space is taken already, so this cannot fail on a built deck.
    reserve_space(sim, ctx, new_id, parking_offset, Some(&mut info));
    let state = deck(sim, ctx);
    let Some(creation) = state
        .locations(new_id, true)
        .and_then(|c| c.first().copied())
    else {
        return;
    };
    let (prep, runway) = (state.spaces[space].prep, state.spaces[space].runway);
    let orient = state
        .runways
        .get(runway as usize)
        .map_or(0.0, |r| r.start_orient);
    sim.set_object_position(new_obj, &creation);
    sim.set_object_orientation(new_obj, orient);
    sim.pathfinder_add_object(new_obj);
    if sim.object_has_ai(new_obj) == FALSE {
        return;
    }
    sim.ai_follow_exit_production_path(new_obj, &[prep], Some(owner), CommandSourceType::FromAi);
}

/// `propagateOrderToSpecificPlane`.
fn order_plane(sim: &mut dyn SimApi, ctx: ModuleContext, jet: ObjectSlot) {
    let Some(jc) = sim.ai_context(jet) else {
        return;
    };
    let state = deck(sim, ctx);
    let (command, position, target) = (
        state.designated_command,
        state.designated_position,
        state.designated_target,
    );
    let Some(command) = command else {
        return;
    };
    let target = sim.find_object(target);
    use AiCommandType as C;
    match command {
        C::GuardPosition | C::AttackPosition | C::AttackMoveToPosition => {
            let mut parms = AiCommandParms::new(command, CommandSourceType::FromAi);
            parms.pos = position;
            if command != C::GuardPosition {
                parms.int_value = NO_MAX_SHOTS_LIMIT;
            }
            ai_update::execute_command(sim, jc, &parms);
        }
        C::ForceAttackObject | C::AttackObject => {
            if let Some(target) = target {
                sim.ai_force_attack_object(
                    jet,
                    target,
                    NO_MAX_SHOTS_LIMIT,
                    CommandSourceType::FromPlayer,
                );
            }
        }
        C::Idle => sim.ai_enter(jet, ctx.owner_slot, CommandSourceType::FromAi),
        _ => {}
    }
}

/// `propagateOrdersToPlanes`.
fn order_planes(sim: &mut dyn SimApi, ctx: ModuleContext) {
    for i in 0..deck(sim, ctx).spaces.len() {
        let id = deck(sim, ctx).spaces[i].object_in_space;
        if id == ObjectId::INVALID {
            continue;
        }
        if let Some(jet) = sim.find_object(id) {
            if can_give_up_space(sim, ctx, Some(jet)) {
                order_plane(sim, ctx, jet);
            }
        }
    }
}

/// `aiDoCommand`: the carrier passes its orders on and does nothing itself.
pub fn do_command(sim: &mut dyn SimApi, ctx: ModuleContext, parms: &AiCommandParms) {
    if parms.source == CommandSourceType::FromAi {
        return;
    }
    use AiCommandType as C;
    let (target, position) = match parms.cmd {
        C::GuardPosition | C::AttackPosition | C::AttackMoveToPosition => {
            (ObjectId::INVALID, parms.pos)
        }
        C::ForceAttackObject | C::AttackObject => (
            parms.obj.unwrap_or(ObjectId::INVALID),
            Coord3D::default(),
        ),
        C::Idle => (ObjectId::INVALID, Coord3D::default()),
        _ => {
            deck(sim, ctx).designated_command = None;
            return;
        }
    };
    let state = deck(sim, ctx);
    state.designated_target = target;
    state.designated_position = position;
    state.designated_command = Some(parms.cmd);
    order_planes(sim, ctx);
}

/// The first lines of `update`. The healing, parking cleanup, replacement and
/// launches are not ported.
pub fn update(sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
    purge_dead(sim, ctx);
    UpdateSleepTime::NONE
}

/// `ParkingPlaceBehaviorInterface` as callers reach it. The module stays in the
/// arena, so this keeps a copy of the members for the questions that take no world,
/// and refreshes it after every call that may change them.
pub struct DeckParking {
    copy: FlightDeck,
}

impl DeckParking {
    pub fn new(sim: &mut dyn SimApi, ctx: ModuleContext) -> Self {
        Self {
            copy: deck(sim, ctx).clone(),
        }
    }

    fn refresh(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.copy = deck(sim, ctx).clone();
    }
}

impl ParkingPlaceFacet for DeckParking {
    fn should_reserve_door_when_queued(&self, _: &dyn SimView, _: ThingTemplateId) -> Bool {
        TRUE
    }
    fn has_available_space_for(&self, sim: &dyn SimView, _: ThingTemplateId) -> Bool {
        self.copy.has_available_space(sim)
    }
    fn has_reserved_space(&self, id: ObjectId) -> Bool {
        self.copy.has_reserved(id)
    }
    fn get_space_index(&self, id: ObjectId) -> Int {
        self.copy.space_index(id)
    }
    fn reserve_space(
        &mut self,
        sim: &mut dyn SimApi,
        ctx: ModuleContext,
        id: ObjectId,
        parking_offset: Real,
        info: Option<&mut ParkingPlaceInfo>,
    ) -> Bool {
        let reserved = reserve_space(sim, ctx, id, parking_offset, info);
        self.refresh(sim, ctx);
        reserved
    }
    fn release_space(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext, id: ObjectId) {
        release_space(sim, ctx, id);
        self.refresh(sim, ctx);
    }
    fn reserve_runway(
        &mut self,
        sim: &mut dyn SimApi,
        ctx: ModuleContext,
        id: ObjectId,
        for_landing: Bool,
    ) -> Bool {
        let reserved = reserve_runway(sim, ctx, id, for_landing != FALSE);
        self.refresh(sim, ctx);
        reserved
    }
    fn release_runway(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext, id: ObjectId) {
        release_runway(sim, ctx, id);
        self.refresh(sim, ctx);
    }
    fn calc_pp_info(
        &self,
        _: &dyn SimView,
        _: ModuleContext,
        id: ObjectId,
        info: &mut ParkingPlaceInfo,
    ) {
        self.copy.pp_info(id, info);
    }
    fn get_runway_index(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext, id: ObjectId) -> Int {
        let index = runway_index(sim, ctx, id);
        self.refresh(sim, ctx);
        index
    }
    fn get_runway_count(&self) -> Int {
        self.copy.runways.len() as Int
    }
    fn get_runway_reservation(
        &mut self,
        sim: &mut dyn SimApi,
        ctx: ModuleContext,
        runway: Int,
        kind: RunwayReservationType,
    ) -> ObjectId {
        let user = runway_reservation(sim, ctx, runway, kind);
        self.refresh(sim, ctx);
        user
    }
    fn get_approach_height(&self) -> Real {
        self.copy.data.approach_height
    }
    fn get_landing_deck_height_offset(&self) -> Real {
        self.copy.data.landing_deck_height_offset
    }
    fn set_healee(
        &mut self,
        sim: &mut dyn SimApi,
        ctx: ModuleContext,
        healee: ObjectSlot,
        add: Bool,
    ) {
        set_healee(sim, ctx, healee, add != FALSE);
        self.refresh(sim, ctx);
    }
    fn kill_all_parked_units(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        kill_all_parked_units(sim, ctx);
        self.refresh(sim, ctx);
    }
    fn defect_all_parked_units(
        &mut self,
        sim: &mut dyn SimApi,
        ctx: ModuleContext,
        new_team: TeamId,
        detection_time: UnsignedInt,
    ) {
        defect_all_parked_units(sim, ctx, new_team, detection_time);
        self.refresh(sim, ctx);
    }
    fn get_taxi_locations(&self, id: ObjectId) -> Option<Vec<Coord3D>> {
        self.copy.locations(id, false)
    }
    fn get_creation_locations(&self, id: ObjectId) -> Option<Vec<Coord3D>> {
        self.copy.locations(id, true)
    }
    fn calc_best_parking_assignment(
        &mut self,
        sim: &mut dyn SimApi,
        ctx: ModuleContext,
        id: ObjectId,
        pos: Option<&mut Coord3D>,
        old_index: Option<&mut Int>,
        new_index: Option<&mut Int>,
    ) -> Bool {
        let found = calc_best_parking_assignment(sim, ctx, id, pos, old_index, new_index);
        self.refresh(sim, ctx);
        found
    }
}

pub fn create_flight_deck_behavior(
    data: &dyn ModuleData,
    _ctx: ModuleContext,
) -> Box<dyn BehaviorModule> {
    let typed = data
        .as_any()
        .downcast_ref::<FlightDeckBehaviorModuleData>()
        .expect("FlightDeckBehavior data type mismatch")
        .clone();
    let mut ai = AiUpdate::new(Arc::new(typed.ai.clone()));
    ai.derived = DerivedAi::FlightDeck(Box::new(FlightDeck::new(Arc::new(typed))));
    Box::new(ai)
}
