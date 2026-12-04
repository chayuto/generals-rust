//! `InGameUI` state (slice U4 of `docs/CLIENT_ARCHITECTURE_PLAN.md`): the message list and its
//! fading, the military caption typewriter, floating text, the superweapon and named timers,
//! the selection list with the solo nexus, the pending GUI command, the build placement mode
//! that `PlaceEventTranslator` reads, the move hints and the cursor the mode asks for.
//!
//! Reference: `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Source/GameClient/InGameUI.cpp`
//! (`message`, `addMessageText`, `update`, `militarySubtitle`, `addFloatingText`,
//! `updateFloatingText`, `addSuperweapon` and the superweapon part of `postDraw`,
//! `addNamedTimer`, `setGUICommand`, `placeBuildAvailable`, `selectDrawable`,
//! `evaluateSoloNexus`, `setMouseCursor`, `createMoveHint`).
//!
//! Not ported here: drawing (the text is a string and a colour, the display strings are
//! `zh_render` work), the mouse-over and command hint trees that pick a tooltip and a cursor
//! from the object under the mouse (`createMouseoverHint`, `createCommandHint`), the popup
//! messages, the world animations, the idle worker list, the radius cursor decals, the
//! replay controls and the video players. The sounds the C++ plays (the typing click, the EVA
//! lines) come back as events for the host.
//!
//! No packet. Unit tests follow the C++ text (`in_game_ui_tests.rs`).

use std::collections::BTreeMap;

use zh_common::math::{Coord3D, ICoord2D};
use zh_common::types::{Bool, DrawableId, Int, ObjectId, Real, UnsignedInt};
use zh_logic::object::weapon_set::WeaponSlotType;
use zh_logic::rules::command_button::GuiCommandType;
use zh_logic::rules::kind_of::KindOfType;

use crate::control_bar::{opt, ButtonId, ControlBar, ThingId};
use crate::select_xlat::{kind_bit, GuiCommandView, KindMask};

/// `MAX_UI_MESSAGES`.
pub const MAX_UI_MESSAGES: usize = 6;
/// `MAX_SUBTITLE_LINES`.
pub const MAX_SUBTITLE_LINES: usize = 4;
/// `MAX_MOVE_HINTS`.
pub const MAX_MOVE_HINTS: usize = 256;
/// `MAX_PLAYER_COUNT`.
pub const MAX_PLAYER_COUNT: usize = 16;
/// `LOGICFRAMES_PER_SECOND`.
pub const LOGIC_FRAMES_PER_SECOND: UnsignedInt = 30;
/// `DEFAULT_FLOATING_TEXT_TIMEOUT`: `LOGICFRAMES_PER_SECOND / 3`.
pub const DEFAULT_FLOATING_TEXT_TIMEOUT: UnsignedInt = LOGIC_FRAMES_PER_SECOND / 3;

/// `Mouse::MouseCursor` numbers the mode logic uses.
pub mod cursor {
    pub const ARROW: i32 = 2;
    pub const SCROLL: i32 = 3;
    pub const CROSS: i32 = 4;
}

