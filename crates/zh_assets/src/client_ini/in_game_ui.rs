//! `InGameUI` (`InGameUI::s_fieldParseTable`, `vendor/GeneralsX/GeneralsMD/Code/GameEngine/
//! Source/GameClient/InGameUI.cpp` line 774, `INI::parseInGameUIDefinition`), a block with no
//! name that writes the one `TheInGameUI`. `MilitaryCaptionPosition` is listed twice in the
//! reference table; the first entry reads it, as `initFromINI` stops at the first match.

use zh_common::ini::{Color, IniError, IniReader};
use zh_common::math::{Coord2D, ICoord2D, RGBAColorInt};
use zh_common::types::{Bool, Int, Real, UnsignedInt};

/// `SHADOW_ALPHA_DECAL`.
const SHADOW_ALPHA_DECAL: UnsignedInt = 1 << 5;
pub const SHADOW_NAMES: [&str; 7] = [
    "SHADOW_DECAL",
    "SHADOW_VOLUME",
    "SHADOW_PROJECTION",
    "SHADOW_DYNAMIC_PROJECTION",
    "SHADOW_DIRECTIONAL_PROJECTION",
    "SHADOW_ALPHA_DECAL",
    "SHADOW_ADDITIVE_DECAL",
];

ini_block! {
    /// `RadiusDecalTemplate`, read by `RadiusDecalTemplate::parseRadiusDecalTemplate`.
    pub struct RadiusDecalTemplate {
        "Texture" => name: String = string,
        "Style" => shadow_type: UnsignedInt = bits(SHADOW_NAMES),
        "OpacityMin" => min_opacity: Real = percent,
        "OpacityMax" => max_opacity: Real = percent,
        "OpacityThrobTime" => opacity_throb_time: UnsignedInt = duration_uint,
        "Color" => color: Color = color,
        "OnlyVisibleToOwningPlayer" => only_visible_to_owning_player: Bool = bool,
    }
}

impl RadiusDecalTemplate {
    pub fn new() -> Self {
        Self {
            shadow_type: SHADOW_ALPHA_DECAL,
            min_opacity: 1.0,
            max_opacity: 1.0,
            opacity_throb_time: zh_common::ini::LOGICFRAMES_PER_SECOND as UnsignedInt,
            only_visible_to_owning_player: 1,
            ..Self::default()
        }
    }
}

/// `parseRadiusDecalTemplate`: a nested block over the member's current value.
fn parse_radius_decal(
    ini: &mut IniReader<'_>,
    store: &mut RadiusDecalTemplate,
) -> Result<(), IniError> {
    store.init_from_ini(ini)
}

