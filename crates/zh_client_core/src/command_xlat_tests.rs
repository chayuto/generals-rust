//! Unit tests of `CommandTranslator` (`command_xlat.rs`): the C++ text of `CommandXlat.cpp` is the
//! reference, there is no oracle run (see the module doc).

use std::collections::BTreeMap;

use zh_common::math::{Coord3D, ICoord2D, IRegion2D};
use zh_common::types::{DrawableId, ObjectId, Relationship};
use zh_logic::gamelogic::message_stream::{GameMessage, GameMessageType as T};
use zh_logic::rules::command_button::GuiCommandType;
use zh_logic::rules::kind_of::KindOfType as K;

use crate::command_xlat::*;
use crate::input::{Keyboard, Mouse};
use crate::select_xlat::{
    kind_bit, DrawableView, GuiCommandView, KindMask, ObjectView, SelectionHost,
};
use crate::xlat::{ClientHost, ClientStream, PRIORITY_COMMAND};

#[derive(Default)]
struct Host {
    /// By drawable id: (relationship, kinds, locally controlled).
    things: BTreeMap<i32, (Relationship, KindMask, bool)>,
    selected: Vec<i32>,
    force_attack: bool,
    force_move: bool,
    prefer: bool,
    waypoint: bool,
    attack_move: bool,
    alt_mouse: bool,
    gui: Option<GuiCommandView>,
    controllable: bool,
    actions: Vec<(ActionType, i32)>,
    attack: Option<CanAttackResult>,
    force_attack_result: Option<CanAttackResult>,
    quick_path: bool,
    double_click_attack_move: bool,
    voice: Vec<T>,
    picked: Option<i32>,
    radar_jumps: u32,
}

impl crate::look_at::ViewHost for Host {
    fn is_in_force_attack_mode(&self) -> bool {
        self.force_attack
    }
    fn use_alternate_mouse(&self) -> bool {
        self.alt_mouse
    }
}
impl crate::place_xlat::PlaceHost for Host {}
impl SelectionHost for Host {
    fn ui_gui_command(&self) -> Option<GuiCommandView> {
        self.gui
    }
    fn ui_set_force_attack_mode(&mut self, on: bool) {
        self.force_attack = on;
    }
    fn ui_is_force_move_mode(&self) -> bool {
        self.force_move
    }
    fn ui_is_prefer_selection_mode(&self) -> bool {
        self.prefer
    }
    fn ui_selected_drawables(&self) -> Vec<DrawableId> {
        self.selected.iter().map(|&i| DrawableId(i)).collect()
    }
    fn ui_selected_objects_controllable(&self) -> bool {
        self.controllable
    }
    fn view_pick_drawable(&self, _p: ICoord2D, _f: bool, _t: u32) -> Option<DrawableId> {
        self.picked.map(DrawableId)
    }
    fn view_screen_to_terrain(&self, p: ICoord2D) -> Option<Coord3D> {
        Some(Coord3D::new(p.x as f32, p.y as f32, 0.0))
    }
    fn drawable(&self, id: DrawableId) -> Option<DrawableView> {
        let (relationship, kinds, mine) = *self.things.get(&id.0)?;
        Some(DrawableView {
            id,
            object: Some(ObjectView {
                id: ObjectId(id.0 + 100),
                effectively_dead: false,
                unselectable_or_masked: false,
                masked: false,
                selectable: true,
                mass_selectable: true,
                locally_controlled: mine,
                relationship,
                contained: false,
            }),
            hidden: false,
            obscured_by_shroud: false,
            position: Coord3D::new(id.0 as f32, 0.0, 0.0),
            template: 1,
            kinds,
            selected: self.selected.contains(&id.0),
            selectable: true,
            mass_selectable: true,
            open_container_drawable: None,
        })
    }
}
impl CommandHost for Host {
    fn view_last_radar_event(&mut self) {
        self.radar_jumps += 1;
    }
    fn ui_is_waypoint_mode(&self) -> bool {
        self.waypoint
    }
    fn ui_set_waypoint_mode(&mut self, on: bool) {
        self.waypoint = on;
    }
    fn ui_is_attack_move_mode(&self) -> bool {
        self.attack_move
    }
    fn ui_toggle_attack_move_mode(&mut self) {
        self.attack_move = !self.attack_move;
    }
    fn ui_set_force_move_mode(&mut self, on: bool) {
        self.force_move = on;
    }
    fn ui_set_prefer_selection_mode(&mut self, on: bool) {
        self.prefer = on;
    }
    fn can_selected_do_action(
        &self,
        action: ActionType,
        target: Option<ObjectId>,
        _rule: SelectionRule,
        _special: bool,
    ) -> bool {
        target.is_some_and(|t| self.actions.contains(&(action, t.0 - 100)))
    }
    fn can_selected_attack(&self, _t: Option<ObjectId>, _f: bool) -> CanAttackResult {
        self.attack.unwrap_or(CanAttackResult::NotPossible)
    }
    fn can_any_force_attack(&self, _v: Option<ObjectId>, _p: Option<Coord3D>) -> CanAttackResult {
        self.force_attack_result
            .unwrap_or(CanAttackResult::NotPossible)
    }
    fn valid_quick_path(&self, _p: Coord3D) -> bool {
        self.quick_path
    }
    fn voice_response(&mut self, t: T) {
        self.voice.push(t);
    }
    fn double_click_attack_move(&self) -> bool {
        self.double_click_attack_move
    }
    fn command_select_count(&self) -> i32 {
        self.selected.len() as i32
    }
}
impl ClientHost for Host {}

