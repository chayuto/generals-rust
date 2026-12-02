//! `PlaceEventTranslator`: the building-placement mode (anchor with the left button, rotate by
//! dragging, confirm with the click, cancel with the right button) and the construction messages
//! it sends (`MSG_DOZER_CONSTRUCT`, the line-build variant, a special power built like a structure).
//!
//! Reference: `vendor/GeneralsX/Core/GameEngine/Source/GameClient/MessageStream/PlaceEventTranslator.cpp`.
//!
//! Every question about the build (what is pending, where it is anchored, whether the builder can
//! make it, whether the place is legal) goes through [`PlaceHost`], as the C++ asks `TheInGameUI`,
//! `TheBuildAssistant`, `TheGameLogic` and `TheTacticalView`. The right-button cancel of a pending
//! build is in `SelectionTranslator`.
//!
//! No packet. Not compared with the reference: its answers come from `BuildAssistant` and
//! `ProductionUpdate` on a live map, which the headless oracle does not have; unit tests below
//! follow the C++ text.

use zh_common::math::{Coord3D, ICoord2D};
use zh_common::types::{Int, ObjectId, Real, UnsignedInt};
use zh_logic::gamelogic::message_stream::{GameMessage, GameMessageDisposition, GameMessageType};
use zh_logic::modules::module::CanMakeType;
use zh_logic::player::build_assistant::LegalBuildCode;

use crate::xlat::{ClientTranslator, XlatCtx};

/// The `ThingTemplate` being placed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingBuild {
    /// `ThingTemplate::getTemplateID`.
    pub template_id: Int,
    /// `TheBuildAssistant->isLineBuildTemplate`.
    pub is_line_build: bool,
}

/// The special power a builder constructs like a structure
/// (`getSpecialPowerConstructionCommandButton`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConstructPower {
    /// `getSpecialPowerTemplate()->getID()`.
    pub special_power_id: Int,
    /// `CommandButton::getOptions`.
    pub options: UnsignedInt,
}

/// What the placement translator asks of the world.
pub trait PlaceHost {
    /// `TheInGameUI->getPendingPlaceType()`.
    fn place_pending_build(&self) -> Option<PendingBuild> {
        None
    }
    /// `TheInGameUI->isPlacementAnchored()`.
    fn place_is_anchored(&self) -> bool {
        false
    }
    /// `TheInGameUI->setPlacementStart(&mouse)` (or `nullptr`).
    fn place_set_start(&mut self, _start: Option<ICoord2D>) {}
    /// `TheInGameUI->setPlacementEnd(&mouse)`.
    fn place_set_end(&mut self, _end: ICoord2D) {}
    /// `TheInGameUI->getPlacementAngle()`.
    fn place_angle(&self) -> Real {
        0.0
    }
    /// `TheInGameUI->getPlacementPoints(&start, &end)`.
    fn place_points(&self) -> (ICoord2D, ICoord2D) {
        (ICoord2D::default(), ICoord2D::default())
    }
    /// `TheInGameUI->setRadiusCursorNone()`.
    fn place_radius_cursor_none(&mut self) {}
    /// `TheInGameUI->getPendingPlaceSourceObjectID`, when `TheGameLogic->findObjectByID` finds it.
    fn place_builder(&self) -> Option<ObjectId> {
        None
    }
    /// `TheInGameUI->placeBuildAvailable(nullptr, nullptr)`.
    fn place_cancel(&mut self) {}
    /// `TheInGameUI->clearAttackMoveToMode()`.
    fn place_clear_attack_move_to_mode(&mut self) {}
    /// `TheBuildAssistant->canMakeUnit(builder, build)`.
    fn place_can_make(&self, _builder: ObjectId, _build: PendingBuild) -> CanMakeType {
        CanMakeType::Ok
    }
    /// `TheBuildAssistant->isLocationLegalToBuild` with the placement flags of the click.
    fn place_is_location_legal(
        &mut self,
        _builder: ObjectId,
        _build: PendingBuild,
        _at: Coord3D,
        _angle: Real,
    ) -> LegalBuildCode {
        LegalBuildCode::Ok
    }
    /// `builder->getProductionUpdateInterface()->getSpecialPowerConstructionCommandButton()`.
    fn place_construct_power(&self, _builder: ObjectId) -> Option<ConstructPower> {
        None
    }
    /// `TheInGameUI->message(label)`.
    fn place_message(&mut self, _label: &str) {}
    /// `TheEva->setShouldPlay(EVA_InsufficientFunds)`.
    fn place_eva_insufficient_funds(&mut self) {}
    /// `TheInGameUI->displayCantBuildMessage(lbc)` and the `VoiceNoBuild` and `NoCanDoSound` sounds.
    fn place_cant_build(&mut self, _builder: ObjectId, _code: LegalBuildCode) {}
    /// `pickAndPlayUnitVoiceResponse(selected, msgType)`.
    fn place_voice_response(&mut self, _msg_type: GameMessageType) {}
    /// `TheGameLogic->getFrame()`.
    fn place_logic_frame(&self) -> UnsignedInt {
        0
    }
}

