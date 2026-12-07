//! `PKT-403` (partial): `buildObjectNow` of `BuildAssistant.cpp`, without a
//! constructor object (with the `Player::onStructureConstructionComplete` it ends
//! in) and with a dozer or worker, where it ends in
//! `DozerAIInterface::construct`; and placement legality
//! (`isLocationLegalToBuild`).
//!
//! Also selling (`sellObject`, `update` and `Player::sellEverythingUnderTheSun`).
//!
//! Also `buildTiledLocations`, where a line of walls is laid out (the preview of the interface
//! and the reference's own line build).
//!
//! Not ported: building along a line, a constructor that is not a dozer.
//! A recorded human dozer order is not checked for legality: it passed on the
//! machine that issued it.
//!
//! Golden tests: `crates/zh_logic/tests/ai/golden_ai_new_map.rs` and
//! `golden_game_start.rs`, recorded from the running reference engine;
//! `orders_construct.rs` for the dozer's order.

use std::collections::BTreeMap;

use zh_common::math::geometry::{GeometryInfo, GeometryType};
use zh_common::math::{
    gm_cosf, gm_floorf, gm_sinf, gm_sqrt, gm_sqrtf, Coord3D, Matrix3D, Region3D,
};
use zh_common::types::{
    Bool, Int, ObjectId, Real, Relationship, TeamId, UnsignedInt, UnsignedShort, FALSE, TRUE,
};

use crate::arena::{ObjectSlot, ThingTemplateId};
use crate::gamelogic::game_engine::StartupStores;
use crate::gamelogic::global_data::PlayerType;
use crate::ai::ai_player::FACTION_STRUCTURE_KINDS;
use crate::ai::ai_state_machine::state_id;
use crate::ai::seams::MapTerrain;
use crate::modules::module::{CanMakeType, CommandSourceType};
use crate::modules::update::ai_update::{AiCommandParms, AiCommandType, AiUpdate, DerivedAi};
use crate::modules::update::dozer_ai_update::{new_task, DOZER_TASK_BUILD};
use crate::modules::update::worker_ai_update;
use crate::pathfinder::pathfind_cell::CellType;
use crate::pathfinder::pathfind_constants::PathfindLayerEnum;
use crate::player::seams::PlayerIndex;
use crate::player::team::TeamFactory;
use crate::rules::kind_of::KindOfType;
use crate::rules::model_state::{ModelConditionFlagType, ModelConditionFlags};
use crate::rules::object_status_types::{ObjectStatusMaskType, ObjectStatusType};
use crate::scripts::GameScripts;
use crate::sim::SimContext;
use crate::spatial::partition_collide::{geom_collides_with_geom, CollideInfo};
use crate::spatial::partition_query::{DistanceCalculationType, QueryCenter};
use crate::spatial::partition_shroud::CellShroudStatus;
use crate::terrain::terrain_logic::TerrainShape;
use crate::sim::prelude::*;

/// `MAP_XY_FACTOR` and `PATHFIND_CELL_SIZE_F`.
const MAP_XY_FACTOR: Real = 10.0;
const PATHFIND_CELL_SIZE_F: Real = 10.0;

/// The engine's `PI`.
pub const PI: Real = std::f32::consts::PI;

/// What map-start building works on besides the sim.
pub struct BuildContext<'a> {
    pub sim: &'a mut SimContext,
    /// Objects given a name (`Object::setName`).
    pub named: &'a mut Vec<(String, ObjectId)>,
    /// Calls into code that is not ported, by name.
    pub unported: &'a mut BTreeMap<&'static str, u32>,
    /// `TheTerrainLogic->getMaximumPathfindExtent`.
    pub pathfind_extent: Region3D,
    pub teams: Option<&'a mut TeamFactory>,
    pub scripts: Option<&'a mut GameScripts>,
    pub stores: Option<&'a StartupStores>,
    pub waypoints: &'a [(String, Coord3D)],
}

impl BuildContext<'_> {
    pub fn unported(&mut self, call: &'static str) {
        *self.unported.entry(call).or_insert(0) += 1;
    }
}

/// `isRemovableForConstruction`.
pub fn is_removable_for_construction(sim: &SimContext, slot: ObjectSlot) -> bool {
    let kind = |k| sim.object_is_kind_of(slot, k) != FALSE;
    if kind(KindOfType::Inert) {
        return false;
    }
    kind(KindOfType::Shrubbery)
        || kind(KindOfType::ClearedByBuild)
        || sim
            .world
            .objects
            .get(slot)
            .is_some_and(|o| o.is_effectively_dead() != FALSE)
}

/// `clearRemovableForConstruction`; the terrain visual part is client only.
fn clear_removable_for_construction(
    sim: &mut SimContext,
    geometry: &GeometryInfo,
    pos: &Coord3D,
    angle: Real,
) {
    for them in sim.find_potential_collisions(pos, geometry, angle, FALSE) {
        if is_removable_for_construction(sim, them)
            && sim.object_is_kind_of(them, KindOfType::AlwaysSelectable) == FALSE
        {
            sim.destroy_object_now(them);
        }
    }
}

/// The box `moveObjectsForConstruction` searches for a building shaped `what`, and
/// the distance it moves units by before its random factor.
pub fn move_away_box(what: &GeometryInfo) -> (GeometryInfo, Real) {
    let gi = if what.get_geom_type() == GeometryType::Box {
        what.clone()
    } else {
        GeometryInfo::new(
            GeometryType::Box,
            FALSE,
            10.0,
            what.get_major_radius(),
            what.get_major_radius(),
        )
    };
    // `WWMath::Pow(r, 2)` is `gm_powf`, which returns `r * r` for an exponent of 2,
    // widened to double; the sum then takes the double `WWMath::Sqrt`.
    let major = gi.get_major_radius();
    let minor = gi.get_minor_radius();
    let sum = f64::from(major * major) + f64::from(minor * minor);
    let mut radius = gm_sqrt(sum) as Real;
    radius *= 1.4; // determinism-ok: `radius *= 1.4f`
    (gi, radius)
}

/// Where a unit in the way is told to go: `radius` scaled by `scale` in direction
/// `dir` from `pos` (`Vector3::Rotate_Z`).
pub fn move_away_destination(pos: &Coord3D, radius: Real, scale: Real, dir: Real) -> Coord3D {
    let varied = scale * radius;
    let (x, y, z): (Real, Real, Real) = (varied, 0.0, 0.0);
    let s = gm_sinf(dir);
    let c = gm_cosf(dir);
    Coord3D {
        x: pos.x + (c * x - s * y),
        y: pos.y + (s * x + c * y),
        z: pos.z + z,
    }
}

