//! The client's answers to its translators: `TheInGameUI`, `TheTacticalView`, `TheGameClient`
//! and `ThePlayerList`, over the live simulation (`ClientHost` of `zh_client_core::xlat`).
//!
//! [`UiState`] is what `InGameUI` keeps between frames (the selection and the command modes).
//! [`AppHost`] borrows it with the view and a read-only look at the simulation for one pass of
//! the translators. Every object has a drawable whose id is the object's id: `DrawableId(n)` is
//! `ObjectId(n)` (the drawable arena of `zh_client_core::live_client` is keyed by object id too).
//!
//! Not answered yet (the defaults of the traits stand): GUI commands and the control bar, build
//! placement, hot-key squads, select-matching, special powers and the hack orders, the shroud.

use std::collections::BTreeSet;

use zh_client_core::command_xlat::{
    ActionType, CanAttackResult, CommandEvaluateType, CommandHost, HackKind, IssuedOrder, SelectionRule,
};
use zh_client_core::gui_command_xlat::{combat_drop_order, fire_weapon_order, special_power_order};
use zh_client_core::select_xlat::GuiCommandView;
use zh_logic::rules::command_button::{
    CommandButton, GuiCommandType, COMMAND_OPTION_NEED_OBJECT_TARGET,
};
use zh_client_core::look_at::{ViewHost, ViewLocation};
use zh_client_core::place_xlat::{PendingBuild, PlaceHost};
use zh_logic::modules::module::CanMakeType;
use zh_logic::player::build_assistant::{is_location_legal_to_build, legal_options, LegalBuildCode, PlacementQuery};
use zh_logic::arena::ThingTemplateId;
use zh_client_core::select_xlat::{kind_bit, DrawableView, KindMask, ObjectView, SelectionHost, SquadMember};
use zh_client_core::xlat::{ClientHost, UiHint};
use zh_logic::gamelogic::message_stream::{GameMessage, GameMessageType};
use zh_common::math::{Coord2D, Coord3D, ICoord2D, IRegion2D};
use zh_common::types::{DrawableId, Int, ObjectId, Real, Relationship, UnsignedInt};
use zh_logic::player::squad::is_selectable;
use zh_logic::rules::kind_of::KindOfType;
use zh_logic::sim::{ObjectRecord, SimContext};

use crate::view::TacticalView;
use zh_logic::sim::prelude::*;

/// How many kinds a `KindOfMaskType` has.
const KIND_COUNT: i32 = 117;

/// The `KindOfMaskType` of a template as the client's masks.
pub fn kind_mask(template: &zh_logic::object::thing_template::ThingTemplate) -> KindMask {
    let mut kinds: KindMask = 0;
    for k in 0..KIND_COUNT {
        let kind = KindOfType::from_i32(k);
        if template.is_kind_of(kind) != 0 {
            kinds |= kind_bit(kind);
        }
    }
    kinds
}

/// What `InGameUI` keeps between frames.
#[derive(Debug, Default, Clone)]
pub struct UiState {
    /// The selected drawables, in the order they were selected.
    pub selected: Vec<ObjectId>,
    /// Drawables selected since the client last looked: `Drawable::onSelected` flashes each.
    pub newly_selected: Vec<ObjectId>,
    /// `isScrolling`.
    pub scrolling: bool,
    /// `isSelecting`: a drag selection is under way.
    pub selecting: bool,
    pub force_attack: bool,
    pub force_move: bool,
    pub prefer_selection: bool,
    pub waypoint_mode: bool,
    pub attack_move: bool,
    /// `TheHotKeyManager`'s keys as the control bar's buttons made them, with whether the
    /// button is shown and enabled now: `key -> (command button slot, can be pressed)`.
    pub hot_keys: std::collections::BTreeMap<String, (usize, bool)>,
    /// The slots of the hot keys pressed this frame (`executeHotKey`), for the bar to press.
    pub hot_key_presses: Vec<usize>,
    pub prevent_left_click_deselection: bool,
    /// `TheGlobalData->m_useAlternateMouse`: left selects and right orders, where the classic
    /// scheme (the default) orders with the left button too.
    pub alternate_mouse: bool,
    /// `m_rightMouseAlwaysScrolls`: the right button drags the view even in the alternate scheme.
    pub right_mouse_always_scrolls: bool,
    /// `Mouse::setCursor`'s index; `0` is the arrow.
    pub cursor: Int,
    pub mouse_locked: bool,
    /// `m_dragSelectRegion` while a drag select is under way (`BeginAreaSelect` of the hint spy).
    pub drag_region: Option<IRegion2D>,
    /// `getMousedOverDrawableID`: the drawable under the cursor.
    pub hovered: Option<ObjectId>,
    /// The command hint the cursor is over (`MSG_ENTER_HINT`, `MSG_DOCK_HINT`,
    /// `MSG_DO_MOVETO_HINT`, ...): the cursor the player sees is chosen from it. Set each time
    /// the context command is evaluated for a hint.
    pub hint: Option<GameMessageType>,
    /// `InGameUI::m_pendingPlaceType` and `m_pendingPlaceSourceObjectID`: the structure a
    /// build button is placing, and the builder it was clicked for.
    pub pending_build: Option<PendingPlace>,
    /// `getPlacementPoints`: where the placement was anchored and where the drag has reached
    /// (screen pixels); `None` before the anchoring click.
    pub place_start: Option<ICoord2D>,
    pub place_end: ICoord2D,
    /// The orientation of `m_placeIcon[0]` before the angle is dragged: the template's
    /// `PlacementViewAngle` (`placeBuildAvailable`).
    pub place_angle: Real,
    /// `InGameUI::setGUICommand`: the button waiting for a target (an index into the command
    /// store).
    pub gui_command: Option<usize>,
    /// `InGameUI::message`: the labels the interface said, in order.
    pub messages: Vec<String>,
    /// `TheEva->setShouldPlay(EVA_InsufficientFunds)` count.
    pub eva_insufficient_funds: u32,
    /// The next production id `requestUniqueUnitID` hands out for a factory whose queue the
    /// logic has not yet seen a click for.
    pub next_unit_id: std::collections::BTreeMap<ObjectId, Int>,
    /// `getObserverLookAtPlayer() != nullptr`, set by the app before the messages go through.
    pub observer_look: bool,
    /// `MSG_META_TOGGLE_PLAYER_OBSERVER` was pressed; the app toggles the observed player.
    pub observer_toggle: bool,
    /// `MSG_META_VIEW_LAST_RADAR_EVENT` came through: the app looks at the last radar event.
    pub view_last_radar_event: bool,
}

