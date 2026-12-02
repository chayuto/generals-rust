//! `SelectionTranslator` (click select, drag box, add and toggle with the prefer-selection mode,
//! double-click select-all-of-a-type, the hot-key groups) and the `SelectionInfo.cpp` helpers it
//! uses (slice U3 of `docs/CLIENT_ARCHITECTURE_PLAN.md`).
//!
//! Reference: `vendor/GeneralsX/Core/GameEngine/Source/GameClient/MessageStream/SelectionXlat.cpp`
//! and `.../GameClient/SelectionInfo.cpp`.
//!
//! Every question about the world goes through [`SelectionHost`]: what `TheInGameUI`,
//! `TheTacticalView`, `TheGameClient` and `ThePlayerList` answer in the C++. The host answers
//! with plain views of a drawable and its object ([`DrawableView`]). The selection list, the
//! GUI command and the "which drawables are in this region" test are host state.
//!
//! No packet. Compared with the reference by `tests/golden_input_orders.rs`.

use std::collections::BTreeMap;

use zh_common::math::{Coord3D, ICoord2D, IRegion2D};
use zh_common::types::{DrawableId, Int, ObjectId, Relationship, UnsignedInt};
use zh_logic::gamelogic::message_stream::{GameMessage, GameMessageDisposition, GameMessageType};
use zh_logic::rules::command_button::GuiCommandType;
use zh_logic::rules::kind_of::KindOfType;

use crate::xlat::{build_region, ClientTranslator, XlatCtx};

// ---------------------------------------------------------------- views

/// A `KindOfMaskType` as bits: bit `k` is `KindOfType` number `k` (there are 117).
pub type KindMask = u128;

pub const fn kind_bit(k: KindOfType) -> KindMask {
    1u128 << (k as i32 as u32)
}

pub const PICK_TYPE_TERRAIN: UnsignedInt = 1;
pub const PICK_TYPE_SELECTABLE: UnsignedInt = 2;
pub const PICK_TYPE_SHRUBBERY: UnsignedInt = 4;
pub const PICK_TYPE_MINES: UnsignedInt = 8;
pub const PICK_TYPE_FORCEATTACKABLE: UnsignedInt = 16;

/// `CommandOption` bits of a `CommandButton` that the selection code looks at.
pub const OPTION_ALLOW_SHRUBBERY_TARGET: UnsignedInt = 1 << 4;
pub const OPTION_ALLOW_MINE_TARGET: UnsignedInt = 1 << 11;

/// `Mouse::MouseCursor` numbers.
pub mod cursor {
    pub const ARROW: i32 = 2;
    pub const SELECTING: i32 = 13;
}

/// What a `CommandButton` that waits for a target gives the translators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuiCommandView {
    pub command: GuiCommandType,
    pub options: UnsignedInt,
}

/// The `Object` questions of the translators.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ObjectView {
    pub id: ObjectId,
    /// `Object::isEffectivelyDead`.
    pub effectively_dead: bool,
    /// `OBJECT_STATUS_UNSELECTABLE` or `OBJECT_STATUS_MASKED`.
    pub unselectable_or_masked: bool,
    /// `OBJECT_STATUS_MASKED`.
    pub masked: bool,
    /// `Object::isSelectable`.
    pub selectable: bool,
    /// `Object::isMassSelectable`.
    pub mass_selectable: bool,
    /// `Object::isLocallyControlled`.
    pub locally_controlled: bool,
    /// `localPlayer->getRelationship(obj->getTeam())`.
    pub relationship: Relationship,
    /// `obj->getContainedBy() != nullptr`.
    pub contained: bool,
}

/// The `Drawable` questions of the translators.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawableView {
    pub id: DrawableId,
    pub object: Option<ObjectView>,
    /// `Drawable::isDrawableEffectivelyHidden`.
    pub hidden: bool,
    /// `Drawable::getFullyObscuredByShroud`.
    pub obscured_by_shroud: bool,
    pub position: Coord3D,
    /// The `ThingTemplate` (an identity for the per-template select counts).
    pub template: u32,
    /// `ThingTemplate::isKindOf` as a mask.
    pub kinds: KindMask,
    /// `Drawable::isSelected`.
    pub selected: bool,
    /// `Drawable::isSelectable`.
    pub selectable: bool,
    /// `Drawable::isMassSelectable`.
    pub mass_selectable: bool,
    /// The drawable of the container when `obj->getContainedBy()` has a contain module that
    /// does not enclose this object (a selection propagates there).
    pub open_container_drawable: Option<DrawableId>,
}

impl DrawableView {
    pub fn is_kind_of(&self, k: KindOfType) -> bool {
        self.kinds & kind_bit(k) != 0
    }
}

/// One live member of a hot-key squad.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SquadMember {
    pub object: ObjectId,
    pub drawable: DrawableId,
    /// `obj->getControllingPlayer() == player`.
    pub controlled_by_local: bool,
    /// `getDrawable()->isKindOf(KINDOF_STRUCTURE)`.
    pub structure: bool,
    pub position: Coord3D,
}

/// What `InGameUI::selectMatchingAcrossScreen` and `...AcrossMap` did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MatchingSelection {
    /// `-1`: nothing of the local player's selected; else the number newly selected.
    pub count: Int,
    /// The objects of the `MSG_CREATE_SELECTED_GROUP_NO_SOUND` the UI appends when `count > 0`.
    pub new_objects: Vec<ObjectId>,
}

