//! The window and menu scheme blocks: `ControlBarScheme`
//! (`ControlBarSchemeManager::m_controlBarSchemeFieldParseTable`, `vendor/GeneralsX/Core/
//! GameEngine/Source/GameClient/GUI/ControlBar/ControlBarScheme.cpp` line 73),
//! `ControlBarResizer` (`ControlBarResizer.cpp` line 62), `ShellMenuScheme`
//! (`GUI/Shell/ShellMenuScheme.cpp` line 63), `WindowTransition`
//! (`GUI/GameWindowTransitions.cpp` line 64), `DrawGroupInfo`
//! (`Common/INI/INIDrawGroupInfo.cpp` line 64) and `HeaderTemplate`
//! (`GUI/HeaderTemplate.cpp` line 66).
//!
//! Mapped images are kept by name: the reference stores an `Image` pointer, null when the
//! name is unknown.

use std::collections::BTreeMap;

use zh_common::ini::{Color, IniError, IniReader, LookupListRec, SEPS_DEFAULT};
use zh_common::math::ICoord2D;
use zh_common::types::{Bool, Int, Real, UnsignedInt};

/// `GAME_COLOR_UNDEFINED`.
pub const GAME_COLOR_UNDEFINED: Color = 0x00FF_FFFF;

/// `INI::parseMappedImage`: the image name (an unknown image is a null pointer).
pub(crate) fn parse_mapped_image(
    ini: &mut IniReader<'_>,
    store: &mut String,
) -> Result<(), IniError> {
    *store = ini.next_token(SEPS_DEFAULT)?.to_owned();
    Ok(())
}

ini_block! {
    /// `ControlBarSchemeImage` (`ImagePart`, also nested in `AnimatingPart`).
    pub struct ControlBarSchemeImage {
        "Position" => position: ICoord2D = icoord2d,
        "Size" => size: ICoord2D = icoord2d,
        "ImageName" => image: String = with(parse_mapped_image),
        "Layer" => layer: Int = int,
    }
}

/// `AnimTypeNames` of `ControlBarScheme.cpp`.
pub const CB_ANIM_TYPE_NAMES: [LookupListRec; 1] = [LookupListRec {
    name: "SLIDE_RIGHT",
    value: 1,
}];

ini_block! {
    /// `ControlBarSchemeAnimation` (`AnimatingPart`).
    pub struct ControlBarSchemeAnimation {
        "Name" => name: String = string,
        "Animation" => anim_type: Int = lookup(CB_ANIM_TYPE_NAMES),
        "Duration" => anim_duration: UnsignedInt = duration_uint,
        "FinalPos" => final_pos: ICoord2D = icoord2d;
        anim_image: Option<ControlBarSchemeImage>
    }
}

impl ControlBarSchemeAnimation {
    fn parse_block(&mut self, ini: &mut IniReader<'_>) -> Result<(), IniError> {
        ini.read_block_fields(|field, ini| {
            if field.eq_ignore_ascii_case("ImagePart") {
                let mut image = ControlBarSchemeImage::default();
                image.init_from_ini(ini)?;
                self.anim_image = Some(image);
                Ok(())
            } else if self.parse_field(field, ini)? {
                Ok(())
            } else {
                Err(IniError::UnknownToken)
            }
        })
    }
}

