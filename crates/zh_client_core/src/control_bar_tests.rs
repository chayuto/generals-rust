//! Unit tests of `control_bar` and `control_bar_cmd`, following the C++ text of
//! `ControlBar*.cpp`. A small scripted world answers the host traits.

use std::collections::BTreeMap;

use zh_common::types::{DrawableId, Int, ObjectId, Relationship};
use zh_logic::gamelogic::message_stream::GameMessageType;
use zh_logic::modules::module::CanMakeType;
use zh_logic::rules::command_button::{GuiCommandType, MAX_COMMANDS_PER_SET};
use zh_logic::rules::kind_of::KindOfType;

use crate::control_bar::*;
use crate::control_bar_cmd::*;
use crate::select_xlat::kind_bit;

#[derive(Default)]
struct World {
    objects: BTreeMap<i32, CbObject>,
    buttons: Vec<CbButton>,
    sets: BTreeMap<String, [Option<ButtonId>; MAX_COMMANDS_PER_SET]>,
    selected: Vec<DrawableId>,
    controllable: bool,
    sciences: Vec<ScienceId>,
    make: Option<CanMakeType>,
    can_build: bool,
    messages: Vec<String>,
    gui_command: Option<ButtonId>,
    placed: Option<(Option<ThingId>, Option<DrawableId>)>,
    flash: BTreeMap<ButtonId, Int>,
}

impl World {
    fn new() -> World {
        World {
            controllable: true,
            can_build: true,
            ..Default::default()
        }
    }
    fn add_object(&mut self, id: i32, set: &str) -> &mut CbObject {
        let o = CbObject {
            id: ObjectId(id),
            drawable: Some(DrawableId(id + 100)),
            command_set: set.to_owned(),
            locally_controlled: true,
            relationship: Some(Relationship::Allies),
            ..Default::default()
        };
        self.objects.insert(id, o);
        self.objects.get_mut(&id).unwrap()
    }
    fn add_button(&mut self, name: &str, command: GuiCommandType, options: u32) -> ButtonId {
        let mut b = CbButton::new(name, command);
        b.options = options;
        self.buttons.push(b);
        self.buttons.len() - 1
    }
    fn set(&mut self, name: &str, buttons: &[(usize, ButtonId)]) {
        let mut arr = [None; MAX_COMMANDS_PER_SET];
        for &(slot, b) in buttons {
            arr[slot] = Some(b);
        }
        self.sets.insert(name.to_owned(), arr);
    }
    fn select(&mut self, ids: &[i32]) {
        self.selected = ids.iter().map(|&i| DrawableId(i + 100)).collect();
    }
}

impl ControlBarHost for World {
    fn select_count(&self) -> Int {
        self.selected.len() as Int
    }
    fn selected_drawables(&self) -> Vec<DrawableId> {
        self.selected.clone()
    }
    fn selected_objects_controllable(&self) -> bool {
        self.controllable
    }
    fn object_of_drawable(&self, id: DrawableId) -> Option<ObjectId> {
        Some(ObjectId(id.0 - 100)).filter(|o| self.objects.contains_key(&o.0))
    }
    fn object(&self, id: ObjectId) -> Option<CbObject> {
        self.objects.get(&id.0).cloned()
    }
    fn button(&self, id: ButtonId) -> Option<CbButton> {
        self.buttons.get(id).cloned().map(|mut b| {
            b.flash_count = self.flash.get(&id).copied().unwrap_or(0);
            b
        })
    }
    fn command_set(&self, name: &str) -> Option<[Option<ButtonId>; MAX_COMMANDS_PER_SET]> {
        self.sets.get(name).copied()
    }
    fn find_button(&self, name: &str) -> Option<ButtonId> {
        self.buttons.iter().position(|b| b.name == name)
    }
    fn local_has_science(&self, s: ScienceId) -> bool {
        self.sciences.contains(&s)
    }
    fn local_can_build(&self, _t: ThingId) -> bool {
        self.can_build
    }
    fn can_make_unit(&self, _o: ObjectId, _t: ThingId) -> CanMakeType {
        self.make.unwrap_or(CanMakeType::Ok)
    }
    fn flash_count(&self, id: ButtonId) -> Int {
        self.flash.get(&id).copied().unwrap_or(0)
    }
    fn set_flash_count(&mut self, id: ButtonId, c: Int) {
        self.flash.insert(id, c);
    }
}