/// What `SelectionTranslator` asks of `TheInGameUI`, `TheTacticalView`, `TheGameClient`,
/// `TheMouse` and `ThePlayerList`. The defaults describe an empty world.
pub trait SelectionHost {
    // ---- TheInGameUI
    fn ui_gui_command(&self) -> Option<GuiCommandView> {
        None
    }
    /// `setGUICommand(nullptr)`.
    fn ui_clear_gui_command(&mut self) {}
    fn ui_set_selecting(&mut self, _selecting: bool) {}
    /// `endAreaSelectHint(nullptr)`.
    fn ui_end_area_select_hint_null(&mut self) {}
    fn ui_set_force_attack_mode(&mut self, _on: bool) {}
    fn ui_is_force_move_mode(&self) -> bool {
        false
    }
    fn ui_is_prefer_selection_mode(&self) -> bool {
        false
    }
    /// `getAllSelectedDrawables`, in list order (the last selected is first).
    fn ui_selected_drawables(&self) -> Vec<DrawableId> {
        Vec::new()
    }
    fn ui_select_drawable(&mut self, _id: DrawableId) {}
    fn ui_deselect_drawable(&mut self, _id: DrawableId) {}
    /// `deselectAllDrawables`; true when something was selected (the UI then appends
    /// `MSG_DESTROY_SELECTED_GROUP`, which [`XlatCtx`] does for the caller).
    fn ui_deselect_all_drawables(&mut self) -> bool {
        false
    }
    fn ui_select_matching_across_screen(&mut self) -> MatchingSelection {
        MatchingSelection::default()
    }
    fn ui_select_matching_across_map(&mut self) -> MatchingSelection {
        MatchingSelection::default()
    }
    fn ui_max_select_count(&self) -> Int {
        0
    }
    fn ui_select_count(&self) -> Int {
        0
    }
    /// `message(format(GUI:MaxSelectionSize, max))`.
    fn ui_max_selection_message(&mut self, _max: Int) {}
    fn ui_is_quit_menu_visible(&self) -> bool {
        false
    }
    fn ui_clear_attack_move_to_mode(&mut self) {}
    fn ui_pending_place_source_object_id(&self) -> ObjectId {
        ObjectId::INVALID
    }
    /// `placeBuildAvailable(nullptr, nullptr)`.
    fn ui_cancel_place_build(&mut self) {}
    fn ui_prevent_left_click_deselection(&self) -> bool {
        false
    }
    fn ui_set_prevent_left_click_deselection(&mut self, _on: bool) {}
    fn ui_first_selected_drawable(&self) -> Option<DrawableId> {
        None
    }
    fn ui_are_all_objects_selected(&self, _objects: &[ObjectId]) -> bool {
        true
    }
    /// `areSelectedObjectsControllable`.
    fn ui_selected_objects_controllable(&self) -> bool {
        false
    }
    // ---- TheTacticalView
    fn view_pick_drawable(
        &self,
        _pixel: ICoord2D,
        _force_attack: bool,
        _pick_type: UnsignedInt,
    ) -> Option<DrawableId> {
        None
    }
    /// The drawables the view finds inside `region`, in its iteration order, before the
    /// callback's own filter.
    fn view_drawables_in_region(&self, _region: &IRegion2D) -> Vec<DrawableId> {
        Vec::new()
    }
    fn view_screen_to_terrain(&self, _pixel: ICoord2D) -> Option<Coord3D> {
        None
    }
    fn view_position(&self) -> Coord3D {
        Coord3D::default()
    }
    fn view_user_look_at(&mut self, _pos: Coord3D) {}
    // ---- TheGameClient, TheWindowManager, ThePlayerList
    fn drawable(&self, _id: DrawableId) -> Option<DrawableView> {
        None
    }
    /// The first window under the drawable's screen position or one of its parents is opaque.
    fn drawable_obscured_by_gui(&self, _id: DrawableId) -> bool {
        false
    }
    /// `TheGameClient->evaluateContextCommand(draw, pos, EVALUATE_ONLY)`.
    fn evaluate_context_command_only(&mut self, _id: DrawableId) -> GameMessageType {
        GameMessageType::MsgInvalid
    }
    /// `localPlayer->getHotkeySquad(group)->getLiveObjects()`; `None` without a squad.
    fn hotkey_squad(&self, _group: Int) -> Option<Vec<SquadMember>> {
        None
    }
    /// `TheGameClient->getDrawableList()`: every drawable, in list order.
    fn drawable_list(&self) -> Vec<DrawableId> {
        Vec::new()
    }
    /// `TheActionManager->canPlayerGarrison(localPlayer, obj, CMD_FROM_PLAYER)`.
    fn can_player_garrison(&self, _object: ObjectId) -> bool {
        false
    }
    /// Some selected object has a weapon that deals `DAMAGE_FLAME`.
    fn selection_has_flame_weapon(&self) -> bool {
        false
    }
    /// `localPlayer->getAcademyStats()->recordDragSelection()`.
    fn record_drag_selection(&mut self) {}
    /// `TheGlobalData->m_doubleClickTimeMS`.
    fn double_click_time_ms(&self) -> UnsignedInt {
        500
    }
}

// ---------------------------------------------------------------- SelectionInfo.cpp

/// `SelectionInfo`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SelectionInfo {
    pub current_count_enemies: Int,
    pub current_count_civilians: Int,
    pub current_count_mine: Int,
    pub current_count_mine_infantry: Int,
    pub current_count_mine_buildings: Int,
    pub current_count_friends: Int,
    pub new_count_enemies: Int,
    pub new_count_civilians: Int,
    pub new_count_crates: Int,
    pub new_count_mine: Int,
    pub new_count_mine_buildings: Int,
    pub new_count_friends: Int,
    pub new_count_garrisonable_buildings: Int,
    pub select_enemies: bool,
    pub select_civilians: bool,
    pub select_mine: bool,
    pub select_mine_buildings: bool,
    pub select_friends: bool,
}