ini_block! {
    /// `ControlBarScheme`: the scalar and image members; `ImagePart` and `AnimatingPart`
    /// entries are collected in `images` and `animations` in file order.
    pub struct ControlBarScheme {
        "ScreenCreationRes" => screen_creation_res: ICoord2D = icoord2d,
        "Side" => side: String = string,
        "QueueButtonImage" => button_queue_image: String = with(parse_mapped_image),
        "RightHUDImage" => right_hud_image: String = with(parse_mapped_image),
        "BuildUpClockColor" => build_up_clock_color: Color = color,
        "ButtonBorderBuildColor" => border_build_color: Color = color,
        "CommandBarBorderColor" => command_bar_border_color: Color = color,
        "ButtonBorderActionColor" => border_action_color: Color = color,
        "ButtonBorderUpgradeColor" => border_upgrade_color: Color = color,
        "ButtonBorderSystemColor" => border_system_color: Color = color,
        "OptionsButtonEnable" => options_button_enable: String = with(parse_mapped_image),
        "OptionsButtonHightlited" => options_button_hightlited: String = with(parse_mapped_image),
        "OptionsButtonPushed" => options_button_pushed: String = with(parse_mapped_image),
        "OptionsButtonDisabled" => options_button_disabled: String = with(parse_mapped_image),
        "IdleWorkerButtonEnable" => idle_worker_button_enable: String = with(parse_mapped_image),
        "IdleWorkerButtonHightlited" => idle_worker_button_hightlited: String = with(parse_mapped_image),
        "IdleWorkerButtonPushed" => idle_worker_button_pushed: String = with(parse_mapped_image),
        "IdleWorkerButtonDisabled" => idle_worker_button_disabled: String = with(parse_mapped_image),
        "BuddyButtonEnable" => buddy_button_enable: String = with(parse_mapped_image),
        "BuddyButtonHightlited" => buddy_button_hightlited: String = with(parse_mapped_image),
        "BuddyButtonPushed" => buddy_button_pushed: String = with(parse_mapped_image),
        "BuddyButtonDisabled" => buddy_button_disabled: String = with(parse_mapped_image),
        "BeaconButtonEnable" => beacon_button_enable: String = with(parse_mapped_image),
        "BeaconButtonHightlited" => beacon_button_hightlited: String = with(parse_mapped_image),
        "BeaconButtonPushed" => beacon_button_pushed: String = with(parse_mapped_image),
        "BeaconButtonDisabled" => beacon_button_disabled: String = with(parse_mapped_image),
        "GenBarButtonIn" => gen_bar_button_in: String = with(parse_mapped_image),
        "GenBarButtonOn" => gen_bar_button_on: String = with(parse_mapped_image),
        "ToggleButtonUpIn" => toggle_button_up_in: String = with(parse_mapped_image),
        "ToggleButtonUpOn" => toggle_button_up_on: String = with(parse_mapped_image),
        "ToggleButtonUpPushed" => toggle_button_up_pushed: String = with(parse_mapped_image),
        "ToggleButtonDownIn" => toggle_button_down_in: String = with(parse_mapped_image),
        "ToggleButtonDownOn" => toggle_button_down_on: String = with(parse_mapped_image),
        "ToggleButtonDownPushed" => toggle_button_down_pushed: String = with(parse_mapped_image),
        "GeneralButtonEnable" => general_button_enable: String = with(parse_mapped_image),
        "GeneralButtonHightlited" => general_button_hightlited: String = with(parse_mapped_image),
        "GeneralButtonPushed" => general_button_pushed: String = with(parse_mapped_image),
        "GeneralButtonDisabled" => general_button_disabled: String = with(parse_mapped_image),
        "UAttackButtonEnable" => u_attack_button_enable: String = with(parse_mapped_image),
        "UAttackButtonHightlited" => u_attack_button_hightlited: String = with(parse_mapped_image),
        "UAttackButtonPushed" => u_attack_button_pushed: String = with(parse_mapped_image),
        "GenArrow" => gen_arrow: String = with(parse_mapped_image),
        "MinMaxButtonEnable" => min_max_button_enable: String = with(parse_mapped_image),
        "MinMaxButtonHightlited" => min_max_button_hightlited: String = with(parse_mapped_image),
        "MinMaxButtonPushed" => min_max_button_pushed: String = with(parse_mapped_image),
        "MinMaxUL" => min_max_ul: ICoord2D = icoord2d,
        "MinMaxLR" => min_max_lr: ICoord2D = icoord2d,
        "GeneralUL" => general_ul: ICoord2D = icoord2d,
        "GeneralLR" => general_lr: ICoord2D = icoord2d,
        "UAttackUL" => u_attack_ul: ICoord2D = icoord2d,
        "UAttackLR" => u_attack_lr: ICoord2D = icoord2d,
        "OptionsUL" => options_ul: ICoord2D = icoord2d,
        "OptionsLR" => options_lr: ICoord2D = icoord2d,
        "WorkerUL" => worker_ul: ICoord2D = icoord2d,
        "WorkerLR" => worker_lr: ICoord2D = icoord2d,
        "ChatUL" => chat_ul: ICoord2D = icoord2d,
        "ChatLR" => chat_lr: ICoord2D = icoord2d,
        "BeaconUL" => beacon_ul: ICoord2D = icoord2d,
        "BeaconLR" => beacon_lr: ICoord2D = icoord2d,
        "PowerBarUL" => power_bar_ul: ICoord2D = icoord2d,
        "PowerBarLR" => power_bar_lr: ICoord2D = icoord2d,
        "MoneyUL" => money_ul: ICoord2D = icoord2d,
        "MoneyLR" => money_lr: ICoord2D = icoord2d,
        "CommandMarkerImage" => command_marker_image: String = with(parse_mapped_image),
        "ExpBarForegroundImage" => exp_bar_foreground: String = with(parse_mapped_image),
        "PowerPurchaseImage" => power_purchase_image: String = with(parse_mapped_image),
        ;
        name: String,
        images: Vec<ControlBarSchemeImage>,
        animations: Vec<ControlBarSchemeAnimation>
    }
}

