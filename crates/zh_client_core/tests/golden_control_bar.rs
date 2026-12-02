//! `ControlBar::getCommandAvailability` of `zh_client_core::control_bar` against the reference
//! (`docs/golden_vectors/ControlBar.json`, recorded by `tests/cpp_harness/gen_control_bar.cpp`).
//!
//! The reference ran the real function over real Objects (a factory, a dozer, a plain unit) in
//! eight conditions, with and without money, for 18 real CommandButtons: 864 cases. A case row
//! holds the answers the real world gave to the questions the Rust bar asks its host (the
//! `field`, space separated numbers after the `|`) and the availability the real bar chose (the
//! `count`). The Rust bar is given the same answers and has to choose the same availability.
//! The rows come from inline INI, not from retail data, so the test needs no game files.

use zh_client_core::control_bar::*;
use zh_common::golden_json::{get_i32, get_str};
use zh_common::types::{Int, ObjectId};
use zh_logic::modules::module::CanMakeType;
use zh_logic::rules::command_button::GuiCommandType as G;
use zh_logic::rules::kind_of::KindOfType;

const VECTORS: &str = include_str!("../../../docs/golden_vectors/ControlBar.json");

/// The buttons of the oracle: name, command, options (the INI of `gen_control_bar.cpp`).
const BUTTONS: [(&str, G, u32); 18] = [
    ("B_BuildCheap", G::UnitBuild, 0),
    ("B_BuildPricey", G::UnitBuild, 0),
    ("B_BuildNever", G::UnitBuild, 0),
    ("B_BuildAiOnly", G::UnitBuild, 0),
    ("B_Dozer", G::DozerConstruct, 0),
    ("B_DozerNever", G::DozerConstruct, 0),
    ("B_UpgP", G::PlayerUpgrade, 0),
    ("B_UpgO", G::ObjectUpgrade, 0),
    ("B_Stop", G::Stop, 0),
    ("B_Sell", G::Sell, 0),
    ("B_Guard", G::Guard, 0),
    ("B_Evac", G::Evacuate, 0),
    ("B_Exit", G::ExitContainer, 0),
    ("B_Overcharge", G::ToggleOvercharge, 0),
    ("B_NeedUpg", G::Guard, opt::NEED_UPGRADE),
    ("B_NotQueue", G::Guard, opt::NOT_QUEUEABLE),
    ("B_IgnUnder", G::Guard, opt::IGNORES_UNDERPOWERED),
    ("B_MustStop", G::Guard, opt::MUST_BE_STOPPED),
];

/// What the real world answered for one case.
struct Facts {
    v: Vec<i64>,
}

impl ControlBarHost for Facts {
    fn buildable(&self, _t: ThingId) -> Buildable {
        match self.v[14] {
            1 => Buildable::IgnorePrerequisites,
            2 => Buildable::No,
            3 => Buildable::OnlyByAi,
            _ => Buildable::Yes,
        }
    }
    fn local_can_build(&self, _t: ThingId) -> bool {
        self.v[15] != 0
    }
    fn local_can_afford_build(&self, _t: ThingId) -> bool {
        self.v[16] != 0
    }
    fn can_make_unit(&self, _o: ObjectId, _t: ThingId) -> CanMakeType {
        match self.v[17] {
            1 => CanMakeType::NoPrereq,
            2 => CanMakeType::NoMoney,
            3 => CanMakeType::FactoryIsDisabled,
            4 => CanMakeType::QueueFull,
            5 => CanMakeType::ParkingPlacesFull,
            6 => CanMakeType::MaxedOutForPlayer,
            _ => CanMakeType::Ok,
        }
    }
    fn local_has_upgrade_complete(&self, _u: UpgradeId) -> bool {
        self.v[18] > 0
    }
    fn local_has_upgrade_in_production(&self, _u: UpgradeId) -> bool {
        self.v[19] > 0
    }
    fn can_afford_upgrade(&self, _u: UpgradeId) -> bool {
        self.v[20] != 0
    }
    fn upgrade_is_player_type(&self, _u: UpgradeId) -> bool {
        self.v[21] > 0
    }
    fn object_has_upgrade(&self, _o: ObjectId, _u: UpgradeId) -> bool {
        self.v[22] > 0
    }
    fn object_affected_by_upgrade(&self, _o: ObjectId, _u: UpgradeId) -> bool {
        self.v[23] != 0
    }
    fn upgrade_in_queue(&self, _o: ObjectId, _u: UpgradeId) -> bool {
        self.v[24] > 0
    }
}

