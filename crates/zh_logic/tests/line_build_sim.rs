//! A line build (`MSG_DOZER_CONSTRUCT_LINE`, `BuildAssistant::buildObjectLineNow`) makes a row
//! of finished structures from the start toward the end, as many as the global data allow and
//! as far as the places stay legal. The reference's own `buildObjectNow` makes them at once
//! (`isDozer && !isLineBuildTemplate` is the only case that sends the dozer to build), with the
//! order's builder as each one's producer. The reference clears no `UNDER_CONSTRUCTION` status
//! on that path (`Player::onStructureConstructionComplete` does not either), so none is cleared
//! here.
//!
//! No retail command set carries a line template: the walls, the moat, the burning barricade
//! and the checkpoint (`KINDOF_LINE_BUILD`) have construct buttons
//! (`Command_ConstructAmericaWall`, ...), but no object's command set holds them, so the
//! orders come from scripts and campaign command sets. The world here is synthetic.

use zh_common::ini::{IniLoadType, IniReader};
use zh_common::io::recorder::{ReplayArg, ReplayCommand};
use zh_common::math::{Coord3D, Matrix3D, Region3D};
use zh_common::types::{Bool, Int, Real, TeamId, FALSE, TRUE};
use zh_logic::arena::ObjectSlot;
use zh_logic::combat::locomotor::LocomotorTemplate;
use zh_logic::gamelogic::command_target::{
    dispatch_command, CommandState, MSG_DOZER_CONSTRUCT, MSG_DOZER_CONSTRUCT_LINE,
};
use zh_logic::gamelogic::frame::{run_frame, NoFrameSeams};
use zh_logic::object::thing::ThingTerrainAccess;
use zh_logic::pathfinder::pathfind_constants::PathfindLayerEnum;
use zh_logic::player::build_assistant::build_object_line_now;
use zh_logic::rules::command_set::{CommandButton, CommandButtonType};
use zh_logic::rules::object_status_types::ObjectStatusType;
use zh_logic::sim::{SimApi, SimContext, SimView};
use zh_logic::terrain::TerrainLogic;

/// Flat, open ground 300 across.
struct Terrain {
    map: TerrainLogic,
}

impl ThingTerrainAccess for Terrain {
    fn terrain_logic(&self) -> Option<&TerrainLogic> {
        Some(&self.map)
    }
    fn get_ground_height(&self, _x: Real, _y: Real, normal: Option<&mut Coord3D>) -> Real {
        if let Some(normal) = normal {
            *normal = Coord3D::new(0.0, 0.0, 1.0);
        }
        0.0
    }
    fn align_on_terrain(
        &self,
        angle: Real,
        pos: &Coord3D,
        stick_to_ground: Bool,
        mtx: &mut Matrix3D,
    ) -> PathfindLayerEnum {
        zh_logic::sim::FlatTerrain.align_on_terrain(angle, pos, stick_to_ground, mtx)
    }
    fn is_cliff_cell(&self, _x: Real, _y: Real) -> Bool {
        FALSE
    }
    fn is_underwater(
        &self,
        _x: Real,
        _y: Real,
        water_z: Option<&mut Real>,
        terrain_z: Option<&mut Real>,
    ) -> Bool {
        if let Some(z) = water_z {
            *z = 0.0;
        }
        if let Some(z) = terrain_z {
            *z = 0.0;
        }
        FALSE
    }
    fn playable_extent(&self) -> Option<Region3D> {
        Some(Region3D {
            lo: Coord3D::new(0.0, 0.0, 0.0),
            hi: Coord3D::new(300.0, 300.0, 100.0),
        })
    }
}

const TEAM: TeamId = TeamId(1);
const PLAYER: Int = 1;

