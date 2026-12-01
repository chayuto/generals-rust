//! `AudioEvent`, `DialogEvent` and `MusicTrack` (`AudioEventInfo::m_audioEventInfo`,
//! `vendor/GeneralsX/Core/GameEngine/Source/Common/INI/INIAudioEventInfo.cpp`),
//! `AudioSettings` (`audioSettingsFieldParseTable`, `.../Common/Audio/GameAudio.cpp` line
//! 91) and `MiscAudio` (`MiscAudio::m_fieldParseTable`, `.../Common/INI/INIMiscAudio.cpp`).

use std::collections::BTreeMap;

use zh_common::ini::{IniError, IniReader, SEPS_DEFAULT};
use zh_common::types::{Bool, Int, Real, UnsignedInt};

pub const AUDIO_PRIORITY_NAMES: [&str; 5] = ["LOWEST", "LOW", "NORMAL", "HIGH", "CRITICAL"];
pub const SOUND_TYPE_NAMES: [&str; 9] = [
    "UI", "WORLD", "SHROUDED", "GLOBAL", "VOICE", "PLAYER", "ALLIES", "ENEMIES", "EVERYONE",
];
pub const AUDIO_CONTROL_NAMES: [&str; 5] = ["LOOP", "RANDOM", "ALL", "POSTDELAY", "INTERRUPT"];
/// `TheSpeakerTypes` of `GameAudio.cpp`.
pub const SPEAKER_TYPES: [&str; 6] = [
    "2 Speakers",
    "Headphones",
    "Surround Sound",
    "4 Speaker",
    "5.1 Surround",
    "7.1 Surround",
];

/// `AudioType`.
pub const AT_MUSIC: Int = 0;
pub const AT_STREAMING: Int = 1;
pub const AT_SOUND_EFFECT: Int = 2;

ini_block! {
    /// `AudioEventInfo`; `pitch_shift` and `delay` are `[min, max]`.
    pub struct AudioEventInfo {
        "Filename" => filename: String = string,
        "Volume" => volume: Real = percent,
        "VolumeShift" => volume_shift: Real = percent,
        "MinVolume" => min_volume: Real = percent,
        "PitchShift" => pitch_shift: [Real; 2] = with(parse_pitch_shift),
        "Delay" => delay: [Int; 2] = with(parse_delay),
        "Limit" => limit: Int = int,
        "LoopCount" => loop_count: Int = int,
        "Priority" => priority: Int = index(AUDIO_PRIORITY_NAMES),
        "Type" => type_flags: UnsignedInt = bits(SOUND_TYPE_NAMES),
        "Control" => control: UnsignedInt = bits(AUDIO_CONTROL_NAMES),
        "Sounds" => sounds: Vec<String> = sounds,
        "SoundsNight" => sounds_night: Vec<String> = sounds,
        "SoundsEvening" => sounds_evening: Vec<String> = sounds,
        "SoundsMorning" => sounds_morning: Vec<String> = sounds,
        "Attack" => attack_sounds: Vec<String> = sounds,
        "Decay" => decay_sounds: Vec<String> = sounds,
        "MinRange" => min_distance: Real = real,
        "MaxRange" => max_distance: Real = real,
        "LowPassCutoff" => low_pass_freq: Real = percent;
        audio_name: String,
        sound_type: Int
    }
}

/// `parsePitchShift`: `min max` in percent, stored as multipliers `[min, max]`.
fn parse_pitch_shift(ini: &mut IniReader<'_>, store: &mut [Real; 2]) -> Result<(), IniError> {
    let min = IniReader::scan_real(ini.next_token(SEPS_DEFAULT)?)?;
    let max = IniReader::scan_real(ini.next_token(SEPS_DEFAULT)?)?;
    *store = [1.0 + min / 100.0, 1.0 + max / 100.0];
    Ok(())
}

/// `parseDelay`: `min max` in milliseconds.
fn parse_delay(ini: &mut IniReader<'_>, store: &mut [Int; 2]) -> Result<(), IniError> {
    let min = IniReader::scan_int(ini.next_token(SEPS_DEFAULT)?)?;
    let max = IniReader::scan_int(ini.next_token(SEPS_DEFAULT)?)?;
    *store = [min, max];
    Ok(())
}