/// `GameMakeColor`.
pub const fn make_color(r: u8, g: u8, b: u8, a: u8) -> u32 {
    ((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | b as u32
}

/// `GameGetColorComponents`: red, green, blue, alpha.
pub const fn color_components(c: u32) -> (u8, u8, u8, u8) {
    ((c >> 16) as u8, (c >> 8) as u8, c as u8, (c >> 24) as u8)
}

/// `ConvertDurationFromMsecsToFrames` and `REAL_TO_INT_CEIL`.
pub fn msecs_to_frames_ceil(msec: Int) -> Int {
    let frames = msec as f32 * (LOGIC_FRAMES_PER_SECOND as f32 / 1000.0);
    let whole = frames as Int;
    if frames > whole as f32 {
        whole + 1
    } else {
        whole
    }
}

/// What the `InGameUI` INI block and the language data give the state.
#[derive(Debug, Clone)]
pub struct InGameUiConfig {
    pub message_color1: u32,
    pub message_color2: u32,
    pub message_delay_ms: Int,
    pub max_select_count: Int,
    pub military_caption_color: u32,
    pub military_caption_position: ICoord2D,
    /// `m_militaryCaptionSpeed` (frames between letters).
    pub military_caption_speed: Int,
    /// `TheGlobalLanguageData->m_militaryCaptionDelayMS`.
    pub military_caption_delay_ms: Int,
    pub floating_text_timeout: UnsignedInt,
    pub floating_text_move_vanish_rate: Real,
    /// `m_superweaponFlashDuration` in frames; zero is no flashing.
    pub superweapon_flash_duration: Real,
    pub superweapon_flash_color: u32,
    pub named_timer_normal_color: u32,
    /// `m_namedTimerPosition`: fractions of the display, where the first line is drawn.
    pub named_timer_position: (Real, Real),
    /// `m_namedTimerFlashDuration` in frames; zero is no flashing.
    pub named_timer_flash_duration: Real,
    pub named_timer_flash_color: u32,
    /// `m_namedTimerNormalFont`, `PointSize` and `Bold`.
    pub named_timer_normal_font: (String, Int, Bool),
    /// `m_namedTimerReadyFont`, `PointSize` and `Bold`: a countdown at zero.
    pub named_timer_ready_font: (String, Int, Bool),
}

impl Default for InGameUiConfig {
    /// The values `InGameUI::init` sets before the INI is read.
    fn default() -> Self {
        Self {
            message_color1: make_color(255, 255, 255, 255),
            message_color2: make_color(255, 255, 255, 255),
            message_delay_ms: 5000,
            max_select_count: -1,
            military_caption_color: make_color(255, 255, 255, 255),
            military_caption_position: ICoord2D { x: 10, y: 380 },
            military_caption_speed: 1,
            military_caption_delay_ms: 750,
            floating_text_timeout: DEFAULT_FLOATING_TEXT_TIMEOUT,
            floating_text_move_vanish_rate: 0.1,
            superweapon_flash_duration: 0.0,
            superweapon_flash_color: make_color(255, 255, 255, 255),
            named_timer_normal_color: make_color(255, 255, 0, 255),
            named_timer_position: (0.05, 0.7),
            named_timer_flash_duration: 1.0,
            named_timer_flash_color: make_color(0, 255, 255, 255),
            named_timer_normal_font: ("Arial".to_owned(), 10, 0),
            named_timer_ready_font: ("Arial".to_owned(), 10, 0),
        }
    }
}

/// One of the `m_uiMessages`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UiMessage {
    pub text: String,
    pub timestamp: UnsignedInt,
    pub color: u32,
    /// The C++ has a display string while the message is shown.
    pub shown: bool,
}

/// `MilitarySubtitleData`: the caption typed out a letter at a time.
#[derive(Debug, Clone, PartialEq)]
pub struct MilitarySubtitle {
    pub subtitle: Vec<char>,
    /// The text typed so far on each of the lines.
    pub lines: Vec<String>,
    pub index: usize,
    pub current_line: usize,
    pub lifetime: UnsignedInt,
    pub block_begin_frame: UnsignedInt,
    pub block_drawn: bool,
    pub increment_on_frame: UnsignedInt,
    pub color: u32,
    pub position: ICoord2D,
}

/// `FloatingTextData`.
#[derive(Debug, Clone, PartialEq)]
pub struct FloatingText {
    pub text: String,
    pub pos: Coord3D,
    pub color: u32,
    pub frame_count: UnsignedInt,
    pub frame_timeout: UnsignedInt,
}

/// `SuperweaponInfo`.
#[derive(Debug, Clone, PartialEq)]
pub struct SuperweaponInfo {
    pub id: ObjectId,
    /// `m_timestamp`: the seconds shown last; `-1` before the first update.
    pub timestamp: Int,
    pub hidden_by_script: bool,
    pub hidden_by_science: bool,
    pub ready: bool,
    pub eva_ready_played: bool,
    pub force_update_text: bool,
    pub player_color: u32,
    /// `SpecialPowerTemplate::isSharedNSync`.
    pub shared_n_sync: bool,
    /// The countdown text (`GUI:<template>: ` and `m:ss`), when it has been set.
    pub name: String,
    pub time: String,
}

/// What a special power module says about a countdown (`isReady`, `getReadyFrame`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SuperweaponStatus {
    /// The owning object exists.
    pub exists: bool,
    pub under_construction: bool,
    /// The module exists.
    pub has_module: bool,
    pub is_ready: bool,
    pub ready_frame: UnsignedInt,
}

/// What an update of the countdowns wants the host to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SuperweaponEvent {
    /// `TheEva->setShouldPlay(...)` for a power that just became ready.
    ReadyEva {
        player_index: usize,
        power: String,
        id: ObjectId,
    },
}

/// `NamedTimerInfo`.
#[derive(Debug, Clone, PartialEq)]
pub struct NamedTimer {
    pub text: String,
    pub color: u32,
    pub timestamp: Int,
    pub is_countdown: bool,
    /// The line drawn.
    pub line: String,
    /// The line is in the ready font: a countdown that has reached zero.
    pub ready_font: bool,
    /// A countdown at zero is drawn in the flash colour now (`m_namedTimerUsedFlashColor` false
    /// when this timer was drawn).
    pub flash_now: bool,
}

/// `MouseMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MouseMode {
    #[default]
    Default,
    GuiCommand,
    BuildPlace,
}

/// The parts of a `CommandButton` that `setGUICommand` and the translators read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GuiCommandInfo {
    pub button: ButtonId,
    pub command: GuiCommandType,
    pub options: UnsignedInt,
    /// `getRadiusCursorType`.
    pub radius_cursor_type: Int,
    pub special_power: Option<Int>,
    pub weapon_slot: WeaponSlotType,
}

/// The cursor ring a button asks for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RadiusCursor {
    pub cursor_type: Int,
    pub special_power: Option<Int>,
    pub weapon_slot: WeaponSlotType,
}

/// The thing `placeBuildAvailable` starts to place.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BuildToPlace {
    pub thing: ThingId,
    /// `ThingTemplate::getPlacementViewAngle`.
    pub placement_view_angle: Real,
}

/// What `placeBuildAvailable(nullptr)` did to the builder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PlaceEffects {
    /// `setSpecialPowerConstructionCommandButton(nullptr)` of this object.
    pub clear_construct_button_of: Option<ObjectId>,
}

