//! `WaveGuideUpdate` (`WaveGuideUpdate.cpp`) in a world with a waypoint path and a bridge:
//! the wave is disabled when made, orients along the path, topples and damages what it
//! reaches, floods a bridge (`TerrainLogic::deleteBridge`: the bridge, its towers and its
//! pathfind layer go) and ends at the last waypoint. Hand-made cases; the reference is
//! `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Source/GameLogic/Object/Update/WaveGuideUpdate.cpp`.

use zh_common::golden_json as json;
use zh_common::ini::IniLoadType;
use zh_common::math::{Coord3D, Matrix3D, Region3D};
use zh_common::types::{Bool, Int, Real, Relationship, TeamId, FALSE, TRUE};
use zh_logic::arena::ObjectSlot;
use zh_logic::combat::locomotor::LocomotorTemplate;
use zh_logic::gamelogic::frame::{run_frame as run_full_frame, NoFrameSeams};
use zh_logic::gamelogic::game_engine::GameDataLoader;
use zh_logic::modules::update::ai_update::AiUpdate;
use zh_logic::object::thing::ThingTerrainAccess;
use zh_logic::pathfinder::pathfind_constants::PathfindLayerEnum;
use zh_logic::pathfinder::Pathfinder;
use zh_logic::rules::disabled_types::DisabledType;
use zh_logic::rules::object_status_types::ObjectStatusType;
use zh_logic::sim::{SimApi, SimContext, SimView, SimWorld};
use zh_logic::terrain::TerrainLogic;

const GOLDEN: &str = include_str!("../../../docs/golden_vectors/PKT-260.json");
const NEUTRAL: TeamId = TeamId(1);
const TEAM_A: TeamId = TeamId(2);

const OBJECTS: &str = "
Object WG_Wave
  KindOf = IMMOBILE WAVEGUIDE
  Behavior = WaveGuideUpdate ModuleTag_Wave
    WaveDelay = 0
    YSize = 100
    LinearWaveSpacing = 25
    WaveBendMagnitude = 0
    WaterVelocity = 1.0
    PreferredHeight = 50
    ShorelineEffectDistance = 20
    DamageRadius = 60
    DamageAmount = 10
    ToppleForce = 0.5
    RandomSplashSoundFrequency = 100
    BridgeParticleAngleFudge = 0
  End
  Geometry = BOX
  GeometryMajorRadius = 5.0
  GeometryMinorRadius = 5.0
  GeometryHeight = 5.0
End
Object WG_Mover
  KindOf = WAVEGUIDE
  Behavior = PhysicsBehavior ModuleTag_Phys
    Mass = 5
  End
  Behavior = AIUpdateInterface ModuleTag_AI
  End
  Locomotor = SET_NORMAL WaveLoco
  Behavior = WaveGuideUpdate ModuleTag_Wave
    WaveDelay = 0
    YSize = 100
    LinearWaveSpacing = 25
    PreferredHeight = 50
    DamageRadius = 60
    DamageAmount = 10
    ToppleForce = 0.5
    RandomSplashSoundFrequency = 100
  End
  Geometry = CYLINDER
  GeometryMajorRadius = 5.0
  GeometryHeight = 5.0
End
Object WaterWaveBridge
  KindOf = IMMOBILE
  Geometry = BOX
  GeometryMajorRadius = 5.0
  GeometryMinorRadius = 5.0
  GeometryHeight = 5.0
End
Object WG_Victim
  KindOf = IMMOBILE
  Body = ActiveBody ModuleTag_Body
    MaxHealth = 100.0
    InitialHealth = 100.0
  End
  Geometry = CYLINDER
  GeometryMajorRadius = 4.0
  GeometryMinorRadius = 4.0
  GeometryHeight = 10.0
End
";

/// Flat ground at zero under the sim's bridges and waypoints.
struct FlatTerrain(TerrainLogic);