const ENEMY: i32 = 7;
const MINE: i32 = 8;
const BUNKER: i32 = 9;

fn host() -> Host {
    let mut h = Host {
        controllable: true,
        quick_path: true,
        selected: vec![1],
        ..Host::default()
    };
    h.things
        .insert(1, (Relationship::Allies, kind_bit(K::Selectable), true));
    h.things.insert(
        ENEMY,
        (Relationship::Enemies, kind_bit(K::Selectable), false),
    );
    h.things
        .insert(MINE, (Relationship::Allies, kind_bit(K::Selectable), true));
    h.things
        .insert(BUNKER, (Relationship::Allies, kind_bit(K::Structure), true));
    h
}

fn pixel_msg(t: T, x: i32, y: i32) -> GameMessage {
    let mut m = GameMessage::new(t, 0);
    m.append_pixel_argument(ICoord2D { x, y });
    m
}

fn click_msg(t: T, x: i32, y: i32) -> GameMessage {
    let mut m = GameMessage::new(t, 0);
    m.append_pixel_region_argument(IRegion2D {
        lo: ICoord2D { x, y },
        hi: ICoord2D { x, y },
    });
    m.append_integer_argument(0);
    m
}

fn run(host: &mut Host, msgs: Vec<GameMessage>) -> Vec<GameMessage> {
    let mut stream = ClientStream::new();
    stream.attach_translator(Box::new(CommandTranslator::new()), PRIORITY_COMMAND);
    for m in msgs {
        stream.list.append_message(m);
    }
    let (kb, mouse) = (Keyboard::new(), Mouse::new());
    stream.propagate_messages(&kb, &mouse, host)
}

fn with_team() -> GameMessage {
    GameMessage::new(T::MsgCreateSelectedGroupNoSound, 0)
}

fn types(out: &[GameMessage]) -> Vec<T> {
    out.iter().map(|m| m.message_type()).collect()
}