impl ControlBarScheme {
    /// `INI::parseControlBarSchemeDefinition` after the name: `initFromINI` over the scheme.
    pub fn parse_block(&mut self, ini: &mut IniReader<'_>) -> Result<(), IniError> {
        ini.read_block_fields(|field, ini| {
            if field.eq_ignore_ascii_case("ImagePart") {
                let mut image = ControlBarSchemeImage::default();
                image.init_from_ini(ini)?;
                self.images.push(image);
            } else if field.eq_ignore_ascii_case("AnimatingPart") {
                let mut anim = ControlBarSchemeAnimation::default();
                anim.parse_block(ini)?;
                // `addAnimation` and then `addImage(m_animImage)`.
                if let Some(image) = &anim.anim_image {
                    self.images.push(image.clone());
                }
                self.animations.push(anim);
            } else if !self.parse_field(field, ini)? {
                return Err(IniError::UnknownToken);
            }
            Ok(())
        })
    }
}

ini_block! {
    /// `ResizerWindow`.
    pub struct ResizerWindow {
        "AltPosition" => alt_pos: ICoord2D = icoord2d,
        "AltSize" => alt_size: ICoord2D = icoord2d;
        name: String,
        default_pos: ICoord2D,
        default_size: ICoord2D
    }
}

ini_block! {
    /// `ShellMenuSchemeImage` (`ImagePart`).
    pub struct ShellMenuSchemeImage {
        "Position" => position: ICoord2D = icoord2d,
        "Size" => size: ICoord2D = icoord2d,
        "ImageName" => image: String = with(parse_mapped_image),
    }
}

ini_block! {
    /// `ShellMenuSchemeLine` (`LinePart`).
    pub struct ShellMenuSchemeLine {
        "StartPosition" => start_pos: ICoord2D = icoord2d,
        "EndPosition" => end_pos: ICoord2D = icoord2d,
        "Color" => color: Color = color,
        "Width" => width: Int = int,
    }
}

impl ShellMenuSchemeLine {
    pub fn new() -> Self {
        Self {
            color: GAME_COLOR_UNDEFINED,
            width: 1,
            ..Self::default()
        }
    }
}

/// `ShellMenuScheme`: the parts in file order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ShellMenuScheme {
    pub name: String,
    pub images: Vec<ShellMenuSchemeImage>,
    pub lines: Vec<ShellMenuSchemeLine>,
}

impl ShellMenuScheme {
    pub fn parse_block(&mut self, ini: &mut IniReader<'_>) -> Result<(), IniError> {
        ini.read_block_fields(|field, ini| {
            if field.eq_ignore_ascii_case("ImagePart") {
                let mut image = ShellMenuSchemeImage::default();
                image.init_from_ini(ini)?;
                self.images.push(image);
            } else if field.eq_ignore_ascii_case("LinePart") {
                let mut line = ShellMenuSchemeLine::new();
                line.init_from_ini(ini)?;
                self.lines.push(line);
            } else {
                return Err(IniError::UnknownToken);
            }
            Ok(())
        })
    }
}

/// `TransitionStyleNames`; values are the `TRANSITION_*` enumerators.
pub const TRANSITION_STYLE_NAMES: [LookupListRec; 15] = [
    LookupListRec {
        name: "FLASH",
        value: 0,
    },
    LookupListRec {
        name: "BUTTONFLASH",
        value: 1,
    },
    LookupListRec {
        name: "WINFADE",
        value: 2,
    },
    LookupListRec {
        name: "WINSCALEUP",
        value: 3,
    },
    LookupListRec {
        name: "MAINMENUSCALEUP",
        value: 4,
    },
    LookupListRec {
        name: "TYPETEXT",
        value: 5,
    },
    LookupListRec {
        name: "SCREENFADE",
        value: 6,
    },
    LookupListRec {
        name: "COUNTUP",
        value: 7,
    },
    LookupListRec {
        name: "FULLFADE",
        value: 8,
    },
    LookupListRec {
        name: "TEXTONFRAME",
        value: 9,
    },
    LookupListRec {
        name: "MAINMENUMEDIUMSCALEUP",
        value: 10,
    },
    LookupListRec {
        name: "MAINMENUSMALLSCALEDOWN",
        value: 11,
    },
    LookupListRec {
        name: "CONTROLBARARROW",
        value: 12,
    },
    LookupListRec {
        name: "SCORESCALEUP",
        value: 13,
    },
    LookupListRec {
        name: "REVERSESOUND",
        value: 14,
    },
];