/// `moveObjectsForConstruction`: tells the units in the way to move. `false` if
/// something there cannot be told. Each unit moved draws two logic random numbers.
/// `relationship` is the building player's to a team and its player.
fn move_objects_for_construction(
    sim: &mut SimContext,
    unported: &mut BTreeMap<&'static str, u32>,
    geometry: &GeometryInfo,
    pos: &Coord3D,
    angle: Real,
    relationship: impl Fn(&SimContext, TeamId, Option<PlayerIndex>) -> Option<Relationship>,
) -> bool {
    let (gi, radius) = move_away_box(geometry);
    let found = sim.find_potential_collisions(pos, &gi, angle, FALSE);
    let mut any_unmovable = false;
    for them in found {
        let kind = |k| sim.object_is_kind_of(them, k) != FALSE;
        if kind(KindOfType::Mine) || kind(KindOfType::Inert) {
            continue;
        }
        if kind(KindOfType::AlwaysSelectable) || is_removable_for_construction(sim, them) {
            continue;
        }
        let Some((team, has_ai)) = sim
            .world
            .objects
            .get(them)
            .map(|o| (o.team_id, o.ai_slot.is_some()))
        else {
            continue;
        };
        let owner = sim.controlling_player(team);
        let friendly = matches!(
            relationship(sim, team, owner),
            Some(Relationship::Neutral | Relationship::Allies)
        );
        if !friendly || !has_ai {
            any_unmovable = true;
            continue;
        }
        let scale = sim.rng_logic_real(0.5, 1.5);
        let dir = sim.rng_logic_real(-PI, PI);
        let dest = move_away_destination(pos, radius, scale, dir);
        let mut parms = AiCommandParms::new(
            AiCommandType::MoveToPositionEvenIfSleeping,
            CommandSourceType::FromAi,
        );
        parms.pos = dest;
        if !sim.deliver_ai_command(them, parms) {
            *unported
                .entry("aiMoveToPositionEvenIfSleeping without resident AI")
                .or_insert(0) += 1;
        }
    }
    !any_unmovable
}

/// `buildObjectNow` without a constructor object.
pub fn build_object_now(
    cx: &mut BuildContext<'_>,
    what: ThingTemplateId,
    pos: &Coord3D,
    angle: Real,
    player: PlayerIndex,
) -> Option<ObjectSlot> {
    let geometry = cx
        .sim
        .rules
        .thing_factory
        .find_by_template_id_final(what.0 as u16)?
        .get_template_geometry_info()
        .clone();
    let human = cx
        .sim
        .world
        .players
        .player(player)
        .map(|p| p.player_type == PlayerType::Human)?;

    clear_removable_for_construction(cx.sim, &geometry, pos, angle);
    // The computer gets to build even if something would not move.
    let relationship = |sim: &SimContext, team, owner| {
        sim.world
            .players
            .player(player)
            .map(|p| p.relationship(Some(team), owner))
    };
    let moved =
        move_objects_for_construction(cx.sim, cx.unported, &geometry, pos, angle, relationship);
    if !moved && human {
        return None;
    }
    build_instantly(cx, None, what, pos, angle, player)
}

/// The part of `buildObjectNow` that makes the object at once: a structure starts under
/// construction and is completed in the same call, as the computer's script and the line
/// builds do. `constructor` is the object that gave the order, the new object's producer.
fn build_instantly(
    cx: &mut BuildContext<'_>,
    constructor: Option<ObjectSlot>,
    what: ThingTemplateId,
    pos: &Coord3D,
    angle: Real,
    player: PlayerIndex,
) -> Option<ObjectSlot> {
    let structure = cx
        .sim
        .rules
        .thing_factory
        .find_by_template_id_final(what.0 as u16)?
        .is_kind_of(KindOfType::Structure)
        != FALSE;
    let team = match cx.sim.world.players.player(player).and_then(|p| p.default_team) {
        Some(team) => team,
        None => *cx.sim.world.player_default_teams.get(&player)?,
    };
    let mut status = ObjectStatusMaskType::new();
    if structure {
        status.set(ObjectStatusType::UnderConstruction.as_i32(), 1);
    }
    let slot = cx.sim.factory_new_object_with_status(what, team, status);
    if let Some(producer) = constructor.and_then(|c| cx.sim.world.objects.id_of(c)) {
        if let Some(rec) = cx.sim.world.objects.get_mut(slot) {
            rec.producer_id = producer;
        }
    }
    let mut ground = *pos;
    ground.z = cx.sim.terrain.get_ground_height(ground.x, ground.y, None);
    cx.sim.set_object_position(slot, &ground);
    cx.sim.set_object_orientation(slot, angle);
    cx.sim.add_object_to_pathfind_map(slot);
    if structure {
        on_structure_construction_complete(cx, slot, player, false);
    } else {
        cx.unported("Player::onUnitCreated in buildObjectNow");
    }
    cx.sim.dispatch_on_build_complete(slot);
    cx.sim.handle_partition_cell_maintenance(slot);
    Some(slot)
}

/// `BuildAssistant::buildObjectLineNow`: objects of `what` end to end from `start` toward
/// `end` (a wall), as many as `buildTiledLocations` finds room for, each made by
/// `buildObjectNow` for `constructor`.
pub fn build_object_line_now(
    sim: &mut SimContext,
    unported: &mut BTreeMap<&'static str, u32>,
    constructor: ObjectSlot,
    what: ThingTemplateId,
    start: &Coord3D,
    end: &Coord3D,
    angle: Real,
) -> Vec<ObjectSlot> {
    let Some(template) = sim.rules.thing_factory.find_by_template_id_final(what.0 as u16) else {
        return Vec::new();
    };
    // How big each object is, and the most the line may have.
    let object_size = template.get_template_geometry_info().get_major_radius() * 2.0;
    let max_objects = sim.rules.global_data.max_line_build_objects;
    let extent = sim
        .terrain
        .terrain_logic()
        .map_or_else(Default::default, |t| t.maximum_pathfind_extent());
    let positions = build_tiled_locations(
        sim,
        what,
        angle,
        start,
        end,
        object_size,
        max_objects,
        Some(constructor),
        &extent,
    );
    positions
        .iter()
        .filter_map(|pos| build_object_with_dozer(sim, unported, constructor, what, pos, angle))
        .collect()
}

