//! `A2` of `docs/CLIENT_ARCHITECTURE_PLAN.md`: the INI blocks only the client reads.
//!
//! Each submodule ports the `FieldParse` tables of one reference parser into plain data
//! structures that hold every field, keeping the C++ token names, value types and
//! evaluation order. [`ClientIni::parse_block`] is the entry `zh_logic`'s `GameDataLoader`
//! calls for a block header it has already consumed; it returns `Ok(false)` for a block
//! kind that is not a client block.
//!
//! Corpus test: `crates/zh_assets/tests/client_ini_corpus.rs` (skipped without the retail
//! archives). Value oracle: `docs/golden_vectors/ClientIni.json`.

#[macro_use]
mod macros;

pub mod audio;
pub mod fx_list;
pub mod image;
pub mod particle;

use std::collections::BTreeMap;

use zh_common::ini::{IniError, IniReader, SEPS_DEFAULT};

pub use audio::{AudioEventInfo, AudioSettings, MiscAudio};
pub use fx_list::FxList;
pub use image::{Anim2DTemplate, ImageCollection, MappedImage};
pub use particle::ParticleSystemTemplate;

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
            _ => return Ok(false),
        }
        Ok(true)
    }
}
