//! Mouse, Eva, campaign and menu data blocks: `Mouse` / `MouseCursor`
//! (`TheMouseFieldParseTable`, `TheMouseCursorFieldParseTable`, `vendor/GeneralsX/Core/
//! GameEngine/Source/GameClient/Input/Mouse.cpp` lines 73 and 91), `EvaEvent`
//! (`EvaCheckInfo::s_evaEventInfo`, `GeneralsMD/.../GameClient/Eva.cpp` line 210),
//! `Campaign` (`CampaignManager::m_campaignFieldParseTable`,
//! `.../GameClient/System/CampaignManager.cpp` line 71), `ChallengeGenerals`
//! (`GUI/ChallengeGenerals.cpp` line 102), `Credits` (`GameClient/Credits.cpp` line 66),
//! `Language` (`GameClient/GlobalLanguage.cpp` line 81), `OnlineChatColors`
//! (`GameNetwork/GameSpy/Chat.cpp` line 43) and `MapCache` (`Common/INI/INIMapCache.cpp`
//! line 102).

use zh_common::ini::{Color, IniError, IniReader, LookupListRec, SEPS_DEFAULT};
use zh_common::math::{Coord3D, ICoord2D, RGBAColorInt};
use zh_common::types::{Bool, Int, Real, UnsignedInt};

use super::audio::parse_audio_event_rts;
use super::ui::parse_mapped_image;

ini_block! {
    /// `CursorInfo`, one `MouseCursor` block.
    pub struct MouseCursor {
        "CursorText" => cursor_text: String = string,
        "CursorTextColor" => cursor_text_color: RGBAColorInt = rgba_int,
        "CursorTextDropColor" => cursor_text_drop_color: RGBAColorInt = rgba_int,
        "W3DModel" => w3d_model_name: String = string,
        "W3DAnim" => w3d_anim_name: String = string,
        "W3DScale" => w3d_scale: Real = real,
        "Loop" => loop_: Bool = bool,
        "Image" => image_name: String = string,
        "Texture" => texture_name: String = string,
        "HotSpot" => hot_spot_position: ICoord2D = icoord2d,
        "Frames" => num_frames: Int = int,
        "FPS" => fps: Real = real,
        "Directions" => num_directions: Int = int;
        cursor_name: String
    }
}

ini_block! {
    /// `Mouse`: the settings the `Mouse` block writes, a block with no name.
    pub struct MouseSettings {
        "TooltipFontName" => tooltip_font_name: String = string,
        "TooltipFontSize" => tooltip_font_size: Int = int,
        "TooltipFontIsBold" => tooltip_font_is_bold: Bool = bool,
        "TooltipAnimateBackground" => tooltip_animate_background: Bool = bool,
        "TooltipFillTime" => tooltip_fill_time: Int = int,
        "TooltipDelayTime" => tooltip_delay_time: Int = int,
        "TooltipTextColor" => tooltip_color_text: RGBAColorInt = rgba_int,
        "TooltipHighlightColor" => tooltip_color_highlight: RGBAColorInt = rgba_int,
        "TooltipShadowColor" => tooltip_color_shadow: RGBAColorInt = rgba_int,
        "TooltipBackgroundColor" => tooltip_color_background: RGBAColorInt = rgba_int,
        "TooltipBorderColor" => tooltip_color_border: RGBAColorInt = rgba_int,
        "TooltipWidth" => tooltip_width: Real = percent,
        "CursorMode" => current_redraw_mode: Int = int,
        "UseTooltipAltTextColor" => use_tooltip_alt_text_color: Bool = bool,
        "UseTooltipAltBackColor" => use_tooltip_alt_back_color: Bool = bool,
        "AdjustTooltipAltColor" => adjust_tooltip_alt_color: Bool = bool,
        "OrthoCamera" => ortho_camera: Bool = bool,
        "OrthoZoom" => ortho_zoom: Real = real,
        "DragTolerance" => drag_tolerance: UnsignedInt = uint,
        "DragTolerance3D" => drag_tolerance_3d: UnsignedInt = uint,
        "DragToleranceMS" => drag_tolerance_ms: UnsignedInt = uint,
    }
}