/// `getPickTypesForCurrentSelection`.
pub fn pick_types_for_current_selection(
    host: &dyn crate::xlat::ClientHost,
    force: bool,
) -> UnsignedInt {
    let mut ret = 0;
    if !host.ui_selected_objects_controllable() {
        return ret;
    }
    // srj: disarming no longer wants PICK_TYPE_MINES. One flame weapon among the selected
    // objects is enough (the loop of the C++ ends as soon as the mask is full).
    if host.selection_has_flame_weapon() && force {
        ret |= PICK_TYPE_SHRUBBERY;
    }
    ret
}

/// `getPickTypesForContext`.
pub fn pick_types_for_context(host: &dyn crate::xlat::ClientHost, force: bool) -> UnsignedInt {
    let mut types = PICK_TYPE_SELECTABLE;
    if force {
        types |= PICK_TYPE_FORCEATTACKABLE;
    }
    match host.ui_gui_command() {
        Some(cmd) => {
            if cmd.options & OPTION_ALLOW_MINE_TARGET != 0 {
                types |= PICK_TYPE_MINES;
            }
            if cmd.options & OPTION_ALLOW_SHRUBBERY_TARGET != 0 {
                types |= PICK_TYPE_SHRUBBERY;
            }
        }
        None => types |= pick_types_for_current_selection(host, force),
    }
    types
}

/// `translatePickTypesToKindof`.
pub fn translate_pick_types_to_kindof(pick_types: UnsignedInt) -> KindMask {
    let mut m = 0;
    if pick_types & PICK_TYPE_SELECTABLE != 0 {
        m |= kind_bit(KindOfType::Selectable);
    }
    if pick_types & PICK_TYPE_SHRUBBERY != 0 {
        m |= kind_bit(KindOfType::Shrubbery);
    }
    if pick_types & PICK_TYPE_MINES != 0 {
        m |= kind_bit(KindOfType::Mine);
    }
    if pick_types & PICK_TYPE_FORCEATTACKABLE != 0 {
        m |= kind_bit(KindOfType::ForceAttackable);
    }
    m
}

/// `PickDrawableStruct` plus `addDrawableToList` over the drawables the view found.
fn drawables_that_will_select(
    host: &dyn crate::xlat::ClientHost,
    region: &IRegion2D,
) -> Vec<DrawableId> {
    let force = host.is_in_force_attack_mode();
    let mut kinds = translate_pick_types_to_kindof(pick_types_for_context(host, force));
    if !force {
        kinds |= kind_bit(KindOfType::AlwaysSelectable);
    }
    let mut out = Vec::new();
    for id in host.view_drawables_in_region(region) {
        add_drawable_to_list(host, id, kinds, &mut out);
    }
    out
}

/// `addDrawableToList`; its `isPointSelection` branch is only for `RTS_GENERALS`.
fn add_drawable_to_list(
    host: &dyn crate::xlat::ClientHost,
    id: DrawableId,
    kinds: KindMask,
    out: &mut Vec<DrawableId>,
) -> bool {
    let Some(d) = host.drawable(id) else {
        return false;
    };
    if d.obscured_by_shroud || d.hidden {
        return false;
    }
    if d.kinds & kinds == 0 {
        return false;
    }
    if !d.selectable {
        match d.object {
            Some(o) if o.contained => {
                if let Some(c) = d.open_container_drawable {
                    return add_drawable_to_list(host, c, kinds, out);
                }
                // an enclosing container: the C++ falls through and keeps the drawable
            }
            _ => return false,
        }
    }
    out.push(id);
    true
}

/// `contextCommandForNewSelection`: true when a context command (not a selection) is meant.
pub fn context_command_for_new_selection(
    host: &mut dyn crate::xlat::ClientHost,
    current: &[DrawableId],
    new: &[DrawableId],
    si: &mut SelectionInfo,
    selection_is_point: bool,
) -> bool {
    if host.is_in_force_attack_mode() || host.ui_is_force_move_mode() {
        return false;
    }
    for &id in current {
        let Some(d) = host.drawable(id) else { continue };
        let Some(o) = d.object else { continue };
        if o.locally_controlled {
            si.current_count_mine += 1;
            if d.is_kind_of(KindOfType::Infantry) {
                si.current_count_mine_infantry += 1;
            } else if d.is_kind_of(KindOfType::Structure) {
                si.current_count_mine_buildings += 1;
            }
        } else {
            match o.relationship {
                Relationship::Allies => si.current_count_friends += 1,
                Relationship::Enemies => si.current_count_enemies += 1,
                Relationship::Neutral => si.current_count_civilians += 1,
            }
        }
    }
    let mut new_mine = None;
    let mut new_friendly = None;
    let mut new_enemy = None;
    let mut new_civilian = None;
    for &id in new {
        let Some(d) = host.drawable(id) else { continue };
        let Some(o) = d.object else { continue };
        if host.can_player_garrison(o.id) {
            si.new_count_garrisonable_buildings += 1;
        }
        if d.is_kind_of(KindOfType::Crate) {
            si.new_count_crates += 1;
        }
        if o.locally_controlled {
            si.new_count_mine += 1;
            new_mine = Some(id);
            if d.is_kind_of(KindOfType::Structure) {
                si.new_count_mine_buildings += 1;
            }
        } else {
            match o.relationship {
                Relationship::Allies => {
                    new_friendly = Some(id);
                    si.new_count_friends += 1;
                }
                Relationship::Enemies => {
                    new_enemy = Some(id);
                    si.new_count_enemies += 1;
                }
                Relationship::Neutral => {
                    new_civilian = Some(id);
                    si.new_count_civilians += 1;
                }
            }
        }
    }
    if si.current_count_enemies > 0
        || si.current_count_friends > 0
        || si.current_count_civilians > 0
    {
        return false;
    }
    if host.use_alternate_mouse() {
        return false;
    }
    let evaluates = |host: &mut dyn crate::xlat::ClientHost, id: Option<DrawableId>| -> bool {
        match id {
            Some(id) => host.evaluate_context_command_only(id) != GameMessageType::MsgInvalid,
            None => false,
        }
    };
    if si.current_count_mine > 0 {
        if si.new_count_enemies > 0 {
            if si.new_count_enemies == 1 && selection_is_point {
                return evaluates(host, new_enemy);
            }
            return selection_is_point;
        }
        if si.new_count_mine > 0 {
            if si.new_count_mine == 1 && selection_is_point && !host.ui_is_prefer_selection_mode() {
                return evaluates(host, new_mine);
            }
            return false;
        }
        if si.new_count_friends > 0 {
            if si.new_count_friends == 1 && selection_is_point {
                return evaluates(host, new_friendly);
            }
            return false;
        }
        if si.current_count_mine_infantry > 0 && si.new_count_garrisonable_buildings == 1 {
            return true;
        }
        if si.new_count_civilians > 0 {
            if si.new_count_civilians == 1 && selection_is_point {
                return evaluates(host, new_civilian);
            }
            return false;
        }
        if si.new_count_crates > 0 {
            return si.new_count_crates == 1 && selection_is_point;
        }
    }
    if si.current_count_mine == 0 {
        return false;
    }
    selection_is_point
}

