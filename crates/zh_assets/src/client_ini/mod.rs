//! `A2` of `docs/CLIENT_ARCHITECTURE_PLAN.md`: the INI blocks only the client reads.
//!
//! Each submodule ports the `FieldParse` tables of one reference parser into plain data
//! structures that hold every field, keeping the C++ token names, value types and
//! evaluation order. [`ClientIni::parse_block`] is the entry `zh_logic`'s `GameDataLoader`
//! calls for a block header it has already consumed; it returns `Ok(false)` for a block
//! kind that is not a client block.
//!
//! Corpus test: `crates/zh_logic/tests/data/client_ini_corpus.rs` (skipped without the retail
//! archives). Value oracle: `docs/golden_vectors/ClientIni.json`.

#[macro_use]
mod macros;

pub mod audio;
pub mod command_map;
pub mod fx_list;
pub mod game;
pub mod image;
pub mod in_game_ui;
pub mod particle;
pub mod ui;
pub mod world;

use std::collections::BTreeMap;

use zh_common::ini::{IniError, IniReader, SEPS_DEFAULT};

pub use audio::{AudioEventInfo, AudioSettings, MiscAudio};
pub use fx_list::FxList;
pub use in_game_ui::InGameUi;
pub use image::{Anim2DTemplate, ImageCollection, MappedImage};
pub use particle::ParticleSystemTemplate;
pub use ui::UiBlocks;

/// Everything the client blocks define, by block kind.
#[derive(Debug, Clone, Default)]
pub struct ClientIni {
    pub particle_systems: BTreeMap<String, ParticleSystemTemplate>,
    pub fx_lists: BTreeMap<String, FxList>,
    pub images: ImageCollection,
    pub animations: BTreeMap<String, Anim2DTemplate>,
    /// `Animation` blocks naming a template that already exists; the reference ignores them.
    pub duplicate_animations: u32,
    /// `AudioEvent`, `DialogEvent` and `MusicTrack` entries by lower-cased name.
    pub audio_events: BTreeMap<String, AudioEventInfo>,
    /// Music track names, `AudioManager::addTrackName` order.
    pub track_names: Vec<String>,
    pub audio_settings: AudioSettings,
    pub misc_audio: MiscAudio,
    pub in_game_ui: InGameUi,
    pub ui: UiBlocks,
    pub mouse: game::MouseSettings,
    pub mouse_cursors: BTreeMap<String, game::MouseCursor>,
    pub eva_events: BTreeMap<String, game::EvaCheckInfo>,
    pub campaigns: BTreeMap<String, game::Campaign>,
    pub challenge_generals: game::ChallengeGenerals,
    pub credits: game::Credits,
    pub language: game::GlobalLanguage,
    pub online_chat_colors: game::OnlineChatColors,
    pub map_cache: BTreeMap<String, game::MapMetaData>,
    pub command_map: BTreeMap<String, command_map::MetaMapRec>,
    /// The names of `command_map` in the order their blocks first appeared (the reference keeps
    /// the records in a list, and the order decides which of two matching bindings acts).
    pub command_map_order: Vec<String>,
    pub videos: BTreeMap<String, world::Video>,
    pub static_lod: BTreeMap<String, world::StaticGameLodInfo>,
    pub dynamic_lod: BTreeMap<String, world::DynamicGameLodInfo>,
    pub lod_presets: Vec<world::LodPresetInfo>,
    pub bench_profiles: Vec<world::BenchProfile>,
    /// `ReallyLowMHz`, 400 until a block sets it.
    pub really_low_mhz: Option<zh_common::types::Int>,
    pub water_sets: BTreeMap<String, world::WaterSetting>,
    pub water_transparency: world::WaterTransparencySetting,
    pub weather: world::WeatherSetting,
}