ini_block! {
    /// `EvaSideSounds`, one `SideSounds` entry.
    pub struct EvaSideSounds {
        "Side" => side: String = string,
        "Sounds" => sound_names: Vec<String> = sounds,
    }
}

/// `EvaCheckInfo`: `m_message` is the block name (an `EvaMessage` name).
#[derive(Debug, Clone, PartialEq)]
pub struct EvaCheckInfo {
    pub message: String,
    pub priority: UnsignedInt,
    pub frames_between_checks: UnsignedInt,
    pub frames_to_expire: UnsignedInt,
    pub eva_side_sounds: Vec<EvaSideSounds>,
}

impl EvaCheckInfo {
    pub fn new(message: &str) -> Self {
        Self {
            message: message.to_owned(),
            priority: 1,
            frames_between_checks: 900,
            frames_to_expire: 150,
            eva_side_sounds: Vec::new(),
        }
    }

    pub fn parse_block(&mut self, ini: &mut IniReader<'_>) -> Result<(), IniError> {
        ini.read_block_fields(|field, ini| {
            let is = |k: &str| field.eq_ignore_ascii_case(k);
            if is("Priority") {
                ini.parse_unsigned_int(&mut self.priority)?;
            } else if is("TimeBetweenChecksMS") {
                ini.parse_duration_unsigned_int(&mut self.frames_between_checks)?;
            } else if is("ExpirationTimeMS") {
                ini.parse_duration_unsigned_int(&mut self.frames_to_expire)?;
            } else if is("SideSounds") {
                let mut sounds = EvaSideSounds::default();
                sounds.init_from_ini(ini)?;
                self.eva_side_sounds.push(sounds);
            } else {
                return Err(IniError::UnknownToken);
            }
            Ok(())
        })
    }
}

ini_block! {
    /// `Mission`, a `Mission` part of a campaign.
    pub struct Mission {
        "Map" => map_name: String = string,
        "NextMission" => next_mission: String = string,
        "IntroMovie" => movie_label: String = string,
        "ObjectiveLine0" => objective_line_0: String = string,
        "ObjectiveLine1" => objective_line_1: String = string,
        "ObjectiveLine2" => objective_line_2: String = string,
        "ObjectiveLine3" => objective_line_3: String = string,
        "ObjectiveLine4" => objective_line_4: String = string,
        "BriefingVoice" => briefing_voice: String = with(parse_audio_event_rts),
        "UnitNames0" => unit_names_0: String = string,
        "UnitNames1" => unit_names_1: String = string,
        "UnitNames2" => unit_names_2: String = string,
        "GeneralName" => general_name: String = string,
        "LocationNameLabel" => location_name_label: String = string,
        "VoiceLength" => voice_length: Int = int;
        name: String
    }
}

ini_block! {
    /// `Campaign`; `Mission` parts are collected in order.
    pub struct Campaign {
        "FirstMission" => first_mission: String = string,
        "CampaignNameLabel" => campaign_name_label: String = string,
        "FinalVictoryMovie" => final_movie_name: String = string,
        "IsChallengeCampaign" => is_challenge_campaign: Bool = bool,
        "PlayerFaction" => player_faction_name: String = string;
        name: String,
        missions: Vec<Mission>
    }
}

impl Campaign {
    pub fn parse_block(&mut self, ini: &mut IniReader<'_>) -> Result<(), IniError> {
        ini.read_block_fields(|field, ini| {
            if field.eq_ignore_ascii_case("Mission") {
                let name = ini.next_token(SEPS_DEFAULT)?.to_owned();
                let mut mission = Mission {
                    name,
                    ..Mission::default()
                };
                mission.init_from_ini(ini)?;
                self.missions.push(mission);
            } else if !self.parse_field(field, ini)? {
                return Err(IniError::UnknownToken);
            }
            Ok(())
        })
    }
}