/// `buildObjectNow` with a constructor object, as `onDozerConstruct` calls it:
/// the builder must offer the building, units in the way are told to move, and a
/// dozer or worker stops and starts it. `None` when nothing was built.
pub fn build_object_with_dozer(
    sim: &mut SimContext,
    unported: &mut BTreeMap<&'static str, u32>,
    dozer: ObjectSlot,
    what: ThingTemplateId,
    pos: &Coord3D,
    angle: Real,
) -> Option<ObjectSlot> {
    let (geometry, line_build) = {
        let template = sim
            .rules
            .thing_factory
            .find_by_template_id_final(what.0 as u16)?;
        (
            template.get_template_geometry_info().clone(),
            template.is_kind_of(KindOfType::LineBuild) != FALSE,
        )
    };
    let player = sim.controlling_player(sim.world.objects.get(dozer)?.team_id)?;
    if !sim.is_possible_to_make_unit(dozer, what, None) {
        return None;
    }
    clear_removable_for_construction(sim, &geometry, pos, angle);
    let team = *sim.world.player_default_teams.get(&player)?;
    let human = sim.player_is_human(team) != FALSE;
    // `Player::getRelationship`, the player entries only.
    let relationship = |sim: &SimContext, _, owner: Option<PlayerIndex>| {
        let entry = owner.and_then(|o| sim.world.player_relation(player, o));
        Some(entry.unwrap_or(Relationship::Neutral))
    };
    let moved = move_objects_for_construction(sim, unported, &geometry, pos, angle, relationship);
    if !moved && human {
        return None;
    }
    if line_build {
        // `isDozer( constructorObject ) && isLineBuildTemplate( what ) == FALSE` fails: the
        // object is made at once, as with no constructor.
        let mut named = Vec::new();
        let pathfind_extent = sim
            .terrain
            .terrain_logic()
            .map_or_else(Default::default, |t| t.maximum_pathfind_extent());
        let mut cx = BuildContext {
            sim,
            named: &mut named,
            unported,
            pathfind_extent,
            teams: None,
            scripts: None,
            stores: None,
            waypoints: &[],
        };
        return build_instantly(&mut cx, Some(dozer), what, pos, angle, player);
    }
    if sim.object_is_kind_of(dozer, KindOfType::Dozer) == FALSE {
        *unported
            .entry("buildObjectNow by a builder that is not a dozer")
            .or_insert(0) += 1;
        return None;
    }
    sim.world.objects.get(dozer)?.ai_slot?;
    let idle = AiCommandParms::new(AiCommandType::Idle, CommandSourceType::FromAi);
    if !sim.deliver_ai_command(dozer, idle) {
        *unported.entry("aiIdle without resident AI").or_insert(0) += 1;
        return None;
    }
    dozer_construct(sim, dozer, what, pos, angle, team, false)
}

/// What `construct` asks of the place of a new building: the computer is held to less
/// than a human.
fn construct_options(human: bool) -> zh_common::types::UnsignedInt {
    use legal_options::*;
    let computer = CLEAR_PATH | NO_OBJECT_OVERLAP;
    if human {
        computer | TERRAIN_RESTRICTIONS | SHROUD_REVEALED
    } else {
        computer
    }
}

/// Whether `construct` checks the place: a human's dozer or worker does, and so does
/// the computer's worker; the computer's dozer builds wherever the AI chose.
fn construct_judges_the_place(human: bool, worker: bool) -> bool {
    human || worker
}

#[cfg(test)]
mod construct_tests {
    use super::{construct_judges_the_place, construct_options};

    /// Generated game g1_025 (frame 4781): the computer's airfield was refused for
    /// objects in the way, where the stock dozer builds it anyway.
    #[test]
    fn the_computers_dozer_builds_without_judging_the_place() {
        assert!(!construct_judges_the_place(false, false));
        assert!(construct_judges_the_place(false, true));
        assert!(construct_judges_the_place(true, false));
        assert!(construct_judges_the_place(true, true));
    }

    #[test]
    fn a_human_builder_is_also_held_to_terrain_and_shroud() {
        assert_eq!(construct_options(false), 0x02 | 0x04);
        assert_eq!(construct_options(true), 0x01 | 0x02 | 0x04 | 0x10);
    }
}