// ---------------------------------------------------------------- SelectionTranslator

/// `SelectionTranslator`.
#[derive(Debug)]
pub struct SelectionTranslator {
    left_mouse_button_is_down: bool,
    drag_selecting: bool,
    last_group_sel_time: UnsignedInt,
    last_group_sel_group: Int,
    left_mouse_down_anchor: ICoord2D,
    right_mouse_down_anchor: ICoord2D,
    right_mouse_down_time_ms: UnsignedInt,
    right_mouse_down_camera_pos: Coord3D,
    displayed_max_warning: bool,
    /// `m_selectCountMap`: per template, what was selected by `selectFriends`.
    pub select_count_map: BTreeMap<u32, Int>,
}

impl Default for SelectionTranslator {
    fn default() -> Self {
        Self::new()
    }
}

fn append_with(ctx: &mut XlatCtx<'_>, t: GameMessageType, f: impl FnOnce(&mut GameMessage)) {
    let id = ctx.append_message(t);
    if let Some(m) = ctx.list.get_message_mut(id) {
        f(m);
    }
}

fn offset_type(base: GameMessageType, n: Int) -> GameMessageType {
    GameMessageType::from_i32(base as Int + n).unwrap_or(GameMessageType::MsgInvalid)
}

impl SelectionTranslator {
    pub fn new() -> Self {
        Self {
            left_mouse_button_is_down: false,
            drag_selecting: false,
            last_group_sel_time: 0,
            last_group_sel_group: -1,
            left_mouse_down_anchor: ICoord2D::default(),
            right_mouse_down_anchor: ICoord2D::default(),
            right_mouse_down_time_ms: 0,
            right_mouse_down_camera_pos: Coord3D::default(),
            displayed_max_warning: false,
            select_count_map: BTreeMap::new(),
        }
    }

    pub fn is_drag_selecting(&self) -> bool {
        self.drag_selecting
    }
    pub fn set_drag_selecting(&mut self, on: bool) {
        self.drag_selecting = on;
    }
    pub fn set_left_mouse_button(&mut self, state: bool) {
        self.left_mouse_button_is_down = state;
    }

    /// The `m_maxSelectCount` check of `selectFriends` and `killThemKillThemAll`: true when the
    /// selection is full.
    fn selection_is_full(&mut self, host: &mut dyn crate::xlat::ClientHost) -> bool {
        let max = host.ui_max_select_count();
        if max > 0 && host.ui_select_count() >= max {
            if !self.displayed_max_warning {
                self.displayed_max_warning = true;
                host.ui_max_selection_message(max);
            }
            return true;
        }
        false
    }

    /// `selectFriends`: select a drawable if it can be, and add its object to `team_msg`.
    pub fn select_friends(
        &mut self,
        host: &mut dyn crate::xlat::ClientHost,
        id: DrawableId,
        drag_selecting: bool,
        team_msg: Option<&mut GameMessage>,
    ) -> bool {
        if !can_select_drawable(&*host, id, drag_selecting) {
            return false;
        }
        if self.selection_is_full(host) {
            return false;
        }
        host.ui_select_drawable(id);
        let Some(d) = host.drawable(id) else {
            return true;
        };
        *self.select_count_map.entry(d.template).or_insert(0) += 1;
        if let (Some(o), Some(m)) = (d.object, team_msg) {
            m.append_object_id_argument(o.id);
        }
        true
    }

    /// `killThemKillThemAll`.
    pub fn kill_them_kill_them_all(
        &mut self,
        host: &mut dyn crate::xlat::ClientHost,
        id: DrawableId,
        kill_msg: Option<&mut GameMessage>,
    ) -> bool {
        let Some(o) = host.drawable(id).and_then(|d| d.object) else {
            return false;
        };
        if self.selection_is_full(host) {
            return false;
        }
        if let Some(m) = kill_msg {
            m.append_object_id_argument(o.id);
        }
        true
    }