/// `PLACEMENT_DRAG_THRESHOLD_DIST`: pixels away from the anchor before the drag turns the building.
const PLACEMENT_DRAG_THRESHOLD_DIST: Int = 5;

/// `PlaceEventTranslator`.
#[derive(Debug)]
pub struct PlaceEventTranslator {
    frame_of_up_button: Int,
}

impl Default for PlaceEventTranslator {
    fn default() -> Self {
        Self::new()
    }
}

impl PlaceEventTranslator {
    pub fn new() -> Self {
        Self {
            frame_of_up_button: -1,
        }
    }

    /// `m_frameOfUpButton`: the logic frame of the last confirm or cancel click (`-1` before).
    pub fn frame_of_up_button(&self) -> Int {
        self.frame_of_up_button
    }

    fn on_button_down(
        &mut self,
        msg: &GameMessage,
        ctx: &mut XlatCtx<'_>,
    ) -> GameMessageDisposition {
        let Some(_build) = ctx.host.place_pending_build() else {
            return GameMessageDisposition::KeepMessage;
        };
        if ctx.host.place_is_anchored() {
            return GameMessageDisposition::KeepMessage;
        }
        let mouse = msg.get_argument(0).pixel;
        if ctx.host.view_screen_to_terrain(mouse).is_none() || ctx.host.place_builder().is_none() {
            ctx.host.place_cancel();
            return GameMessageDisposition::KeepMessage;
        }
        ctx.host.place_set_start(Some(mouse));
        GameMessageDisposition::DestroyMessage
    }

    fn on_click(&mut self, ctx: &mut XlatCtx<'_>) -> GameMessageDisposition {
        let build = ctx.host.place_pending_build();
        ctx.host.place_radius_cursor_none();
        let mut disp = GameMessageDisposition::KeepMessage;
        if let Some(build) = build.filter(|_| ctx.host.place_is_anchored()) {
            let angle = ctx.host.place_angle();
            let (anchor_start, anchor_end) = ctx.host.place_points();
            let Some(world_start) = ctx.host.view_screen_to_terrain(anchor_start) else {
                return disp;
            };
            let world_end = ctx.host.view_screen_to_terrain(anchor_end);
            if build.is_line_build && world_end.is_none() {
                return disp;
            }
            let builder = ctx.host.place_builder();
            let cmt = builder.map_or(CanMakeType::Ok, |b| ctx.host.place_can_make(b, build));
            if cmt != CanMakeType::Ok {
                match cmt {
                    CanMakeType::NoMoney => {
                        ctx.host.place_eva_insufficient_funds();
                        ctx.host.place_message("GUI:NotEnoughMoneyToBuild");
                    }
                    CanMakeType::QueueFull => ctx.host.place_message("GUI:ProductionQueueFull"),
                    CanMakeType::ParkingPlacesFull => {
                        ctx.host.place_message("GUI:ParkingPlacesFull")
                    }
                    CanMakeType::MaxedOutForPlayer => ctx.host.place_message("GUI:UnitMaxedOut"),
                    _ => ctx.host.place_cancel(),
                }
                return disp;
            }
            // the C++ asserts that the builder exists
            let Some(builder) = builder else {
                return disp;
            };
            let lbc = ctx
                .host
                .place_is_location_legal(builder, build, world_start, angle);
            if lbc == LegalBuildCode::Ok {
                let mut sent_power = false;
                if let Some(power) = ctx.host.place_construct_power(builder) {
                    let id = ctx.append_message(GameMessageType::MsgDoSpecialPowerAtLocation);
                    if let Some(m) = ctx.list.get_message_mut(id) {
                        m.append_integer_argument(power.special_power_id);
                        m.append_location_argument(world_start);
                        m.append_real_argument(angle);
                        m.append_object_id_argument(ObjectId::INVALID);
                        m.append_integer_argument(power.options as Int);
                        m.append_object_id_argument(builder);
                    }
                    ctx.host.place_cancel();
                    sent_power = true;
                }
                if !sent_power {
                    let t = if build.is_line_build {
                        GameMessageType::MsgDozerConstructLine
                    } else {
                        GameMessageType::MsgDozerConstruct
                    };
                    let id = ctx.append_message(t);
                    if let Some(m) = ctx.list.get_message_mut(id) {
                        m.append_integer_argument(build.template_id);
                        m.append_location_argument(world_start);
                        m.append_real_argument(angle);
                        if build.is_line_build {
                            m.append_location_argument(world_end.unwrap_or_default());
                        }
                    }
                    ctx.host.place_voice_response(t);
                    ctx.host.place_cancel();
                }
            } else {
                ctx.host.place_cant_build(builder, lbc);
                ctx.host.place_set_start(None);
            }
            disp = GameMessageDisposition::DestroyMessage;
            self.frame_of_up_button = ctx.host.place_logic_frame() as Int;
        }
        if disp == GameMessageDisposition::DestroyMessage {
            ctx.host.place_clear_attack_move_to_mode();
        }
        disp
    }