/// The angle `handleBuildPlacements` gives the place icon for a drag from `start` to `end` on the
/// ground (`Coord2D::toAngle` of the vector), snapped to 45 degrees in force attack mode.
pub fn placement_drag_angle(start: Coord3D, end: Coord3D, force_attack: bool) -> Real {
    let v = Coord2D {
        x: end.x - start.x,
        y: end.y - start.y,
    };
    let angle = v.to_angle();
    if force_attack {
        let snap = 45.0 * std::f32::consts::PI / 180.0;
        // `WWMath::Roundf`: floor of the value and a half.
        return zh_common::math::gm_floorf(angle / snap + 0.5) * snap;
    }
    angle
}

/// A structure being placed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingPlace {
    /// `ThingTemplate::getTemplateID`.
    pub template_id: Int,
    /// The builder (`getPendingPlaceSourceObjectID`).
    pub source: ObjectId,
}

/// What a pass of the translators can see and change.
pub struct AppHost<'a> {
    pub sim: Option<&'a SimContext>,
    pub ui: &'a mut UiState,
    pub view: &'a mut TacticalView,
    /// `timeGetTime()`, in milliseconds.
    pub time_ms: UnsignedInt,
    /// Whether the cursor scrolls the view at the screen's edge (a window with the cursor in it).
    pub edge_scroll: bool,
    /// `FramePacer::getBaseOverUpdateFpsRatio`.
    pub base_over_update_fps_ratio: Real,
    /// `TheGameLogic->isInReplayGame()`.
    pub in_replay: bool,
}

impl AppHost<'_> {
    fn records(&self) -> impl Iterator<Item = &ObjectRecord> + '_ {
        let sim = self.sim;
        (1..sim.map_or(1, |s| s.world.next_object_id)).filter_map(move |raw| {
            let w = &sim?.world;
            w.objects
                .slot_by_id(ObjectId(raw))
                .and_then(|s| w.objects.get(s))
        })
    }

    fn record(&self, id: ObjectId) -> Option<&ObjectRecord> {
        let w = &self.sim?.world;
        w.objects.slot_by_id(id).and_then(|s| w.objects.get(s))
    }

    fn local_player(&self) -> Int {
        self.sim.map_or(0, |s| s.world.players.local_player())
    }

    /// The `Drawable` and `Object` questions about one object.
    pub fn view_of(&self, id: ObjectId) -> Option<DrawableView> {
        let sim = self.sim?;
        let rec = self.record(id)?;
        let template = rec.thing.get_template(&sim.rules.thing_factory);
        let kinds = kind_mask(template);
        let owner = sim.player_of_team(rec.team_id).map(|p| p.index);
        let local = self.local_player();
        let locally_controlled = owner == Some(local);
        let relationship = if locally_controlled {
            Relationship::Allies
        } else {
            sim.world
                .players
                .player(local)
                .map_or(Relationship::Neutral, |p| {
                    p.relationship(Some(rec.team_id), owner)
                })
        };
        let selectable = is_selectable(sim, id);
        let structure = kinds & kind_bit(KindOfType::Structure) != 0;
        let dead = rec.is_effectively_dead() != 0;
        let p = rec.thing.get_position();
        Some(DrawableView {
            id: DrawableId(id.0),
            object: Some(ObjectView {
                id,
                effectively_dead: dead,
                unselectable_or_masked: !selectable,
                masked: false,
                selectable,
                mass_selectable: selectable && !structure,
                locally_controlled,
                relationship,
                contained: rec.contained_by.is_some(),
            }),
            hidden: false,
            obscured_by_shroud: false,
            position: Coord3D::new(p.x, p.y, p.z),
            template: template.get_template_id() as u32,
            kinds,
            selected: self.ui.selected.contains(&id),
            selectable,
            mass_selectable: selectable && !structure,
            open_container_drawable: None,
        })
    }

    /// The pixel centre and radius of an object as the view draws it: where a click hits it.
    fn screen_disc(&self, rec: &ObjectRecord) -> Option<(i32, i32, i32)> {
        let p = rec.thing.get_position();
        let g = &rec.geometry;
        let mid = Coord3D::new(p.x, p.y, p.z + g.get_max_height_above_position() * 0.5);
        let (x, y) = self.view.world_to_screen(mid)?;
        let r = g.get_major_radius().max(3.0);
        let (rx, ry) = self
            .view
            .world_to_screen(Coord3D::new(mid.x + r, mid.y, mid.z))?;
        let (ux, uy) = self
            .view
            .world_to_screen(Coord3D::new(mid.x, mid.y + r, mid.z))?;
        let radius = (rx - x)
            .abs()
            .max((ry - y).abs())
            .max((ux - x).abs())
            .max((uy - y).abs());
        Some((x, y, radius.max(8)))
    }

    /// The `CommandButton` waiting for a target (`InGameUI::getGUICommand`).
    fn gui_button(&self) -> Option<&CommandButton> {
        let id = self.ui.gui_command?;
        self.sim?.rules.command_store.button(id)
    }

    /// The ground height under a point, or 0 with no map.
    fn ground(&self, x: Real, y: Real) -> Real {
        self.sim
            .map_or(0.0, |s| s.terrain.get_ground_height(x, y, None))
    }
}