impl CommandUiHost for World {
    fn ui_message(&mut self, label: &str) {
        self.messages.push(label.to_owned());
    }
    fn ui_set_gui_command(&mut self, b: Option<ButtonId>) {
        self.gui_command = b;
    }
    fn ui_place_build_available(&mut self, t: Option<ThingId>, s: Option<DrawableId>) {
        self.placed = Some((t, s));
    }
    fn request_unique_unit_id(&mut self, _o: ObjectId) -> Option<Int> {
        Some(7)
    }
}

fn evaluated(w: &mut World) -> ControlBar {
    let mut bar = ControlBar::new();
    bar.evaluate_context_ui(w);
    bar
}

#[test]
fn empty_selection_shows_nothing() {
    let mut w = World::new();
    let bar = evaluated(&mut w);
    assert_eq!(bar.context, ControlBarContext::None);
    assert_eq!(bar.parents, Parents::default());
    assert!(!bar.ui_dirty);
}

#[test]
fn command_set_shows_the_command_context_with_button_states() {
    let mut w = World::new();
    let stop = w.add_button("Command_Stop", GuiCommandType::Stop, 0);
    let mut build = CbButton::new("Command_Build", GuiCommandType::UnitBuild);
    build.thing = Some(5);
    w.buttons.push(build);
    let build = w.buttons.len() - 1;
    let secret = w.add_button("Command_Secret", GuiCommandType::Guard, opt::SCRIPT_ONLY);
    w.set("Set", &[(0, stop), (1, build), (2, secret)]);
    w.add_object(1, "Set");
    w.select(&[1]);
    let bar = evaluated(&mut w);
    assert_eq!(bar.context, ControlBarContext::Command);
    assert!(bar.parents.command && !bar.parents.build_queue);
    assert_eq!(bar.current_drawable, Some(DrawableId(101)));
    assert_eq!(bar.portrait, Some(ObjectId(1)));
    assert!(!bar.slots[0].hidden && bar.slots[0].enabled);
    assert!(!bar.slots[1].hidden && bar.slots[1].enabled);
    assert!(bar.slots[2].hidden, "script-only buttons are hidden");
    assert!(bar.slots[3].hidden, "no button in the slot");
}

#[test]
fn under_construction_beats_the_command_set_and_sold_shows_nothing() {
    let mut w = World::new();
    let cancel = w.add_button(
        "Command_CancelConstruction",
        GuiCommandType::DozerConstructCancel,
        0,
    );
    w.add_object(1, "Set").under_construction = true;
    w.objects.get_mut(&1).unwrap().construction_percent = 42;
    w.select(&[1]);
    let bar = evaluated(&mut w);
    assert_eq!(bar.context, ControlBarContext::UnderConstruction);
    assert!(bar.parents.under_construction && !bar.parents.command);
    assert_eq!(bar.displayed_construct_percent, 42);
    assert_eq!(bar.cancel_construction_button, Some(cancel));
    w.objects.get_mut(&1).unwrap().under_construction = false;
    w.objects.get_mut(&1).unwrap().sold = true;
    let bar = evaluated(&mut w);
    assert_eq!(bar.context, ControlBarContext::None);
}

#[test]
fn enemy_selection_shows_no_commands_but_a_neutral_garrison_shows_its_inventory() {
    let mut w = World::new();
    w.controllable = false;
    w.add_object(1, "Set").relationship = Some(Relationship::Enemies);
    w.select(&[1]);
    assert_eq!(evaluated(&mut w).context, ControlBarContext::None);
    // a neutral garrisonable building with no command set
    let o = w.add_object(2, "");
    o.relationship = Some(Relationship::Neutral);
    o.locally_controlled = false;
    o.contain = Some(CbContain {
        contain_max: 4,
        contain_count: 1,
        garrisonable: true,
        contained: vec![CbContained {
            id: ObjectId(9),
            veterancy: 2,
        }],
        ..Default::default()
    });
    w.select(&[2]);
    let bar = evaluated(&mut w);
    assert_eq!(bar.context, ControlBarContext::StructureInventory);
    assert!(!bar.slots[0].hidden && bar.slots[0].enabled);
    assert_eq!(bar.slots[0].contained, Some(ObjectId(9)));
    assert_eq!(bar.slots[0].overlay, Overlay::Elite);
    assert!(bar.slots[4].hidden, "slots past the capacity hide");
    assert!(!bar.slots[STRUCTURE_EVACUATE_SLOT].hidden);
    assert!(
        bar.slots[STRUCTURE_EVACUATE_SLOT].enabled,
        "something is inside"
    );
}