    fn on_position(&mut self, msg: &GameMessage, ctx: &mut XlatCtx<'_>) -> GameMessageDisposition {
        if !ctx.host.place_is_anchored() {
            return GameMessageDisposition::KeepMessage;
        }
        let mouse = msg.get_argument(0).pixel;
        let (start, _) = ctx.host.place_points();
        let x = mouse.x.wrapping_sub(start.x);
        let y = mouse.y.wrapping_sub(start.y);
        // `sqrt((x * x) + (y * y)) >= 5` for an integer sum is `sum >= 25` (a wrapped, negative
        // sum is a NaN in the C++ and compares false either way)
        let sum = x.wrapping_mul(x).wrapping_add(y.wrapping_mul(y));
        if sum >= PLACEMENT_DRAG_THRESHOLD_DIST * PLACEMENT_DRAG_THRESHOLD_DIST {
            ctx.host.place_set_end(mouse);
            return GameMessageDisposition::DestroyMessage;
        }
        GameMessageDisposition::KeepMessage
    }
}

impl ClientTranslator for PlaceEventTranslator {
    fn translate_game_message(
        &mut self,
        msg: &GameMessage,
        ctx: &mut XlatCtx<'_>,
    ) -> GameMessageDisposition {
        use GameMessageType as T;
        match msg.message_type() {
            T::MsgRawMouseLeftDoubleClick | T::MsgRawMouseLeftButtonDown => {
                self.on_button_down(msg, ctx)
            }
            T::MsgMouseLeftDoubleClick | T::MsgMouseLeftClick => self.on_click(ctx),
            T::MsgRawMousePosition => self.on_position(msg, ctx),
            _ => GameMessageDisposition::KeepMessage,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{Keyboard, Mouse};
    use crate::xlat::{ClientHost, ClientStream, PRIORITY_PLACE_EVENT};
    use zh_logic::gamelogic::message_stream::GameMessageList;

    #[derive(Default)]
    struct Host {
        pending: Option<PendingBuild>,
        anchored: bool,
        start: Option<ICoord2D>,
        end: ICoord2D,
        builder: Option<ObjectId>,
        can_make: Option<CanMakeType>,
        legal: Option<LegalBuildCode>,
        power: Option<ConstructPower>,
        log: Vec<String>,
    }
    impl crate::look_at::ViewHost for Host {}
    impl crate::select_xlat::SelectionHost for Host {
        fn view_screen_to_terrain(&self, p: ICoord2D) -> Option<Coord3D> {
            (p.x >= 0).then(|| Coord3D::new(p.x as f32, p.y as f32, 0.0))
        }
    }
    impl ClientHost for Host {}
    impl crate::command_xlat::CommandHost for Host {}
    impl PlaceHost for Host {
        fn place_pending_build(&self) -> Option<PendingBuild> {
            self.pending
        }
        fn place_is_anchored(&self) -> bool {
            self.anchored
        }
        fn place_set_start(&mut self, s: Option<ICoord2D>) {
            self.start = s;
            self.anchored = s.is_some();
            self.log.push(format!("start {s:?}"));
        }
        fn place_set_end(&mut self, e: ICoord2D) {
            self.end = e;
        }
        fn place_angle(&self) -> Real {
            1.5
        }
        fn place_points(&self) -> (ICoord2D, ICoord2D) {
            (self.start.unwrap_or_default(), self.end)
        }
        fn place_builder(&self) -> Option<ObjectId> {
            self.builder
        }
        fn place_cancel(&mut self) {
            self.pending = None;
            self.anchored = false;
            self.log.push("cancel".into());
        }
        fn place_can_make(&self, _b: ObjectId, _t: PendingBuild) -> CanMakeType {
            self.can_make.unwrap_or(CanMakeType::Ok)
        }
        fn place_is_location_legal(
            &mut self,
            _b: ObjectId,
            _t: PendingBuild,
            _at: Coord3D,
            _a: Real,
        ) -> LegalBuildCode {
            self.legal.unwrap_or(LegalBuildCode::Ok)
        }
        fn place_construct_power(&self, _b: ObjectId) -> Option<ConstructPower> {
            self.power
        }
        fn place_message(&mut self, l: &str) {
            self.log.push(l.to_string());
        }
        fn place_cant_build(&mut self, _b: ObjectId, c: LegalBuildCode) {
            self.log.push(format!("cant {c:?}"));
        }
        fn place_logic_frame(&self) -> UnsignedInt {
            77
        }
    }

    fn run(host: &mut Host, msgs: Vec<GameMessage>) -> Vec<GameMessage> {
        let mut stream = ClientStream::new();
        stream.attach_translator(Box::new(PlaceEventTranslator::new()), PRIORITY_PLACE_EVENT);
        for m in msgs {
            stream.list.append_message(m);
        }
        let (kb, mouse) = (Keyboard::new(), Mouse::new());
        stream.propagate_messages(&kb, &mouse, host)
    }

    fn pixel_msg(t: GameMessageType, x: i32, y: i32) -> GameMessage {
        let mut m = GameMessage::new(t, 0);
        m.append_pixel_argument(ICoord2D { x, y });
        m
    }

    fn pending_host() -> Host {
        Host {
            pending: Some(PendingBuild {
                template_id: 42,
                is_line_build: false,
            }),
            builder: Some(ObjectId(9)),
            ..Host::default()
        }
    }

    #[test]
    fn a_left_button_down_anchors_the_building_and_is_eaten() {
        let mut h = pending_host();
        let out = run(
            &mut h,
            vec![pixel_msg(
                GameMessageType::MsgRawMouseLeftButtonDown,
                40,
                50,
            )],
        );
        assert!(out.is_empty());
        assert_eq!(h.start, Some(ICoord2D { x: 40, y: 50 }));
    }

    #[test]
    fn without_a_builder_or_terrain_the_placement_is_cancelled_and_the_click_kept() {
        let mut h = pending_host();
        h.builder = None;
        let out = run(
            &mut h,
            vec![pixel_msg(
                GameMessageType::MsgRawMouseLeftButtonDown,
                40,
                50,
            )],
        );
        assert_eq!(out.len(), 1);
        assert_eq!(h.log, vec!["cancel".to_string()]);
        let mut h = pending_host();
        let out = run(
            &mut h,
            vec![pixel_msg(
                GameMessageType::MsgRawMouseLeftButtonDown,
                -1,
                50,
            )],
        );
        assert_eq!(out.len(), 1);
        assert!(h.pending.is_none());
    }

    #[test]
    fn a_drag_of_five_pixels_turns_the_building_and_is_eaten() {
        let mut h = pending_host();
        h.anchored = true;
        h.start = Some(ICoord2D { x: 100, y: 100 });
        let out = run(
            &mut h,
            vec![
                pixel_msg(GameMessageType::MsgRawMousePosition, 103, 103),
                pixel_msg(GameMessageType::MsgRawMousePosition, 103, 104),
            ],
        );
        assert_eq!(
            out.len(),
            1,
            "3,3 is 4.2 px away: kept; 3,4 is 5 px away: eaten"
        );
        assert_eq!(h.end, ICoord2D { x: 103, y: 104 });
    }

    #[test]
    fn the_click_sends_the_construct_message_and_ends_placement() {
        let mut h = pending_host();
        h.anchored = true;
        h.start = Some(ICoord2D { x: 10, y: 20 });
        let out = run(
            &mut h,
            vec![GameMessage::new(GameMessageType::MsgMouseLeftClick, 0)],
        );
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].message_type(), GameMessageType::MsgDozerConstruct);
        assert_eq!(out[0].get_argument(0).integer, 42);
        assert_eq!(
            out[0].get_argument(1).location,
            Coord3D::new(10.0, 20.0, 0.0)
        );
        assert_eq!(out[0].get_argument(2).real, 1.5);
        assert!(h.pending.is_none());
    }