    fn on_raw_mouse_position(
        &mut self,
        msg: &GameMessage,
        ctx: &mut XlatCtx<'_>,
    ) -> GameMessageDisposition {
        let pixel = msg.get_argument(0).pixel;
        if self.left_mouse_button_is_down {
            let dx = (pixel.x.wrapping_sub(self.left_mouse_down_anchor.x)).wrapping_abs();
            let dy = (pixel.y.wrapping_sub(self.left_mouse_down_anchor.y)).wrapping_abs();
            let tol = ctx.mouse.drag_tolerance as Int;
            if dx > tol || dy > tol {
                if !self.drag_selecting {
                    self.drag_selecting = true;
                    ctx.host.set_mouse_lock(true);
                    ctx.host.ui_set_selecting(true);
                }
            }
            if self.drag_selecting {
                let region = build_region(self.left_mouse_down_anchor, pixel);
                append_with(ctx, GameMessageType::MsgBeginAreaSelectionHint, |m| {
                    m.append_pixel_region_argument(region)
                });
            }
        } else {
            let force = ctx.host.is_in_force_attack_mode();
            let pick_type = pick_types_for_context(&*ctx.host, true);
            let under = ctx.host.view_pick_drawable(pixel, force, pick_type);
            let hit = under
                .and_then(|id| ctx.host.drawable(id))
                .filter(|d| match d.object {
                    Some(o) => !o.effectively_dead || d.is_kind_of(KindOfType::AlwaysSelectable),
                    None => false,
                });
            if let Some(d) = hit {
                append_with(ctx, GameMessageType::MsgMouseoverDrawableHint, |m| {
                    m.append_drawable_id_argument(d.id)
                });
            } else if let Some(pos) = ctx.host.view_screen_to_terrain(pixel) {
                append_with(ctx, GameMessageType::MsgMouseoverLocationHint, |m| {
                    m.append_location_argument(pos)
                });
            }
        }
        GameMessageDisposition::KeepMessage
    }

    fn on_mouse_left_double_click(
        &mut self,
        msg: &GameMessage,
        ctx: &mut XlatCtx<'_>,
    ) -> GameMessageDisposition {
        use GameMessageDisposition::*;
        let modifiers = msg.get_argument(1).integer;
        if ctx.host.is_in_force_attack_mode() {
            return KeepMessage;
        }
        let region = msg.get_argument(0).pixel_region;
        if !(region.height() == 0 && region.width() == 0) {
            return KeepMessage;
        }
        let select_across_map = modifiers & crate::input::KEY_STATE_ALT as Int != 0;
        let Some(picked) = ctx
            .host
            .view_pick_drawable(region.lo, false, PICK_TYPE_SELECTABLE)
            .and_then(|id| ctx.host.drawable(id))
        else {
            return KeepMessage;
        };
        if !picked.mass_selectable {
            return KeepMessage;
        }
        let Some(obj) = picked.object else {
            return KeepMessage;
        };
        if !obj.locally_controlled {
            return KeepMessage;
        }
        let prefer = ctx.host.ui_is_prefer_selection_mode();
        let previous = if prefer {
            ctx.host.ui_selected_drawables()
        } else {
            Vec::new()
        };
        // selectSingleDrawableWithoutSound
        ctx.deselect_all_drawables();
        ctx.host.ui_select_drawable(picked.id);
        append_with(ctx, GameMessageType::MsgCreateSelectedGroupNoSound, |m| {
            m.append_boolean_argument(1);
            m.append_object_id_argument(obj.id);
        });
        let matching = if select_across_map {
            ctx.host.ui_select_matching_across_map()
        } else {
            ctx.host.ui_select_matching_across_screen()
        };
        if matching.count > 0 {
            append_with(ctx, GameMessageType::MsgCreateSelectedGroupNoSound, |m| {
                m.append_boolean_argument(0);
                for o in &matching.new_objects {
                    m.append_object_id_argument(*o);
                }
            });
        }
        append_with(ctx, GameMessageType::MsgEndAreaSelectionHint, |m| {
            m.append_drawable_id_argument(picked.id)
        });
        if prefer && !previous.is_empty() {
            let id = ctx.append_message(GameMessageType::MsgCreateSelectedGroupNoSound);
            if let Some(m) = ctx.list.get_message_mut(id) {
                m.append_boolean_argument(0);
            }
            for d in previous {
                let Some(v) = ctx.host.drawable(d) else {
                    continue;
                };
                if v.mass_selectable {
                    ctx.host.ui_select_drawable(d);
                    if let (Some(o), Some(m)) = (v.object, ctx.list.get_message_mut(id)) {
                        m.append_object_id_argument(o.id);
                    }
                }
            }
        }
        DestroyMessage
    }

    fn on_mouseover_drawable_hint(
        &mut self,
        msg: &GameMessage,
        ctx: &mut XlatCtx<'_>,
    ) -> GameMessageDisposition {
        use GameMessageDisposition::*;
        if ctx.host.ui_is_scrolling() {
            return KeepMessage;
        }
        let id = msg.get_argument(0).drawable_id;
        let Some(draw) = ctx.host.drawable(id) else {
            return KeepMessage;
        };
        if ctx.host.evaluate_context_command_only(id) != GameMessageType::MsgInvalid {
            return KeepMessage;
        }
        ctx.host.ui_hint(crate::xlat::UiHint::Mouseover, msg);
        let ignore = matches!(
            ctx.host.ui_gui_command().map(|c| c.command),
            Some(
                GuiCommandType::AttackMove
                    | GuiCommandType::Guard
                    | GuiCommandType::GuardWithoutPursuit
                    | GuiCommandType::GuardFlyingUnitsOnly
            )
        );
        if !ignore && !draw.is_kind_of(KindOfType::Shrubbery) {
            let c = if can_select_drawable(&*ctx.host, id, false) {
                cursor::SELECTING
            } else {
                cursor::ARROW
            };
            ctx.host.set_mouse_cursor(c);
        }
        DestroyMessage
    }