#[test]
fn beacon_and_ocl_timer_contexts() {
    let mut w = World::new();
    let beacon = w.add_object(1, "");
    beacon.is_beacon = true;
    beacon.caption = "Meet at the bridge".to_owned();
    w.select(&[1]);
    let bar = evaluated(&mut w);
    assert_eq!(bar.context, ControlBarContext::Beacon);
    assert!(bar.beacon.shown);
    // `populateBeacon` fills the entry with the drawable's caption.
    assert_eq!(bar.beacon.text, "Meet at the bridge");
    // an object with an OCL update shows the timer, before its command set
    let o = w.add_object(2, "Set");
    o.has_ocl_update = true;
    o.ocl_remaining_frames = 95;
    o.ocl_percent = 0.25;
    w.select(&[2]);
    let bar = evaluated(&mut w);
    assert_eq!(bar.context, ControlBarContext::OclTimer);
    assert_eq!(bar.ocl_timer, Some((3, 0.25)));
}

#[test]
fn multi_select_keeps_the_common_multi_select_commands() {
    let mut w = World::new();
    let a = w.add_button("A", GuiCommandType::Stop, opt::OK_FOR_MULTI_SELECT);
    let b = w.add_button("B", GuiCommandType::Guard, opt::OK_FOR_MULTI_SELECT);
    let c = w.add_button("C", GuiCommandType::Sell, 0);
    let am = w.add_button("AM", GuiCommandType::AttackMove, opt::OK_FOR_MULTI_SELECT);
    w.set("S1", &[(0, a), (1, b), (2, c)]);
    w.set("S2", &[(0, a), (1, c), (3, am)]);
    w.add_object(1, "S1");
    w.add_object(2, "S2");
    w.select(&[1, 2]);
    let bar = evaluated(&mut w);
    assert_eq!(bar.context, ControlBarContext::MultiSelect);
    assert_eq!(
        bar.common_commands[0],
        Some(a),
        "the same button in both sets stays"
    );
    assert_eq!(
        bar.common_commands[1], None,
        "different buttons in a slot drop out"
    );
    assert!(bar.slots[1].hidden);
    assert!(bar.slots[2].hidden, "not for multi select");
    assert_eq!(
        bar.common_commands[3],
        Some(am),
        "attack-move is added when only a later unit has it"
    );
    assert!(!bar.slots[3].hidden);
}

#[test]
fn solo_nexus_is_evaluated_alone() {
    struct W2(World);
    impl ControlBarHost for W2 {
        fn solo_nexus_drawable(&self) -> Option<DrawableId> {
            Some(DrawableId(102))
        }
        fn select_count(&self) -> Int {
            self.0.select_count()
        }
        fn selected_drawables(&self) -> Vec<DrawableId> {
            self.0.selected_drawables()
        }
        fn object_of_drawable(&self, id: DrawableId) -> Option<ObjectId> {
            self.0.object_of_drawable(id)
        }
        fn object(&self, id: ObjectId) -> Option<CbObject> {
            self.0.object(id)
        }
        fn command_set(&self, n: &str) -> Option<[Option<ButtonId>; MAX_COMMANDS_PER_SET]> {
            self.0.command_set(n)
        }
        fn button(&self, id: ButtonId) -> Option<CbButton> {
            ControlBarHost::button(&self.0, id)
        }
    }
    let mut w = World::new();
    let a = w.add_button("A", GuiCommandType::Stop, 0);
    w.set("S", &[(0, a)]);
    w.add_object(1, "");
    w.add_object(2, "S");
    w.select(&[1, 2]);
    let mut w = W2(w);
    let mut bar = ControlBar::new();
    bar.evaluate_context_ui(&mut w);
    assert_eq!(bar.context, ControlBarContext::Command);
    assert_eq!(bar.current_drawable, Some(DrawableId(102)));
}

fn availability(w: &World, b: &CbButton, o: &CbObject) -> CommandAvailability {
    ControlBar::new()
        .get_command_availability(w, b, Some(o), false)
        .0
}