    #[test]
    fn a_line_build_sends_both_ends() {
        let mut h = pending_host();
        h.pending = Some(PendingBuild {
            template_id: 7,
            is_line_build: true,
        });
        h.anchored = true;
        h.start = Some(ICoord2D { x: 10, y: 20 });
        h.end = ICoord2D { x: 90, y: 20 };
        let out = run(
            &mut h,
            vec![GameMessage::new(GameMessageType::MsgMouseLeftClick, 0)],
        );
        assert_eq!(
            out[0].message_type(),
            GameMessageType::MsgDozerConstructLine
        );
        assert_eq!(
            out[0].get_argument(3).location,
            Coord3D::new(90.0, 20.0, 0.0)
        );
    }

    #[test]
    fn a_builder_that_cannot_make_it_keeps_the_placement_and_says_why() {
        for (cmt, label) in [
            (CanMakeType::NoMoney, "GUI:NotEnoughMoneyToBuild"),
            (CanMakeType::QueueFull, "GUI:ProductionQueueFull"),
            (CanMakeType::ParkingPlacesFull, "GUI:ParkingPlacesFull"),
            (CanMakeType::MaxedOutForPlayer, "GUI:UnitMaxedOut"),
        ] {
            let mut h = pending_host();
            h.anchored = true;
            h.can_make = Some(cmt);
            let out = run(
                &mut h,
                vec![GameMessage::new(GameMessageType::MsgMouseLeftClick, 0)],
            );
            assert_eq!(out.len(), 1, "the click goes on");
            assert_eq!(h.log, vec![label.to_string()]);
            assert!(h.pending.is_some());
        }
    }