ini_block! {
    /// `GeneralPersona`.
    pub struct GeneralPersona {
        "StartsEnabled" => starts_enabled: Bool = bool,
        "BioNameString" => str_bio_name: String = string,
        "BioDOBString" => str_bio_dob: String = string,
        "BioBirthplaceString" => str_bio_birthplace: String = string,
        "BioStrategyString" => str_bio_strategy: String = string,
        "BioRankString" => str_bio_rank: String = string,
        "BioBranchString" => str_bio_branch: String = string,
        "BioClassNumberString" => str_bio_class_number: String = string,
        "BioPortraitSmall" => image_bio_portrait_small: String = with(parse_mapped_image),
        "BioPortraitLarge" => image_bio_portrait_large: String = with(parse_mapped_image),
        "Campaign" => str_campaign: String = string,
        "PlayerTemplate" => str_player_template_name: String = string,
        "PortraitMovieLeftName" => str_portrait_movie_left_name: String = string,
        "PortraitMovieRightName" => str_portrait_movie_right_name: String = string,
        "DefeatedImage" => image_defeated: String = with(parse_mapped_image),
        "VictoriousImage" => image_victorious: String = with(parse_mapped_image),
        "DefeatedString" => str_defeated: String = string,
        "VictoriousString" => str_victorious: String = string,
        "SelectionSound" => str_selection_sound: String = string,
        "TauntSound1" => str_taunt_sound1: String = string,
        "TauntSound2" => str_taunt_sound2: String = string,
        "TauntSound3" => str_taunt_sound3: String = string,
        "WinSound" => str_win_sound: String = string,
        "LossSound" => str_loss_sound: String = string,
        "PreviewSound" => str_preview_sound: String = string,
        "NameSound" => str_name_sound: String = string,
    }
}

/// `ChallengeGenerals::NUM_GENERALS`.
pub const NUM_GENERALS: usize = 12;

/// `ChallengeGenerals`: twelve `GeneralPersona<N>` slots, a block with no name.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChallengeGenerals {
    pub position: [GeneralPersona; NUM_GENERALS],
}

impl ChallengeGenerals {
    pub fn parse_block(&mut self, ini: &mut IniReader<'_>) -> Result<(), IniError> {
        ini.read_block_fields(|field, ini| {
            let index = field
                .to_ascii_lowercase()
                .strip_prefix("generalpersona")
                .and_then(|n| n.parse::<usize>().ok())
                .filter(|&n| n < NUM_GENERALS)
                .ok_or(IniError::UnknownToken)?;
            self.position[index].init_from_ini(ini)
        })
    }
}

/// `CreditStyleNames`.
pub const CREDIT_STYLE_NAMES: [LookupListRec; 4] = [
    LookupListRec {
        name: "TITLE",
        value: 0,
    },
    LookupListRec {
        name: "MINORTITLE",
        value: 1,
    },
    LookupListRec {
        name: "NORMAL",
        value: 2,
    },
    LookupListRec {
        name: "COLUMN",
        value: 3,
    },
];

/// One entry of the credits: a style and its text, `None` for a blank line.
#[derive(Debug, Clone, PartialEq)]
pub struct CreditsLine {
    pub style: Int,
    pub text: Option<String>,
}

ini_block! {
    /// `CreditsManager`; `Text` and `Blank` lines are collected in order under the
    /// style in force when they are read (`CREDIT_STYLE_BLANK` is 4).
    pub struct Credits {
        "ScrollRate" => scroll_rate: Int = int,
        "ScrollRateEveryFrames" => scroll_rate_per_frames: Int = int,
        "ScrollDown" => scroll_down: Bool = bool,
        "TitleColor" => title_color: Color = color,
        "MinorTitleColor" => position_color: Color = color,
        "NormalColor" => normal_color: Color = color,
        "Style" => current_style: Int = lookup(CREDIT_STYLE_NAMES);
        lines: Vec<CreditsLine>
    }
}