#[test]
fn availability_follows_the_c_plus_plus_order_of_checks() {
    use CommandAvailability as A;
    let w = World::new();
    let b = CbButton::new("B", GuiCommandType::Stop);
    let mut o = CbObject::default();
    assert_eq!(availability(&w, &b, &o), A::Available);
    o.unmanned = true;
    assert_eq!(availability(&w, &b, &o), A::Hidden);
    o.unmanned = false;
    o.single_use_used = true;
    assert_eq!(availability(&w, &b, &o), A::Restricted);
    o.single_use_used = false;
    // disabled: only sell, evacuate, exit, beacon, rally, stop and switch weapon stay usable
    o.disabled = true;
    assert_eq!(availability(&w, &b, &o), A::Available);
    let guard = CbButton::new("G", GuiCommandType::Guard);
    assert_eq!(availability(&w, &guard, &o), A::Restricted);
    // a disabled underpowered object with a button that ignores it
    let mut ignores = CbButton::new("I", GuiCommandType::Guard);
    ignores.options = opt::IGNORES_UNDERPOWERED;
    o.only_underpowered = true;
    assert_eq!(availability(&w, &ignores, &o), A::Available);
    o.disabled = false;
    // a moving unit and a button that must be stopped
    let mut must = CbButton::new("M", GuiCommandType::Guard);
    must.options = opt::MUST_BE_STOPPED;
    o.has_ai = true;
    o.ai_moving = true;
    assert_eq!(availability(&w, &must, &o), A::Restricted);
}

#[test]
fn availability_of_build_commands() {
    use CommandAvailability as A;
    let mut w = World::new();
    let mut unit = CbButton::new("U", GuiCommandType::UnitBuild);
    unit.thing = Some(3);
    let mut o = CbObject {
        id: ObjectId(1),
        production: Some(CbProductionQueue::default()),
        ..Default::default()
    };
    assert_eq!(availability(&w, &unit, &o), A::Available);
    w.make = Some(CanMakeType::NoMoney);
    assert_eq!(availability(&w, &unit, &o), A::Restricted);
    w.make = None;
    w.can_build = false;
    assert_eq!(availability(&w, &unit, &o), A::Restricted);
    w.can_build = true;
    // a full queue
    o.production = Some(CbProductionQueue {
        entries: (0..9)
            .map(|i| CbProduction::Unit {
                production_id: i,
                thing: 3,
                percent: 0,
            })
            .collect(),
    });
    assert_eq!(availability(&w, &unit, &o), A::Restricted);
    // a dozer construct button on something that is not a dozer
    let mut dozer = CbButton::new("D", GuiCommandType::DozerConstruct);
    dozer.thing = Some(3);
    assert_eq!(availability(&w, &dozer, &o), A::Restricted);
    o.kinds = kind_bit(KindOfType::Dozer);
    o.has_ai = true;
    o.has_dozer_ai = true;
    assert_eq!(availability(&w, &dozer, &o), A::Available);
    o.dozer_build_pending = true;
    assert_eq!(availability(&w, &dozer, &o), A::Restricted);
}

#[test]
fn availability_of_weapon_and_power_buttons() {
    use CommandAvailability as A;
    struct P(World, PowerState, CbWeapon);
    impl ControlBarHost for P {
        fn power_state(&self, _o: ObjectId, _b: &CbButton) -> PowerState {
            self.1
        }
        fn weapon(
            &self,
            _o: ObjectId,
            _s: zh_logic::object::weapon_set::WeaponSlotType,
        ) -> CbWeapon {
            self.2
        }
    }
    let o = CbObject {
        has_ai: true,
        ..Default::default()
    };
    let power = CbButton::new("P", GuiCommandType::SpecialPower);
    let fire = CbButton::new("F", GuiCommandType::FireWeapon);
    let bar = ControlBar::new();
    let mut p = P(World::new(), PowerState::NotReady(40), CbWeapon::default());
    assert_eq!(
        bar.get_command_availability(&p, &power, Some(&o), false),
        (A::NotReady, Some(40))
    );
    p.1 = PowerState::AbilityInUse;
    assert_eq!(
        bar.get_command_availability(&p, &power, Some(&o), false).0,
        A::Restricted
    );
    p.1 = PowerState::BattlePlanActive;
    assert_eq!(
        bar.get_command_availability(&p, &power, Some(&o), false).0,
        A::Active
    );
    p.1 = PowerState::Ready;
    assert_eq!(
        bar.get_command_availability(&p, &power, Some(&o), false).0,
        A::Available
    );
    // no weapon in the slot: restricted; a clip reloading: not ready with a clock
    assert_eq!(
        bar.get_command_availability(&p, &fire, Some(&o), false).0,
        A::Restricted
    );
    p.2 = CbWeapon {
        present: true,
        reloading_clip: Some(60),
        ..Default::default()
    };
    assert_eq!(
        bar.get_command_availability(&p, &fire, Some(&o), false),
        (A::NotReady, Some(60))
    );
    p.2 = CbWeapon {
        present: true,
        ready_to_fire: true,
        ..Default::default()
    };
    assert_eq!(
        bar.get_command_availability(&p, &fire, Some(&o), false).0,
        A::Available
    );
    p.2.next_shot_now = true;
    assert_eq!(
        bar.get_command_availability(&p, &fire, Some(&o), false).0,
        A::NotReady
    );
}