/// `DozerAIUpdate::construct` and `WorkerAIUpdate::construct` of a new building
/// (`is_rebuild` for a rebuild hole's worker: no checks, no cost). The worker leaves
/// its supply truck state once the building exists, as the reference does.
pub(crate) fn dozer_construct(
    sim: &mut SimContext,
    dozer: ObjectSlot,
    what: ThingTemplateId,
    pos: &Coord3D,
    angle: Real,
    team: TeamId,
    is_rebuild: bool,
) -> Option<ObjectSlot> {
    // `m_isRebuild` is set before anything is checked.
    let module = sim.world.objects.get(dozer)?.ai_slot?;
    let mut worker = false;
    if let Some(ai) = sim
        .resident_state_mut(module)
        .and_then(|state| state.downcast_mut::<AiUpdate>())
    {
        match &mut ai.derived {
            DerivedAi::Dozer(d) => d.brain.is_rebuild = Bool::from(is_rebuild),
            DerivedAi::Worker(w) => {
                w.brain.is_rebuild = Bool::from(is_rebuild);
                worker = true;
            }
            DerivedAi::Base | DerivedAi::Transport | DerivedAi::Wander | DerivedAi::SupplyTruck(_) | DerivedAi::Chinook(_) | DerivedAi::Jet(_) | DerivedAi::HackInternet(_) | DerivedAi::Missile(_) | DerivedAi::FlightDeck(_) | DerivedAi::DeliverPayload(_) | DerivedAi::DeployStyle(_) | DerivedAi::AssaultTransport(_) | DerivedAi::RailedTransport(_) => return None,
        }
    }
    let human = sim.player_is_human(team) != FALSE;
    if !is_rebuild {
        if human && sim.production_can_make_unit(dozer, what, None) != CanMakeType::Ok {
            return None;
        }
        let options = construct_options(human);
        // A stand-in terrain without a map has no place to judge.
        let extent = sim.terrain.terrain_logic().map(|t| t.maximum_pathfind_extent());
        // `DozerAIUpdate::construct` just builds for the computer ("the ai will
        // validate, or cheat"); `WorkerAIUpdate::construct` still checks the place.
        let judged = construct_judges_the_place(human, worker);
        if let (true, Some(pathfind_extent)) = (judged, extent) {
            let query = PlacementQuery {
                pos,
                what,
                angle,
                options,
                builder: Some(dozer),
                skirmish_ai: false,
                pathfind_extent: &pathfind_extent,
            };
            if is_location_legal_to_build(sim, &query) != LegalBuildCode::Ok {
                return None;
            }
        }
    }
    let ctx = sim.world.modules.meta(module).context(module);
    let dozer_id = sim.world.objects.get(dozer)?.id;

    let mut status = ObjectStatusMaskType::new();
    status.set(ObjectStatusType::UnderConstruction.as_i32(), 1);
    if is_rebuild {
        status.set(ObjectStatusType::Reconstructing.as_i32(), 1);
    }
    let slot = sim.factory_new_object_with_status(what, team, status);
    {
        let object = sim.world.objects.get_mut(slot)?;
        object.producer_id = dozer_id;
        object.builder_id = dozer_id;
    }
    // The worker leaves its supply truck state here, before the cost, the terrain
    // and `newTask` (whose own call then finds it a dozer already): the idle state's
    // random draw comes before `findPositionAround`'s.
    if worker {
        worker_ai_update::exiting_supply_truck_state(sim, ctx);
    }
    if !is_rebuild {
        let cost = sim.unit_cost_to_build(team, what);
        sim.withdraw_player_money(team, cost as UnsignedInt);
    }
    sim.set_object_position(slot, pos);
    sim.set_object_orientation(slot, angle);
    let shape = {
        let object = sim.world.objects.get(slot)?;
        TerrainShape {
            position: *object.thing.get_position(),
            angle: object.thing.get_orientation(),
            geom_type: object.geometry.get_geom_type(),
            is_small: object.geometry.get_is_small(),
            major_radius: object.geometry.get_major_radius(),
            minor_radius: object.geometry.get_minor_radius(),
        }
    };
    if let Some(terrain) = sim.terrain.terrain_logic_mut() {
        terrain.flatten_terrain(&shape);
    }
    let mut adjusted = *pos;
    adjusted.z = sim.terrain.get_ground_height(pos.x, pos.y, None);
    sim.set_object_position(slot, &adjusted);
    sim.add_object_to_pathfind_map(slot);
    // `Player::onStructureCreated` is empty.
    sim.set_object_construction_percent(slot, 0.0);
    let health = sim.object_health(slot);
    sim.body_internal_change_health(slot, -health + 1.0);
    let mut clear = ModelConditionFlags::new();
    clear.set(ModelConditionFlagType::PartiallyConstructed as Int, 1);
    clear.set(ModelConditionFlagType::ActivelyBeingConstructed as Int, 1);
    let mut set = ModelConditionFlags::new();
    set.set(ModelConditionFlagType::AwaitingConstruction as Int, 1);
    sim.clear_and_set_model_condition_flags(slot, &clear, &set);
    new_task(sim, ctx, DOZER_TASK_BUILD, slot);
    Some(slot)
}

/// `Player::onStructureConstructionComplete` (`onStructureCreated` is empty). The
/// academy and control bar calls are left to the client; the Eva lines are
/// `SimContext::structure_superweapon_detected`.
pub fn on_structure_construction_complete(
    cx: &mut BuildContext<'_>,
    structure: ObjectSlot,
    player: PlayerIndex,
    is_rebuild: bool,
) {
    cx.sim.world.object_count_changed_frame = cx.sim.world.frame;
    cx.sim.remove_object_from_pathfind_map(structure);
    cx.sim.add_object_to_pathfind_map(structure);
    if !is_rebuild {
        cx.sim.record_structure_built(structure);
    }
    cx.sim.friend_adjust_power_for_player(structure, TRUE);
    if cx.sim.world.players.player(player).is_some_and(|p| p.ai.is_some()) {
        crate::ai::ai_player::on_structure_produced(cx, player, structure);
    }
    cx.sim.structure_superweapon_detected(structure);
}

/// `BuildAssistant::LocalLegalToBuildOptions`.
pub mod legal_options {
    use zh_common::types::UnsignedInt;

    pub const TERRAIN_RESTRICTIONS: UnsignedInt = 0x01;
    pub const CLEAR_PATH: UnsignedInt = 0x02;
    pub const NO_OBJECT_OVERLAP: UnsignedInt = 0x04;
    pub const USE_QUICK_PATHFIND: UnsignedInt = 0x08;
    pub const SHROUD_REVEALED: UnsignedInt = 0x10;
    pub const NO_ENEMY_OBJECT_OVERLAP: UnsignedInt = 0x20;
    pub const IGNORE_STEALTHED: UnsignedInt = 0x40;
    pub const FAIL_STEALTHED_WITHOUT_FEEDBACK: UnsignedInt = 0x80;
}

/// `LegalBuildCode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LegalBuildCode {
    Ok,
    RestrictedTerrain,
    NotFlatEnough,
    ObjectsInTheWay,
    NoClearPath,
    Shroud,
    TooCloseToSupplies,
    GenericFailure,
}

/// What `isLocationLegalToBuild` is asked about.
#[derive(Debug, Clone, Copy)]
pub struct PlacementQuery<'a> {
    pub pos: &'a Coord3D,
    pub what: ThingTemplateId,
    pub angle: Real,
    pub options: UnsignedInt,
    pub builder: Option<ObjectSlot>,
    /// `Player::isSkirmishAIPlayer` of the player passed in, if any.
    pub skirmish_ai: bool,
    /// `TheTerrainLogic->getMaximumPathfindExtent`.
    pub pathfind_extent: &'a Region3D,
}

/// What the queries read of the template to be built.
struct Planned {
    geometry: GeometryInfo,
    factory_exit_width: Real,
    factory_extra_bib_width: Real,
    near_supplies_forbidden: bool,
}

/// `getShroudedStatus(player) >= OBJECTSHROUD_FOGGED`: no cell of the object is
/// clear. The client's memory of fogged objects is not kept.
fn is_fogged_or_shrouded(sim: &SimContext, slot: ObjectSlot, player: PlayerIndex) -> bool {
    if sim.object_is_kind_of(slot, KindOfType::AlwaysVisible) != FALSE {
        return false;
    }
    let Some(id) = sim.world.objects.id_of(slot) else {
        return false;
    };
    let partition = &sim.world.partition;
    // No `PartitionData` is clear; before the first update the status is invalid.
    if !partition.is_registered(id) || !partition.updated_since_last_reset() {
        return false;
    }
    !partition.object_cells(id).iter().any(|&cell| {
        partition
            .shroud_cell(cell)
            .is_some_and(|c| c.status(player as usize) == CellShroudStatus::Clear)
    })
}