fn world() -> SimContext {
    let mut sim = SimContext::new();
    let mut wheels = LocomotorTemplate::new();
    wheels
        .parse_ini_block(
            "Locomotor Wheels\n  Surfaces = GROUND\n  Appearance = TREADS\n  Speed = 60\n  \
             TurnRate = 360\n  Acceleration = 120\n  Braking = 120\nEnd\n",
        )
        .expect("locomotor");
    wheels.name = "Wheels".to_owned();
    sim.rules.locomotor_store.add_template(wheels);
    let ini = "Object Dozer\n  KindOf = VEHICLE DOZER SELECTABLE\n  Geometry = CYLINDER\n  \
         GeometryMajorRadius = 6.0\n  GeometryHeight = 8.0\n  \
         Body = ActiveBody ModuleTag_Body\n    MaxHealth = 100\n    InitialHealth = 100\n  End\n  \
         Behavior = PhysicsBehavior ModuleTag_Phys\n    Mass = 5\n  End\n  \
         Behavior = DozerAIUpdate ModuleTag_AI\n    RepairHealthPercentPerSecond = 20%\n    \
         BoredTime = 2000\n    BoredRange = 120\n  End\n  \
         Locomotor = SET_NORMAL Wheels\nEnd\n\
         Object Wall\n  KindOf = STRUCTURE IMMOBILE LINEBUILD\n  Geometry = BOX\n  \
         GeometryMajorRadius = 10.0\n  GeometryMinorRadius = 4.0\n  GeometryHeight = 10.0\n  \
         GeometryIsSmall = No\n  BuildTime = 3.0\n  VisionRange = 50.0\n  \
         Body = ActiveBody ModuleTag_Body\n    MaxHealth = 200\n    InitialHealth = 200\n  End\n\
         End\n\
         Object Tower\n  KindOf = STRUCTURE IMMOBILE\n  Geometry = CYLINDER\n  \
         GeometryMajorRadius = 6.0\n  GeometryHeight = 10.0\n  \
         Body = ActiveBody ModuleTag_Body\n    MaxHealth = 200\n    InitialHealth = 200\n  End\n\
         End\n";
    let mut reader = IniReader::new("object.ini", ini.as_bytes(), IniLoadType::Overwrite);
    sim.rules
        .load_thing_templates_from_ini(&mut reader)
        .expect("templates");
    sim.rules.command_sets.insert(
        "DozerSet",
        vec![CommandButton {
            command: CommandButtonType::DozerConstruct,
            object: "Wall".to_owned(),
            upgrade: String::new(),
        }],
    );
    sim.rules.global_data.gravity = -1.0;
    sim.rules.global_data.partition_cell_size = 20.0;
    sim.rules.global_data.max_line_build_objects = 10;
    let extent = Region3D {
        lo: Coord3D::new(0.0, 0.0, 0.0),
        hi: Coord3D::new(300.0, 300.0, 100.0),
    };
    let mut map = TerrainLogic::new();
    map.set_synthetic_bounds(30, 30, 100.0);
    sim.terrain = Box::new(Terrain { map });
    sim.init_partition(20.0, extent);
    sim.new_pathfind_map(&extent, 0.0);
    sim.world.team_players.insert(TEAM, PLAYER);
    sim.world.player_default_teams.insert(PLAYER, TEAM);
    sim.world.set_team_human(TEAM, TRUE);
    sim.world
        .set_player_relation(PLAYER, PLAYER, zh_common::types::Relationship::Allies);
    sim
}

fn spawn(sim: &mut SimContext, name: &str, x: Real, y: Real) -> ObjectSlot {
    let template = sim.rules.thing_factory.find_template_id(name).expect(name);
    let slot = sim.spawn_object(template, TEAM, Coord3D::new(x, y, 0.0), 0.0);
    if name == "Dozer" {
        sim.world
            .objects
            .get_mut(slot)
            .expect("dozer")
            .command_set_override = "DozerSet".into();
    }
    if name == "Tower" {
        sim.add_object_to_pathfind_map(slot);
    }
    slot
}