/// `MoveHintStruct`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MoveHint {
    pub pos: Coord3D,
    pub frame: UnsignedInt,
    pub source_id: ObjectId,
}

/// `InGameUI`.
#[derive(Debug, Clone)]
pub struct InGameUi {
    pub config: InGameUiConfig,
    pub messages: [UiMessage; MAX_UI_MESSAGES],
    pub military_subtitle: Option<MilitarySubtitle>,
    pub tooltips_disabled_until: Option<UnsignedInt>,
    pub floating_text: Vec<FloatingText>,
    last_floating_update: Option<UnsignedInt>,
    pub superweapons: Vec<BTreeMap<String, Vec<SuperweaponInfo>>>,
    pub superweapon_hidden_by_script: bool,
    pub superweapon_used_flash_color: bool,
    pub superweapon_last_flash_frame: UnsignedInt,
    pub named_timers: BTreeMap<String, NamedTimer>,
    pub show_named_timers: bool,
    pub named_timer_used_flash_color: bool,
    pub named_timer_last_flash_frame: UnsignedInt,
    // selection
    selected: Vec<DrawableId>,
    kinds: BTreeMap<DrawableId, KindMask>,
    solo_nexus: Option<DrawableId>,
    pub frame_selection_changed: UnsignedInt,
    // modes
    pub input_enabled: bool,
    pub is_scrolling: bool,
    pub is_selecting: bool,
    pub mouse_mode: MouseMode,
    pub mouse_mode_cursor: Int,
    /// What `Mouse::setCursor` was last given.
    pub cursor: Int,
    pending_gui_command: Option<GuiCommandInfo>,
    pub radius_cursor: Option<RadiusCursor>,
    // placement
    pending_place: Option<BuildToPlace>,
    pending_place_source: ObjectId,
    place_icon_angle: Option<Real>,
    place_anchor_start: ICoord2D,
    place_anchor_end: ICoord2D,
    place_anchor_in_progress: bool,
    pub prevent_left_click_deselection: bool,
    // hints
    pub move_hints: Vec<MoveHint>,
    next_move_hint: usize,
    pub is_drag_selecting: bool,
}

impl Default for InGameUi {
    fn default() -> Self {
        Self::new(InGameUiConfig::default())
    }
}

impl InGameUi {
    pub fn new(config: InGameUiConfig) -> Self {
        Self {
            config,
            messages: std::array::from_fn(|_| UiMessage::default()),
            military_subtitle: None,
            tooltips_disabled_until: None,
            floating_text: Vec::new(),
            last_floating_update: None,
            superweapons: (0..MAX_PLAYER_COUNT).map(|_| BTreeMap::new()).collect(),
            superweapon_hidden_by_script: false,
            superweapon_used_flash_color: true,
            superweapon_last_flash_frame: 0,
            named_timers: BTreeMap::new(),
            show_named_timers: true,
            named_timer_used_flash_color: true,
            named_timer_last_flash_frame: 0,
            selected: Vec::new(),
            kinds: BTreeMap::new(),
            solo_nexus: None,
            frame_selection_changed: 0,
            input_enabled: true,
            is_scrolling: false,
            is_selecting: false,
            mouse_mode: MouseMode::Default,
            mouse_mode_cursor: cursor::ARROW,
            cursor: cursor::ARROW,
            pending_gui_command: None,
            radius_cursor: None,
            pending_place: None,
            pending_place_source: ObjectId::INVALID,
            place_icon_angle: None,
            place_anchor_start: ICoord2D::default(),
            place_anchor_end: ICoord2D::default(),
            place_anchor_in_progress: false,
            prevent_left_click_deselection: false,
            move_hints: vec![MoveHint::default(); MAX_MOVE_HINTS],
            next_move_hint: 0,
            is_drag_selecting: false,
        }
    }

    // ------------------------------------------------------------------ messages

    /// `InGameUI::addMessageText` (`rgb` is the color of `messageColor`, without alpha).
    pub fn add_message_text(&mut self, text: &str, rgb: Option<u32>, frame: UnsignedInt) {
        let (mut color1, mut color2) = (self.config.message_color1, self.config.message_color2);
        if let Some(rgb) = rgb {
            color1 = (rgb & 0x00ff_ffff) | make_color(0, 0, 0, 255);
            color2 = color1;
        }
        // the oldest message is dropped, the others move down
        self.messages[MAX_UI_MESSAGES - 1] = UiMessage::default();
        for i in (1..MAX_UI_MESSAGES).rev() {
            self.messages[i] = self.messages[i - 1].clone();
        }
        let color = if !self.messages[1].shown || self.messages[1].color == color2 {
            color1
        } else {
            color2
        };
        self.messages[0] = UiMessage {
            text: text.to_owned(),
            timestamp: frame,
            color,
            shown: true,
        };
    }

    /// `InGameUI::message`: the host fetches and formats the text.
    pub fn message(&mut self, text: &str, frame: UnsignedInt) {
        self.add_message_text(text, None, frame);
    }