fn builder_player(sim: &SimContext, builder: Option<ObjectSlot>) -> Option<PlayerIndex> {
    let object = sim.world.objects.get(builder?)?;
    sim.controlling_player(object.team_id)
}

fn resident_ai(sim: &SimContext, slot: ObjectSlot) -> Option<&AiUpdate> {
    let module = sim.world.objects.get(slot)?.ai_slot?;
    sim.world
        .modules
        .payload(module)?
        .as_any()?
        .downcast_ref::<AiUpdate>()
}

/// `getAI() && getAI()->isBusy()`.
fn ai_is_busy(sim: &SimContext, slot: ObjectSlot) -> bool {
    resident_ai(sim, slot).is_some_and(|ai| ai.machine.current_state_id() == state_id::BUSY)
}

fn is_undetected_stealth(sim: &SimContext, slot: ObjectSlot) -> bool {
    sim.world.objects.get(slot).is_some_and(|o| {
        let has = |s: ObjectStatusType| o.status.test(s.as_i32()) != FALSE;
        has(ObjectStatusType::Stealthed)
            && !has(ObjectStatusType::Detected)
            && !has(ObjectStatusType::Disguised)
    })
}

/// `BuildAssistant::isLocationClearOfObjects`. The client's faction bibs are left
/// out.
fn is_location_clear_of_objects(
    sim: &SimContext,
    query: &PlacementQuery<'_>,
    build: &Planned,
) -> LegalBuildCode {
    use legal_options::*;
    let PlacementQuery {
        pos,
        angle,
        options,
        builder,
        ..
    } = *query;
    let only_check_enemies = options == NO_ENEMY_OBJECT_OVERLAP;
    let kind = |slot, k| sim.object_is_kind_of(slot, k) != FALSE;
    for them in sim.find_potential_collisions(pos, &build.geometry, angle, FALSE) {
        let mut feedback = true;
        let rel = builder.map_or(Relationship::Neutral, |b| sim.player_relationship(b, them));
        if options & IGNORE_STEALTHED != 0
            && rel != Relationship::Allies
            && is_undetected_stealth(sim, them)
        {
            if options & FAIL_STEALTHED_WITHOUT_FEEDBACK != 0 {
                feedback = false;
            } else {
                continue;
            }
        }
        if is_removable_for_construction(sim, them)
            || kind(them, KindOfType::Mine)
            || kind(them, KindOfType::Inert)
        {
            continue;
        }
        let immobile = kind(them, KindOfType::Immobile);
        if immobile && only_check_enemies && builder.is_some() && rel != Relationship::Enemies {
            continue;
        }
        if !cfg!(feature = "retail-crc")
            && builder_player(sim, builder)
                .is_some_and(|player| is_fogged_or_shrouded(sim, them, player))
        {
            return LegalBuildCode::Shroud;
        }
        let object = sim.world.objects.get(them);
        let using_ability = object.is_some_and(|o| {
            o.status.test(ObjectStatusType::IsUsingAbility.as_i32()) != FALSE
        });
        if rel == Relationship::Allies && (using_ability || ai_is_busy(sim, them)) {
            return LegalBuildCode::ObjectsInTheWay;
        }
        let disabled = object.is_some_and(|o| o.is_disabled() != FALSE);
        if immobile || disabled || (builder.is_some() && rel == Relationship::Enemies) {
            return if feedback {
                LegalBuildCode::ObjectsInTheWay
            } else {
                LegalBuildCode::GenericFailure
            };
        }
    }
    if only_check_enemies {
        return LegalBuildCode::Ok;
    }
    exit_areas_clear(sim, query, build)
}

/// Where a factory exit rectangle of width `width` lies: past the front edge of a
/// building of major radius `major`.
fn exit_area(
    pos: &Coord3D,
    angle: Real,
    major: Real,
    width: Real,
    geometry: GeometryInfo,
) -> Option<CollideInfo> {
    (width > 0.0).then(|| {
        let mut at = *pos;
        let c = gm_cosf(angle);
        let s = gm_sinf(angle);
        let offset = major + width / 2.0;
        at.x += c * offset;
        at.y += s * offset;
        CollideInfo {
            pos: at,
            geometry,
            angle,
        }
    })
}

/// The footprint widened by the extra bib width. A box widens its minor radius by
/// `minor_extra`, which for the other building is also the new building's width.
fn bib_bounds(geometry: &GeometryInfo, extra: Real, minor_extra: Real) -> GeometryInfo {
    let mut bounds = geometry.clone();
    bounds.set_major_radius(bounds.get_major_radius() + extra);
    if bounds.get_geom_type() != GeometryType::Box {
        let major = bounds.get_major_radius();
        bounds.set(GeometryType::Box, FALSE, 40.0, major, major);
    } else {
        bounds.set_minor_radius(bounds.get_minor_radius() + minor_extra);
    }
    bounds
}