#[test]
fn update_applies_availability_to_the_slots_and_the_veteran_overlay() {
    let mut w = World::new();
    let mut build = CbButton::new("U", GuiCommandType::UnitBuild);
    build.thing = Some(3);
    w.buttons.push(build);
    let mut check = CbButton::new("C", GuiCommandType::ToggleOvercharge);
    check.options = opt::CHECK_LIKE;
    w.buttons.push(check);
    w.set("S", &[(0, 0), (1, 1)]);
    let o = w.add_object(1, "S");
    o.production = Some(CbProductionQueue::default());
    o.overcharge_active = true;
    w.select(&[1]);
    let mut bar = evaluated(&mut w);
    assert!(
        bar.slots[1].checked,
        "check-like buttons show an active command"
    );
    w.make = Some(CanMakeType::NoMoney);
    bar.update(&mut w, 1);
    assert!(!bar.slots[0].enabled);
    // the object is gone: the bar goes back to nothing
    w.objects.clear();
    bar.update(&mut w, 2);
    assert_eq!(bar.context, ControlBarContext::None);
}

#[test]
fn build_queue_shows_when_the_object_produces() {
    let mut w = World::new();
    let cancel = w.add_button(
        "Command_CancelUnitCreate",
        GuiCommandType::CancelUnitBuild,
        0,
    );
    let up = w.add_button(
        "Command_CancelUpgradeCreate",
        GuiCommandType::CancelUpgrade,
        0,
    );
    w.set("S", &[]);
    let o = w.add_object(1, "S");
    o.production = Some(CbProductionQueue {
        entries: vec![
            CbProduction::Unit {
                production_id: 11,
                thing: 3,
                percent: 30,
            },
            CbProduction::Upgrade {
                upgrade: 4,
                percent: 0,
            },
        ],
    });
    w.select(&[1]);
    let bar = evaluated(&mut w);
    assert!(bar.parents.build_queue);
    assert_eq!(bar.portrait, None);
    assert_eq!(bar.queue[0].command, Some(cancel));
    assert_eq!(bar.queue[0].production_id, Some(11));
    assert_eq!(bar.queue[1].command, Some(up));
    assert_eq!(bar.queue[1].upgrade, Some(4));
    assert!(!bar.queue[2].enabled);
    assert_eq!(bar.displayed_queue_count, 2);
}

fn clicked(w: &mut World, bar: &mut ControlBar, target: ClickTarget) -> ClickOutcome {
    bar.process_command_ui(w, target)
}

#[test]
fn click_on_a_unit_build_button_queues_a_unit_or_says_why_not() {
    let mut w = World::new();
    let mut build = CbButton::new("U", GuiCommandType::UnitBuild);
    build.thing = Some(3);
    w.buttons.push(build);
    w.set("S", &[(0, 0)]);
    w.add_object(1, "S").production = Some(CbProductionQueue::default());
    w.select(&[1]);
    let mut bar = evaluated(&mut w);
    let out = clicked(&mut w, &mut bar, ClickTarget::Slot(0));
    assert_eq!(out.status, CbCommandStatus::CommandUsed);
    assert_eq!(out.messages.len(), 1);
    let m = &out.messages[0];
    assert_eq!(m.message_type(), GameMessageType::MsgQueueUnitCreate);
    assert_eq!(m.get_argument(0).integer, 3);
    assert_eq!(m.get_argument(1).integer, 7);
    assert_eq!(
        w.placed,
        Some((None, None)),
        "a click cancels a pending placement first"
    );
    w.make = Some(CanMakeType::QueueFull);
    let out = clicked(&mut w, &mut bar, ClickTarget::Slot(0));
    assert!(out.messages.is_empty());
    assert_eq!(w.messages, vec!["GUI:ProductionQueueFull"]);
}