impl ViewHost for AppHost<'_> {
    fn time_ms(&self) -> UnsignedInt {
        self.time_ms
    }
    fn is_selecting(&self) -> bool {
        self.ui.selecting
    }
    fn ui_is_scrolling(&self) -> bool {
        self.ui.scrolling
    }
    fn set_ui_scrolling(&mut self, scrolling: bool) {
        self.ui.scrolling = scrolling;
    }
    fn is_in_force_attack_mode(&self) -> bool {
        self.ui.force_attack
    }
    fn set_scroll_amount(&mut self, offset: Coord2D) {
        self.view.scroll_amount = offset;
    }
    fn display_size(&self) -> (Int, Int) {
        (self.view.width, self.view.height)
    }
    fn cursor_captured(&self) -> bool {
        self.edge_scroll
    }
    fn mouse_cursor(&self) -> Int {
        self.ui.cursor
    }
    fn set_mouse_cursor(&mut self, cursor: Int) {
        self.ui.cursor = cursor;
    }
    fn view_angle(&self) -> Real {
        self.view.angle
    }
    fn view_pitch(&self) -> Real {
        self.view.pitch
    }
    fn view_location(&self) -> ViewLocation {
        self.view.location()
    }
    fn set_mouse_lock(&mut self, locked: bool) {
        self.ui.mouse_locked = locked;
    }
    fn user_set_angle(&mut self, angle: Real) {
        self.view.set_angle(angle);
    }
    fn user_set_pitch(&mut self, pitch: Real) {
        self.view.set_pitch(pitch);
    }
    fn user_zoom(&mut self, zoom: Real) {
        self.view.user_zoom(zoom);
    }
    fn user_set_angle_to_default(&mut self) {
        self.view.set_angle_to_default();
    }
    fn user_set_pitch_to_default(&mut self) {
        self.view.set_pitch_to_default();
    }
    fn user_set_zoom_to_default(&mut self) {
        self.view.set_zoom_to_default();
    }
    fn user_set_location(&mut self, location: &ViewLocation) {
        self.view.set_location(location);
    }
    fn scroll_by(&mut self, offset: Coord2D) {
        self.view.scroll_by(offset);
    }
    fn user_scroll_by(&mut self, offset: Coord2D) {
        self.view.scroll_by(offset);
    }
    fn base_over_update_fps_ratio(&self) -> Real {
        self.base_over_update_fps_ratio
    }
    fn use_alternate_mouse(&self) -> bool {
        self.ui.alternate_mouse
    }
    fn use_right_mouse_scroll_with_alternate_mouse(&self) -> bool {
        self.ui.right_mouse_always_scrolls
    }
    fn in_single_player_or_skirmish(&self) -> bool {
        !self.in_replay
    }
}

impl AppHost<'_> {
    fn toggle_observer_request(&mut self) -> bool {
        if self.ui.observer_look {
            self.ui.observer_toggle = true;
        }
        self.ui.observer_look
    }
}