impl ClientIni {
    /// The block kinds [`Self::parse_block`] handles.
    pub const HANDLED: &'static [&'static str] =
        &[
        "ParticleSystem",
        "FXList",
        "MappedImage",
        "Animation",
        "AudioEvent",
        "DialogEvent",
        "MusicTrack",
        "AudioSettings",
        "MiscAudio",
        "InGameUI",
        "ControlBarScheme",
        "ControlBarResizer",
        "ShellMenuScheme",
        "WindowTransition",
        "DrawGroupInfo",
        "HeaderTemplate",
        "Mouse",
        "MouseCursor",
        "EvaEvent",
        "Campaign",
        "ChallengeGenerals",
        "Credits",
        "Language",
        "OnlineChatColors",
        "MapCache",
        "CommandMap",
        "Video",
        "StaticGameLOD",
        "DynamicGameLOD",
        "LODPreset",
        "BenchProfile",
        "ReallyLowMHz",
        "WaterSet",
        "WaterTransparency",
        "Weather",
    ];

    pub fn handles(kind: &str) -> bool {
        Self::HANDLED.contains(&kind)
    }

    /// Parses the block `kind` whose header line `ini` has just consumed (its keyword
    /// token is already read). `Ok(false)` if `kind` is not handled here.
    pub fn parse_block(&mut self, kind: &str, ini: &mut IniReader<'_>) -> Result<bool, IniError> {
        match kind {
            "ParticleSystem" => {
                let name = ini.next_token(SEPS_DEFAULT)?.to_owned();
                let template = self
                    .particle_systems
                    .entry(name)
                    .or_insert_with(ParticleSystemTemplate::new);
                template.parse_block(ini)?;
            }
            "FXList" => {
                let name = ini.next_token(SEPS_DEFAULT)?.to_owned();
                self.fx_lists.entry(name).or_default().parse_block(ini)?;
            }
            "MappedImage" => self.images.parse_definition(ini)?,
            "Animation" => {
                let name = ini.next_token(SEPS_DEFAULT)?.to_owned();
                if self.animations.contains_key(&name) {
                    self.duplicate_animations += 1;
                    ini.skip_block()?;
                } else {
                    let mut template = Anim2DTemplate::new(&name);
                    template.parse_block(ini, &self.images)?;
                    self.animations.insert(name, template);
                }
            }
            "AudioEvent" => {
                let events = &mut self.audio_events;
                AudioEventInfo::parse_definition(events, ini, "DefaultSoundEffect", audio::AT_SOUND_EFFECT)?;
            }
            "DialogEvent" => {
                let events = &mut self.audio_events;
                AudioEventInfo::parse_definition(events, ini, "DefaultDialog", audio::AT_STREAMING)?;
            }
            "MusicTrack" => {
                let has_default = self.audio_events.contains_key("defaultmusictrack");
                let events = &mut self.audio_events;
                let name =
                    AudioEventInfo::parse_definition(events, ini, "DefaultMusicTrack", audio::AT_MUSIC)?;
                if has_default {
                    self.track_names.push(name);
                }
            }
            "AudioSettings" => self.audio_settings.init_from_ini(ini)?,
            "MiscAudio" => self.misc_audio.init_from_ini(ini)?,
            "InGameUI" => self.in_game_ui.parse_block(ini)?,
            "ControlBarScheme" => {
                let name = ini.next_token(SEPS_DEFAULT)?.to_owned();
                // `newControlBarScheme` lower-cases the name and clears an existing scheme.
                let scheme = self.ui.control_bar_schemes.entry(name.to_ascii_lowercase()).or_default();
                *scheme = ui::ControlBarScheme::default();
                scheme.name = name.to_ascii_lowercase();
                scheme.parse_block(ini)?;
            }
            "ControlBarResizer" => {
                let name = ini.next_token(SEPS_DEFAULT)?.to_owned();
                let window = self.ui.resizer_windows.entry(name.clone()).or_default();
                window.name = name;
                window.init_from_ini(ini)?;
            }
            "ShellMenuScheme" => {
                let name = ini.next_token(SEPS_DEFAULT)?.to_ascii_lowercase();
                // `newShellMenuScheme` replaces a scheme of the same name.
                let mut scheme = ui::ShellMenuScheme { name: name.clone(), ..Default::default() };
                scheme.parse_block(ini)?;
                self.ui.shell_menu_schemes.insert(name, scheme);
            }
            "WindowTransition" => {
                let name = ini.next_token(SEPS_DEFAULT)?.to_owned();
                let mut group = ui::TransitionGroup { name: name.clone(), ..Default::default() };
                group.parse_block(ini)?;
                self.ui.window_transitions.insert(name, group);
            }
            "DrawGroupInfo" => self.ui.draw_group_info.parse_block(ini)?,
            "HeaderTemplate" => {
                let name = ini.next_token(SEPS_DEFAULT)?.to_owned();
                let template = self.ui.header_templates.entry(name.clone()).or_default();
                template.name = name;
                template.init_from_ini(ini)?;
            }
            "Mouse" => self.mouse.init_from_ini(ini)?,
            "MouseCursor" => {
                let name = ini.next_token(SEPS_DEFAULT)?.to_owned();
                let cursor = self.mouse_cursors.entry(name.clone()).or_default();
                cursor.cursor_name = name;
                cursor.init_from_ini(ini)?;
            }
            "EvaEvent" => {
                let name = ini.next_token(SEPS_DEFAULT)?.to_owned();
                let mut info = game::EvaCheckInfo::new(&name);
                info.parse_block(ini)?;
                self.eva_events.insert(name, info);
            }
            "Campaign" => {
                let name = ini.next_token(SEPS_DEFAULT)?.to_ascii_lowercase();
                // `newCampaign` lower-cases the name and replaces a campaign of that name.
                let mut campaign = game::Campaign { name: name.clone(), ..Default::default() };
                campaign.parse_block(ini)?;
                self.campaigns.insert(name, campaign);
            }
            "ChallengeGenerals" => self.challenge_generals.parse_block(ini)?,
            "Credits" => self.credits.parse_block(ini)?,
            "Language" => self.language.parse_block(ini)?,
            "OnlineChatColors" => self.online_chat_colors.init_from_ini(ini)?,
            "MapCache" => {
                let name = ini.next_token(SEPS_DEFAULT)?.to_ascii_lowercase();
                let entry = self.map_cache.entry(name.clone()).or_default();
                entry.name = name;
                entry.init_from_ini(ini)?;
            }
            "CommandMap" => {
                let name = ini.next_token(SEPS_DEFAULT)?.to_owned();
                if !self.command_map.contains_key(&name) {
                    self.command_map_order.push(name.clone());
                }
                let rec = self.command_map.entry(name.clone()).or_default();
                rec.name = name;
                rec.init_from_ini(ini)?;
            }
            "Video" => {
                let name = ini.next_token(SEPS_DEFAULT)?.to_owned();
                let mut video = world::Video { internal_name: name.clone(), ..Default::default() };
                video.init_from_ini(ini)?;
                self.videos.insert(name, video);
            }
            "StaticGameLOD" => {
                let name = ini.next_token(SEPS_DEFAULT)?.to_owned();
                let lod = self.static_lod.entry(name.clone()).or_default();
                lod.name = name;
                lod.init_from_ini(ini)?;
            }
            "DynamicGameLOD" => {
                let name = ini.next_token(SEPS_DEFAULT)?.to_owned();
                let lod = self.dynamic_lod.entry(name.clone()).or_default();
                lod.name = name;
                lod.init_from_ini(ini)?;
            }
            "LODPreset" => self.lod_presets.push(world::LodPresetInfo::parse_line(ini)?),
            "BenchProfile" => self.bench_profiles.push(world::BenchProfile::parse_line(ini)?),
            "ReallyLowMHz" => {
                let mut mhz = 0;
                ini.parse_int(&mut mhz)?;
                self.really_low_mhz = Some(mhz);
            }
            "WaterSet" => {
                let name = ini.next_token(SEPS_DEFAULT)?.to_ascii_uppercase();
                if !world::TIME_OF_DAY_NAMES.contains(&name.as_str()) {
                    return Err(IniError::InvalidData);
                }
                self.water_sets.entry(name).or_default().init_from_ini(ini)?;
            }
            "WaterTransparency" => self.water_transparency.init_from_ini(ini)?,
            "Weather" => self.weather.init_from_ini(ini)?,
            _ => return Ok(false),
        }
        Ok(true)
    }
}