/// The second half of `isLocationClearOfObjects`: no structure nearby may overlap
/// the building, its factory exit or theirs.
fn exit_areas_clear(
    sim: &SimContext,
    query: &PlacementQuery<'_>,
    build: &Planned,
) -> LegalBuildCode {
    use legal_options::IGNORE_STEALTHED;
    let PlacementQuery {
        pos,
        angle,
        options,
        builder,
        skirmish_ai,
        ..
    } = *query;
    let range = 2.0 * (build.geometry.get_major_radius() + build.geometry.get_minor_radius());
    let mut my_exit_width = build.factory_exit_width;
    let mut my_extra_width = build.factory_extra_bib_width;
    // The skirmish AI keeps a gap so it does not build itself into a corner.
    if skirmish_ai && my_extra_width < 3.0 * PATHFIND_CELL_SIZE_F {
        my_extra_width = 3.0 * PATHFIND_CELL_SIZE_F;
        my_exit_width -= my_extra_width;
        if my_exit_width < 0.0 {
            my_exit_width = 0.0;
        }
    }
    let mine = CollideInfo {
        pos: *pos,
        geometry: bib_bounds(&build.geometry, my_extra_width, my_extra_width),
        angle,
    };
    let mut my_exit_geometry = build.geometry.clone();
    if my_exit_geometry.get_geom_type() != GeometryType::Box {
        my_exit_geometry.set_minor_radius(my_exit_geometry.get_major_radius());
    }
    my_exit_geometry.set_major_radius(my_exit_width / 2.0);
    let my_exit = exit_area(
        pos,
        angle,
        build.geometry.get_major_radius(),
        my_exit_width,
        my_exit_geometry,
    );

    let nearby = sim.search_partition(
        QueryCenter::Position(*pos),
        range,
        DistanceCalculationType::FromBoundingSphere2d,
    );
    for them in nearby {
        if sim.object_is_kind_of(them, KindOfType::Structure) == FALSE {
            continue;
        }
        if options & IGNORE_STEALTHED != 0
            && builder.map_or(Relationship::Neutral, |b| sim.player_relationship(b, them))
                != Relationship::Allies
            && is_undetected_stealth(sim, them)
        {
            continue;
        }
        if is_removable_for_construction(sim, them) {
            continue;
        }
        let Some(object) = sim.world.objects.get(them) else {
            continue;
        };
        let (his_exit_width, his_extra_width) = object
            .thing
            .template_override()
            .get_final(&sim.rules.thing_factory)
            .map_or((0.0, 0.0), |t| {
                (t.get_factory_exit_width(), t.get_factory_extra_bib_width())
            });
        let his_pos = *object.thing.get_position();
        let his_angle = object.thing.get_orientation();
        let his = CollideInfo {
            pos: his_pos,
            geometry: bib_bounds(&object.geometry, his_extra_width, my_extra_width),
            angle: his_angle,
        };
        let mut his_exit_geometry = object.geometry.clone();
        his_exit_geometry.set_major_radius(his_exit_width / 2.0);
        if his_exit_geometry.get_geom_type() != GeometryType::Box {
            his_exit_geometry.set_minor_radius(object.geometry.get_major_radius());
        }
        let his_exit = exit_area(
            &his_pos,
            his_angle,
            object.geometry.get_major_radius(),
            his_exit_width,
            his_exit_geometry,
        );
        if geom_collides_with_geom(&his, &mine) {
            return LegalBuildCode::ObjectsInTheWay;
        }
        if my_exit.is_none()
            && his_exit.is_none()
            && his_extra_width == 0.0
            && my_extra_width == 0.0
        {
            continue;
        }
        if sim.object_is_kind_of(them, KindOfType::Immobile) == FALSE {
            continue;
        }
        // My exit against him, his exit against me, and the two exits.
        let overlaps = my_exit
            .as_ref()
            .is_some_and(|exit| geom_collides_with_geom(&his, exit))
            || his_exit
                .as_ref()
                .is_some_and(|exit| geom_collides_with_geom(exit, &mine))
            || my_exit
                .as_ref()
                .zip(his_exit.as_ref())
                .is_some_and(|(my, theirs)| geom_collides_with_geom(theirs, my));
        if overlaps {
            let shrouded = builder_player(sim, builder)
                .is_some_and(|player| is_fogged_or_shrouded(sim, them, player));
            return if shrouded {
                LegalBuildCode::Shroud
            } else {
                LegalBuildCode::ObjectsInTheWay
            };
        }
    }
    LegalBuildCode::Ok
}

/// The `SampleBuildData` of the footprint samples.
struct Footprint {
    restricted: bool,
    hi_z: Real,
    lo_z: Real,
    map: Region3D,
}

impl Footprint {
    /// `checkSampleBuildLocation`. Terrain types flagged `RestrictConstruction`
    /// are not looked up: the shipped data has none.
    fn sample(&mut self, sim: &SimContext, at: &Coord3D) {
        let cell_x = gm_floorf(at.x / PATHFIND_CELL_SIZE_F) as Int;
        let cell_y = gm_floorf(at.y / PATHFIND_CELL_SIZE_F) as Int;
        let cell = sim
            .world
            .pathfinder
            .as_deref()
            .and_then(|p| p.cell_type(PathfindLayerEnum::Ground, cell_x, cell_y));
        if matches!(
            cell,
            None | Some(CellType::Water | CellType::Cliff | CellType::Impassable)
        ) {
            self.restricted = true;
        }
        if at.z < self.lo_z {
            self.lo_z = at.z;
        }
        if at.z > self.hi_z {
            self.hi_z = at.z;
        }
        let border = sim.rules.global_data.min_dist_from_edge_of_map_for_build;
        if border > 0.0
            && (at.x < self.map.lo.x + border
                || at.x > self.map.hi.x - border
                || at.y < self.map.lo.y + border
                || at.y > self.map.hi.y - border)
        {
            self.restricted = true;
        }
    }
}

/// `BuildAssistant::iterateFootprint` with `checkSampleBuildLocation`.
fn sample_footprint(
    sim: &SimContext,
    geometry: &GeometryInfo,
    angle: Real,
    pos: &Coord3D,
    resolution: Real,
    data: &mut Footprint,
) {
    let mut transform = Matrix3D::identity();
    transform.rows[0][3] += pos.x;
    transform.rows[1][3] += pos.y;
    transform.rows[2][3] += pos.z;
    transform.rotate_z(angle);

    let circular = geometry.get_geom_type() != GeometryType::Box;
    let (half_height, half_width) = if circular {
        let radius = geometry.get_bounding_circle_radius();
        (radius, radius)
    } else {
        (geometry.get_minor_radius(), geometry.get_major_radius())
    };
    let mut y = -half_height;
    while y < half_height + resolution {
        if y > half_height {
            y = half_height;
        }
        let mut x = -half_width;
        while x < half_width + resolution {
            if x > half_width {
                x = half_width;
            }
            let local = Coord3D::new(x, y, sim.terrain.get_ground_height(x, y, None));
            let v = Matrix3D::transform_vector(&transform, &local);
            // A circle takes only the points within it.
            let outside = circular && {
                let dx = v.x - pos.x;
                let dy = v.y - pos.y;
                gm_sqrtf(dx * dx + dy * dy) > half_width
            };
            if !outside {
                let z = sim.terrain.get_ground_height(v.x, v.y, None);
                data.sample(sim, &Coord3D::new(v.x, v.y, z));
            }
            x += resolution;
        }
        y += resolution;
    }
}

