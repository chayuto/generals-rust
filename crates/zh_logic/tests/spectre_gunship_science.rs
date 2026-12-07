//! `SpectreGunshipDeploymentUpdate::getExtraRequiredScience` and
//! `SpecialPowerUpdateModule::doesSpecialPowerUpdatePassScienceTest`
//! (`vendor/GeneralsX/GeneralsMD/Code/GameEngine/Source/GameLogic/Object/Update/SpecialPowerUpdateModule.cpp`).
//! `AirF_AmericaCommandCenter` has one deployment module per gunship level, all on the
//! same special power; `SpecialPowerModule::initiateIntentToDoSpecialPower` launches
//! from the first that passes the science test. Without the test the first module (the
//! wrong level) launched: game `g1_014` made a `...Gunship3` where the reference made a
//! `...Gunship2`.

use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::Coord3D;
use zh_common::types::{Bool, TeamId, FALSE, TRUE};
use zh_logic::arena::{ModuleSlot, ObjectSlot};
use zh_logic::rules::science::{ScienceTextLookup, ScienceType};
use zh_logic::sim::{prelude::*, RulesRegistry, SimContext};

struct SciText;

impl ScienceTextLookup for SciText {
    fn fetch_label(&mut self, label: &str) -> String {
        label.to_owned()
    }
}

fn reader(text: &str) -> IniReader<'_> {
    IniReader::new("sgd.ini", text.as_bytes(), IniLoadType::Overwrite)
}

const TEMPLATES: &str = "Object SGD_Center\n\
  Behavior = SpectreGunshipDeploymentUpdate SGD_Level3\n\
    SpecialPowerTemplate = P_SGD\n    GunshipTemplateName = SGD_Ship3\n    RequiredScience = SCIENCE_SGD3\n  End\n\
  Behavior = SpectreGunshipDeploymentUpdate SGD_Level2\n\
    SpecialPowerTemplate = P_SGD\n    GunshipTemplateName = SGD_Ship2\n    RequiredScience = SCIENCE_SGD2\n  End\n\
  Behavior = SpectreGunshipDeploymentUpdate SGD_Any\n\
    SpecialPowerTemplate = P_SGD\n    GunshipTemplateName = SGD_Ship1\n  End\n\
End\n";

fn world() -> SimContext {
    let mut rules = RulesRegistry::new();
    rules
        .science_store
        .load_from_ini(
            &mut reader("Science SCIENCE_SGD2\nEnd\nScience SCIENCE_SGD3\nEnd\n"),
            &mut rules.name_keys,
            &mut SciText,
        )
        .expect("sciences");
    rules
        .special_power_store
        .load_from_ini(
            &mut reader("SpecialPower P_SGD\n  Enum = SPECIAL_SPECTRE_GUNSHIP\nEnd\n"),
            &rules.science_store,
            &mut rules.name_keys,
        )
        .expect("special power");
    rules
        .load_thing_templates_from_ini(&mut reader(TEMPLATES))
        .expect("templates");
    rules.thing_factory.post_process_load();
    let mut sim = SimContext::new();
    sim.rules = rules;
    sim.world.player_default_teams.insert(1, TeamId(1));
    sim.add_player_team(TeamId(1), 1);
    sim
}

fn science(sim: &mut SimContext, name: &str) -> ScienceType {
    sim.rules
        .science_store
        .get_science_from_internal_name(name, &mut sim.rules.name_keys)
}

fn module(sim: &SimContext, owner: ObjectSlot, tag: &str) -> ModuleSlot {
    let key = sim.rules.name_keys.lookup_key(tag).expect("tag");
    let obj = sim.world.objects.get(owner).expect("object");
    obj.behaviors
        .iter()
        .map(|&(ms, _)| ms)
        .find(|&ms| sim.world.modules.meta(ms).tag_key == key)
        .expect("module")
}

fn passes(sim: &mut SimContext, owner: ObjectSlot, tag: &str) -> Bool {
    let slot = module(sim, owner, tag);
    sim.dispatch_module(slot, |m, sim, ctx| {
        m.as_special_power_update_mut()
            .expect("special power update")
            .does_pass_science_test(&*sim, ctx)
    })
    .expect("dispatch")
}

#[test]
fn each_level_needs_its_science() {
    let mut sim = world();
    let tid = sim
        .rules
        .thing_factory
        .find_template_id("SGD_Center")
        .expect("template");
    let center = sim.spawn_object(tid, TeamId(1), Coord3D::new(10.0, 10.0, 0.0), 0.0);
    let (s2, s3) = (
        science(&mut sim, "SCIENCE_SGD2"),
        science(&mut sim, "SCIENCE_SGD3"),
    );
    let levels = |sim: &mut SimContext| {
        ["SGD_Level3", "SGD_Level2", "SGD_Any"].map(|tag| passes(sim, center, tag))
    };
    assert_eq!(
        levels(&mut sim),
        [FALSE, FALSE, TRUE],
        "no science: only the module without one"
    );
    sim.world
        .players
        .player_mut(1)
        .expect("player")
        .push_science(s2);
    assert_eq!(levels(&mut sim), [FALSE, TRUE, TRUE], "level 2 only");
    sim.world
        .players
        .player_mut(1)
        .expect("player")
        .push_science(s3);
    assert_eq!(levels(&mut sim), [TRUE, TRUE, TRUE], "both levels");
}