impl SelectionHost for AppHost<'_> {
    /// `TheGameClient->evaluateContextCommand(draw, pos, EVALUATE_ONLY)`: what the selected would
    /// do for a click on the drawable, asked of the command translator on the selection as it is.
    fn evaluate_context_command_only(&mut self, id: DrawableId) -> GameMessageType {
        use zh_client_core::command_xlat::CommandTranslator;
        use zh_client_core::input::{Keyboard, Mouse};
        let Some(at) = self.drawable(id).map(|d| d.position) else {
            return GameMessageType::MsgInvalid;
        };
        let mut translator = CommandTranslator::new().with_team_exists(!self.ui.selected.is_empty());
        let mut list = zh_logic::gamelogic::message_stream::GameMessageList::new();
        let (keyboard, mouse) = (Keyboard::new(), Mouse::new());
        let mut ctx = zh_client_core::xlat::XlatCtx {
            list: &mut list,
            keyboard: &keyboard,
            mouse: &mouse,
            host: self,
        };
        translator.evaluate_context_command(&mut ctx, Some(id), at, CommandEvaluateType::EvaluateOnly)
    }
    fn ui_set_selecting(&mut self, selecting: bool) {
        self.ui.selecting = selecting;
    }
    fn ui_set_force_attack_mode(&mut self, on: bool) {
        self.ui.force_attack = on;
    }
    fn ui_is_force_move_mode(&self) -> bool {
        self.ui.force_move
    }
    fn ui_is_prefer_selection_mode(&self) -> bool {
        self.ui.prefer_selection
    }
    fn ui_selected_drawables(&self) -> Vec<DrawableId> {
        self.ui.selected.iter().map(|o| DrawableId(o.0)).collect()
    }
    fn ui_select_drawable(&mut self, id: DrawableId) {
        let o = ObjectId(id.0);
        if !self.ui.selected.contains(&o) {
            self.ui.selected.push(o);
            self.ui.newly_selected.push(o);
        }
    }
    fn ui_deselect_drawable(&mut self, id: DrawableId) {
        self.ui.selected.retain(|o| o.0 != id.0);
    }
    fn ui_deselect_all_drawables(&mut self) -> bool {
        let any = !self.ui.selected.is_empty();
        self.ui.selected.clear();
        any
    }
    fn ui_select_count(&self) -> Int {
        self.ui.selected.len() as Int
    }
    fn ui_gui_command(&self) -> Option<zh_client_core::select_xlat::GuiCommandView> {
        let b = self.gui_button()?;
        Some(zh_client_core::select_xlat::GuiCommandView {
            command: b.command,
            options: b.options,
        })
    }
    fn ui_clear_gui_command(&mut self) {
        self.ui.gui_command = None;
    }
    fn ui_clear_attack_move_to_mode(&mut self) {
        self.ui.attack_move = false;
    }
    fn ui_pending_place_source_object_id(&self) -> ObjectId {
        self.ui.pending_build.map_or(ObjectId::INVALID, |p| p.source)
    }
    fn ui_cancel_place_build(&mut self) {
        self.ui.pending_build = None;
        self.ui.place_start = None;
    }
    fn ui_prevent_left_click_deselection(&self) -> bool {
        self.ui.prevent_left_click_deselection
    }
    fn ui_set_prevent_left_click_deselection(&mut self, on: bool) {
        self.ui.prevent_left_click_deselection = on;
    }
    fn ui_first_selected_drawable(&self) -> Option<DrawableId> {
        self.ui.selected.first().map(|o| DrawableId(o.0))
    }
    fn ui_are_all_objects_selected(&self, objects: &[ObjectId]) -> bool {
        objects.iter().all(|o| self.ui.selected.contains(o))
    }
    fn ui_selected_objects_controllable(&self) -> bool {
        !self.ui.selected.is_empty()
            && self.ui.selected.iter().all(|&o| {
                self.view_of(o)
                    .and_then(|d| d.object)
                    .is_some_and(|o| o.locally_controlled)
            })
    }
    fn view_pick_drawable(
        &self,
        pixel: ICoord2D,
        _force_attack: bool,
        _pick_type: UnsignedInt,
    ) -> Option<DrawableId> {
        // The nearest object whose disc holds the pixel. A unit inside a container has its
        // drawable hidden (`OpenContain::onContaining`), so it is not there to pick.
        self.records()
            .filter(|rec| rec.contained_by.is_none())
            .filter_map(|rec| {
                let (x, y, r) = self.screen_disc(rec)?;
                let d2 = i64::from(x - pixel.x).pow(2) + i64::from(y - pixel.y).pow(2);
                (d2 <= i64::from(r) * i64::from(r)).then_some((d2, rec.id))
            })
            .min_by_key(|(d2, id)| (*d2, id.0))
            .map(|(_, id)| DrawableId(id.0))
    }
    fn view_drawables_in_region(&self, region: &IRegion2D) -> Vec<DrawableId> {
        let (lo, hi) = (region.lo, region.hi);
        if lo.x == hi.x && lo.y == hi.y {
            return self.view_pick_drawable(lo, false, 0).into_iter().collect();
        }
        self.records()
            .filter(|rec| rec.contained_by.is_none())
            .filter(|rec| {
                self.screen_disc(rec).is_some_and(|(x, y, _)| {
                    (lo.x..=hi.x).contains(&x) && (lo.y..=hi.y).contains(&y)
                })
            })
            .map(|rec| DrawableId(rec.id.0))
            .collect()
    }
    fn view_screen_to_terrain(&self, pixel: ICoord2D) -> Option<Coord3D> {
        // The ground under the pixel: the plane at the look-at height, then one step of the
        // terrain's own height there.
        let flat = self
            .view
            .screen_to_ground(pixel.x, pixel.y, self.view.pos.z)?;
        let z = self.ground(flat.x, flat.y);
        let again = self.view.screen_to_ground(pixel.x, pixel.y, z)?;
        Some(Coord3D::new(
            again.x,
            again.y,
            self.ground(again.x, again.y),
        ))
    }
    fn view_position(&self) -> Coord3D {
        self.view.pos
    }
    fn view_user_look_at(&mut self, pos: Coord3D) {
        self.view.look_at(pos);
    }
    fn drawable(&self, id: DrawableId) -> Option<DrawableView> {
        self.view_of(ObjectId(id.0))
    }
    fn drawable_list(&self) -> Vec<DrawableId> {
        self.records().map(|r| DrawableId(r.id.0)).collect()
    }
    /// `localPlayer->getHotkeySquad(group)->getLiveObjects()`: the logic's hotkey squad (filled by
    /// `MSG_CREATE_TEAMn`), the objects that still exist and can be selected.
    fn hotkey_squad(&self, group: Int) -> Option<Vec<SquadMember>> {
        let sim = self.sim?;
        let squads = sim.world.player_squads.get(&self.local_player())?;
        let mut squad = squads.hotkeys.get(usize::try_from(group).ok()?)?.clone();
        let ids = zh_logic::player::squad::live_objects(&mut squad, sim);
        Some(
            ids.into_iter()
                .filter_map(|id| {
                    let d = self.view_of(id)?;
                    Some(SquadMember {
                        object: id,
                        drawable: d.id,
                        controlled_by_local: d.object.as_ref().is_some_and(|o| o.locally_controlled),
                        structure: d.kinds & kind_bit(KindOfType::Structure) != 0,
                        position: d.position,
                    })
                })
                .collect(),
        )
    }
}