impl AudioEventInfo {
    /// One definition: `INI::parseAudioEventDefinition` (`SoundEffect`),
    /// `parseDialogDefinition` (`Streaming`) or `parseMusicTrackDefinition` (`Music`).
    /// A new entry starts as a copy of `default_name`'s entry when that exists.
    pub fn parse_definition(
        events: &mut BTreeMap<String, AudioEventInfo>,
        ini: &mut IniReader<'_>,
        default_name: &str,
        sound_type: Int,
    ) -> Result<String, IniError> {
        let name = ini.next_token(SEPS_DEFAULT)?.to_owned();
        let key = name.to_ascii_lowercase();
        // `newAudioEventInfo`: an existing entry is reused.
        let default = events.get(&default_name.to_ascii_lowercase()).cloned();
        let track = events.entry(key.clone()).or_default();
        if let Some(default) = default {
            if key != default_name.to_ascii_lowercase() {
                *track = default;
            }
        }
        track.audio_name = name.clone();
        track.sound_type = sound_type;
        track.init_from_ini(ini)?;
        Ok(name)
    }
}

/// `parseSpeakerType`: the index of the name, 0 when unknown.
fn parse_speaker_type(ini: &mut IniReader<'_>, store: &mut UnsignedInt) -> Result<(), IniError> {
    let mut name = String::new();
    ini.parse_ascii_string(&mut name)?;
    *store = SPEAKER_TYPES.iter().position(|t| *t == name).unwrap_or(0) as UnsignedInt;
    Ok(())
}

ini_block! {
    /// `AudioSettings`.
    pub struct AudioSettings {
        "AudioRoot" => audio_root: String = string,
        "SoundsFolder" => sounds_folder: String = string,
        "MusicFolder" => music_folder: String = string,
        "StreamingFolder" => streaming_folder: String = string,
        "SoundsExtension" => sounds_extension: String = string,
        "UseDigital" => use_digital: Bool = bool,
        "UseMidi" => use_midi: Bool = bool,
        "OutputRate" => output_rate: Int = int,
        "OutputBits" => output_bits: Int = int,
        "OutputChannels" => output_channels: Int = int,
        "SampleCount2D" => sample_count_2d: Int = int,
        "SampleCount3D" => sample_count_3d: Int = int,
        "StreamCount" => stream_count: Int = int,
        "Preferred3DHW1" => preferred_3d_provider_0: String = string,
        "Preferred3DHW2" => preferred_3d_provider_1: String = string,
        "Preferred3DHW3" => preferred_3d_provider_2: String = string,
        "Preferred3DHW4" => preferred_3d_provider_3: String = string,
        "Preferred3DSW" => preferred_3d_provider_4: String = string,
        "Default2DSpeakerType" => default_speaker_type_2d: UnsignedInt = with(parse_speaker_type),
        "Default3DSpeakerType" => default_speaker_type_3d: UnsignedInt = with(parse_speaker_type),
        "MinSampleVolume" => min_volume: Real = percent,
        "Use3DSoundRangeVolumeFade" => use_3d_sound_range_volume_fade: Bool = bool,
        "3DSoundRangeVolumeFadeExponent" => sound_range_volume_fade_exponent_3d: Real = real,
        "GlobalMinRange" => global_min_range: Int = int,
        "GlobalMaxRange" => global_max_range: Int = int,
        "TimeBetweenDrawableSounds" => drawable_ambient_frames: UnsignedInt = duration_uint,
        "TimeToFadeAudio" => fade_audio_frames: UnsignedInt = duration_uint,
        "AudioFootprintInBytes" => max_cache_size: UnsignedInt = uint,
        "Relative2DVolume" => relative_2d_volume: Real = percent,
        "DefaultSoundVolume" => default_sound_volume: Real = percent,
        "Default3DSoundVolume" => default_3d_sound_volume: Real = percent,
        "DefaultSpeechVolume" => default_speech_volume: Real = percent,
        "DefaultMusicVolume" => default_music_volume: Real = percent,
        "DefaultMoneyTransactionVolume" => default_money_transaction_volume: Real = percent,
        "MicrophoneDesiredHeightAboveTerrain" => microphone_desired_height_above_terrain: Real = real,
        "MicrophoneMaxPercentageBetweenGroundAndCamera" => microphone_max_percentage_between_ground_and_camera: Real = percent,
        "ZoomMinDistance" => zoom_min_distance: Real = real,
        "ZoomMaxDistance" => zoom_max_distance: Real = real,
        "ZoomSoundVolumePercentageAmount" => zoom_sound_volume_percentage_amount: Real = percent,
    }
}