    fn on_mouse_left_click(
        &mut self,
        msg: &GameMessage,
        ctx: &mut XlatCtx<'_>,
    ) -> GameMessageDisposition {
        use GameMessageDisposition::*;
        if ctx.host.ui_is_quit_menu_visible() {
            return DestroyMessage;
        }
        let region = msg.get_argument(0).pixel_region;
        let is_point = region.height() == 0 && region.width() == 0;
        let will_select = drawables_that_will_select(&*ctx.host, &region);
        if will_select.is_empty() {
            return KeepMessage;
        }
        let current = ctx.host.ui_selected_drawables();
        if ctx.host.ui_gui_command().is_some() {
            // currentlyLookingForSelection: a GUI command waits for its target
            return KeepMessage;
        }
        let mut si = SelectionInfo::default();
        if context_command_for_new_selection(
            &mut *ctx.host,
            &current,
            &will_select,
            &mut si,
            is_point,
        ) {
            return KeepMessage;
        }
        let prefer = ctx.host.ui_is_prefer_selection_mode();
        let mut add_to_group = prefer;
        if si.current_count_enemies > 0
            || si.current_count_civilians > 0
            || si.current_count_friends > 0
            || si.current_count_mine_buildings > 0
        {
            add_to_group = false;
        }
        if si.new_count_mine > 0 {
            si.select_mine = true;
            if si.new_count_mine_buildings == 1 && si.new_count_mine == 1 {
                add_to_group = false;
                si.select_mine_buildings = true;
            } else if si.new_count_mine_buildings > 0 {
                // Mark Lorenzen, 6/12/03: the one building may be the only selectable thing.
                let mut only_the_one = true;
                let mut building = DrawableId::INVALID;
                for &id in &will_select {
                    let Some(d) = ctx.host.drawable(id) else {
                        continue;
                    };
                    if d.is_kind_of(KindOfType::Structure) {
                        if building == DrawableId::INVALID {
                            building = d.id;
                        } else if building != d.id {
                            only_the_one = false;
                        }
                    } else if d.selectable {
                        only_the_one = false;
                    }
                    if !only_the_one {
                        break;
                    }
                }
                if only_the_one {
                    add_to_group = false;
                    si.select_mine_buildings = true;
                }
            }
        } else if si.new_count_enemies > 0 && si.new_count_civilians > 0 && si.new_count_friends > 0
        {
            return KeepMessage;
        } else if si.new_count_enemies == 1 {
            add_to_group = false;
            si.select_enemies = true;
        } else if si.new_count_civilians == 1 {
            add_to_group = false;
            si.select_civilians = true;
        } else if si.new_count_friends == 1 {
            add_to_group = false;
            si.select_friends = true;
        }
        if !(si.select_mine || si.select_enemies || si.select_civilians || si.select_friends) {
            return KeepMessage;
        }
        self.last_group_sel_group = -1;
        let all_selected = will_select
            .iter()
            .all(|&id| ctx.host.drawable(id).map_or(true, |d| d.selected));
        if prefer && is_point && all_selected {
            let mid = ctx.append_message(GameMessageType::MsgRemoveFromSelectedGroup);
            for &id in &will_select {
                let Some(d) = ctx.host.drawable(id) else {
                    continue;
                };
                let Some(o) = d.object else { continue };
                if let Some(m) = ctx.list.get_message_mut(mid) {
                    m.append_object_id_argument(o.id);
                }
                ctx.host.ui_deselect_drawable(id);
            }
        } else {
            if !add_to_group {
                ctx.deselect_all_drawables();
            }
            let mid = ctx.append_message(GameMessageType::MsgCreateSelectedGroup);
            if let Some(m) = ctx.list.get_message_mut(mid) {
                m.append_boolean_argument(if add_to_group { 0 } else { 1 });
            }
            let mut new_selected = 0;
            let mut last = None;
            for &id in &will_select {
                last = Some(id);
                let Some(d) = ctx.host.drawable(id) else {
                    continue;
                };
                let Some(o) = d.object else { continue };
                if o.contained {
                    continue;
                }
                let mut to_select = None;
                if si.select_mine && o.locally_controlled {
                    if !d.is_kind_of(KindOfType::Structure) || si.select_mine_buildings {
                        to_select = Some((id, o.id));
                    }
                } else if (si.select_enemies && o.relationship == Relationship::Enemies)
                    || (si.select_civilians && o.relationship == Relationship::Neutral)
                    || (si.select_friends && o.relationship == Relationship::Allies)
                {
                    to_select = Some((id, o.id));
                }
                if let Some((did, oid)) = to_select {
                    if let Some(m) = ctx.list.get_message_mut(mid) {
                        m.append_object_id_argument(oid);
                    }
                    ctx.host.ui_select_drawable(did);
                    new_selected += 1;
                }
            }
            if new_selected > 1 {
                ctx.host.record_drag_selection();
            }
            // The debug hand-of-god, hurt-me and debug-selection modes of `newDrawablesSelected == 1`
            // exist in `RTS_DEBUG` builds only.
            let _ = last;
        }
        ctx.host.ui_clear_attack_move_to_mode();
        DestroyMessage
    }

    fn on_raw_mouse_left_button_up(
        &mut self,
        msg: &GameMessage,
        ctx: &mut XlatCtx<'_>,
    ) -> GameMessageDisposition {
        self.left_mouse_button_is_down = false;
        if self.drag_selecting {
            self.drag_selecting = false;
            ctx.host.set_mouse_lock(false);
            ctx.host.ui_set_selecting(false);
            ctx.host.ui_end_area_select_hint_null();
            let region = build_region(self.left_mouse_down_anchor, msg.get_argument(0).pixel);
            append_with(ctx, GameMessageType::MsgEndAreaSelectionHint, |m| {
                m.append_pixel_region_argument(region)
            });
        } else if ctx.host.ui_gui_command().is_none()
            && !ctx.keyboard.is_shift()
            && !ctx.keyboard.is_ctrl()
            && !ctx.keyboard.is_alt()
            && ctx.host.use_alternate_mouse()
            && ctx.host.ui_pending_place_source_object_id() == ObjectId::INVALID
        {
            if !ctx.host.ui_prevent_left_click_deselection() {
                ctx.deselect_all_drawables();
                self.last_group_sel_group = -1;
            } else {
                ctx.host.ui_set_prevent_left_click_deselection(false);
            }
        }
        GameMessageDisposition::KeepMessage
    }