/// The `{"cat": ...}` rows (`extract_vector_lines` wants `"seed"` rows).
fn rows() -> Vec<&'static str> {
    VECTORS
        .lines()
        .map(|l| l.trim().trim_end_matches(','))
        .filter(|l| l.starts_with("{\"cat\""))
        .collect()
}

fn availability_code(a: CommandAvailability) -> i32 {
    match a {
        CommandAvailability::Restricted => 0,
        CommandAvailability::Available => 1,
        CommandAvailability::Active => 2,
        CommandAvailability::Hidden => 3,
        CommandAvailability::NotReady => 4,
        CommandAvailability::CantAfford => 5,
    }
}

#[test]
fn command_availability_matches_the_reference_for_every_case() {
    let mut cases = 0;
    let mut mismatches = Vec::new();
    let mut tally = [0i32; 6];
    for line in rows() {
        if get_str(line, "cat") != Some("Case") {
            continue;
        }
        let field = get_str(line, "field").unwrap();
        let (head, facts) = field.split_once('|').unwrap();
        let name = head.split_whitespace().last().unwrap();
        let v: Vec<i64> = facts
            .split_whitespace()
            .map(|t| t.parse().unwrap())
            .collect();
        assert_eq!(v.len(), 25, "{field}");
        let (_, command, options) = *BUTTONS.iter().find(|b| b.0 == name).unwrap();
        let mut button = CbButton::new(name, command);
        button.options = options;
        // the template and the upgrade are present when the real button had them (-1 is none)
        if v[15] >= 0 {
            button.thing = Some(1);
        }
        if v[18] >= 0 {
            button.upgrade = Some(1);
        }
        let mut kinds = 0;
        if v[10] != 0 {
            kinds |= zh_client_core::select_xlat::kind_bit(KindOfType::Dozer);
        }
        let obj = CbObject {
            id: ObjectId(1),
            kinds,
            disabled: v[0] != 0,
            only_underpowered: v[1] != 0,
            unmanned: v[2] != 0,
            subdued: v[3] != 0,
            script_disabled_or_unpowered: v[4] != 0,
            script_unsellable: v[5] != 0,
            single_use_used: v[6] != 0,
            has_ai: v[7] != 0,
            ai_moving: v[8] != 0,
            has_dozer_ai: v[9] != 0,
            production: (v[11] != 0).then(|| CbProductionQueue {
                entries: (0..v[12])
                    .map(|i| CbProduction::Unit {
                        production_id: i as Int,
                        thing: 1,
                        percent: 0,
                    })
                    .collect(),
            }),
            controller_is_computer: v[13] != 0,
            ..Default::default()
        };
        let host = Facts { v };
        let (got, _) =
            ControlBar::new().get_command_availability(&host, &button, Some(&obj), false);
        let want = get_i32(line, "count").unwrap();
        tally[availability_code(got) as usize] += 1;
        if availability_code(got) != want {
            mismatches.push(format!("{head}: want {want}, got {got:?}"));
        }
        cases += 1;
    }
    for line in rows() {
        if get_str(line, "cat") == Some("Setup") && get_str(line, "field") == Some("cases") {
            assert_eq!(get_i32(line, "count"), Some(cases), "case count");
        }
        if get_str(line, "cat") == Some("Tally") {
            let i: usize = get_str(line, "field").unwrap()["availability".len()..]
                .parse()
                .unwrap();
            assert_eq!(
                get_i32(line, "count"),
                Some(tally[i]),
                "tally of availability {i}"
            );
        }
    }
    assert_eq!(cases, 864, "every case of the oracle is run");
    assert!(
        mismatches.is_empty(),
        "{} of {cases} cases differ; first: {:?}",
        mismatches.len(),
        &mismatches[..mismatches.len().min(5)]
    );
}