/// The finished walls, from the west.
fn walls(sim: &SimContext) -> Vec<(Real, Real, bool)> {
    let mut out: Vec<(Real, Real, bool)> = (1..sim.world.next_object_id)
        .filter_map(|raw| {
            let rec = sim
                .world
                .objects
                .slot_by_id(zh_common::types::ObjectId(raw))
                .and_then(|s| sim.world.objects.get(s))?;
            if rec.thing.get_template(&sim.rules.thing_factory).get_name() != "Wall" {
                return None;
            }
            let p = rec.thing.get_position();
            let building = rec
                .status
                .test(ObjectStatusType::UnderConstruction.as_i32())
                != 0;
            Some((p.x, p.y, building))
        })
        .collect();
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

fn wall_id(sim: &SimContext) -> i32 {
    sim.rules
        .thing_factory
        .find_template_id("Wall")
        .expect("Wall")
        .0 as i32
}

#[test]
fn a_line_build_makes_walls_end_to_end_with_the_dozer_as_producer() {
    let mut sim = world();
    sim.reveal_map_for_player_permanently(TEAM);
    let dozer = spawn(&mut sim, "Dozer", 60.0, 100.0);
    let wall = zh_logic::arena::ThingTemplateId(wall_id(&sim) as u32);
    let mut unported = Default::default();
    let made = build_object_line_now(
        &mut sim,
        &mut unported,
        dozer,
        wall,
        &Coord3D::new(60.0, 150.0, 0.0),
        &Coord3D::new(120.0, 150.0, 0.0),
        0.0,
    );
    // 60 long, 20 apart: the start and three more.
    assert_eq!(made.len(), 4, "unported: {unported:?}");
    let row = walls(&sim);
    let xs: Vec<Real> = row.iter().map(|w| w.0).collect();
    assert_eq!(xs, vec![60.0, 80.0, 100.0, 120.0]);
    assert!(row.iter().all(|w| w.1 == 150.0), "on the line");
    let id = sim.object(dozer).expect("dozer").id;
    for slot in made {
        assert_eq!(sim.object(slot).expect("wall").producer_id, id);
    }
}

#[test]
fn the_row_is_cut_by_the_global_limit_and_by_the_first_place_that_is_not_legal() {
    let mut sim = world();
    sim.reveal_map_for_player_permanently(TEAM);
    let dozer = spawn(&mut sim, "Dozer", 60.0, 100.0);
    let wall = zh_logic::arena::ThingTemplateId(wall_id(&sim) as u32);
    let mut unported = Default::default();

    sim.rules.global_data.max_line_build_objects = 2;
    let made = build_object_line_now(
        &mut sim,
        &mut unported,
        dozer,
        wall,
        &Coord3D::new(60.0, 150.0, 0.0),
        &Coord3D::new(160.0, 150.0, 0.0),
        0.0,
    );
    assert_eq!(made.len(), 2, "MaxLineBuildObjects");

    // A tower stands where the fourth would; the chain stops at the first illegal place.
    sim.rules.global_data.max_line_build_objects = 10;
    spawn(&mut sim, "Tower", 160.0, 200.0);
    run_frame(&mut sim, &mut NoFrameSeams);
    let made = build_object_line_now(
        &mut sim,
        &mut unported,
        dozer,
        wall,
        &Coord3D::new(60.0, 200.0, 0.0),
        &Coord3D::new(220.0, 200.0, 0.0),
        0.0,
    );
    let xs: Vec<Real> = made
        .iter()
        .map(|&s| sim.object(s).expect("wall").thing.get_position().x)
        .collect();
    assert_eq!(
        xs,
        vec![60.0, 80.0, 100.0, 120.0, 140.0],
        "up to the wall before the tower"
    );
}

#[test]
fn the_line_order_of_the_selected_dozer_is_carried_out_and_a_single_order_of_a_line_template_is_made_at_once(
) {
    let mut sim = world();
    sim.reveal_map_for_player_permanently(TEAM);
    let dozer = spawn(&mut sim, "Dozer", 60.0, 100.0);
    let dozer_id = sim.object(dozer).expect("dozer").id;
    sim.world
        .player_squads
        .entry(PLAYER)
        .or_default()
        .selection
        .ids = vec![dozer_id.0 as u32];
    let mut state = CommandState {
        in_game: true,
        ..CommandState::default()
    };
    let template = wall_id(&sim);
    let line = ReplayCommand::new(MSG_DOZER_CONSTRUCT_LINE, PLAYER)
        .with(ReplayArg::integer(template))
        .with(ReplayArg::location(60.0, 150.0, 0.0))
        .with(ReplayArg::real(0.0))
        .with(ReplayArg::location(100.0, 150.0, 0.0));
    dispatch_command(&mut sim, &mut state, &line);
    let row = walls(&sim);
    assert_eq!(
        row.iter().map(|w| w.0).collect::<Vec<_>>(),
        vec![60.0, 80.0, 100.0],
        "not carried out: {:?}, unported: {:?}",
        state.not_carried_out,
        state.unported
    );

    // The single order of a line template is `buildObjectNow` too: made at once, not built.
    let single = ReplayCommand::new(MSG_DOZER_CONSTRUCT, PLAYER)
        .with(ReplayArg::integer(template))
        .with(ReplayArg::location(60.0, 250.0, 0.0))
        .with(ReplayArg::real(0.0));
    dispatch_command(&mut sim, &mut state, &single);
    let all = walls(&sim);
    assert_eq!(all.len(), 4, "one more wall: {all:?}");
}