impl AppHost<'_> {
    /// The `TheActionManager` checks of `InGameUI::canSelectedObjectsDoAction`, asked of the
    /// simulation without changing it: every one reads through `SimView`. The reference's reads
    /// that change something are the first read of a shared power's timer, which starts it, and
    /// the parking module's question to a landing aircraft; the first answers as it would (the
    /// power is ready), and an aircraft's landing is not asked from here and answers no.
    fn selected_can_act_on(
        &self,
        action: ActionType,
        target: Option<ObjectId>,
        rule: SelectionRule,
        additional_checking: bool,
    ) -> bool {
        use zh_logic::modules::module::CommandSourceType;
        use zh_logic::player::action_manager as am;
        let Some(sim) = self.sim else {
            return false;
        };
        let world = &sim.world;
        let Some(target_slot) = target.and_then(|t| world.objects.slot_by_id(t)) else {
            return false;
        };
        let from = CommandSourceType::FromPlayer;
        let can = |id: &ObjectId| {
            let Some(slot) = world.objects.slot_by_id(*id) else {
                return false;
            };
            match action {
                ActionType::RepairObject => {
                    // Unless someone else is already healing it (`getSoleHealingBenefactor`).
                    let benefactor = world.objects.get(target_slot).map_or(ObjectId::INVALID, |t| {
                        if world.frame > t.sole_healing_benefactor_expiration_frame {
                            ObjectId::INVALID
                        } else {
                            t.sole_healing_benefactor_id
                        }
                    });
                    am::can_repair_object(sim, slot, Some(target_slot), from) != 0
                        && (benefactor == ObjectId::INVALID || benefactor == *id)
                }
                ActionType::GetRepairedAt => am::can_get_repaired_at(sim, slot, target_slot, from),
                ActionType::GetHealedAt => {
                    // A container that only heals is not a transport.
                    am::can_get_healed_at(sim, slot, target_slot, from)
                        && sim.contain_is_heal(target_slot) == 0
                }
                ActionType::ResumeConstruction => {
                    am::can_resume_construction_of(sim, slot, Some(target_slot), from) != 0
                }
                ActionType::DockAt => am::can_dock_at(sim, slot, target_slot),
                ActionType::EnterObject | ActionType::CombatDropInto => {
                    let mode = if action == ActionType::CombatDropInto {
                        am::CanEnterType::CombatDropInto
                    } else if additional_checking {
                        am::CanEnterType::CheckCapacity
                    } else {
                        am::CanEnterType::DontCheckCapacity
                    };
                    am::can_enter_object_view(sim, slot, target_slot, from, mode, false)
                }
                ActionType::HijackVehicle => am::can_hijack_vehicle(sim, slot, target_slot, from),
                ActionType::SabotageBuilding => {
                    am::can_sabotage_building(sim, slot, target_slot, from)
                }
                ActionType::ConvertObjectToCarbomb => {
                    am::can_convert_object_to_car_bomb(sim, slot, target_slot, from)
                }
                ActionType::CaptureBuilding => {
                    am::can_capture_building_peek(sim, slot, target_slot, from)
                }
                ActionType::DisableVehicleViaHacking => {
                    am::can_disable_vehicle_via_hacking_peek(sim, slot, target_slot, from, true)
                }
                ActionType::StealCashViaHacking => {
                    am::can_steal_cash_via_hacking_peek(sim, slot, target_slot, from)
                }
                ActionType::DisableBuildingViaHacking => {
                    am::can_disable_building_via_hacking_peek(sim, slot, target_slot, from)
                }
                ActionType::MakeDefector => {
                    am::can_make_object_defector(sim, slot, target_slot, from)
                }
                ActionType::SetRallyPoint => false,
            }
        };
        match rule {
            SelectionRule::Any => self.ui.selected.iter().any(can),
            SelectionRule::All => self.ui.selected.iter().all(can),
        }
    }

    /// The button of the first selected object's command set whose special power is `kind`
    /// (`handleCaptureBuildingCommand` and `handleHackCommand`).
    fn hack_button(&self, kind: HackKind) -> Option<&CommandButton> {
        use zh_logic::rules::special_power_types::SpecialPowerType as P;
        let want = match kind {
            HackKind::BlackLotusCaptureBuilding => P::BlackLotusCaptureBuilding,
            HackKind::InfantryCaptureBuilding => P::InfantryCaptureBuilding,
            HackKind::BlackLotusDisableVehicle => P::BlackLotusDisableVehicleHack,
            HackKind::BlackLotusStealCash => P::BlackLotusStealCashHack,
            HackKind::HackerDisableBuilding => P::HackerDisableBuilding,
        };
        let sim = self.sim?;
        let rec = self.record(*self.ui.selected.iter().next()?)?;
        let template = rec.thing.get_template(&sim.rules.thing_factory);
        let set = if rec.command_set_override.is_empty() {
            template.friend_get_command_set_string()
        } else {
            rec.command_set_override.as_str()
        };
        let store = &sim.rules.command_store;
        store
            .find_command_set(set)?
            .buttons
            .iter()
            .flatten()
            .filter_map(|&b| store.button(b))
            .find(|b| {
                b.command == GuiCommandType::SpecialPower
                    && b.special_power_id
                        .and_then(|id| {
                            sim.rules
                                .special_power_store
                                .find_special_power_template_by_id(id)
                        })
                        .is_some_and(|t| t.special_power_type() == want)
            })
    }
}

