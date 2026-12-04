//! A portable structure on an Overlord or a Helix shares its carrier's disabled types.
//!
//! `Object::setDisabledUntil` (vendor/GeneralsX `Object.cpp:2229`) passes the type and the
//! frame on to `contain->friend_getRider()`, and `Object::clearDisabled` (`Object.cpp:2368`)
//! takes a `FOREVER` type off it again. `OverlordContain::friend_getRider` is the front of its
//! list and `HelixContain::friend_getRider` the portable structure. A subdued Avenger's laser
//! turret is subdued too, so its `AIUpdateInterface` (which processes only `DISABLED_HELD`)
//! is not updated while it is.

use std::fmt::Write as _;
use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::Coord3D;
use zh_common::types::{Int, Relationship, TeamId, FALSE};
use zh_logic::arena::ObjectSlot;
use zh_logic::rules::disabled_types::DisabledType;
use zh_logic::rules::object_status_types::ObjectStatusMaskType;
use zh_logic::sim::{RulesRegistry, SimApi, SimContext, SimView, SimWorld};

const TEAM: TeamId = TeamId(2);

fn rules() -> RulesRegistry {
    let body = "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 100.0\n    InitialHealth = 100.0\n  End\n";
    let mut text = String::new();
    let _ = write!(
        text,
        "Object PR_Gun\n  KindOf = PRELOAD PORTABLE_STRUCTURE\n  TransportSlotCount = 1\n{body}End\n"
    );
    for (name, module) in [("PR_Lord", "OverlordContain"), ("PR_Helix", "HelixContain")] {
        let _ = write!(
            text,
            "Object {name}\n  KindOf = PRELOAD VEHICLE\n{body}  Behavior = {module} ModuleTag_Contain\n    Slots = 1\n    AllowInsideKindOf = PORTABLE_STRUCTURE\n  End\nEnd\n"
        );
    }
    let mut rules = RulesRegistry::new();
    let mut ini = IniReader::new("object.ini", text.as_bytes(), IniLoadType::Overwrite);
    rules
        .load_thing_templates_from_ini(&mut ini)
        .unwrap_or_else(|e| panic!("line {}: {e:?}", ini.get_line_num()));
    rules
}

fn spawn(sim: &mut SimContext, name: &str) -> ObjectSlot {
    let tid = sim.rules.thing_factory.find_template_id(name).expect(name);
    sim.spawn_object_with_status(
        tid,
        TEAM,
        Coord3D::default(),
        0.0,
        ObjectStatusMaskType::new(),
    )
}

fn disabled(sim: &SimContext, slot: ObjectSlot, t: DisabledType) -> bool {
    sim.object(slot)
        .is_some_and(|o| o.is_disabled_by_type(t) != FALSE)
}

#[test]
fn carrier_disabled_types_reach_the_portable_rider() {
    for carrier in ["PR_Lord", "PR_Helix"] {
        let mut sim = SimContext::new();
        sim.rules = rules();
        sim.world = SimWorld::new();
        sim.world.team_players.insert(TEAM, 0 as Int);
        sim.world.player_default_teams.insert(0, TEAM);
        sim.world.set_player_relation(0, 0, Relationship::Allies);
        sim.world.frame = 10;

        let lord = spawn(&mut sim, carrier);
        let gun = spawn(&mut sim, "PR_Gun");
        sim.contain_add(lord, gun);
        assert_eq!(
            sim.object(gun).and_then(|o| o.contained_by),
            Some(lord),
            "{carrier}"
        );

        sim.set_disabled(lord, DisabledType::Subdued);
        assert!(
            disabled(&sim, gun, DisabledType::Subdued),
            "{carrier}: rider not subdued"
        );

        sim.set_disabled_until(lord, DisabledType::Emp, 40);
        assert!(
            disabled(&sim, gun, DisabledType::Emp),
            "{carrier}: rider not EMPed"
        );

        assert!(sim.clear_disabled(lord, DisabledType::Subdued) != FALSE);
        assert!(
            !disabled(&sim, gun, DisabledType::Subdued),
            "{carrier}: FOREVER type kept"
        );

        // A timed type is not taken off the rider; it runs out on its own.
        assert!(sim.clear_disabled(lord, DisabledType::Emp) != FALSE);
        assert!(
            disabled(&sim, gun, DisabledType::Emp),
            "{carrier}: timed type cleared"
        );
    }
}