#[test]
fn a_click_on_the_ground_moves_the_team_and_is_eaten() {
    let mut h = host();
    let out = run(
        &mut h,
        vec![with_team(), click_msg(T::MsgMouseLeftClick, 40, 50)],
    );
    assert_eq!(
        types(&out),
        vec![T::MsgCreateSelectedGroupNoSound, T::MsgDoMoveto]
    );
    assert_eq!(
        out[1].get_argument(0).location,
        Coord3D::new(40.0, 50.0, 0.0)
    );
    assert_eq!(h.voice, vec![T::MsgDoMoveto]);
}

#[test]
fn without_a_team_nothing_moves_but_the_click_is_eaten() {
    let mut h = host();
    let out = run(&mut h, vec![click_msg(T::MsgMouseLeftClick, 40, 50)]);
    assert!(out.is_empty());
}

#[test]
fn the_move_follows_the_mode_waypoint_attack_move_force_move() {
    let cases: [(fn(&mut Host), T); 3] = [
        (|h| h.waypoint = true, T::MsgAddWaypoint),
        (|h| h.attack_move = true, T::MsgDoAttackmoveto),
        (|h| h.force_move = true, T::MsgDoForcemoveto),
    ];
    for (set, want) in cases {
        let mut h = host();
        set(&mut h);
        let out = run(
            &mut h,
            vec![with_team(), click_msg(T::MsgMouseLeftClick, 1, 2)],
        );
        assert_eq!(out[1].message_type(), want);
    }
}

#[test]
fn a_click_on_an_enemy_that_can_be_attacked_attacks_it() {
    let mut h = host();
    h.picked = Some(ENEMY);
    h.attack = Some(CanAttackResult::Possible);
    let out = run(
        &mut h,
        vec![with_team(), click_msg(T::MsgMouseLeftClick, 7, 0)],
    );
    assert_eq!(out[1].message_type(), T::MsgDoAttackObject);
    assert_eq!(out[1].get_argument(0).object_id, ObjectId(ENEMY + 100));
}

#[test]
fn the_order_of_the_checks_dock_and_repair_come_before_enter_and_attack() {
    let mut h = host();
    h.picked = Some(BUNKER);
    h.attack = Some(CanAttackResult::Possible);
    h.actions = vec![
        (ActionType::EnterObject, BUNKER),
        (ActionType::DockAt, BUNKER),
    ];
    let out = run(
        &mut h,
        vec![with_team(), click_msg(T::MsgMouseLeftClick, 9, 0)],
    );
    assert_eq!(out[1].message_type(), T::MsgDock);
    let mut h = host();
    h.picked = Some(BUNKER);
    h.attack = Some(CanAttackResult::Possible);
    h.actions = vec![(ActionType::EnterObject, BUNKER)];
    let out = run(
        &mut h,
        vec![with_team(), click_msg(T::MsgMouseLeftClick, 9, 0)],
    );
    assert_eq!(out[1].message_type(), T::MsgEnter);
    assert_eq!(out[1].get_argument(0).object_id, ObjectId::INVALID);
    assert_eq!(out[1].get_argument(1).object_id, ObjectId(BUNKER + 100));
}

#[test]
fn force_attack_mode_skips_the_context_orders() {
    let mut h = host();
    h.force_attack = true;
    h.picked = Some(BUNKER);
    h.actions = vec![(ActionType::EnterObject, BUNKER)];
    h.force_attack_result = Some(CanAttackResult::Possible);
    let out = run(
        &mut h,
        vec![with_team(), click_msg(T::MsgMouseLeftClick, 9, 0)],
    );
    assert_eq!(out[1].message_type(), T::MsgDoForceAttackObject);
    // and the ground
    let mut h = host();
    h.force_attack = true;
    h.force_attack_result = Some(CanAttackResult::Possible);
    let out = run(
        &mut h,
        vec![with_team(), click_msg(T::MsgMouseLeftClick, 3, 4)],
    );
    assert_eq!(out[1].message_type(), T::MsgDoForceAttackGround);
    assert_eq!(out[1].get_argument(0).location, Coord3D::new(3.0, 4.0, 0.0));
}