    #[test]
    fn an_illegal_place_unanchors_and_eats_the_click() {
        let mut h = pending_host();
        h.anchored = true;
        h.legal = Some(LegalBuildCode::ObjectsInTheWay);
        let out = run(
            &mut h,
            vec![GameMessage::new(GameMessageType::MsgMouseLeftClick, 0)],
        );
        assert!(out.is_empty());
        assert!(h.log.contains(&"cant ObjectsInTheWay".to_string()));
        assert!(h.pending.is_some() && !h.anchored);
    }

    #[test]
    fn a_special_power_built_like_a_structure_fires_at_the_location() {
        let mut h = pending_host();
        h.anchored = true;
        h.start = Some(ICoord2D { x: 5, y: 6 });
        h.power = Some(ConstructPower {
            special_power_id: 3,
            options: 0x200,
        });
        let out = run(
            &mut h,
            vec![GameMessage::new(GameMessageType::MsgMouseLeftClick, 0)],
        );
        assert_eq!(
            out[0].message_type(),
            GameMessageType::MsgDoSpecialPowerAtLocation
        );
        assert_eq!(out[0].get_argument(0).integer, 3);
        assert_eq!(out[0].get_argument(4).integer, 0x200);
        assert_eq!(out[0].get_argument(5).object_id, ObjectId(9));
    }

    #[test]
    fn the_frame_of_the_up_button_is_remembered() {
        let mut t = PlaceEventTranslator::new();
        assert_eq!(t.frame_of_up_button(), -1);
        let mut h = pending_host();
        h.anchored = true;
        let mut list = GameMessageList::new();
        let (kb, mouse) = (Keyboard::new(), Mouse::new());
        let msg = GameMessage::new(GameMessageType::MsgMouseLeftClick, 0);
        let mut ctx = XlatCtx {
            list: &mut list,
            keyboard: &kb,
            mouse: &mouse,
            host: &mut h,
        };
        t.translate_game_message(&msg, &mut ctx);
        assert_eq!(t.frame_of_up_button(), 77);
    }
}