/// `INI::parseAudioEventRTS`: an event name, or `NoSound` which leaves the member as is.
pub(crate) fn parse_audio_event_rts(ini: &mut IniReader<'_>, store: &mut String) -> Result<(), IniError> {
    let token = ini.next_token(SEPS_DEFAULT)?;
    if !token.eq_ignore_ascii_case("NoSound") {
        *store = token.to_owned();
    }
    Ok(())
}

ini_block! {
    /// `MiscAudio`: every member is an `AudioEventRTS` event name.
    pub struct MiscAudio {
        "RadarNotifyUnitUnderAttackSound" => radar_unit_under_attack_sound: String = with(parse_audio_event_rts),
        "RadarNotifyHarvesterUnderAttackSound" => radar_harvester_under_attack_sound: String = with(parse_audio_event_rts),
        "RadarNotifyStructureUnderAttackSound" => radar_structure_under_attack_sound: String = with(parse_audio_event_rts),
        "RadarNotifyUnderAttackSound" => radar_under_attack_sound: String = with(parse_audio_event_rts),
        "RadarNotifyInfiltrationSound" => radar_infiltration_sound: String = with(parse_audio_event_rts),
        "RadarNotifyOnlineSound" => radar_online_sound: String = with(parse_audio_event_rts),
        "RadarNotifyOfflineSound" => radar_offline_sound: String = with(parse_audio_event_rts),
        "DefectorTimerTickSound" => defector_timer_tick_sound: String = with(parse_audio_event_rts),
        "DefectorTimerDingSound" => defector_timer_ding_sound: String = with(parse_audio_event_rts),
        "LockonTickSound" => lockon_tick_sound: String = with(parse_audio_event_rts),
        "AllCheerSound" => all_cheer_sound: String = with(parse_audio_event_rts),
        "BattleCrySound" => battle_cry_sound: String = with(parse_audio_event_rts),
        "GUIClickSound" => gui_click_sound: String = with(parse_audio_event_rts),
        "NoCanDoSound" => no_can_do_sound: String = with(parse_audio_event_rts),
        "StealthDiscoveredSound" => stealth_discovered_sound: String = with(parse_audio_event_rts),
        "StealthNeutralizedSound" => stealth_neutralized_sound: String = with(parse_audio_event_rts),
        "MoneyDepositSound" => money_deposit_sound: String = with(parse_audio_event_rts),
        "MoneyWithdrawSound" => money_withdraw_sound: String = with(parse_audio_event_rts),
        "BuildingDisabled" => building_disabled: String = with(parse_audio_event_rts),
        "BuildingReenabled" => building_reenabled: String = with(parse_audio_event_rts),
        "VehicleDisabled" => vehicle_disabled: String = with(parse_audio_event_rts),
        "VehicleReenabled" => vehicle_reenabled: String = with(parse_audio_event_rts),
        "SplatterVehiclePilotsBrain" => splatter_vehicle_pilots_brain: String = with(parse_audio_event_rts),
        "TerroristInCarMoveVoice" => terrorist_in_car_move_voice: String = with(parse_audio_event_rts),
        "TerroristInCarAttackVoice" => terrorist_in_car_attack_voice: String = with(parse_audio_event_rts),
        "TerroristInCarSelectVoice" => terrorist_in_car_select_voice: String = with(parse_audio_event_rts),
        "CrateHeal" => crate_heal: String = with(parse_audio_event_rts),
        "CrateShroud" => crate_shroud: String = with(parse_audio_event_rts),
        "CrateSalvage" => crate_salvage: String = with(parse_audio_event_rts),
        "CrateFreeUnit" => crate_free_unit: String = with(parse_audio_event_rts),
        "CrateMoney" => crate_money: String = with(parse_audio_event_rts),
        "UnitPromoted" => unit_promoted: String = with(parse_audio_event_rts),
        "RepairSparks" => repair_sparks: String = with(parse_audio_event_rts),
        "SabotageShutDownBuilding" => sabotage_shut_down_building: String = with(parse_audio_event_rts),
        "SabotageResetTimeBuilding" => sabotage_reset_timer_building: String = with(parse_audio_event_rts),
        "AircraftWheelScreech" => aircraft_wheel_screech: String = with(parse_audio_event_rts),
    }
}