#[test]
fn my_own_unit_is_no_target_in_prefer_selection_mode() {
    let mut h = host();
    h.picked = Some(MINE);
    h.prefer = true;
    h.actions = vec![(ActionType::EnterObject, MINE)];
    let out = run(
        &mut h,
        vec![with_team(), click_msg(T::MsgMouseLeftClick, 8, 0)],
    );
    assert_eq!(
        types(&out),
        vec![T::MsgCreateSelectedGroupNoSound],
        "the click is eaten, no order"
    );
}

#[test]
fn the_hover_makes_the_hint_for_the_same_decision() {
    let mut h = host();
    h.attack = Some(CanAttackResult::PossibleAfterMoving);
    let mut hover = GameMessage::new(T::MsgMouseoverDrawableHint, 0);
    hover.append_drawable_id_argument(DrawableId(ENEMY));
    let out = run(&mut h, vec![hover]);
    assert_eq!(out[0].message_type(), T::MsgMouseoverDrawableHint);
    assert_eq!(out[1].message_type(), T::MsgDoAttackObjectAfterMovingHint);
    assert_eq!(out[1].get_argument(0).object_id, ObjectId(ENEMY + 100));
    // over the ground: a move hint, or the invalid hint when there is no quick path
    let mut at = GameMessage::new(T::MsgMouseoverLocationHint, 0);
    at.append_location_argument(Coord3D::new(5.0, 6.0, 0.0));
    let out = run(&mut h, vec![at.clone()]);
    assert_eq!(out[1].message_type(), T::MsgDoMovetoHint);
    h.quick_path = false;
    let out = run(&mut h, vec![at]);
    assert_eq!(out[1].message_type(), T::MsgDoInvalidHint);
}

#[test]
fn without_a_controllable_selection_there_is_no_order_and_no_hint() {
    let mut h = host();
    h.controllable = false;
    let out = run(
        &mut h,
        vec![with_team(), click_msg(T::MsgMouseLeftClick, 4, 4)],
    );
    assert_eq!(
        types(&out),
        vec![T::MsgCreateSelectedGroupNoSound, T::MsgMouseLeftClick],
        "no order: the click is kept"
    );
}

#[test]
fn the_alternate_mouse_gives_orders_on_the_right_click_only() {
    let mut h = host();
    h.alt_mouse = true;
    let out = run(
        &mut h,
        vec![with_team(), click_msg(T::MsgMouseLeftClick, 1, 1)],
    );
    assert_eq!(types(&out).len(), 2, "the left click is kept, no order");
    let down = {
        let mut m = pixel_msg(T::MsgRawMouseRightButtonDown, 1, 1);
        m.append_integer_argument(0);
        m.append_integer_argument(100);
        m
    };
    let up = {
        let mut m = pixel_msg(T::MsgRawMouseRightButtonUp, 1, 1);
        m.append_integer_argument(0);
        m.append_integer_argument(110);
        m
    };
    let mut mouse = Mouse::new();
    mouse.drag_tolerance = 8;
    mouse.drag_tolerance_ms = 500;
    let mut stream = ClientStream::new();
    stream.attach_translator(Box::new(CommandTranslator::new()), PRIORITY_COMMAND);
    for m in [
        with_team(),
        down,
        up,
        click_msg(T::MsgMouseRightClick, 1, 1),
    ] {
        stream.list.append_message(m);
    }
    let mut h = host();
    h.alt_mouse = true;
    let out = stream.propagate_messages(&Keyboard::new(), &mouse, &mut h);
    assert_eq!(out.last().map(|m| m.message_type()), Some(T::MsgDoMoveto));
}

#[test]
fn a_double_click_guards_the_position_when_the_option_is_on() {
    let mut h = host();
    h.double_click_attack_move = true;
    let out = run(
        &mut h,
        vec![with_team(), click_msg(T::MsgMouseLeftDoubleClick, 20, 30)],
    );
    let guard = out
        .iter()
        .find(|m| m.message_type() == T::MsgDoGuardPosition)
        .unwrap();
    assert_eq!(
        guard.get_argument(0).location,
        Coord3D::new(20.0, 30.0, 0.0)
    );
    assert_eq!(guard.get_argument(1).integer, 0);
}