impl ThingTerrainAccess for FlatTerrain {
    fn terrain_logic(&self) -> Option<&TerrainLogic> {
        Some(&self.0)
    }
    fn terrain_logic_mut(&mut self) -> Option<&mut TerrainLogic> {
        Some(&mut self.0)
    }
    fn get_ground_height(&self, _x: Real, _y: Real, normal: Option<&mut Coord3D>) -> Real {
        if let Some(n) = normal {
            *n = Coord3D::new(0.0, 0.0, 1.0);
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
        self.0.align_on_terrain(angle, pos, stick_to_ground, mtx)
    }
    fn is_underwater(
        &self,
        _x: Real,
        _y: Real,
        _water_z: Option<&mut Real>,
        _terrain_z: Option<&mut Real>,
    ) -> Bool {
        FALSE
    }
    fn get_layer_for_destination(&self, pos: &Coord3D) -> PathfindLayerEnum {
        self.0.get_layer_for_destination(pos)
    }
    fn get_layer_height(
        &self,
        x: Real,
        y: Real,
        layer: PathfindLayerEnum,
        normal: Option<&mut Coord3D>,
        clip: Bool,
    ) -> Real {
        let mut normal = normal;
        let height = self.get_ground_height(x, y, normal.as_deref_mut());
        if layer == PathfindLayerEnum::Ground {
            return height;
        }
        let loc = Coord3D::new(x, y, height);
        match self.0.bridges().find_layer_at(&loc, layer, clip != FALSE) {
            Some(bridge) => height.max(bridge.geometry.height(&loc, normal)),
            None => height,
        }
    }
}

fn extent() -> Region3D {
    Region3D {
        lo: Coord3D::new(0.0, 0.0, 0.0),
        hi: Coord3D::new(600.0, 600.0, 100.0),
    }
}

/// A world with the waypoints `WaveGuide1` (100, 300) -> (500, 300) and the templates above.
/// `branch` gives the first waypoint a second link.
fn new_sim(branch: bool) -> SimContext {
    let golden = json::get_str(GOLDEN, "ini")
        .expect("ini")
        .replace("\\n", "\n");
    let mut loader = GameDataLoader::new();
    let mut locomotor = LocomotorTemplate::new();
    locomotor
        .parse_ini_block(
            "Locomotor WaveLoco\n  Surfaces = GROUND\n  Appearance = TREADS\n  Speed = 40\n  \
             TurnRate = 360\n  Acceleration = 120\n  Braking = 120\n  MinSpeed = 0\nEnd\n",
        )
        .expect("locomotor");
    locomotor.name = "WaveLoco".to_owned();
    loader.rules.locomotor_store.add_template(locomotor);
    loader.load_bytes(
        "wave.ini",
        format!("{golden}\n{OBJECTS}").as_bytes(),
        IniLoadType::Overwrite,
    );
    assert!(
        loader.report.failures.is_empty(),
        "{:?}",
        loader.report.failures
    );
    let mut sim = SimContext::new();
    sim.rules = loader.rules;
    sim.world = SimWorld::new();
    let w = &mut sim.world;
    for (player, team) in [NEUTRAL, TEAM_A].into_iter().enumerate() {
        w.team_players.insert(team, player as Int);
        w.player_default_teams.insert(player as Int, team);
    }
    w.team_is_neutral.insert(NEUTRAL, TRUE);
    w.neutral_team_id = NEUTRAL;
    w.local_player_index = 1;
    for i in 0..2 {
        for j in 0..2 {
            let rel = if i == j {
                Relationship::Allies
            } else {
                Relationship::Neutral
            };
            w.set_player_relation(i, j, rel);
        }
    }
    w.frame = 10;
    w.next_object_id = 1;
    w.rng.init_random_with_seed(7);
    let mut terrain = TerrainLogic::new();
    let labels = [String::new(), String::new(), String::new()];
    terrain.push_waypoint_for_test(
        1,
        "WaveGuide1",
        Coord3D::new(100.0, 300.0, 0.0),
        labels.clone(),
    );
    terrain.push_waypoint_for_test(
        2,
        "WaveEnd",
        Coord3D::new(500.0, 300.0, 0.0),
        labels.clone(),
    );
    terrain.add_waypoint_link_for_test(1, 2);
    if branch {
        terrain.push_waypoint_for_test(3, "Side", Coord3D::new(100.0, 400.0, 0.0), labels);
        terrain.add_waypoint_link_for_test(1, 3);
    }
    sim.terrain = Box::new(FlatTerrain(terrain));
    sim.init_partition(20.0, extent());
    sim.world.pathfinder = Some(Box::new(Pathfinder::new(0.0)));
    sim
}

fn make(sim: &mut SimContext, name: &str, x: Real, y: Real) -> ObjectSlot {
    let template = sim
        .rules
        .thing_factory
        .find_template_id(name)
        .unwrap_or_else(|| panic!("no template {name}"));
    let slot = sim.factory_new_object(template, TEAM_A);
    sim.set_object_position(slot, &Coord3D::new(x, y, 0.0));
    sim.set_object_orientation(slot, 0.0);
    slot
}

fn run_frame(sim: &mut SimContext) {
    sim.step_sleepy_updates();
    sim.update_partition();
    sim.process_destroy_list();
    sim.world.frame += 1;
}

fn alive(sim: &SimContext, slot: ObjectSlot) -> bool {
    sim.object(slot).is_some_and(|o| !o.is_destroyed())
}

fn wet(sim: &SimContext, slot: ObjectSlot) -> bool {
    sim.object(slot)
        .is_some_and(|o| o.status.test(ObjectStatusType::Wet.as_i32()) != FALSE)
}

fn count_of(sim: &SimContext, name: &str) -> usize {
    sim.world
        .objects
        .world_iter()
        .filter(|&s| {
            let rec = sim.world.objects.get(s).expect("object");
            !rec.is_destroyed()
                && rec
                    .thing
                    .template_override()
                    .get_final(&sim.rules.thing_factory)
                    .is_some_and(|t| t.get_name() == name)
        })
        .count()
}

/// The wave is made disabled, and a script enables it.
fn enable(sim: &mut SimContext, wave: ObjectSlot) {
    run_frame(sim);
    assert!(sim.object(wave).expect("wave").is_disabled() != FALSE);
    sim.clear_disabled(wave, DisabledType::Default);
}

#[test]
fn the_wave_waits_disabled_and_leaves_things_out_of_its_damage_radius_alone() {
    let mut sim = new_sim(false);
    let wave = make(&mut sim, "WG_Wave", 250.0, 300.0);
    let ahead = make(&mut sim, "WG_Victim", 330.0, 300.0);
    sim.update_partition();
    enable(&mut sim, wave);
    for _ in 0..3 {
        run_frame(&mut sim);
    }
    // The path runs east.
    assert_eq!(sim.object(wave).expect("wave").thing.get_orientation(), 0.0);
    assert!(!wet(&sim, ahead));
    assert!(alive(&sim, wave));
}

#[test]
fn the_wave_wets_topples_and_damages_what_it_passed_once() {
    let mut sim = new_sim(false);
    let wave = make(&mut sim, "WG_Wave", 250.0, 300.0);
    let behind = make(&mut sim, "WG_Victim", 230.0, 300.0);
    sim.update_partition();
    enable(&mut sim, wave);
    run_frame(&mut sim);
    assert_eq!(sim.object_health(behind), 90.0, "10 points of water damage");
    assert!(wet(&sim, behind));
    // Wet things are not hit again.
    for _ in 0..3 {
        run_frame(&mut sim);
    }
    assert_eq!(sim.object_health(behind), 90.0);
}

#[test]
fn a_bridge_the_wave_reaches_is_replaced_and_deleted_from_the_terrain() {
    let mut sim = new_sim(false);
    let bridge = make(&mut sim, "BB_Full", 300.0, 300.0);
    sim.add_landmark_bridge(bridge);
    sim.new_pathfind_map(&extent(), 0.0);
    let tower_ids: Vec<_> = sim
        .bridge_list()
        .and_then(|l| l.iter().next())
        .map(|b| b.tower_ids)
        .expect("bridge")
        .to_vec();
    assert!(tower_ids.iter().any(|id| sim.find_object(*id).is_some()));
    let layer = sim
        .bridge_list()
        .and_then(|l| l.iter().next())
        .expect("bridge")
        .layer;
    assert!(!sim
        .world
        .pathfinder
        .as_ref()
        .expect("pathfinder")
        .layer(layer)
        .is_destroyed());
    let wave = make(&mut sim, "WG_Wave", 350.0, 300.0);
    sim.update_partition();
    enable(&mut sim, wave);
    run_frame(&mut sim);
    run_frame(&mut sim);
    run_frame(&mut sim);

    assert!(
        sim.bridge_list().is_some_and(|l| l.is_empty()),
        "the bridge left the terrain"
    );
    assert!(!alive(&sim, bridge));
    assert!(
        tower_ids.iter().all(|id| sim.find_object(*id).is_none()),
        "the towers went with it"
    );
    assert!(sim
        .world
        .pathfinder
        .as_ref()
        .expect("pathfinder")
        .layer(layer)
        .is_destroyed());
    assert_eq!(count_of(&sim, "WaterWaveBridge"), 1);
}

#[test]
fn the_wave_ends_at_the_last_waypoint() {
    let mut sim = new_sim(false);
    let wave = make(&mut sim, "WG_Wave", 495.0, 300.0);
    sim.update_partition();
    enable(&mut sim, wave);
    run_frame(&mut sim);
    assert!(!alive(&sim, wave), "within the extra distance of the end");
}

#[test]
fn a_path_that_forks_destroys_the_wave() {
    let mut sim = new_sim(true);
    let wave = make(&mut sim, "WG_Wave", 250.0, 300.0);
    sim.update_partition();
    enable(&mut sim, wave);
    run_frame(&mut sim);
    assert!(!alive(&sim, wave));
}

/// `startMoving` puts the guide on the first waypoint and orders its AI along the path with
/// the extra distance, and the AI carries it east.
#[test]
fn a_wave_with_an_ai_follows_the_waypoint_path() {
    let mut sim = new_sim(false);
    let wave = make(&mut sim, "WG_Mover", 250.0, 300.0);
    sim.new_pathfind_map(&extent(), 0.0);
    sim.update_partition();
    sim.world.frame = 10;
    // Disabled when made; a script enables it.
    run_full_frame(&mut sim, &mut NoFrameSeams);
    assert!(sim.object(wave).expect("wave").is_disabled() != FALSE);
    sim.clear_disabled(wave, DisabledType::Default);
    run_full_frame(&mut sim, &mut NoFrameSeams);
    let x0 = sim.object(wave).expect("wave").thing.get_position().x;
    assert!((x0 - 100.0).abs() < 5.0, "on the first waypoint, not {x0}");
    let ms = sim.object(wave).and_then(|o| o.ai_slot).expect("AI");
    let extra = sim
        .resident_state_mut(ms)
        .and_then(|a| a.downcast_mut::<AiUpdate>())
        .expect("AIUpdate")
        .path_extra_distance;
    assert_eq!(extra, 100.0);
    for _ in 0..60 {
        run_full_frame(&mut sim, &mut NoFrameSeams);
    }
    let pos = *sim.object(wave).expect("wave").thing.get_position();
    assert!(pos.x > x0 + 20.0, "moved east: {} -> {}", x0, pos.x);
    assert!((pos.y - 300.0).abs() < 10.0);
}