    /// The message part of `InGameUI::update`: a message older than the delay fades by
    /// `(age * 0.01)` of alpha per frame and goes when the alpha is zero.
    pub fn update_messages(&mut self, frame: UnsignedInt) {
        let timeout = msecs_to_frames_ceil(self.config.message_delay_ms);
        for i in (0..MAX_UI_MESSAGES).rev() {
            // `currLogicFrame - timestamp > messageTimeout`: the int timeout turns unsigned
            let age = frame.wrapping_sub(self.messages[i].timestamp);
            if age > timeout as UnsignedInt {
                let (r, g, b, a) = color_components(self.messages[i].color);
                let amount = (age as f32 * 0.01) as Int;
                let a = if (a as Int) - amount < 0 {
                    0
                } else {
                    a - amount as u8
                };
                self.messages[i].color = make_color(r, g, b, a);
                if a == 0 {
                    self.messages[i] = UiMessage::default();
                }
            }
        }
    }

    // ------------------------------------------------------------------ military subtitle

    /// `InGameUI::disableTooltipsUntil` and `clearTooltipsDisabled`.
    pub fn disable_tooltips_until(&mut self, frame: UnsignedInt) {
        self.tooltips_disabled_until = Some(frame);
    }

    /// `InGameUI::militarySubtitle`: `title` is the fetched text; false when it is empty or the
    /// duration is not positive.
    pub fn start_military_subtitle(
        &mut self,
        title: &str,
        duration_ms: Int,
        frame: UnsignedInt,
    ) -> bool {
        self.remove_military_subtitle();
        if title.is_empty() || duration_ms <= 0 {
            return false;
        }
        let timeout =
            frame + ((LOGIC_FRAMES_PER_SECOND as f32 * duration_ms as f32) / 1000.0) as UnsignedInt;
        self.disable_tooltips_until(timeout);
        self.military_subtitle = Some(MilitarySubtitle {
            subtitle: title.chars().collect(),
            lines: vec![String::new()],
            index: 0,
            current_line: 0,
            lifetime: timeout,
            block_begin_frame: frame,
            block_drawn: true,
            increment_on_frame: frame
                + ((LOGIC_FRAMES_PER_SECOND as f32 * self.config.military_caption_delay_ms as f32)
                    / 1000.0) as UnsignedInt,
            color: self.config.military_caption_color,
            position: self.config.military_caption_position,
        });
        true
    }

    /// `InGameUI::removeMilitarySubtitle`.
    pub fn remove_military_subtitle(&mut self) {
        if self.military_subtitle.take().is_some() {
            self.tooltips_disabled_until = None;
        }
    }

    /// The subtitle part of `InGameUI::update`. Returns true when a letter was typed (the host
    /// plays `MilitarySubtitlesTyping`).
    pub fn update_military_subtitle(&mut self, frame: UnsignedInt, time_frozen: bool) -> bool {
        let speed = self.config.military_caption_speed;
        let delay_frames = ((LOGIC_FRAMES_PER_SECOND as f32
            * self.config.military_caption_delay_ms as f32)
            / 1000.0) as UnsignedInt;
        let Some(s) = &mut self.military_subtitle else {
            return false;
        };
        if time_frozen {
            s.lifetime = s.lifetime.wrapping_sub(1);
            s.block_begin_frame = s.block_begin_frame.wrapping_sub(1);
            s.increment_on_frame = s.increment_on_frame.wrapping_sub(1);
        }
        let mut typed = false;
        if (s.lifetime as i32) < (frame as i32) {
            let (r, g, b, a) = color_components(s.color);
            let amount = (frame.wrapping_sub(s.lifetime) as f32 * 0.1) as Int;
            if (a as Int) - amount < 0 {
                self.remove_military_subtitle();
            } else {
                s.color = make_color(r, g, b, a - amount as u8);
            }
            return false;
        }
        if s.block_begin_frame + 9 < frame {
            s.block_begin_frame = frame;
            s.block_drawn = !s.block_drawn;
        }
        if s.increment_on_frame < frame {
            let ch = s.subtitle.get(s.index).copied().unwrap_or('\0');
            if ch == '\n' {
                s.current_line += 1;
                if s.current_line < MAX_SUBTITLE_LINES {
                    s.lines.push(String::new());
                    s.block_drawn = true;
                    s.increment_on_frame = frame + delay_frames;
                } else {
                    s.index = s.subtitle.len();
                }
            } else {
                if let Some(line) = s.lines.get_mut(s.current_line) {
                    line.push(ch);
                }
                typed = true;
                s.increment_on_frame = frame + speed.max(0) as UnsignedInt;
            }
            s.index += 1;
            if s.index >= s.subtitle.len() {
                s.increment_on_frame = s.lifetime + 1;
            }
        }
        typed
    }

    // ------------------------------------------------------------------ floating text

    /// `InGameUI::addFloatingText` (`draw_icon_ui` is `TheGameLogic->getDrawIconUI()`).
    pub fn add_floating_text(
        &mut self,
        text: &str,
        pos: Coord3D,
        color: u32,
        frame: UnsignedInt,
        draw_icon_ui: bool,
    ) {
        if !draw_icon_ui {
            return;
        }
        let timeout = if self.config.floating_text_timeout == 0 {
            DEFAULT_FLOATING_TEXT_TIMEOUT
        } else {
            self.config.floating_text_timeout
        };
        self.floating_text.insert(
            0,
            FloatingText {
                text: text.to_owned(),
                pos,
                color,
                frame_count: 0,
                frame_timeout: frame + timeout,
            },
        );
    }