#[test]
fn click_on_a_button_that_needs_a_target_sets_the_gui_command() {
    let mut w = World::new();
    let b = w.add_button(
        "Fire",
        GuiCommandType::FireWeapon,
        opt::NEED_TARGET_POS | opt::USES_MINE_CLEARING_WEAPONSET,
    );
    w.set("S", &[(0, b)]);
    w.add_object(1, "S").has_ai = true;
    w.select(&[1]);
    let mut bar = evaluated(&mut w);
    let out = clicked(&mut w, &mut bar, ClickTarget::Slot(0));
    assert_eq!(w.gui_command, Some(b));
    assert_eq!(out.messages.len(), 1);
    assert_eq!(
        out.messages[0].message_type(),
        GameMessageType::MsgSetMineClearingDetail
    );
}

#[test]
fn click_on_simple_buttons_gives_their_messages() {
    let mut w = World::new();
    let stop = w.add_button("Stop", GuiCommandType::Stop, 0);
    let sell = w.add_button("Sell", GuiCommandType::Sell, 0);
    let am = w.add_button("AM", GuiCommandType::AttackMove, 0);
    let mut fire = CbButton::new("Fire", GuiCommandType::FireWeapon);
    fire.max_shots_to_fire = 3;
    w.buttons.push(fire);
    let fire = w.buttons.len() - 1;
    let mut sp = CbButton::new("SP", GuiCommandType::SpecialPower);
    sp.special_power = Some(12);
    sp.options = opt::OPTION_ONE;
    w.buttons.push(sp);
    let sp = w.buttons.len() - 1;
    w.set("S", &[(0, stop), (1, sell), (2, am), (3, fire), (4, sp)]);
    w.add_object(1, "S").has_ai = true;
    w.select(&[1]);
    let mut bar = evaluated(&mut w);
    let kinds: Vec<_> = (0..5)
        .map(|i| {
            let out = clicked(&mut w, &mut bar, ClickTarget::Slot(i));
            assert_eq!(out.status, CbCommandStatus::CommandUsed);
            out.messages
        })
        .collect();
    assert_eq!(kinds[0][0].message_type(), GameMessageType::MsgDoStop);
    assert_eq!(kinds[1][0].message_type(), GameMessageType::MsgSell);
    assert_eq!(
        kinds[2][0].message_type(),
        GameMessageType::MsgMetaToggleAttackmove
    );
    assert_eq!(kinds[3][0].message_type(), GameMessageType::MsgDoWeapon);
    assert_eq!(kinds[3][0].get_argument(1).integer, 3);
    assert_eq!(
        kinds[4][0].message_type(),
        GameMessageType::MsgDoSpecialPower
    );
    assert_eq!(kinds[4][0].get_argument(0).integer, 12);
    assert_eq!(kinds[4][0].get_argument(1).integer, opt::OPTION_ONE as Int);
    assert_eq!(kinds[4][0].get_argument(2).object_id, ObjectId::INVALID);
}

#[test]
fn click_on_the_dozer_construct_button_starts_placement() {
    let mut w = World::new();
    let mut b = CbButton::new("Dozer", GuiCommandType::DozerConstruct);
    b.thing = Some(8);
    w.buttons.push(b);
    w.set("S", &[(0, 0)]);
    w.add_object(1, "S");
    w.select(&[1]);
    let mut bar = evaluated(&mut w);
    let out = clicked(&mut w, &mut bar, ClickTarget::Slot(0));
    assert!(out.messages.is_empty());
    assert_eq!(w.placed, Some((Some(8), Some(DrawableId(101)))));
    w.make = Some(CanMakeType::NoMoney);
    clicked(&mut w, &mut bar, ClickTarget::Slot(0));
    assert_eq!(w.messages, vec!["GUI:NotEnoughMoneyToBuild"]);
}