ini_block! {
    /// `InGameUI`; the 33 radius cursors are `RadiusCursorType` slots.
    pub struct InGameUi {
        "MaxSelectionSize" => max_select_count: Int = int,
        "MessageColor1" => message_color1: Color = color,
        "MessageColor2" => message_color2: Color = color,
        "MessagePosition" => message_position: ICoord2D = icoord2d,
        "MessageFont" => message_font: String = string,
        "MessagePointSize" => message_point_size: Int = int,
        "MessageBold" => message_bold: Bool = bool,
        "MessageDelayMS" => message_delay_ms: Int = int,
        "MilitaryCaptionColor" => military_caption_color: RGBAColorInt = rgba_int,
        "MilitaryCaptionPosition" => military_caption_position: ICoord2D = icoord2d,
        "MilitaryCaptionTitleFont" => military_caption_title_font: String = string,
        "MilitaryCaptionTitlePointSize" => military_caption_title_point_size: Int = int,
        "MilitaryCaptionTitleBold" => military_caption_title_bold: Bool = bool,
        "MilitaryCaptionFont" => military_caption_font: String = string,
        "MilitaryCaptionPointSize" => military_caption_point_size: Int = int,
        "MilitaryCaptionBold" => military_caption_bold: Bool = bool,
        "MilitaryCaptionRandomizeTyping" => military_caption_randomize_typing: Bool = bool,
        "MilitaryCaptionSpeed" => military_caption_speed: Int = int,
        "SuperweaponCountdownPosition" => superweapon_position: Coord2D = coord2d,
        "SuperweaponCountdownFlashDuration" => superweapon_flash_duration: Real = duration_real,
        "SuperweaponCountdownFlashColor" => superweapon_flash_color: Color = color,
        "SuperweaponCountdownNormalFont" => superweapon_normal_font: String = string,
        "SuperweaponCountdownNormalPointSize" => superweapon_normal_point_size: Int = int,
        "SuperweaponCountdownNormalBold" => superweapon_normal_bold: Bool = bool,
        "SuperweaponCountdownReadyFont" => superweapon_ready_font: String = string,
        "SuperweaponCountdownReadyPointSize" => superweapon_ready_point_size: Int = int,
        "SuperweaponCountdownReadyBold" => superweapon_ready_bold: Bool = bool,
        "NamedTimerCountdownPosition" => named_timer_position: Coord2D = coord2d,
        "NamedTimerCountdownFlashDuration" => named_timer_flash_duration: Real = duration_real,
        "NamedTimerCountdownFlashColor" => named_timer_flash_color: Color = color,
        "NamedTimerCountdownNormalFont" => named_timer_normal_font: String = string,
        "NamedTimerCountdownNormalPointSize" => named_timer_normal_point_size: Int = int,
        "NamedTimerCountdownNormalBold" => named_timer_normal_bold: Bool = bool,
        "NamedTimerCountdownNormalColor" => named_timer_normal_color: Color = color,
        "NamedTimerCountdownReadyFont" => named_timer_ready_font: String = string,
        "NamedTimerCountdownReadyPointSize" => named_timer_ready_point_size: Int = int,
        "NamedTimerCountdownReadyBold" => named_timer_ready_bold: Bool = bool,
        "NamedTimerCountdownReadyColor" => named_timer_ready_color: Color = color,
        "FloatingTextTimeOut" => floating_text_time_out: UnsignedInt = duration_uint,
        "FloatingTextMoveUpSpeed" => floating_text_move_up_speed: Real = velocity,
        "FloatingTextVanishRate" => floating_text_move_vanish_rate: Real = velocity,
        "PopupMessageColor" => popup_message_color: Color = color,
        "DrawableCaptionFont" => drawable_caption_font: String = string,
        "DrawableCaptionPointSize" => drawable_caption_point_size: Int = int,
        "DrawableCaptionBold" => drawable_caption_bold: Bool = bool,
        "DrawableCaptionColor" => drawable_caption_color: Color = color,
        "DrawRMBScrollAnchor" => draw_rmb_scroll_anchor: Bool = bool,
        "MoveRMBScrollAnchor" => move_rmb_scroll_anchor: Bool = bool,
        "AttackDamageAreaRadiusCursor" => attack_damage_area_radius_cursor: RadiusDecalTemplate = with(parse_radius_decal),
        "AttackScatterAreaRadiusCursor" => attack_scatter_area_radius_cursor: RadiusDecalTemplate = with(parse_radius_decal),
        "AttackContinueAreaRadiusCursor" => attack_continue_area_radius_cursor: RadiusDecalTemplate = with(parse_radius_decal),
        "FriendlySpecialPowerRadiusCursor" => friendly_special_power_radius_cursor: RadiusDecalTemplate = with(parse_radius_decal),
        "OffensiveSpecialPowerRadiusCursor" => offensive_special_power_radius_cursor: RadiusDecalTemplate = with(parse_radius_decal),
        "SuperweaponScatterAreaRadiusCursor" => superweapon_scatter_area_radius_cursor: RadiusDecalTemplate = with(parse_radius_decal),
        "GuardAreaRadiusCursor" => guard_area_radius_cursor: RadiusDecalTemplate = with(parse_radius_decal),
        "EmergencyRepairRadiusCursor" => emergency_repair_radius_cursor: RadiusDecalTemplate = with(parse_radius_decal),
        "ParticleCannonRadiusCursor" => particle_cannon_radius_cursor: RadiusDecalTemplate = with(parse_radius_decal),
        "A10StrikeRadiusCursor" => a10_strike_radius_cursor: RadiusDecalTemplate = with(parse_radius_decal),
        "CarpetBombRadiusCursor" => carpet_bomb_radius_cursor: RadiusDecalTemplate = with(parse_radius_decal),
        "DaisyCutterRadiusCursor" => daisy_cutter_radius_cursor: RadiusDecalTemplate = with(parse_radius_decal),
        "ParadropRadiusCursor" => paradrop_radius_cursor: RadiusDecalTemplate = with(parse_radius_decal),
        "SpySatelliteRadiusCursor" => spy_satellite_radius_cursor: RadiusDecalTemplate = with(parse_radius_decal),
        "SpectreGunshipRadiusCursor" => spectre_gunship_radius_cursor: RadiusDecalTemplate = with(parse_radius_decal),
        "HelixNapalmBombRadiusCursor" => helix_napalm_bomb_radius_cursor: RadiusDecalTemplate = with(parse_radius_decal),
        "NuclearMissileRadiusCursor" => nuclear_missile_radius_cursor: RadiusDecalTemplate = with(parse_radius_decal),
        "EMPPulseRadiusCursor" => emp_pulse_radius_cursor: RadiusDecalTemplate = with(parse_radius_decal),
        "ArtilleryRadiusCursor" => artillery_radius_cursor: RadiusDecalTemplate = with(parse_radius_decal),
        "FrenzyRadiusCursor" => frenzy_radius_cursor: RadiusDecalTemplate = with(parse_radius_decal),
        "NapalmStrikeRadiusCursor" => napalm_strike_radius_cursor: RadiusDecalTemplate = with(parse_radius_decal),
        "ClusterMinesRadiusCursor" => cluster_mines_radius_cursor: RadiusDecalTemplate = with(parse_radius_decal),
        "ScudStormRadiusCursor" => scud_storm_radius_cursor: RadiusDecalTemplate = with(parse_radius_decal),
        "AnthraxBombRadiusCursor" => anthrax_bomb_radius_cursor: RadiusDecalTemplate = with(parse_radius_decal),
        "AmbushRadiusCursor" => ambush_radius_cursor: RadiusDecalTemplate = with(parse_radius_decal),
        "RadarRadiusCursor" => radar_radius_cursor: RadiusDecalTemplate = with(parse_radius_decal),
        "SpyDroneRadiusCursor" => spy_drone_radius_cursor: RadiusDecalTemplate = with(parse_radius_decal),
        "ClearMinesRadiusCursor" => clear_mines_radius_cursor: RadiusDecalTemplate = with(parse_radius_decal),
        "AmbulanceRadiusCursor" => ambulance_radius_cursor: RadiusDecalTemplate = with(parse_radius_decal),
        "NetworkLatencyFont" => network_latency_font: String = string,
        "NetworkLatencyBold" => network_latency_bold: Bool = bool,
        "NetworkLatencyPosition" => network_latency_position: Coord2D = coord2d,
        "NetworkLatencyColor" => network_latency_color: Color = color,
        "NetworkLatencyDropColor" => network_latency_drop_color: Color = color,
        "RenderFpsFont" => render_fps_font: String = string,
        "RenderFpsBold" => render_fps_bold: Bool = bool,
        "RenderFpsPosition" => render_fps_position: Coord2D = coord2d,
        "RenderFpsColor" => render_fps_color: Color = color,
        "RenderFpsLowColor" => render_fps_low_color: Color = color,
        "RenderFpsLimitColor" => render_fps_limit_color: Color = color,
        "RenderFpsDropColor" => render_fps_drop_color: Color = color,
        "RenderFpsRefreshMs" => render_fps_refresh_ms: UnsignedInt = uint,
        "SystemTimeFont" => system_time_font: String = string,
        "SystemTimeBold" => system_time_bold: Bool = bool,
        "SystemTimePosition" => system_time_position: Coord2D = coord2d,
        "SystemTimeColor" => system_time_color: Color = color,
        "SystemTimeDropColor" => system_time_drop_color: Color = color,
        "GameTimeFont" => game_time_font: String = string,
        "GameTimeBold" => game_time_bold: Bool = bool,
        "GameTimePosition" => game_time_position: Coord2D = coord2d,
        "GameTimeColor" => game_time_color: Color = color,
        "GameTimeDropColor" => game_time_drop_color: Color = color,
        "PlayerInfoListFont" => player_info_list_font: String = string,
        "PlayerInfoListBold" => player_info_list_bold: Bool = bool,
        "PlayerInfoListPosition" => player_info_list_position: Coord2D = coord2d,
        "PlayerInfoListLabelColor" => player_info_list_label_color: Color = color,
        "PlayerInfoListValueColor" => player_info_list_value_color: Color = color,
        "PlayerInfoListDropColor" => player_info_list_drop_color: Color = color,
        "PlayerInfoListBackgroundAlpha" => player_info_list_background_alpha: UnsignedInt = uint,

    }
}

impl InGameUi {
    /// `INI::parseInGameUIDefinition`.
    pub fn parse_block(&mut self, ini: &mut IniReader<'_>) -> Result<(), IniError> {
        self.init_from_ini(ini)
    }
}