    /// `InGameUI::updateFloatingText`: once per logic frame; past its timeout the alpha
    /// falls by the vanish rate times the frames over, and the text goes at zero.
    pub fn update_floating_text(&mut self, frame: UnsignedInt) {
        // a function-local `static` starts at the first frame it sees, which therefore does nothing
        let last = *self.last_floating_update.get_or_insert(frame);
        if last == frame {
            return;
        }
        self.last_floating_update = Some(frame);
        let rate = self.config.floating_text_move_vanish_rate;
        self.floating_text.retain_mut(|f| {
            f.frame_count += 1;
            if frame > f.frame_timeout {
                let (r, g, b, a) = color_components(f.color);
                let amount = ((frame - f.frame_timeout) as f32 * rate) as Int;
                let a = if (a as Int) - amount < 0 {
                    0
                } else {
                    a - amount as u8
                };
                f.color = make_color(r, g, b, a);
                if a == 0 {
                    return false;
                }
            }
            true
        });
    }

    /// `InGameUI::clearFloatingText`.
    pub fn clear_floating_text(&mut self) {
        self.floating_text.clear();
    }

    // ------------------------------------------------------------------ superweapons

    /// `findSWInfo`.
    pub fn find_superweapon(
        &self,
        player: usize,
        power: &str,
        id: ObjectId,
    ) -> Option<&SuperweaponInfo> {
        self.superweapons
            .get(player)?
            .get(power)?
            .iter()
            .find(|i| i.id == id)
    }

    /// `InGameUI::addSuperweapon` (`hidden_by_science` is the player lacking the required
    /// science).
    pub fn add_superweapon(
        &mut self,
        player: usize,
        power: &str,
        id: ObjectId,
        hidden_by_science: bool,
        player_color: u32,
        shared_n_sync: bool,
    ) {
        if self.find_superweapon(player, power, id).is_some() {
            return;
        }
        let Some(map) = self.superweapons.get_mut(player) else {
            return;
        };
        map.entry(power.to_owned())
            .or_default()
            .push(SuperweaponInfo {
                id,
                timestamp: -1,
                hidden_by_script: false,
                hidden_by_science,
                ready: false,
                eva_ready_played: false,
                force_update_text: false,
                player_color,
                shared_n_sync,
                name: String::new(),
                time: String::new(),
            });
    }

    /// `InGameUI::removeSuperweapon`.
    pub fn remove_superweapon(&mut self, player: usize, power: &str, id: ObjectId) -> bool {
        let Some(map) = self.superweapons.get_mut(player) else {
            return false;
        };
        let Some(list) = map.get_mut(power) else {
            return false;
        };
        let Some(at) = list.iter().position(|i| i.id == id) else {
            return false;
        };
        list.remove(at);
        if list.is_empty() {
            map.remove(power);
        }
        true
    }

    /// `InGameUI::objectChangedTeam`: `powers` are the template names of the object's special
    /// power modules; `frame0_non_construction_non_command_center` is
    /// `frame == 0 && !under construction && !KINDOF_COMMANDCENTER`.
    pub fn object_changed_team(
        &mut self,
        id: ObjectId,
        powers: &[(String, bool, bool)],
        old_player: i32,
        new_player: i32,
        frame0_new: bool,
    ) {
        if old_player < 0 || new_player < 0 {
            return;
        }
        for (name, hidden_by_science, shared) in powers {
            let found = self
                .find_superweapon(old_player as usize, name, id)
                .is_some();
            if found {
                self.remove_superweapon(old_player as usize, name, id);
                self.add_superweapon(
                    new_player as usize,
                    name,
                    id,
                    *hidden_by_science,
                    0,
                    *shared,
                );
            } else if frame0_new {
                self.add_superweapon(
                    new_player as usize,
                    name,
                    id,
                    *hidden_by_science,
                    0,
                    *shared,
                );
            }
        }
    }

    /// `hideObjectSuperweaponDisplayByScript` and `showObjectSuperweaponDisplayByScript`.
    pub fn set_object_superweapon_hidden_by_script(&mut self, id: ObjectId, hidden: bool) {
        for map in &mut self.superweapons {
            for list in map.values_mut() {
                for info in list.iter_mut().filter(|i| i.id == id) {
                    info.hidden_by_script = hidden;
                }
            }
        }
    }

    /// `setSuperweaponDisplayEnabledByScript`.
    pub fn set_superweapon_display_enabled_by_script(&mut self, enable: bool) {
        self.superweapon_hidden_by_script = !enable;
    }