ini_block! {
    /// `TransitionWindow` (`Window`).
    pub struct TransitionWindow {
        "WinName" => win_name: String = string,
        "Style" => style: Int = lookup(TRANSITION_STYLE_NAMES),
        "FrameDelay" => frame_delay: Int = int,
    }
}

/// `TransitionGroup` (`WindowTransition`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TransitionGroup {
    pub name: String,
    pub fire_once: Bool,
    pub windows: Vec<TransitionWindow>,
}

impl TransitionGroup {
    pub fn parse_block(&mut self, ini: &mut IniReader<'_>) -> Result<(), IniError> {
        ini.read_block_fields(|field, ini| {
            if field.eq_ignore_ascii_case("Window") {
                let mut window = TransitionWindow::default();
                window.init_from_ini(ini)?;
                self.windows.push(window);
            } else if field.eq_ignore_ascii_case("FireOnce") {
                ini.parse_bool(&mut self.fire_once)?;
            } else {
                return Err(IniError::UnknownToken);
            }
            Ok(())
        })
    }
}

/// `DrawGroupInfo`'s position union: a pixel offset or a fraction of the screen.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DrawGroupOffset {
    pub pixel: Int,
    pub percent: Real,
    pub using_pixel: Bool,
}

ini_block! {
    /// `DrawGroupInfo`, a block with no name.
    pub struct DrawGroupInfo {
        "UsePlayerColor" => use_player_color: Bool = bool,
        "ColorForText" => color_for_text: Color = color,
        "ColorForTextDropShadow" => color_for_text_drop_shadow: Color = color,
        "FontName" => font_name: String = qstring,
        "FontSize" => font_size: Int = int,
        "FontIsBold" => font_is_bold: Bool = bool,
        "DropShadowOffsetX" => drop_shadow_offset_x: Int = int,
        "DropShadowOffsetY" => drop_shadow_offset_y: Int = int;
        offset_x: DrawGroupOffset,
        offset_y: DrawGroupOffset
    }
}

impl DrawGroupInfo {
    pub fn parse_block(&mut self, ini: &mut IniReader<'_>) -> Result<(), IniError> {
        ini.read_block_fields(|field, ini| {
            let is = |k: &str| field.eq_ignore_ascii_case(k);
            if is("DrawPositionXPixel") || is("DrawPositionYPixel") {
                let slot = if is("DrawPositionYPixel") {
                    &mut self.offset_y
                } else {
                    &mut self.offset_x
                };
                slot.using_pixel = 1;
                ini.parse_int(&mut slot.pixel)?;
            } else if is("DrawPositionXPercent") || is("DrawPositionYPercent") {
                let slot = if is("DrawPositionYPercent") {
                    &mut self.offset_y
                } else {
                    &mut self.offset_x
                };
                slot.using_pixel = 0;
                ini.parse_percent_to_real(&mut slot.percent)?;
            } else if !self.parse_field(field, ini)? {
                return Err(IniError::UnknownToken);
            }
            Ok(())
        })
    }
}

ini_block! {
    /// `HeaderTemplate`.
    pub struct HeaderTemplate {
        "Font" => font_name: String = qstring,
        "Point" => point: Int = int,
        "Bold" => bold: Bool = bool;
        name: String
    }
}

/// The scheme and window blocks by name (lower-cased where the reference lower-cases).
#[derive(Debug, Clone, Default)]
pub struct UiBlocks {
    pub control_bar_schemes: BTreeMap<String, ControlBarScheme>,
    pub resizer_windows: BTreeMap<String, ResizerWindow>,
    pub shell_menu_schemes: BTreeMap<String, ShellMenuScheme>,
    pub window_transitions: BTreeMap<String, TransitionGroup>,
    pub draw_group_info: DrawGroupInfo,
    pub header_templates: BTreeMap<String, HeaderTemplate>,
}