    fn on_raw_mouse_right_button_up(
        &mut self,
        msg: &GameMessage,
        ctx: &mut XlatCtx<'_>,
    ) -> GameMessageDisposition {
        let anchor = msg.get_argument(0).pixel;
        let time_ms = msg.get_argument(2).integer as UnsignedInt;
        let camera = ctx.host.view_position();
        if ctx.mouse.is_click_3d(
            self.right_mouse_down_time_ms,
            time_ms,
            self.right_mouse_down_anchor,
            anchor,
            self.right_mouse_down_camera_pos,
            camera,
        ) {
            if ctx.host.ui_gui_command().is_some() {
                ctx.host.ui_clear_gui_command();
                ctx.host.set_ui_scrolling(false);
                return GameMessageDisposition::DestroyMessage;
            } else if ctx.host.ui_pending_place_source_object_id() != ObjectId::INVALID {
                ctx.host.ui_cancel_place_build();
                ctx.host.ui_set_prevent_left_click_deselection(false);
                ctx.host.set_ui_scrolling(false);
                return GameMessageDisposition::DestroyMessage;
            } else if !ctx.host.use_alternate_mouse() {
                ctx.deselect_all_drawables();
            }
        }
        GameMessageDisposition::KeepMessage
    }

    fn on_meta_create_team(
        &mut self,
        msg: &GameMessage,
        ctx: &mut XlatCtx<'_>,
    ) -> GameMessageDisposition {
        let group = msg.message_type() as Int - GameMessageType::MsgMetaCreateTeam0 as Int;
        if (0..10).contains(&group) {
            let mid = ctx.append_message(offset_type(GameMessageType::MsgCreateTeam0, group));
            // `TheGameClient->getDrawableList()`: every drawable, in its list order
            for id in ctx.host.drawable_list() {
                let Some(d) = ctx.host.drawable(id) else {
                    continue;
                };
                if let Some(o) = d.object {
                    if d.selected && o.locally_controlled {
                        if let Some(m) = ctx.list.get_message_mut(mid) {
                            m.append_object_id_argument(o.id);
                        }
                    }
                }
            }
        }
        GameMessageDisposition::DestroyMessage
    }

    fn on_meta_select_team(
        &mut self,
        msg: &GameMessage,
        ctx: &mut XlatCtx<'_>,
    ) -> GameMessageDisposition {
        let group = msg.message_type() as Int - GameMessageType::MsgMetaSelectTeam0 as Int;
        if (0..10).contains(&group) {
            let now = ctx.host.time_ms();
            if self.last_group_sel_time == 0 {
                self.last_group_sel_time = now;
            }
            let mut perform = true;
            if now.wrapping_sub(self.last_group_sel_time) < ctx.host.double_click_time_ms()
                && group == self.last_group_sel_group
            {
                // double-press: jump the view (bugfix: select again if part of it was deselected)
                perform = false;
                if let Some(squad) = ctx.host.hotkey_squad(group) {
                    if let Some(last) = squad.last() {
                        ctx.host.view_user_look_at(last.position);
                        let objs: Vec<ObjectId> = squad.iter().map(|m| m.object).collect();
                        perform = !ctx.host.ui_are_all_objects_selected(&objs);
                    }
                }
            }
            if perform {
                ctx.deselect_all_drawables();
                ctx.append_message(offset_type(GameMessageType::MsgSelectTeam0, group));
                if let Some(squad) = ctx.host.hotkey_squad(group) {
                    for m in squad {
                        if m.controlled_by_local {
                            ctx.host.ui_select_drawable(m.drawable);
                        }
                    }
                }
            }
            self.last_group_sel_time = now;
            self.last_group_sel_group = group;
        }
        GameMessageDisposition::DestroyMessage
    }

    fn on_meta_add_team(
        &mut self,
        msg: &GameMessage,
        ctx: &mut XlatCtx<'_>,
    ) -> GameMessageDisposition {
        let group = msg.message_type() as Int - GameMessageType::MsgMetaAddTeam0 as Int;
        if (0..10).contains(&group) {
            let now = ctx.host.time_ms();
            if self.last_group_sel_time == 0 {
                self.last_group_sel_time = now;
            }
            if now.wrapping_sub(self.last_group_sel_time) < ctx.host.double_click_time_ms()
                && group == self.last_group_sel_group
            {
                if let Some(squad) = ctx.host.hotkey_squad(group) {
                    if let Some(last) = squad.last() {
                        ctx.host.view_user_look_at(last.position);
                    }
                }
            } else {
                if let Some(first) = ctx.host.ui_first_selected_drawable() {
                    if ctx
                        .host
                        .drawable(first)
                        .is_some_and(|d| d.is_kind_of(KindOfType::Structure))
                    {
                        // Kris, 2005-01-12: no other units with a structure selected
                        ctx.deselect_all_drawables();
                    }
                }
                ctx.append_message(offset_type(GameMessageType::MsgAddTeam0, group));
                if let Some(squad) = ctx.host.hotkey_squad(group) {
                    if squad.first().is_some_and(|m| m.structure) {
                        ctx.deselect_all_drawables();
                    }
                    for m in squad {
                        ctx.host.ui_select_drawable(m.drawable);
                    }
                }
            }
            self.last_group_sel_time = now;
            self.last_group_sel_group = group;
        }
        GameMessageDisposition::DestroyMessage
    }