    /// The countdown logic of `InGameUI::postDraw`, for every shown power in the order the C++
    /// walks them (player, then power name, then list). `status` answers for an object and its
    /// power; `local_player` and `relationship_enemy` choose the EVA line by the caller.
    pub fn update_superweapons(
        &mut self,
        frame: UnsignedInt,
        status: &dyn Fn(ObjectId, &str) -> SuperweaponStatus,
    ) -> Vec<SuperweaponEvent> {
        let mut events = Vec::new();
        if frame == 0 {
            return events;
        }
        let hidden_by_script_all = self.superweapon_hidden_by_script;
        let flash_duration = self.config.superweapon_flash_duration;
        let mut flash_toggle = false;
        for (player, map) in self.superweapons.iter_mut().enumerate() {
            for (name, list) in map.iter_mut() {
                for info in list.iter_mut() {
                    if info.hidden_by_script || info.hidden_by_science {
                        continue;
                    }
                    let st = status(info.id, name);
                    if !st.exists || st.under_construction || !st.has_module {
                        continue;
                    }
                    let ready_secs: Int = if st.ready_frame < frame {
                        0
                    } else {
                        ((st.ready_frame - frame) as f32 / LOGIC_FRAMES_PER_SECOND as f32) as Int
                    };
                    if st.is_ready && !info.eva_ready_played {
                        events.push(SuperweaponEvent::ReadyEva {
                            player_index: player,
                            power: name.clone(),
                            id: info.id,
                        });
                        info.eva_ready_played = true;
                    } else if !st.is_ready {
                        info.eva_ready_played = false;
                    }
                    if !hidden_by_script_all {
                        let change = ready_secs != info.timestamp
                            || st.is_ready != info.ready
                            || info.force_update_text;
                        if change {
                            info.force_update_text = false;
                            info.ready = st.is_ready;
                            info.timestamp = ready_secs;
                            let min = ready_secs / 60;
                            let sec = ready_secs - min * 60;
                            info.name = format!("GUI:{name}: ");
                            info.time = format!("{min}:{sec:02}");
                        }
                        if st.is_ready && flash_duration != 0.0 {
                            flash_toggle = true;
                        }
                    }
                    if info.shared_n_sync {
                        break;
                    }
                }
            }
        }
        if flash_toggle
            && frame as i64 >= self.superweapon_last_flash_frame as i64 + flash_duration as i64
        {
            self.superweapon_used_flash_color = !self.superweapon_used_flash_color;
            self.superweapon_last_flash_frame = frame;
        }
        events
    }

    // ------------------------------------------------------------------ named timers

    /// `InGameUI::addNamedTimer`.
    pub fn add_named_timer(&mut self, name: &str, text: &str, is_countdown: bool) {
        self.remove_named_timer(name);
        self.named_timers.insert(
            name.to_owned(),
            NamedTimer {
                text: text.to_owned(),
                color: self.config.named_timer_normal_color,
                timestamp: -1,
                is_countdown,
                line: String::new(),
                ready_font: false,
                flash_now: false,
            },
        );
    }

    /// `InGameUI::removeNamedTimer`.
    pub fn remove_named_timer(&mut self, name: &str) {
        self.named_timers.remove(name);
    }

    /// `InGameUI::showNamedTimerDisplay`.
    pub fn show_named_timer_display(&mut self, show: bool) {
        self.show_named_timers = show;
    }

    /// The named timer part of `InGameUI::postDraw`; `counter` is
    /// `TheScriptEngine->getCounter(name)->value`, in frames. It makes each line, picks its font,
    /// and steps the flash of the countdowns at zero in the order they are drawn, so each timer
    /// knows its colour ([`NamedTimer::flash_now`]).
    pub fn update_named_timers(&mut self, frame: UnsignedInt, counter: &dyn Fn(&str) -> Int) {
        if frame == 0 || !self.show_named_timers {
            return;
        }
        let flash_duration = self.config.named_timer_flash_duration;
        for (name, info) in self.named_timers.iter_mut() {
            let frames_left = counter(name);
            let ready_secs = if frames_left > 0 {
                (frames_left as f32 * (1.0 / LOGIC_FRAMES_PER_SECOND as f32)) as Int
            } else {
                0
            };
            if (info.is_countdown && ready_secs != info.timestamp)
                || (!info.is_countdown && frames_left != info.timestamp)
            {
                if ready_secs == 0 && info.is_countdown {
                    // Go bold: it is good to go.
                    info.ready_font = true;
                } else if info.timestamp == 0 || info.is_countdown {
                    // It was at zero and has fired: the bold goes.
                    info.ready_font = false;
                }
                info.timestamp = ready_secs;
                let min = ready_secs / 60;
                let sec = ready_secs - min * 60;
                info.line = if !info.is_countdown {
                    format!("{} {}", info.text, frames_left)
                } else if sec >= 10 {
                    format!("{} {}:{}", info.text, min, sec)
                } else {
                    format!("{} {}:0{}", info.text, min, sec)
                };
            }
            info.flash_now = false;
            if ready_secs == 0 && info.is_countdown && flash_duration != 0.0 {
                if frame as Int >= self.named_timer_last_flash_frame as Int + flash_duration as Int
                {
                    self.named_timer_used_flash_color = !self.named_timer_used_flash_color;
                    self.named_timer_last_flash_frame = frame;
                }
                info.flash_now = !self.named_timer_used_flash_color;
            }
        }
    }

    /// The colour a named timer is drawn in: the flash colour on the flashing half of a countdown
    /// at zero, else its own.
    pub fn named_timer_color(&self, info: &NamedTimer) -> u32 {
        if info.flash_now {
            self.config.named_timer_flash_color
        } else {
            info.color
        }
    }

    // ------------------------------------------------------------------ selection