impl Credits {
    pub fn parse_block(&mut self, ini: &mut IniReader<'_>) -> Result<(), IniError> {
        ini.read_block_fields(|field, ini| {
            if field.eq_ignore_ascii_case("Blank") {
                self.lines.push(CreditsLine {
                    style: 4,
                    text: None,
                });
            } else if field.eq_ignore_ascii_case("Text") {
                let text = ini.next_quoted_ascii_string()?;
                self.lines.push(CreditsLine {
                    style: self.current_style,
                    text: Some(text),
                });
            } else if !self.parse_field(field, ini)? {
                return Err(IniError::UnknownToken);
            }
            Ok(())
        })
    }
}

/// `FontDesc`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FontDesc {
    pub name: String,
    pub size: Int,
    pub bold: Bool,
}

/// `GlobalLanguage::parseFontDesc`: quoted name, size, bold.
fn parse_font_desc(ini: &mut IniReader<'_>, store: &mut FontDesc) -> Result<(), IniError> {
    store.name = ini.next_quoted_ascii_string()?;
    store.size = IniReader::scan_int(ini.next_token(SEPS_DEFAULT)?)?;
    store.bold = IniReader::scan_bool(ini.next_token(SEPS_DEFAULT)?)?;
    Ok(())
}

/// `ResolutionFontSizeMethodNames`.
pub const RESOLUTION_FONT_SIZE_METHOD_NAMES: [LookupListRec; 4] = [
    LookupListRec {
        name: "CLASSIC",
        value: 0,
    },
    LookupListRec {
        name: "CLASSIC_NO_CEILING",
        value: 1,
    },
    LookupListRec {
        name: "STRICT",
        value: 2,
    },
    LookupListRec {
        name: "BALANCED",
        value: 3,
    },
];

ini_block! {
    /// `GlobalLanguage`; `LocalFontFile` entries are pushed to the front, as the reference does.
    pub struct GlobalLanguage {
        "UnicodeFontName" => unicode_font_name: String = string,
        "MilitaryCaptionSpeed" => military_caption_speed: Int = int,
        "UseHardWordWrap" => use_hard_wrap: Bool = bool,
        "ResolutionFontAdjustment" => resolution_font_size_adjustment: Real = real,
        "ResolutionFontSizeMethod" => resolution_font_size_method: Int = lookup(RESOLUTION_FONT_SIZE_METHOD_NAMES),
        "CopyrightFont" => copyright_font: FontDesc = with(parse_font_desc),
        "MessageFont" => message_font: FontDesc = with(parse_font_desc),
        "MilitaryCaptionTitleFont" => military_caption_title_font: FontDesc = with(parse_font_desc),
        "MilitaryCaptionDelayMS" => military_caption_delay_ms: Int = int,
        "MilitaryCaptionFont" => military_caption_font: FontDesc = with(parse_font_desc),
        "SuperweaponCountdownNormalFont" => superweapon_countdown_normal_font: FontDesc = with(parse_font_desc),
        "SuperweaponCountdownReadyFont" => superweapon_countdown_ready_font: FontDesc = with(parse_font_desc),
        "NamedTimerCountdownNormalFont" => named_timer_countdown_normal_font: FontDesc = with(parse_font_desc),
        "NamedTimerCountdownReadyFont" => named_timer_countdown_ready_font: FontDesc = with(parse_font_desc),
        "DrawableCaptionFont" => drawable_caption_font: FontDesc = with(parse_font_desc),
        "DefaultWindowFont" => default_window_font: FontDesc = with(parse_font_desc),
        "DefaultDisplayStringFont" => default_display_string_font: FontDesc = with(parse_font_desc),
        "TooltipFontName" => tooltip_font: FontDesc = with(parse_font_desc),
        "NativeDebugDisplay" => native_debug_display: FontDesc = with(parse_font_desc),
        "DrawGroupInfoFont" => draw_group_info_font: FontDesc = with(parse_font_desc),
        "CreditsTitleFont" => credits_title_font: FontDesc = with(parse_font_desc),
        "CreditsMinorTitleFont" => credits_position_font: FontDesc = with(parse_font_desc),
        "CreditsNormalFont" => credits_normal_font: FontDesc = with(parse_font_desc);
        local_fonts: Vec<String>
    }
}