#[test]
fn a_gui_command_that_does_not_fit_the_target_makes_the_invalid_hint() {
    let mut h = host();
    h.gui = Some(GuiCommandView {
        command: GuiCommandType::FireWeapon,
        options: 0x200,
    });
    h.picked = Some(ENEMY);
    let mut hover = GameMessage::new(T::MsgMouseoverDrawableHint, 0);
    hover.append_drawable_id_argument(DrawableId(ENEMY));
    let out = run(&mut h, vec![hover]);
    assert_eq!(out[1].message_type(), T::MsgInvalidGuicommandHint);
}

#[test]
fn the_modes_and_the_team_state_follow_their_messages() {
    let mut h = host();
    run(
        &mut h,
        vec![
            GameMessage::new(T::MsgMetaBeginWaypoints, 0),
            GameMessage::new(T::MsgMetaBeginForcemove, 0),
            GameMessage::new(T::MsgMetaBeginPreferSelection, 0),
            GameMessage::new(T::MsgMetaBeginForceattack, 0),
        ],
    );
    assert!(h.waypoint && h.force_move && h.prefer && h.force_attack);
    run(
        &mut h,
        vec![
            GameMessage::new(T::MsgMetaEndWaypoints, 0),
            GameMessage::new(T::MsgMetaEndForcemove, 0),
            GameMessage::new(T::MsgMetaEndPreferSelection, 0),
            GameMessage::new(T::MsgMetaEndForceattack, 0),
        ],
    );
    assert!(!h.waypoint && !h.force_move && !h.prefer && !h.force_attack);
    // a destroyed group ends the team: the next click moves nobody
    let out = run(
        &mut h,
        vec![
            with_team(),
            GameMessage::new(T::MsgDestroySelectedGroup, 0),
            click_msg(T::MsgMouseLeftClick, 2, 2),
        ],
    );
    assert_eq!(
        types(&out),
        vec![T::MsgCreateSelectedGroupNoSound, T::MsgDestroySelectedGroup]
    );
}

#[test]
fn the_space_bars_meta_message_asks_the_host_to_look_at_the_last_radar_event_and_is_eaten() {
    let mut h = host();
    let out = run(
        &mut h,
        vec![
            GameMessage::new(T::MsgMetaViewLastRadarEvent, 0),
            GameMessage::new(T::MsgMetaViewLastRadarEvent, 0),
        ],
    );
    assert_eq!(h.radar_jumps, 2);
    assert!(types(&out).is_empty(), "the message is destroyed");
}

#[test]
fn the_toggle_message_enters_and_leaves_attack_move_mode_and_the_mode_decides_the_click() {
    // `MSG_META_TOGGLE_ATTACKMOVE` (the key, and the bar's button through the stream) flips the
    // mode: the next click on the ground is an attack-move, a second toggle makes it a move.
    let mut h = host();
    run(&mut h, vec![GameMessage::new(T::MsgMetaToggleAttackmove, 0)]);
    assert!(h.attack_move, "the first toggle entered the mode");
    let out = run(
        &mut h,
        vec![with_team(), click_msg(T::MsgMouseLeftClick, 1, 2)],
    );
    assert_eq!(out[1].message_type(), T::MsgDoAttackmoveto);
    run(&mut h, vec![GameMessage::new(T::MsgMetaToggleAttackmove, 0)]);
    assert!(!h.attack_move, "the second toggle left it");
    let out = run(
        &mut h,
        vec![with_team(), click_msg(T::MsgMouseLeftClick, 1, 2)],
    );
    assert_eq!(out[1].message_type(), T::MsgDoMoveto);
}