    /// `getAllSelectedDrawables`: the last selected first.
    pub fn selected_drawables(&self) -> &[DrawableId] {
        &self.selected
    }

    /// `getSelectCount`.
    pub fn select_count(&self) -> Int {
        self.selected.len() as Int
    }

    /// `getSoloNexusSelectedDrawableID`.
    pub fn solo_nexus(&self) -> Option<DrawableId> {
        self.solo_nexus
    }

    /// `InGameUI::selectDrawable`: `kinds` are the kinds of the drawable's object.
    pub fn select_drawable(
        &mut self,
        bar: &mut ControlBar,
        id: DrawableId,
        kinds: KindMask,
        frame: UnsignedInt,
    ) {
        if self.selected.contains(&id) {
            return;
        }
        self.frame_selection_changed = frame;
        self.selected.insert(0, id);
        self.kinds.insert(id, kinds);
        self.evaluate_solo_nexus(Some(id));
        // ControlBar::onDrawableSelected
        bar.on_drawable_selected();
        self.set_gui_command(None, false);
    }

    /// `InGameUI::deselectDrawable`.
    pub fn deselect_drawable(
        &mut self,
        bar: &mut ControlBar,
        id: DrawableId,
        frame: UnsignedInt,
    ) -> PlaceEffects {
        let Some(at) = self.selected.iter().position(|&d| d == id) else {
            return PlaceEffects::default();
        };
        self.frame_selection_changed = frame;
        self.selected.remove(at);
        self.kinds.remove(&id);
        self.evaluate_solo_nexus(None);
        // ControlBar::onDrawableDeselected
        bar.on_drawable_deselected();
        if self.selected.is_empty() {
            self.set_gui_command(None, false);
        }
        self.place_build_available(None, None)
    }

    /// `InGameUI::deselectAllDrawables`; true when something was selected (the caller appends
    /// `MSG_DESTROY_SELECTED_GROUP`).
    pub fn deselect_all_drawables(&mut self, bar: &mut ControlBar, frame: UnsignedInt) -> bool {
        let had = !self.selected.is_empty();
        for id in self.selected.clone() {
            self.deselect_drawable(bar, id, frame);
        }
        self.selected.clear();
        self.solo_nexus = None;
        had
    }

    /// `InGameUI::evaluateSoloNexus`.
    fn evaluate_solo_nexus(&mut self, newly_added: Option<DrawableId>) {
        self.solo_nexus = None;
        let nexus = kind_bit(KindOfType::MobNexus);
        let ignored = kind_bit(KindOfType::IgnoredInGui);
        if let Some(n) = newly_added.and_then(|d| self.kinds.get(&d)) {
            if n & (nexus | ignored) == 0 {
                return;
            }
        }
        let mut found = 0u16;
        for &d in &self.selected {
            let k = self.kinds.get(&d).copied().unwrap_or(0);
            if k & nexus != 0 {
                found += 1;
                if found == 1 {
                    self.solo_nexus = Some(d);
                } else {
                    self.solo_nexus = None;
                    return;
                }
            } else if k & ignored == 0 {
                self.solo_nexus = None;
                return;
            }
        }
    }

    // ------------------------------------------------------------------ cursor and modes

    /// `InGameUI::setMouseCursor`.
    pub fn set_mouse_cursor(&mut self, c: Int) {
        self.cursor = c;
        if self.mouse_mode == MouseMode::GuiCommand && c != cursor::ARROW && c != cursor::SCROLL {
            self.mouse_mode_cursor = c;
        }
    }

    /// `InGameUI::setScrolling`.
    pub fn set_scrolling(&mut self, scrolling: bool) {
        if self.is_scrolling == scrolling {
            return;
        }
        self.set_mouse_cursor(if scrolling {
            cursor::SCROLL
        } else {
            cursor::ARROW
        });
        self.is_scrolling = scrolling;
    }

    /// `InGameUI::setSelecting`.
    pub fn set_selecting(&mut self, selecting: bool) {
        self.is_selecting = selecting;
    }

    /// `setRadiusCursorNone`.
    pub fn set_radius_cursor_none(&mut self) {
        self.radius_cursor = None;
    }

    /// `InGameUI::setGUICommand`; `playback` is `TheRecorder->getMode() == RECORDERMODETYPE_PLAYBACK`
    /// (nothing changes then).
    pub fn set_gui_command(&mut self, command: Option<GuiCommandInfo>, playback: bool) {
        if playback {
            return;
        }
        if let Some(c) = &command {
            if c.options & opt::NEED_TARGET == 0 {
                // "does not need additional user interaction"
                self.pending_gui_command = None;
                self.mouse_mode = MouseMode::Default;
                return;
            }
            self.mouse_mode = MouseMode::GuiCommand;
        } else {
            self.mouse_mode = MouseMode::Default;
        }
        self.pending_gui_command = command;
        match command {
            Some(c)
                if c.options & opt::NEED_TARGET != 0
                    && c.options & opt::CONTEXTMODE_COMMAND == 0 =>
            {
                self.set_mouse_cursor(cursor::ARROW);
                self.radius_cursor = Some(RadiusCursor {
                    cursor_type: c.radius_cursor_type,
                    special_power: c.special_power,
                    weapon_slot: c.weapon_slot,
                });
            }
            _ => {
                self.set_mouse_cursor(cursor::ARROW);
                self.radius_cursor = None;
            }
        }
        self.mouse_mode_cursor = self.cursor;
    }

