//! `ScriptEngine::transferObjectName` from the code that replaces an object
//! (`RebuildHoleExposeDie::onDie`, `RebuildHoleBehavior::update`, the crate
//! collides, `PhysicsBehavior::onCollide`, the object creation list): the
//! simulation records each pair and the script engine takes them, in order,
//! before it next looks at a name. A synthetic world, no retail data.

use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::Coord3D;
use zh_common::types::{ObjectId, TeamId, TRUE};
use zh_logic::arena::ObjectSlot;
use zh_logic::combat::damage::DamageInfo;
use zh_logic::gamelogic::game_engine::StartupStores;
use zh_logic::player::team::TeamFactory;
use zh_logic::scripts::{GameScripts, ScriptGame};
use zh_logic::sim::{SimApi, SimContext, SimView};

const OBJECTS: &str = "\
Object T_Hole
  KindOf = STRUCTURE IMMOBILE REBUILD_HOLE
  Geometry = CYLINDER
  GeometryMajorRadius = 12
  GeometryHeight = 8
  Body = ActiveBody ModuleTag_Body
    MaxHealth = 500
    InitialHealth = 500
  End
End
Object T_House
  KindOf = STRUCTURE IMMOBILE
  Geometry = CYLINDER
  GeometryMajorRadius = 12
  GeometryHeight = 20
  Body = ActiveBody ModuleTag_Body
    MaxHealth = 100
    InitialHealth = 100
  End
  Behavior = RebuildHoleExposeDie ModuleTag_Die
    HoleName = T_Hole
    HoleMaxHealth = 50
  End
End
Object T_Unit
  KindOf = VEHICLE
  Body = ActiveBody ModuleTag_Body
    MaxHealth = 100
    InitialHealth = 100
  End
End
";

const NEUTRAL: TeamId = TeamId(3);
const OWNER: TeamId = TeamId(1);

fn world() -> SimContext {
    let mut sim = SimContext::new();
    let mut reader = IniReader::new("object.ini", OBJECTS.as_bytes(), IniLoadType::Overwrite);
    sim.rules
        .load_thing_templates_from_ini(&mut reader)
        .expect("templates");
    let w = &mut sim.world;
    for (player, team) in [NEUTRAL, OWNER].into_iter().enumerate() {
        w.team_players.insert(team, player as i32);
        w.player_default_teams.insert(player as i32, team);
    }
    w.team_is_neutral.insert(NEUTRAL, TRUE);
    w.neutral_team_id = NEUTRAL;
    sim
}

fn spawn(sim: &mut SimContext, name: &str, x: f32) -> ObjectSlot {
    let template = sim
        .rules
        .thing_factory
        .find_template_id(name)
        .expect("template");
    sim.spawn_object(
        template,
        OWNER,
        Coord3D {
            x,
            y: 100.0,
            z: 0.0,
        },
        0.0,
    )
}

fn id(sim: &SimContext, slot: ObjectSlot) -> ObjectId {
    sim.object(slot).expect("object").id
}

/// The script engine with `named` in its cache, as `createNamedCache` makes it.
struct Scripts {
    scripts: GameScripts,
    teams: TeamFactory,
    stores: StartupStores,
    named: Vec<(String, ObjectId)>,
}

impl Scripts {
    fn new(named: &[(&str, ObjectId)]) -> Self {
        let mut scripts = GameScripts::default();
        for &(name, id) in named {
            scripts.engine.add_object_to_cache(name, id);
        }
        Self {
            scripts,
            teams: TeamFactory::new(),
            stores: StartupStores::default(),
            named: named.iter().map(|&(n, id)| (n.to_owned(), id)).collect(),
        }
    }

    /// `TheScriptEngine->UPDATE()`, the first step of the frame.
    fn update(&mut self, sim: &mut SimContext) {
        let game = ScriptGame {
            teams: &mut self.teams,
            stores: &self.stores,
            waypoints: &[],
            named_objects: &mut self.named,
        };
        self.scripts.update(sim, game);
    }

    fn name_of(&self, id: ObjectId) -> Option<&str> {
        self.named
            .iter()
            .find(|(_, n)| *n == id)
            .map(|(name, _)| name.as_str())
    }
}

#[test]
fn a_named_building_passes_its_name_to_its_hole() {
    let mut sim = world();
    let house = spawn(&mut sim, "T_House", 100.0);
    let house_id = id(&sim, house);
    let mut scripts = Scripts::new(&[("Bunker", house_id)]);

    let mut damage = DamageInfo::default();
    damage.input.amount = 1000.0;
    sim.attempt_damage(house, &mut damage);

    let hole_template = sim.rules.thing_factory.find_template_id("T_Hole");
    let hole = sim
        .world_object_slots()
        .into_iter()
        .find(|&slot| sim.object_template_id(slot) == hole_template)
        .expect("a hole");
    let hole_id = id(&sim, hole);
    assert_eq!(
        sim.world.transferred_object_names,
        vec![(house_id, hole_id)]
    );

    scripts.update(&mut sim);
    assert!(sim.world.transferred_object_names.is_empty());
    assert_eq!(scripts.scripts.engine.unit_named("Bunker"), Some(hole_id));
    assert_eq!(scripts.name_of(hole_id), Some("Bunker"));
}

#[test]
fn transfers_are_taken_in_the_order_they_were_made() {
    let mut sim = world();
    let pilot = spawn(&mut sim, "T_Unit", 100.0);
    let tank = spawn(&mut sim, "T_Unit", 200.0);
    let jet = spawn(&mut sim, "T_Unit", 300.0);
    let (pilot_id, tank_id, jet_id) = (id(&sim, pilot), id(&sim, tank), id(&sim, jet));
    let mut scripts = Scripts::new(&[("Hero", pilot_id), ("Other", jet_id)]);

    // The pilot climbs into the tank, then the tank's name goes on to the jet.
    sim.transfer_object_name(pilot, tank);
    sim.transfer_object_name(tank, jet);
    // An object without a name passes nothing on.
    let nameless = spawn(&mut sim, "T_Unit", 400.0);
    sim.transfer_object_name(nameless, tank);

    scripts.update(&mut sim);
    assert_eq!(scripts.scripts.engine.unit_named("Hero"), Some(jet_id));
    // The jet's own entry lost its object when the jet took the new name.
    assert_eq!(scripts.scripts.engine.unit_named("Other"), None);
    assert_eq!(scripts.name_of(jet_id), Some("Hero"));
    assert_eq!(scripts.name_of(tank_id), Some("Hero"));
}