impl PlaceHost for AppHost<'_> {
    fn place_pending_build(&self) -> Option<PendingBuild> {
        let p = self.ui.pending_build?;
        let sim = self.sim?;
        let line = sim
            .rules
            .thing_factory
            .find_by_template_id_final(p.template_id as zh_common::types::UnsignedShort)
            .is_some_and(|t| t.is_kind_of(KindOfType::LineBuild) != 0);
        Some(PendingBuild {
            template_id: p.template_id,
            is_line_build: line,
        })
    }
    fn place_is_anchored(&self) -> bool {
        self.ui.place_start.is_some()
    }
    fn place_set_start(&mut self, start: Option<ICoord2D>) {
        self.ui.place_start = start;
        if let Some(s) = start {
            self.ui.place_end = s;
        }
    }
    fn place_set_end(&mut self, end: ICoord2D) {
        self.ui.place_end = end;
    }
    fn place_angle(&self) -> Real {
        // `handleBuildPlacements` turns the icon along the drag, from the anchor to the end, once
        // the mouse has moved; in force attack mode to the nearest 45 degrees.
        let (start, end) = (self.ui.place_start, self.ui.place_end);
        let Some(start) = start.filter(|s| *s != end) else {
            return self.ui.place_angle;
        };
        let (Some(a), Some(b)) = (
            self.view_screen_to_terrain(start),
            self.view_screen_to_terrain(end),
        ) else {
            return self.ui.place_angle;
        };
        placement_drag_angle(a, b, self.ui.force_attack)
    }
    fn place_points(&self) -> (ICoord2D, ICoord2D) {
        (self.ui.place_start.unwrap_or_default(), self.ui.place_end)
    }
    fn place_radius_cursor_none(&mut self) {}
    fn place_builder(&self) -> Option<ObjectId> {
        let p = self.ui.pending_build?;
        self.record(p.source).map(|r| r.id)
    }
    fn place_cancel(&mut self) {
        self.ui.pending_build = None;
        self.ui.place_start = None;
    }
    fn place_can_make(&self, builder: ObjectId, build: PendingBuild) -> CanMakeType {
        let Some(sim) = self.sim else {
            return CanMakeType::Ok;
        };
        let Some(slot) = sim.world.objects.slot_by_id(builder) else {
            return CanMakeType::NoPrereq;
        };
        sim.production_can_make_unit(slot, ThingTemplateId(build.template_id as u32), None)
    }
    fn place_is_location_legal(
        &mut self,
        builder: ObjectId,
        build: PendingBuild,
        at: Coord3D,
        angle: Real,
    ) -> LegalBuildCode {
        let Some(sim) = self.sim else {
            return LegalBuildCode::Ok;
        };
        let options = legal_options::CLEAR_PATH
            | legal_options::TERRAIN_RESTRICTIONS
            | legal_options::NO_OBJECT_OVERLAP
            | legal_options::SHROUD_REVEALED
            | legal_options::USE_QUICK_PATHFIND;
        let extent = sim
            .terrain
            .terrain_logic()
            .map_or_else(Default::default, |t| t.maximum_pathfind_extent());
        let query = PlacementQuery {
            pos: &at,
            what: ThingTemplateId(build.template_id as u32),
            angle,
            options,
            builder: sim.world.objects.slot_by_id(builder),
            skirmish_ai: false,
            pathfind_extent: &extent,
        };
        is_location_legal_to_build(sim, &query)
    }
    fn place_message(&mut self, label: &str) {
        self.ui.messages.push(label.to_owned());
    }
    fn place_eva_insufficient_funds(&mut self) {
        self.ui.eva_insufficient_funds += 1;
    }
    fn place_logic_frame(&self) -> UnsignedInt {
        self.sim.map_or(0, |s| s.world.frame)
    }
}