    /// `getGUICommand`.
    pub fn gui_command(&self) -> Option<GuiCommandInfo> {
        self.pending_gui_command
    }

    /// The part of the pending command the translators read (`SelectionHost::ui_gui_command`).
    pub fn gui_command_view(&self) -> Option<GuiCommandView> {
        self.pending_gui_command.map(|c| GuiCommandView {
            command: c.command,
            options: c.options,
        })
    }

    // ------------------------------------------------------------------ placement

    /// `InGameUI::placeBuildAvailable`.
    pub fn place_build_available(
        &mut self,
        build: Option<BuildToPlace>,
        source: Option<ObjectId>,
    ) -> PlaceEffects {
        let mut effects = PlaceEffects::default();
        if build.is_some() {
            self.radius_cursor = None;
        }
        if self.pending_place.is_some() && build.is_some() {
            effects = self.place_build_available(None, None);
        }
        self.pending_place = build;
        self.prevent_left_click_deselection = self.pending_place_source != ObjectId::INVALID;
        let source_object = source.filter(|&s| s != ObjectId::INVALID);
        self.pending_place_source = source_object.unwrap_or(ObjectId::INVALID);
        if let Some(b) = build {
            self.mouse_mode = MouseMode::BuildPlace;
            self.mouse_mode_cursor = cursor::CROSS;
            self.set_mouse_cursor(cursor::CROSS);
            self.place_icon_angle = Some(b.placement_view_angle);
        } else {
            if self.mouse_mode == MouseMode::BuildPlace {
                self.mouse_mode = MouseMode::Default;
                self.mouse_mode_cursor = cursor::ARROW;
            }
            self.set_mouse_cursor(cursor::ARROW);
            self.set_placement_start(None);
            self.place_icon_angle = None;
            if source_object.is_some() {
                effects.clear_construct_button_of = source_object;
            }
        }
        effects
    }

    /// `getPendingPlaceType`.
    pub fn pending_place_type(&self) -> Option<BuildToPlace> {
        self.pending_place
    }

    /// `getPendingPlaceSourceObjectID`.
    pub fn pending_place_source(&self) -> ObjectId {
        self.pending_place_source
    }

    /// `setPlacementStart`.
    pub fn set_placement_start(&mut self, start: Option<ICoord2D>) {
        match start {
            Some(s) => {
                self.place_anchor_start = s;
                self.place_anchor_end = s;
                self.place_anchor_in_progress = true;
            }
            None => self.place_anchor_in_progress = false,
        }
    }

    /// `setPlacementEnd`.
    pub fn set_placement_end(&mut self, end: ICoord2D) {
        self.place_anchor_end = end;
    }

    /// `isPlacementAnchored`.
    pub fn is_placement_anchored(&self) -> bool {
        self.place_anchor_in_progress
    }

    /// `getPlacementPoints`.
    pub fn placement_points(&self) -> (ICoord2D, ICoord2D) {
        (self.place_anchor_start, self.place_anchor_end)
    }

    /// `getPlacementAngle`: the orientation of the icon at the cursor.
    pub fn placement_angle(&self) -> Real {
        self.place_icon_angle.unwrap_or(0.0)
    }

    /// The translator turns the building icon (`Drawable::setOrientation`).
    pub fn set_placement_angle(&mut self, angle: Real) {
        if self.place_icon_angle.is_some() {
            self.place_icon_angle = Some(angle);
        }
    }

    // ------------------------------------------------------------------ hints

    /// `InGameUI::beginAreaSelectHint` and `endAreaSelectHint`.
    pub fn set_drag_selecting(&mut self, on: bool) {
        self.is_drag_selecting = on;
    }

    /// `InGameUI::createMoveHint`: `source` is argument 0 of the message, `pos` its location
    /// (the C++ reads the location out of the same union slot), `single_immobile` is a lone
    /// selected `KINDOF_IMMOBILE` object.
    pub fn create_move_hint(
        &mut self,
        source: ObjectId,
        pos: Coord3D,
        frame: UnsignedInt,
        single_immobile: bool,
    ) {
        for i in 0..MAX_MOVE_HINTS {
            if self.move_hints[i].source_id == source && self.move_hints[i].frame != 0 {
                self.expire_move_hint(i);
            }
        }
        if single_immobile {
            return;
        }
        self.move_hints[self.next_move_hint].frame = frame;
        self.move_hints[self.next_move_hint].pos = pos;
        self.next_move_hint += 1;
        if self.next_move_hint == MAX_MOVE_HINTS {
            self.next_move_hint = 0;
        }
    }

    /// `InGameUI::expireHint(MOVE_HINT, index)`.
    pub fn expire_move_hint(&mut self, index: usize) {
        if let Some(h) = self.move_hints.get_mut(index) {
            h.source_id = ObjectId::INVALID;
            h.frame = 0;
        }
    }

    /// `setInputEnabled`.
    pub fn set_input_enabled(&mut self, enable: bool) {
        self.input_enabled = enable;
    }
}