    fn on_meta_view_team(
        &mut self,
        msg: &GameMessage,
        ctx: &mut XlatCtx<'_>,
    ) -> GameMessageDisposition {
        let group = msg.message_type() as Int - GameMessageType::MsgMetaViewTeam0 as Int;
        if (0..10).contains(&group) {
            if let Some(squad) = ctx.host.hotkey_squad(group) {
                if let Some(last) = squad.last() {
                    ctx.host.view_user_look_at(last.position);
                }
            }
        }
        GameMessageDisposition::DestroyMessage
    }
}

/// `CanSelectDrawable`.
pub fn can_select_drawable(
    host: &dyn crate::xlat::ClientHost,
    id: DrawableId,
    drag_selecting: bool,
) -> bool {
    let Some(d) = host.drawable(id) else {
        return false;
    };
    let Some(o) = d.object else {
        return false;
    };
    if o.effectively_dead && !d.is_kind_of(KindOfType::AlwaysSelectable) {
        return false;
    }
    // attacking cargo planes without being able to select them
    if !d.is_kind_of(KindOfType::Selectable) && d.is_kind_of(KindOfType::ForceAttackable) {
        return false;
    }
    if d.hidden {
        return false;
    }
    if host.drawable_obscured_by_gui(id) {
        return false;
    }
    // structures are picked one by one, never by a drag
    if drag_selecting && d.is_kind_of(KindOfType::Structure) {
        return false;
    }
    if o.unselectable_or_masked {
        return false;
    }
    if !o.selectable {
        return false;
    }
    // everything selectable is selectable, but a drag only picks your own
    if drag_selecting && !o.locally_controlled {
        return false;
    }
    true
}

impl ClientTranslator for SelectionTranslator {
    fn translate_game_message(
        &mut self,
        msg: &GameMessage,
        ctx: &mut XlatCtx<'_>,
    ) -> GameMessageDisposition {
        use GameMessageDisposition::*;
        use GameMessageType as T;
        if !ctx.host.input_enabled() {
            // keep the message so the window translator can handle it
            if self.drag_selecting {
                self.drag_selecting = false;
                ctx.host.ui_set_selecting(false);
                ctx.host.ui_end_area_select_hint_null();
                ctx.host.set_mouse_lock(false);
            }
            return KeepMessage;
        }
        let t = msg.message_type();
        let ti = t as Int;
        let in_range = |base: T| (base as Int..base as Int + 10).contains(&ti);
        match t {
            T::MsgMetaBeginForceattack => {
                ctx.host.ui_set_force_attack_mode(true);
                KeepMessage
            }
            T::MsgMetaEndForceattack => {
                ctx.host.ui_set_force_attack_mode(false);
                KeepMessage
            }
            T::MsgRawMousePosition => self.on_raw_mouse_position(msg, ctx),
            T::MsgMouseLeftDoubleClick => self.on_mouse_left_double_click(msg, ctx),
            T::MsgMouseoverDrawableHint => self.on_mouse_over_hint(msg, ctx),
            T::MsgMouseLeftClick => self.on_mouse_left_click(msg, ctx),
            T::MsgRawMouseLeftButtonDown => {
                self.left_mouse_button_is_down = true;
                self.left_mouse_down_anchor = msg.get_argument(0).pixel;
                KeepMessage
            }
            T::MsgRawMouseLeftButtonUp => self.on_raw_mouse_left_button_up(msg, ctx),
            T::MsgRawMouseRightButtonDown => {
                self.right_mouse_down_anchor = msg.get_argument(0).pixel;
                self.right_mouse_down_time_ms = msg.get_argument(2).integer as UnsignedInt;
                self.right_mouse_down_camera_pos = ctx.host.view_position();
                KeepMessage
            }
            T::MsgRawMouseRightButtonUp => self.on_raw_mouse_right_button_up(msg, ctx),
            _ if in_range(T::MsgMetaCreateTeam0) => self.on_meta_create_team(msg, ctx),
            _ if in_range(T::MsgMetaSelectTeam0) => self.on_meta_select_team(msg, ctx),
            _ if in_range(T::MsgMetaAddTeam0) => self.on_meta_add_team(msg, ctx),
            _ if in_range(T::MsgMetaViewTeam0) => self.on_meta_view_team(msg, ctx),
            T::MsgMetaOptions => {
                // stop drawing selection feedback; the command translator shows the options
                self.left_mouse_button_is_down = false;
                KeepMessage
            }
            _ => KeepMessage,
        }
    }
}

impl SelectionTranslator {
    fn on_mouse_over_hint(
        &mut self,
        msg: &GameMessage,
        ctx: &mut XlatCtx<'_>,
    ) -> GameMessageDisposition {
        self.on_mouseover_drawable_hint(msg, ctx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_types_translate_to_kinds() {
        let m = translate_pick_types_to_kindof(PICK_TYPE_SELECTABLE | PICK_TYPE_MINES);
        assert_eq!(
            m,
            kind_bit(KindOfType::Selectable) | kind_bit(KindOfType::Mine)
        );
        assert_eq!(translate_pick_types_to_kindof(0), 0);
    }

    #[test]
    fn the_message_types_of_a_group_are_consecutive() {
        assert_eq!(
            offset_type(GameMessageType::MsgCreateTeam0, 9) as Int,
            GameMessageType::MsgCreateTeam0 as Int + 9
        );
        assert_ne!(
            offset_type(GameMessageType::MsgSelectTeam0, 3),
            GameMessageType::MsgInvalid
        );
    }
}