impl GlobalLanguage {
    pub fn parse_block(&mut self, ini: &mut IniReader<'_>) -> Result<(), IniError> {
        ini.read_block_fields(|field, ini| {
            if field.eq_ignore_ascii_case("LocalFontFile") {
                let name = ini.next_ascii_string()?;
                self.local_fonts.insert(0, name);
            } else if !self.parse_field(field, ini)? {
                return Err(IniError::UnknownToken);
            }
            Ok(())
        })
    }
}

ini_block! {
    /// `GameSpyColor[]`: the `OnlineChatColors` block, no name.
    pub struct OnlineChatColors {
        "Default" => default: Color = color,
        "CurrentRoom" => current_room: Color = color,
        "ChatRoom" => room: Color = color,
        "Game" => game: Color = color,
        "GameFull" => game_full: Color = color,
        "GameCRCMismatch" => game_crc_mismatch: Color = color,
        "PlayerNormal" => player_normal: Color = color,
        "PlayerOwner" => player_owner: Color = color,
        "PlayerBuddy" => player_buddy: Color = color,
        "PlayerSelf" => player_self: Color = color,
        "PlayerIgnored" => player_ignored: Color = color,
        "ChatNormal" => chat_normal: Color = color,
        "ChatEmote" => chat_emote: Color = color,
        "ChatOwner" => chat_owner: Color = color,
        "ChatOwnerEmote" => chat_owner_emote: Color = color,
        "ChatPriv" => chat_private: Color = color,
        "ChatPrivEmote" => chat_private_emote: Color = color,
        "ChatPrivOwner" => chat_private_owner: Color = color,
        "ChatPrivOwnerEmote" => chat_private_owner_emote: Color = color,
        "ChatBuddy" => chat_buddy: Color = color,
        "ChatSelf" => chat_self: Color = color,
        "AcceptTrue" => accept_true: Color = color,
        "AcceptFalse" => accept_false: Color = color,
        "MapSelected" => map_selected: Color = color,
        "MapUnselected" => map_unselected: Color = color,
        "MOTD" => motd: Color = color,
        "MOTDHeading" => motd_heading: Color = color,
    }
}

/// `parseSupplyPositionCoord3D` and `parseTechPositionsCoord3D` push to the front.
fn parse_position_front(ini: &mut IniReader<'_>, store: &mut Vec<Coord3D>) -> Result<(), IniError> {
    let mut c = Coord3D::default();
    ini.parse_coord3d(&mut c)?;
    store.insert(0, c);
    Ok(())
}

ini_block! {
    /// `MapMetaDataReader`: one `MapCache` entry.
    pub struct MapMetaData {
        "isOfficial" => is_official: Bool = bool,
        "isMultiplayer" => is_multiplayer: Bool = bool,
        "extentMin" => extent_lo: Coord3D = coord3d,
        "extentMax" => extent_hi: Coord3D = coord3d,
        "numPlayers" => num_players: Int = int,
        "fileSize" => file_size: UnsignedInt = uint,
        "fileCRC" => crc: UnsignedInt = uint,
        "timestampLo" => timestamp_lo: Int = int,
        "timestampHi" => timestamp_hi: Int = int,
        "displayName" => display_name: String = string,
        "nameLookupTag" => name_lookup_tag: String = string,
        "supplyPosition" => supply_positions: Vec<Coord3D> = with(parse_position_front),
        "techPosition" => tech_positions: Vec<Coord3D> = with(parse_position_front),
        "Player_1_Start" => waypoint_1: Coord3D = coord3d,
        "Player_2_Start" => waypoint_2: Coord3D = coord3d,
        "Player_3_Start" => waypoint_3: Coord3D = coord3d,
        "Player_4_Start" => waypoint_4: Coord3D = coord3d,
        "Player_5_Start" => waypoint_5: Coord3D = coord3d,
        "Player_6_Start" => waypoint_6: Coord3D = coord3d,
        "Player_7_Start" => waypoint_7: Coord3D = coord3d,
        "Player_8_Start" => waypoint_8: Coord3D = coord3d,
        "InitialCameraPosition" => initial_camera_position: Coord3D = coord3d;
        name: String
    }
}