/// `AIUpdateInterface::isQuickPathAvailable`, which asks
/// `clientSafeQuickDoesPathExistForUI` in Zero Hour; no without an AI.
pub(crate) fn quick_path_available(sim: &SimContext, slot: ObjectSlot, to: &Coord3D) -> bool {
    let (Some(ai), Some(object)) = (resident_ai(sim, slot), sim.world.objects.get(slot)) else {
        return false;
    };
    let surfaces = ai.locomotor_set.get_valid_surfaces();
    sim.world.pathfinder.as_deref().is_some_and(|p| {
        p.quick_path_exists_for_ui(sim.terrain(), surfaces, object.thing.get_position(), to)
    })
}

/// `clientSafeQuickDoesPathExist` from where the unit stands; no without an AI. It
/// is stricter than [`quick_path_available`].
pub(crate) fn quick_path_from_unit(sim: &SimContext, slot: ObjectSlot, to: &Coord3D) -> bool {
    let (Some(ai), Some(object)) = (resident_ai(sim, slot), sim.world.objects.get(slot)) else {
        return false;
    };
    let surfaces = ai.locomotor_set.get_valid_surfaces();
    sim.world.pathfinder.as_deref().is_some_and(|p| {
        p.quick_path_exists(sim.terrain(), surfaces, object.thing.get_position(), to)
    })
}

/// `BuildAssistant::isLocationLegalToBuild`.
pub fn is_location_legal_to_build(sim: &SimContext, query: &PlacementQuery<'_>) -> LegalBuildCode {
    use legal_options::*;
    let PlacementQuery {
        pos,
        angle,
        options,
        builder,
        pathfind_extent: extent,
        ..
    } = *query;
    // Never off the map, whatever the options.
    if !(extent.lo.x < pos.x && pos.x < extent.hi.x && extent.lo.y < pos.y && pos.y < extent.hi.y) {
        return LegalBuildCode::RestrictedTerrain;
    }
    if options & SHROUD_REVEALED != 0 {
        let partition = &sim.world.partition;
        let (x, y) = partition.world_to_cell(pos.x, pos.y);
        let player = builder_player(sim, builder).unwrap_or(-1);
        if partition.shroud_status(player, x, y) != CellShroudStatus::Clear {
            return LegalBuildCode::Shroud;
        }
    }
    let Some(build) = sim
        .rules
        .thing_factory
        .find_by_template_id_final(query.what.0 as u16)
        .map(|t| Planned {
            geometry: t.get_template_geometry_info().clone(),
            factory_exit_width: t.get_factory_exit_width(),
            factory_extra_bib_width: t.get_factory_extra_bib_width(),
            near_supplies_forbidden: t.is_kind_of(KindOfType::CannotBuildNearSupplies) != FALSE,
        })
    else {
        return LegalBuildCode::GenericFailure;
    };
    // Both overlap options run the same check with all the options.
    for overlap in [NO_OBJECT_OVERLAP, NO_ENEMY_OBJECT_OVERLAP] {
        if options & overlap != 0 {
            let code = is_location_clear_of_objects(sim, query, &build);
            if code != LegalBuildCode::Ok {
                return code;
            }
        }
    }
    let border = sim.rules.global_data.supply_build_border;
    if build.near_supplies_forbidden && border > 0.0 {
        let range = build.geometry.get_bounding_circle_radius() + border * 2.0;
        let supply = sim.closest_object_to_position(
            pos,
            range,
            DistanceCalculationType::FromBoundingSphere2d,
            &mut |s| sim.object_is_kind_of(s, KindOfType::SupplySource) != FALSE,
        );
        if let Some(object) = supply.and_then(|s| sim.world.objects.get(s)) {
            let mut expanded = object.geometry.clone();
            expanded.expand_footprint(border);
            let mine = CollideInfo {
                pos: *pos,
                geometry: build.geometry.clone(),
                angle,
            };
            let theirs = CollideInfo {
                pos: *object.thing.get_position(),
                geometry: expanded,
                angle: object.thing.get_orientation(),
            };
            if geom_collides_with_geom(&mine, &theirs) {
                return LegalBuildCode::TooCloseToSupplies;
            }
        }
    }
    if options & CLEAR_PATH != 0 {
        let walker = builder.filter(|&b| sim.object_is_kind_of(b, KindOfType::Immobile) == FALSE);
        if walker.is_some_and(|b| !quick_path_available(sim, b, pos)) {
            return LegalBuildCode::NoClearPath;
        }
    }
    if options & TERRAIN_RESTRICTIONS != 0 {
        if sim.terrain().get_layer_for_destination(pos) != PathfindLayerEnum::Ground {
            return LegalBuildCode::RestrictedTerrain;
        }
        let map = sim
            .terrain
            .terrain_logic()
            .map_or_else(Region3D::default, |t| t.get_extent());
        let mut data = Footprint {
            restricted: false,
            hi_z: map.lo.z,
            lo_z: map.hi.z,
            map,
        };
        let allowed = sim.rules.global_data.allowed_height_variation_for_building;
        // A coarse pass at three times the resolution, then a full one.
        for step in [3.0 * MAP_XY_FACTOR, MAP_XY_FACTOR] {
            sample_footprint(sim, &build.geometry, angle, pos, step, &mut data);
            if data.restricted {
                return LegalBuildCode::RestrictedTerrain;
            }
            if data.hi_z - data.lo_z > allowed {
                return LegalBuildCode::NotFlatEnough;
            }
        }
    }
    LegalBuildCode::Ok
}

/// `FRAMES_TO_ALLOW_SCAFFOLD` and `TOTAL_FRAMES_TO_SELL_OBJECT`.
const FRAMES_TO_ALLOW_SCAFFOLD: Real = 30.0 * 1.5;
const TOTAL_FRAMES_TO_SELL_OBJECT: Real = 30.0 * 3.0;

/// `ObjectSellInfo`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObjectSellInfo {
    pub id: ObjectId,
    pub sell_frame: UnsignedInt,
}

/// `Player::sellEverythingUnderTheSun`.
pub fn sell_everything(sim: &mut SimContext, player: PlayerIndex) {
    for slot in sim.player_object_slots(player) {
        let wanted = FACTION_STRUCTURE_KINDS
            .iter()
            .chain(&[KindOfType::CommandCenter, KindOfType::FsPower])
            .any(|&kind| sim.object_is_kind_of(slot, kind) != FALSE);
        if let Some(id) = sim.world.objects.id_of(slot).filter(|_| wanted) {
            sell_object(sim, id);
        }
    }
}