impl CommandHost for AppHost<'_> {
    fn view_last_radar_event(&mut self) {
        self.ui.view_last_radar_event = true;
    }

    fn toggle_player_observer(&mut self) -> bool {
        self.toggle_observer_request()
    }

    fn ui_is_waypoint_mode(&self) -> bool {
        self.ui.waypoint_mode
    }
    fn ui_set_waypoint_mode(&mut self, on: bool) {
        self.ui.waypoint_mode = on;
    }
    fn ui_is_attack_move_mode(&self) -> bool {
        self.ui.attack_move
    }
    fn ui_toggle_attack_move_mode(&mut self) {
        self.ui.attack_move = !self.ui.attack_move;
    }
    fn ui_set_force_move_mode(&mut self, on: bool) {
        self.ui.force_move = on;
    }
    fn ui_set_prefer_selection_mode(&mut self, on: bool) {
        self.ui.prefer_selection = on;
    }
    fn can_selected_do_action(
        &self,
        action: ActionType,
        target: Option<ObjectId>,
        rule: SelectionRule,
        special: bool,
    ) -> bool {
        // `InGameUI::canSelectedObjectsDoAction`: no object under the cursor for a rally point,
        // one for every other action.
        if (action == ActionType::SetRallyPoint) != target.is_none() || self.ui.selected.is_empty()
        {
            return false;
        }
        if action != ActionType::SetRallyPoint {
            return self.selected_can_act_on(action, target, rule, special);
        }
        // `ACTIONTYPE_SET_RALLY_POINT` wants a locally controlled `KINDOF_AUTO_RALLYPOINT` object.
        let can = |id: &ObjectId| {
            self.view_of(*id).is_some_and(|d| {
                d.is_kind_of(KindOfType::AutoRallyPoint)
                    && d.object.is_some_and(|o| o.locally_controlled)
            })
        };
        match rule {
            SelectionRule::Any => self.ui.selected.iter().any(can),
            SelectionRule::All => self.ui.selected.iter().all(can),
        }
    }
    fn hack_power_available(&self, kind: HackKind) -> bool {
        self.hack_button(kind).is_some()
    }
    fn issue_hack_power(
        &mut self,
        kind: HackKind,
        target: DrawableId,
        pos: Coord3D,
        ty: CommandEvaluateType,
    ) -> IssuedOrder {
        // `issueSpecialPowerCommand` of the button found in the command set.
        let Some((power, options)) = self
            .hack_button(kind)
            .and_then(|b| Some((b.special_power_id?, b.options)))
        else {
            return IssuedOrder::default();
        };
        special_power_order(
            power as Int,
            options,
            ty,
            Some(ObjectId(target.0)),
            pos,
            ObjectId::INVALID,
        )
    }
    fn gui_weapon(&self) -> (Int, Int) {
        self.gui_button()
            .map_or((0, 0x7fff_ffff), |b| (b.weapon_slot as Int, b.max_shots_to_fire))
    }
    fn gui_special_power(&self) -> Option<Int> {
        self.gui_button()?.special_power_id.map(|p| p as Int)
    }
    /// `InGameUI::canSelectedObjectsDoSpecialPower` and the weapon and combat drop checks of
    /// `handleGuiCommand`, in the form this client can answer: a special power needs a selected
    /// object with the power's module, an object target needs an object that fits the button's
    /// relationship options.
    fn gui_command_valid(
        &mut self,
        command: GuiCommandView,
        target: Option<ObjectId>,
        _pos: Coord3D,
    ) -> bool {
        let Some(sim) = self.sim else {
            return false;
        };
        let needs_object = command.options & COMMAND_OPTION_NEED_OBJECT_TARGET != 0;
        match command.command {
            GuiCommandType::SpecialPowerFromShortcut => {
                let Some(power) = self.gui_button().and_then(|b| b.special_power_id) else {
                    return false;
                };
                if needs_object && target.is_none() {
                    return false;
                }
                let local = sim.world.players.local_player();
                crate::bar_host::most_ready_power_object(sim, local, power).is_some()
            }
            GuiCommandType::SpecialPower => {
                let Some(power) = self.gui_button().and_then(|b| b.special_power_id) else {
                    return false;
                };
                if needs_object && target.is_none() {
                    return false;
                }
                self.ui.selected.iter().any(|&id| {
                    sim.world
                        .objects
                        .slot_by_id(id)
                        .is_some_and(|s| sim.find_special_power_module(s, power).is_some())
                })
            }
            GuiCommandType::FireWeapon => !needs_object || target.is_some(),
            GuiCommandType::CombatDrop => true,
            _ => false,
        }
    }
    fn issue_gui_command(
        &mut self,
        command: GuiCommandView,
        ty: CommandEvaluateType,
        target: Option<DrawableId>,
        pos: Coord3D,
    ) -> IssuedOrder {
        let Some(b) = self.gui_button() else {
            return IssuedOrder::default();
        };
        let target = target.map(|d| ObjectId(d.0));
        match command.command {
            GuiCommandType::SpecialPower => match b.special_power_id {
                Some(p) => special_power_order(
                    p as Int,
                    b.options,
                    ty,
                    target,
                    pos,
                    ObjectId::INVALID,
                ),
                None => IssuedOrder::default(),
            },
            GuiCommandType::SpecialPowerFromShortcut => match b.special_power_id {
                Some(p) => {
                    let local = self.sim.map_or(0, |s| s.world.players.local_player());
                    let source = self
                        .sim
                        .and_then(|s| crate::bar_host::most_ready_power_object(s, local, p))
                        .unwrap_or(ObjectId::INVALID);
                    special_power_order(p as Int, b.options, ty, target, pos, source)
                }
                None => IssuedOrder::default(),
            },
            GuiCommandType::FireWeapon => fire_weapon_order(
                b.weapon_slot as Int,
                b.max_shots_to_fire,
                b.special_power_id.map(|p| p as Int),
                b.options,
                ty,
                target,
                pos,
            ),
            GuiCommandType::CombatDrop => combat_drop_order(b.options, ty, target, pos),
            _ => IssuedOrder::default(),
        }
    }
    fn can_selected_attack(&self, target: Option<ObjectId>, force: bool) -> CanAttackResult {
        // `InGameUI::getCanSelectedObjectsAttack` with `SELECTION_ANY`: the best answer of
        // `ActionManager::getCanAttackObject` over the selection.
        use zh_logic::modules::module::CommandSourceType;
        use zh_logic::object::weapon_set::{ATTACK_FORCED_BIT, ATTACK_NEW_TARGET};
        let Some(sim) = self.sim else {
            return CanAttackResult::NotPossible;
        };
        let world = &sim.world;
        let Some(target_slot) = target.and_then(|t| world.objects.slot_by_id(t)) else {
            return CanAttackResult::NotPossible;
        };
        use zh_logic::object::weapon_set::CanAttackResult as Logic;
        let attack_type = if force { ATTACK_FORCED_BIT } else { ATTACK_NEW_TARGET };
        self.ui
            .selected
            .iter()
            .filter_map(|id| world.objects.slot_by_id(*id))
            .map(|slot| {
                zh_logic::player::action_manager::get_can_attack_object(
                    sim,
                    slot,
                    target_slot,
                    CommandSourceType::FromPlayer,
                    attack_type,
                )
            })
            .max_by_key(|r| *r as i32)
            .map_or(CanAttackResult::NotPossible, |r| match r {
                Logic::NotPossible => CanAttackResult::NotPossible,
                Logic::InvalidShot => CanAttackResult::InvalidShot,
                Logic::PossibleAfterMoving => CanAttackResult::PossibleAfterMoving,
                Logic::Possible => CanAttackResult::Possible,
            })
    }
    fn command_select_count(&self) -> Int {
        self.ui.selected.len() as Int
    }
    fn command_object_position(&self, target: ObjectId) -> Coord3D {
        self.view_of(target)
            .map_or_else(Coord3D::default, |d| d.position)
    }
}

