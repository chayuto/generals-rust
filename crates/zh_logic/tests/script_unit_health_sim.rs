//! `UNIT_HEALTH` (`ScriptConditions::evaluateUnitHealth`, vendor/GeneralsX
//! `ScriptConditions.cpp`; 52 uses in SkirmishScripts.scb): a unit with no body module
//! is false whatever the comparison (`if (!theObj->getBodyModule()) return false`), and a
//! unit with one compares `(health * 100 + initial / 2) / initial`, in whole percent.
//! Neither asks the host for anything.

use zh_common::ini::IniLoadType;
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::{Int, ObjectId};
use zh_logic::arena::ObjectSlot;
use zh_logic::gamelogic::game_engine::{GameDataLoader, StartupStores};
use zh_logic::player::team::TeamFactory;
use zh_logic::scripts::script_types::condition_type as ct;
use zh_logic::scripts::{
    Condition, GameScripts, Parameter, ParameterType, ScriptGame, ScriptTemplateRegistry,
};
use zh_logic::sim::{SimApi, SimContext, SimView};

const INI: &str = "\
Object Bodied
  KindOf = INFANTRY
  Body = ActiveBody ModuleTag_Body
    MaxHealth = 200
    InitialHealth = 200
  End
End
Object Bodiless
  KindOf = INFANTRY
End
";

struct Game {
    sim: SimContext,
    stores: StartupStores,
    teams: TeamFactory,
    scripts: GameScripts,
    named: Vec<(String, ObjectId)>,
}

impl Game {
    fn new() -> Self {
        let mut loader = GameDataLoader::new();
        loader.load_bytes("fixture.ini", INI.as_bytes(), IniLoadType::Overwrite);
        assert!(loader.report.failures.is_empty());
        let mut sim = SimContext::new();
        sim.rules = loader.rules;
        sim.init_partition(
            20.0,
            Region3D {
                lo: Coord3D::new(0.0, 0.0, 0.0),
                hi: Coord3D::new(1000.0, 1000.0, 100.0),
            },
        );
        Self {
            sim,
            stores: loader.stores,
            teams: TeamFactory::new(),
            scripts: GameScripts::default(),
            named: Vec::new(),
        }
    }

    fn spawn(&mut self, template: &str, name: &str) -> ObjectSlot {
        let id = self
            .sim
            .rules
            .thing_factory
            .find_template_id(template)
            .expect("template");
        let slot =
            self.sim
                .spawn_object(id, Default::default(), Coord3D::new(10.0, 10.0, 0.0), 0.0);
        let id = self.sim.world.objects.id_of(slot).expect("id");
        self.named.push((name.to_owned(), id));
        self.scripts.engine.add_object_to_cache(name, id);
        slot
    }

    /// `UNIT_HEALTH name <comparison> percent`.
    fn health(&mut self, name: &str, comparison: Int, percent: Int) -> bool {
        let mut unit = Parameter::new(ParameterType::Int, 0);
        unit.string_val = name.to_owned();
        let mut condition = Condition::new(ct::UNIT_HEALTH, &ScriptTemplateRegistry::new());
        condition.parms = vec![
            unit,
            Parameter::new(ParameterType::Int, comparison),
            Parameter::new(ParameterType::Int, percent),
        ];
        let Game {
            sim,
            stores,
            teams,
            scripts,
            named,
        } = self;
        let mut waypoints = Vec::new();
        let mut result = false;
        scripts.with_world(
            sim,
            ScriptGame {
                teams,
                stores,
                waypoints: &mut waypoints,
                named_objects: named,
            },
            |engine, world| result = engine.evaluate_condition(world, &mut condition),
        );
        result
    }
}

const LESS_THAN: Int = 0;
const EQUAL: Int = 2;
const GREATER_EQUAL: Int = 3;
const NOT_EQUAL: Int = 5;

#[test]
fn a_unit_with_no_body_is_false_for_every_comparison() {
    let mut g = Game::new();
    let slot = g.spawn("Bodiless", "hulk");
    assert!(g.sim.object(slot).expect("object").body_slot.is_none());
    for comparison in [LESS_THAN, EQUAL, GREATER_EQUAL, NOT_EQUAL] {
        assert!(!g.health("hulk", comparison, 50), "comparison {comparison}");
        assert!(!g.health("hulk", comparison, 0), "comparison {comparison}");
    }
    // An unknown name is false as well.
    assert!(!g.health("nobody", GREATER_EQUAL, 0));
    assert!(g.scripts.unported.is_empty(), "{:?}", g.scripts.unported);
}

#[test]
fn a_unit_with_a_body_compares_its_rounded_percent() {
    let mut g = Game::new();
    let slot = g.spawn("Bodied", "tank");
    assert!(g.health("tank", EQUAL, 100));
    g.sim.body_internal_change_health(slot, -101.0);
    // 99 of 200 is 49.5, which `+ initial / 2` rounds to 50.
    assert!(g.health("tank", EQUAL, 50));
    assert!(g.health("tank", LESS_THAN, 51));
    assert!(!g.health("tank", GREATER_EQUAL, 51));
    assert!(g.scripts.unported.is_empty(), "{:?}", g.scripts.unported);
}
