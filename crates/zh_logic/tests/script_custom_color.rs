//! `NAMED_CUSTOM_COLOR` (`ScriptActions::doNamedCustomColor`, vendor/GeneralsX
//! `ScriptActions.cpp`) gives a named object `Object::setCustomIndicatorColor`, and a name handed
//! to a new object (`ScriptEngine::transferObjectName`) takes the old object's colour, or loses the
//! new object's own when the old one has none. The colour is saved in `Object::xfer`, in no CRC.

use zh_common::ini::IniLoadType;
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::{Int, ObjectId};
use zh_logic::arena::ObjectSlot;
use zh_logic::gamelogic::game_engine::GameDataLoader;
use zh_logic::player::team::TeamFactory;
use zh_logic::scripts::script_types::action_type as at;
use zh_logic::scripts::{GameScripts, Parameter, ParameterType, ScriptAction, ScriptGame};
use zh_logic::sim::{SimApi, SimContext, SimView};

const INI: &str = "\
Object C_Unit
  KindOf = INFANTRY
  Body = ActiveBody ModuleTag_Body
    MaxHealth = 100
    InitialHealth = 100
  End
End
";

struct Game {
    sim: SimContext,
    stores: zh_logic::gamelogic::game_engine::StartupStores,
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

    fn spawn(&mut self) -> (ObjectSlot, ObjectId) {
        let template = self
            .sim
            .rules
            .thing_factory
            .find_template_id("C_Unit")
            .expect("template");
        let slot = self.sim.spawn_object(
            template,
            Default::default(),
            Coord3D::new(10.0, 10.0, 0.0),
            0.0,
        );
        let id = self.sim.world.objects.id_of(slot).expect("id");
        (slot, id)
    }

    fn name(&mut self, name: &str, id: ObjectId) {
        self.named.push((name.to_owned(), id));
        self.scripts.engine.add_object_to_cache(name, id);
    }

    fn color(&mut self, name: &str, color: Int) {
        let mut word = Parameter::new(ParameterType::Int, 0);
        word.string_val = name.to_owned();
        let colour = Parameter::new(ParameterType::Int, color);
        let mut action = ScriptAction {
            action_type: at::NAMED_CUSTOM_COLOR,
            parms: vec![word, colour],
            has_warnings: 0,
        };
        let Game {
            sim,
            stores,
            teams,
            scripts,
            named,
        } = self;
        let mut waypoints = Vec::new();
        scripts.with_world(
            sim,
            ScriptGame {
                teams,
                stores,
                waypoints: &mut waypoints,
                named_objects: named,
            },
            |engine, world| engine.execute_action(world, &mut action),
        );
    }

    fn transfer(&mut self, name: &str, to: ObjectId) {
        let Game {
            sim,
            stores,
            teams,
            scripts,
            named,
        } = self;
        let mut waypoints = Vec::new();
        scripts.with_world(
            sim,
            ScriptGame {
                teams,
                stores,
                waypoints: &mut waypoints,
                named_objects: named,
            },
            |engine, world| engine.transfer_object_name(world, name, to),
        );
    }

    fn indicator(&self, slot: ObjectSlot) -> Int {
        self.sim.object(slot).expect("object").indicator_color
    }
}

#[test]
fn the_action_sets_the_colour_of_the_named_object() {
    let mut g = Game::new();
    let (slot, id) = g.spawn();
    g.name("hero", id);
    assert_eq!(g.indicator(slot), 0);
    g.color("hero", 0x00ff_00ff);
    assert_eq!(g.indicator(slot), 0x00ff_00ff);
    assert!(g.sim.has_custom_indicator_color(slot));
    // An unknown name does nothing, and no call went to the host as missing.
    g.color("nobody", 5);
    assert_eq!(g.indicator(slot), 0x00ff_00ff);
    assert!(g.scripts.unported.is_empty(), "{:?}", g.scripts.unported);
    // Zero is no custom colour.
    g.color("hero", 0);
    assert!(!g.sim.has_custom_indicator_color(slot));
}

#[test]
fn a_transferred_name_takes_the_colour_or_clears_the_new_objects() {
    let mut g = Game::new();
    let (old, old_id) = g.spawn();
    let (new, new_id) = g.spawn();
    g.name("hero", old_id);
    g.color("hero", 0x1234_5678);
    g.sim.set_custom_indicator_color(new, 7);

    g.transfer("hero", new_id);
    assert_eq!(g.indicator(new), 0x1234_5678);

    // The old object of the next transfer has none: the new object loses its own.
    let (third, third_id) = g.spawn();
    g.sim.set_custom_indicator_color(third, 9);
    g.color("hero", 0);
    g.transfer("hero", third_id);
    assert_eq!(g.indicator(third), 0);
    let _ = old;
}