impl ClientHost for AppHost<'_> {
    /// `HotKeyManager::executeHotKey`: a hidden button does nothing, a disabled one answers with
    /// a click sound and nothing else, an enabled one is pressed.
    fn execute_hot_key(&mut self, key: &str) -> bool {
        match self.ui.hot_keys.get(&key.to_ascii_lowercase()) {
            Some(&(slot, true)) => {
                self.ui.hot_key_presses.push(slot);
                true
            }
            _ => false,
        }
    }
    fn is_in_replay_game(&self) -> bool {
        self.in_replay
    }
    /// The hints `InGameUI` keeps for the draw: the drag region (`setSelectionRegion`, cleared by
    /// `endAreaSelectHint`) and the drawable the cursor is over (`m_mousedOverDrawableID`).
    fn ui_hint(&mut self, hint: UiHint, msg: &GameMessage) {
        match hint {
            UiHint::BeginAreaSelect => {
                self.ui.drag_region = Some(msg.get_argument(0).pixel_region);
            }
            UiHint::EndAreaSelect => self.ui.drag_region = None,
            UiHint::Mouseover => {
                self.ui.hovered = (msg.message_type() == GameMessageType::MsgMouseoverDrawableHint)
                    .then(|| ObjectId(msg.get_argument(0).drawable_id.0));
            }
            UiHint::Command => self.ui.hint = Some(msg.message_type()),
            _ => {}
        }
    }
    /// `ThePlayerList->getLocalPlayer()->isPlayerActive()`: false for an observer, whose keys
    /// (`USABLE_IN_OBSERVER`) then work.
    fn local_player_active(&self) -> bool {
        self.sim.map_or(true, |s| {
            crate::observer_ui::player_is_active(s, s.world.players.local_player())
        })
    }
}

/// The ids of the objects in `ui.selected` that are still alive, for a caller that wants to
/// forget the dead ones.
pub fn alive_selection(sim: &SimContext, ui: &UiState) -> BTreeSet<ObjectId> {
    ui.selected
        .iter()
        .copied()
        .filter(|&id| {
            sim.world
                .objects
                .slot_by_id(id)
                .and_then(|s| sim.world.objects.get(s))
                .is_some_and(|r| r.is_effectively_dead() == 0)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hot_key_presses_the_slot_of_an_enabled_button_and_nothing_else() {
        let (mut ui, mut view) = (UiState::default(), TacticalView::new(crate::view::ViewSettings::default(), 800, 600, Coord3D::new(0.0, 0.0, 0.0)));
        ui.hot_keys.insert("a".into(), (3, true));
        ui.hot_keys.insert("b".into(), (4, false));
        let mut host = AppHost {
            sim: None,
            ui: &mut ui,
            view: &mut view,
            time_ms: 0,
            edge_scroll: false,
            base_over_update_fps_ratio: 1.0,
            in_replay: false,
        };
        // `HotKeyManager::executeHotKey`: the key is found without regard to case.
        assert!(host.execute_hot_key("A"));
        // A hidden or disabled button, and a key no button took, do nothing.
        assert!(!host.execute_hot_key("b"));
        assert!(!host.execute_hot_key("c"));
        assert_eq!(ui.hot_key_presses, vec![3]);
    }

    #[test]
    fn the_placement_angle_follows_the_drag_and_snaps_in_force_attack_mode() {
        let origin = Coord3D::new(0.0, 0.0, 0.0);
        let along_y = Coord3D::new(0.0, 100.0, 0.0);
        let half_pi = std::f32::consts::FRAC_PI_2;
        assert!((placement_drag_angle(origin, along_y, false) - half_pi).abs() < 1e-5);
        // 30 degrees snaps to 45 in force attack mode, 20 to none.
        let thirty = Coord3D::new(100.0, 57.735, 0.0);
        assert!((placement_drag_angle(origin, thirty, true) - 0.785_398).abs() < 1e-4);
        let twenty = Coord3D::new(100.0, 36.397, 0.0);
        assert!(placement_drag_angle(origin, twenty, true).abs() < 1e-4);
    }
}