/// `BuildAssistant::sellObject`.
pub fn sell_object(sim: &mut SimContext, id: ObjectId) {
    let Some(slot) = sim.find_object(id) else {
        return;
    };
    if sim.object_is_kind_of(slot, KindOfType::Structure) == FALSE
        || sim.world.sell_list.iter().any(|info| info.id == id)
    {
        return;
    }
    sim.set_object_construction_percent(slot, 99.9);
    // `push_front`.
    let sell_frame = sim.world.frame;
    sim.world
        .sell_list
        .insert(0, ObjectSellInfo { id, sell_frame });
    sim.set_model_condition_state(slot, ModelConditionFlagType::PartiallyConstructed);
    sim.set_model_condition_state(slot, ModelConditionFlagType::ActivelyBeingConstructed);
    // The reference's two orders of the status and the deselection.
    if cfg!(feature = "retail-crc") {
        set_sold_status(sim, slot);
    }
    sim.deselect_object(slot, UnsignedShort::MAX, TRUE);
    if !cfg!(feature = "retail-crc") {
        set_sold_status(sim, slot);
    }
    let _ = sim.with_production(slot, |production, sim, ctx| {
        production.cancel_and_refund_all_production(sim, ctx)
    });
    sim.with_contain(slot, &mut |module, sim, ctx| {
        if let Some(contain) = module.as_contain_mut() {
            contain.on_selling(sim, ctx);
        }
    });
    if sim.object_has_ai(slot) != FALSE {
        sim.ai_idle(slot, CommandSourceType::FromAi);
    }
    sim.with_parking_place(slot, &mut |parking, sim, ctx| {
        parking.kill_all_parked_units(sim, ctx)
    });
    // The structure's mines go at once.
    let objects: Vec<ObjectSlot> = sim.world.objects.world_iter().collect();
    for mine in objects {
        if sim.object_is_kind_of(mine, KindOfType::Mine) != FALSE
            && sim.object(mine).is_some_and(|o| o.producer_id == id)
        {
            sim.destroy_object(mine);
        }
    }
}

fn set_sold_status(sim: &mut SimContext, slot: ObjectSlot) {
    sim.set_status(slot, ObjectStatusType::Unselectable);
    sim.set_status(slot, ObjectStatusType::Sold);
}

/// `BuildAssistant::update`: the sell list.
pub fn update_sell_list(sim: &mut SimContext) {
    let mut at = 0;
    while let Some(&ObjectSellInfo { id, sell_frame }) = sim.world.sell_list.get(at) {
        let Some(slot) = sim.find_object(id) else {
            sim.world.sell_list.remove(at);
            continue;
        };
        let elapsed = sim.world.frame.wrapping_sub(sell_frame);
        if elapsed as Real >= FRAMES_TO_ALLOW_SCAFFOLD {
            let previous = construction_percent(sim, slot);
            sim.set_object_construction_percent(
                slot,
                previous - (100.0 / TOTAL_FRAMES_TO_SELL_OBJECT),
            );
            if previous > 0.0 && construction_percent(sim, slot) <= 0.0 {
                let mut clear = ModelConditionFlags::new();
                clear.set(ModelConditionFlagType::PartiallyConstructed as Int, 1);
                clear.set(ModelConditionFlagType::ActivelyBeingConstructed as Int, 1);
                let mut set = ModelConditionFlags::new();
                set.set(ModelConditionFlagType::Sold as Int, 1);
                sim.clear_and_set_model_condition_flags(slot, &clear, &set);
            }
        }
        // Kept a while below zero, for the scaffold to sink.
        if construction_percent(sim, slot) > -50.0 {
            at += 1;
            continue;
        }
        refund_sold_object(sim, slot);
        let _ = sim.with_production(slot, |production, sim, ctx| {
            production.cancel_and_refund_all_production(sim, ctx)
        });
        sim.destroy_object(slot);
        sim.world.sell_list.remove(at);
    }
}

fn construction_percent(sim: &SimContext, slot: ObjectSlot) -> Real {
    sim.object(slot).map_or(0.0, |o| o.construction_percent)
}

fn refund_sold_object(sim: &mut SimContext, slot: ObjectSlot) {
    let Some((team, template)) = sim
        .object(slot)
        .map(|o| o.team_id)
        .zip(sim.object_template_id(slot))
    else {
        return;
    };
    let refund = sim
        .rules
        .thing_factory
        .find_by_template_id_final(template.0 as UnsignedShort)
        .map_or(0, |t| t.get_refund_value());
    let value = if refund != 0 {
        refund as UnsignedInt
    } else {
        let cost = sim.unit_cost_for(team, template);
        (cost as Real * sim.rules.global_data.sell_percentage) as UnsignedInt
    };
    sim.deposit_player_money(team, value, FALSE);
}

/// `BuildAssistant::buildTiledLocations`: where the objects of a line build stand, from `start`
/// toward `end`, `tiling_size` apart. The first is at `start`; the chain stops at the first
/// place that is not legal, and has at most `max_tiles` places (at least the first one).
pub fn build_tiled_locations(
    sim: &SimContext,
    what: ThingTemplateId,
    angle: Real,
    start: &Coord3D,
    end: &Coord3D,
    tiling_size: Real,
    max_tiles: Int,
    builder: Option<ObjectSlot>,
    pathfind_extent: &Region3D,
) -> Vec<Coord3D> {
    use legal_options::*;
    let mut placement = Coord3D::new(end.x - start.x, end.y - start.y, 0.0);
    let length = placement.length();
    let mut tiles_needed = (length / tiling_size) as Int + 1;
    if tiles_needed > max_tiles {
        tiles_needed = max_tiles;
    }
    let mut positions = vec![*start];
    placement.normalize();
    for i in 1..tiles_needed {
        let mut pos = Coord3D::new(
            placement.x * (tiling_size * i as Real) + start.x,
            placement.y * (tiling_size * i as Real) + start.y,
            0.0,
        );
        pos.z = sim.terrain.get_ground_height(pos.x, pos.y, None);
        let query = PlacementQuery {
            pos: &pos,
            what,
            angle,
            options: USE_QUICK_PATHFIND
                | TERRAIN_RESTRICTIONS
                | CLEAR_PATH
                | NO_OBJECT_OVERLAP
                | SHROUD_REVEALED,
            builder,
            skirmish_ai: false,
            pathfind_extent,
        };
        if is_location_legal_to_build(sim, &query) != LegalBuildCode::Ok {
            break;
        }
        positions.push(pos);
    }
    positions
}