#[test]
fn click_on_a_transport_exit_button_sends_the_contained_object_out() {
    let mut w = World::new();
    let exit = w.add_button("Exit", GuiCommandType::ExitContainer, 0);
    w.set("S", &[(0, exit), (1, exit)]);
    let o = w.add_object(1, "S");
    o.contain = Some(CbContain {
        contain_max: 2,
        contain_count: 1,
        displayed_on_control_bar: true,
        contained: vec![CbContained {
            id: ObjectId(40),
            veterancy: 0,
        }],
        ..Default::default()
    });
    w.select(&[1]);
    let mut bar = evaluated(&mut w);
    assert_eq!(bar.slots[0].contained, Some(ObjectId(40)));
    // doTransportInventoryUI disables the seats, but updateContextCommand (which populateCommand
    // runs last) enables every exit button the object may use, empty or not.
    assert!(bar.slots[0].enabled && bar.slots[1].enabled);
    assert_eq!(bar.slots[1].contained, None);
    let out = clicked(&mut w, &mut bar, ClickTarget::Slot(0));
    assert_eq!(out.messages[0].message_type(), GameMessageType::MsgExit);
    assert_eq!(out.messages[0].get_argument(0).object_id, ObjectId(40));
    let out = clicked(&mut w, &mut bar, ClickTarget::Slot(1));
    assert!(out.messages.is_empty());
}

#[test]
fn click_on_purchase_science_buys_the_first_science_that_can_be_bought() {
    struct S(World);
    impl ControlBarHost for S {
        fn button(&self, id: ButtonId) -> Option<CbButton> {
            ControlBarHost::button(&self.0, id)
        }
    }
    impl CommandUiHost for S {
        fn can_purchase_science(&self, s: Int) -> bool {
            s == 6
        }
    }
    let mut w = World::new();
    let mut b = CbButton::new("Sci", GuiCommandType::PurchaseScience);
    b.sciences = vec![5, 6, 7];
    w.buttons.push(b);
    let mut s = S(w);
    let mut bar = ControlBar::new();
    bar.slots[0].command = Some(0);
    let out = bar.process_command_ui(&mut s, ClickTarget::Slot(0));
    assert_eq!(
        out.messages[0].message_type(),
        GameMessageType::MsgPurchaseScience
    );
    assert_eq!(out.messages[0].get_argument(0).integer, 6);
    assert!(bar.ui_dirty);
}

#[test]
fn click_with_nothing_selected_goes_back_to_the_empty_context() {
    let mut w = World::new();
    let stop = w.add_button("Stop", GuiCommandType::Stop, 0);
    let mut bar = ControlBar::new();
    bar.slots[0].command = Some(stop);
    bar.context = ControlBarContext::Command;
    let out = clicked(&mut w, &mut bar, ClickTarget::Slot(0));
    assert_eq!(out.status, CbCommandStatus::CommandNotUsed);
    assert_eq!(bar.context, ControlBarContext::None);
}

#[test]
fn sell_and_evacuate_work_on_a_disabled_object_but_not_a_subdued_one() {
    use CommandAvailability as A;
    let w = World::new();
    let sell = CbButton::new("Sell", GuiCommandType::Sell);
    let mut o = CbObject {
        disabled: true,
        ..Default::default()
    };
    assert_eq!(availability(&w, &sell, &o), A::Available);
    o.subdued = true;
    assert_eq!(availability(&w, &sell, &o), A::Restricted);
    o.script_unsellable = true;
    assert_eq!(availability(&w, &sell, &o), A::Hidden);
    let evac = CbButton::new("Evac", GuiCommandType::Evacuate);
    let mut o = CbObject {
        disabled: true,
        contain: Some(CbContain {
            contain_count: 2,
            ..Default::default()
        }),
        ..Default::default()
    };
    assert_eq!(availability(&w, &evac, &o), A::Available);
    o.contain.as_mut().unwrap().contain_count = 0;
    assert_eq!(availability(&w, &evac, &o), A::Restricted);
}

#[test]
fn flashing_buttons_toggle_every_ten_frames() {
    let mut w = World::new();
    let stop = w.add_button("Stop", GuiCommandType::Stop, 0);
    w.set("S", &[(0, stop)]);
    w.add_object(1, "S");
    w.select(&[1]);
    let mut bar = evaluated(&mut w);
    bar.flash = true;
    w.flash.insert(stop, 2);
    bar.update(&mut w, 5);
    assert!(!bar.slots[0].flashing);
    bar.update(&mut w, 10);
    assert!(bar.slots[0].flashing);
    assert_eq!(w.flash[&stop], 1);
    bar.update(&mut w, 20);
    assert!(!bar.slots[0].flashing);
    assert!(
        !bar.flash,
        "the bar stops flashing when the last count runs out"
    );
}
