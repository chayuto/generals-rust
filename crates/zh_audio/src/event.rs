//! `AudioEventRTS`: one request to play a named audio event, and the choices made for it (the
//! file, the pitch and volume shifts, the delay, the attack and decay parts, the loop count).
//!
//! Ported from `vendor/GeneralsX/Core/GameEngine/Source/Common/Audio/AudioEventRTS.cpp` and
//! `Include/Common/AudioEventRTS.h`. The choices use the audio random stream
//! (`GameAudioRandomValue`), not the logic's, as the reference does for an event that is not
//! logical audio.

use std::sync::Arc;

use zh_assets::client_ini::audio::{AudioEventInfo, AudioSettings, AT_MUSIC, AT_STREAMING};
use zh_common::math::Coord3D;
use zh_common::random_value::PrngState;
use zh_common::types::{Int, ObjectId};

/// `AudioPriority`.
pub const AP_LOWEST: Int = 0;
pub const AP_NORMAL: Int = 2;
pub const AP_CRITICAL: Int = 4;

/// `SoundType` bits of `AudioEventInfo::m_type` (`SOUND_TYPE_NAMES` order).
pub const ST_UI: u32 = 1 << 0;
pub const ST_WORLD: u32 = 1 << 1;
pub const ST_SHROUDED: u32 = 1 << 2;
pub const ST_GLOBAL: u32 = 1 << 3;
pub const ST_VOICE: u32 = 1 << 4;
pub const ST_PLAYER: u32 = 1 << 5;
pub const ST_ALLIES: u32 = 1 << 6;
pub const ST_ENEMIES: u32 = 1 << 7;
pub const ST_EVERYONE: u32 = 1 << 8;

/// `AudioControl` bits of `AudioEventInfo::m_control` (`AUDIO_CONTROL_NAMES` order).
pub const AC_LOOP: u32 = 1 << 0;
pub const AC_RANDOM: u32 = 1 << 1;
pub const AC_ALL: u32 = 1 << 2;
pub const AC_POSTDELAY: u32 = 1 << 3;
pub const AC_INTERRUPT: u32 = 1 << 4;

/// `AudioHandle` and `AudioHandleSpecialValues`.
pub type AudioHandle = u32;
pub const AHSV_NO_SOUND: AudioHandle = 0;
pub const AHSV_ERROR: AudioHandle = 1;
pub const AHSV_NOT_FOR_LOCAL: AudioHandle = 2;
pub const AHSV_MUTED: AudioHandle = 3;
pub const AHSV_FIRST_HANDLE: AudioHandle = 4;

/// The owner of an event, `AudioEventRTS::OwnerType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    /// `OT_INVALID`: the event is not in the world (a UI sound, speech, music).
    Invalid,
    /// `OT_Positional`.
    Positional,
    /// `OT_Object`: follows the object.
    Object(ObjectId),
    /// `OT_Dead`: the object is gone, the sound stays where it last was.
    Dead,
}

/// The owning player's relation to the local player, for the `PLAYER`, `ALLIES` and `ENEMIES`
/// sound types (`AudioManager::shouldPlayLocally`). The caller works it out from the players.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Relation {
    /// No owning player (`getNthPlayer` found none).
    #[default]
    NoPlayer,
    Own,
    Ally,
    Enemy,
    Neutral,
}

/// `PortionToPlay`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Portion {
    Attack,
    Sound,
    Decay,
    Done,
}

/// `AudioEventRTS`.
#[derive(Debug, Clone)]
pub struct AudioEventRTS {
    pub name: String,
    pub info: Option<Arc<AudioEventInfo>>,
    /// `m_volume`: `None` is the reference's `-1`, the event's own volume.
    pub volume: Option<f32>,
    pub owner: Owner,
    pub position: Coord3D,
    pub player_index: Int,
    pub relation: Relation,
    /// The position is in the shroud of the local player (`ST_SHROUDED` events do not play).
    pub shrouded: bool,
    pub pitch_shift: f32,
    pub volume_shift: f32,
    pub loop_count: Int,
    pub playing_audio_index: Int,
    /// `m_delay`, in milliseconds.
    pub delay_ms: f32,
    pub attack_name: String,
    pub decay_name: String,
    /// `m_filenameToLoad`.
    pub filename: String,
    pub portion: Portion,
    pub uninterruptible: bool,
    pub handle: AudioHandle,
    pub handle_to_kill: AudioHandle,
}

impl AudioEventRTS {
    pub fn new(name: &str) -> Self {
        AudioEventRTS {
            name: name.to_owned(),
            info: None,
            volume: None,
            owner: Owner::Invalid,
            position: Coord3D::new(0.0, 0.0, 0.0),
            player_index: -1,
            relation: Relation::NoPlayer,
            shrouded: false,
            pitch_shift: 1.0,
            volume_shift: 0.0,
            loop_count: 1,
            playing_audio_index: -1,
            delay_ms: 0.0,
            attack_name: String::new(),
            decay_name: String::new(),
            filename: String::new(),
            portion: Portion::Sound,
            uninterruptible: false,
            handle: AHSV_NO_SOUND,
            handle_to_kill: AHSV_NO_SOUND,
        }
    }

    /// `AudioEventRTS(name, &position)`.
    pub fn at(name: &str, position: Coord3D) -> Self {
        let mut e = Self::new(name);
        e.owner = Owner::Positional;
        e.position = position;
        e
    }

    /// `AudioEventRTS(name, objectID)`, with the object's position for the first frames.
    pub fn for_object(name: &str, id: ObjectId, position: Coord3D) -> Self {
        let mut e = Self::new(name);
        e.owner = if id.0 > 0 {
            Owner::Object(id)
        } else {
            Owner::Invalid
        };
        e.position = position;
        e
    }

    /// `getObjectID`.
    pub fn object_id(&self) -> Option<ObjectId> {
        match self.owner {
            Owner::Object(id) => Some(id),
            _ => None,
        }
    }

    /// `isPositionalAudio`: the event must be a `WORLD` sound, and have a place.
    pub fn is_positional(&self) -> bool {
        if let Some(info) = &self.info {
            if info.type_flags & ST_WORLD == 0 {
                return false;
            }
        }
        self.owner != Owner::Invalid
    }

    /// `getVolume`.
    pub fn volume(&self) -> f32 {
        match (self.volume, &self.info) {
            (Some(v), _) => v,
            (None, Some(info)) => info.volume,
            (None, None) => 0.5,
        }
    }

    fn info(&self) -> Option<&Arc<AudioEventInfo>> {
        self.info.as_ref()
    }

    /// `generateFilenamePrefix`: `Data\Audio\Sounds\`, with the language folder when `localized`.
    pub fn filename_prefix(
        settings: &AudioSettings,
        sound_type: Int,
        localized: Option<&str>,
    ) -> String {
        let folder = if sound_type == AT_MUSIC {
            &settings.music_folder
        } else if sound_type == AT_STREAMING {
            &settings.streaming_folder
        } else {
            &settings.sounds_folder
        };
        let mut s = format!("{}\\{}\\", settings.audio_root, folder);
        if let Some(language) = localized {
            s.push_str(language);
            s.push('\\');
        }
        s
    }

    /// `generateFilenameExtension`.
    fn extension(settings: &AudioSettings, sound_type: Int) -> String {
        if sound_type == AT_MUSIC {
            String::new()
        } else {
            format!(".{}", settings.sounds_extension)
        }
    }

    /// `adjustForLocalization`: the file in the language's folder when there is one.
    fn localize(
        path: &mut String,
        settings: &AudioSettings,
        sound_type: Int,
        language: &str,
        exists: &dyn Fn(&str) -> bool,
    ) {
        let name = path.rsplit(['\\', '/']).next().unwrap_or("").to_owned();
        let localized = format!(
            "{}{}",
            Self::filename_prefix(settings, sound_type, Some(language)),
            name
        );
        if exists(&localized) {
            *path = localized;
        }
    }

    /// `generateFilename`: which file to play. `last_index` is the index chosen for the event's
    /// name the last time (the reference keeps it in the event's template).
    pub fn generate_filename(
        &mut self,
        settings: &AudioSettings,
        language: &str,
        rng: &mut PrngState,
        exists: &dyn Fn(&str) -> bool,
    ) {
        let Some(info) = self.info().cloned() else {
            return;
        };
        let sound_type = info.sound_type;
        self.filename = Self::filename_prefix(settings, sound_type, None);
        if sound_type == AT_MUSIC || sound_type == AT_STREAMING {
            self.filename.push_str(&info.filename);
            let mut f = std::mem::take(&mut self.filename);
            Self::localize(&mut f, settings, sound_type, language, exists);
            self.filename = f;
            return;
        }
        let count = info.sounds.len() as Int;
        if count == 0 {
            self.filename.clear();
            return;
        }
        let which = if info.control & AC_RANDOM != 0 {
            let mut which = rng.get_game_audio_random_value(0, count - 1);
            if which == self.playing_audio_index && count > 2 {
                which = (which + 1) % count;
            }
            self.playing_audio_index = which;
            which
        } else {
            self.playing_audio_index += 1;
            self.playing_audio_index.rem_euclid(count)
        };
        self.filename.push_str(&info.sounds[which as usize]);
        self.filename
            .push_str(&Self::extension(settings, sound_type));
        let mut f = std::mem::take(&mut self.filename);
        Self::localize(&mut f, settings, sound_type, language, exists);
        self.filename = f;
        // The delay is chosen with the file, so that it applies between every loop.
        self.delay_ms =
            rng.get_game_audio_random_value_real(info.delay[0] as f32, info.delay[1] as f32);
    }

    /// `generatePlayInfo`: the pitch and volume shifts, the loop count and the attack and decay.
    pub fn generate_play_info(
        &mut self,
        settings: &AudioSettings,
        language: &str,
        rng: &mut PrngState,
        exists: &dyn Fn(&str) -> bool,
    ) {
        let Some(info) = self.info().cloned() else {
            return;
        };
        self.pitch_shift =
            rng.get_game_audio_random_value_real(info.pitch_shift[0], info.pitch_shift[1]);
        // Volume shifts are between 0 and 1.
        self.volume_shift = rng.get_game_audio_random_value_real(1.0 + info.volume_shift, 1.0);
        self.loop_count = info.loop_count;
        self.portion = Portion::Attack;
        let sound_type = info.sound_type;
        let pick = |names: &[String], rng: &mut PrngState| -> String {
            let n = rng.get_game_audio_random_value(0, names.len() as Int - 1);
            let mut path = Self::filename_prefix(settings, sound_type, None);
            path.push_str(&names[n as usize]);
            path.push_str(&Self::extension(settings, sound_type));
            Self::localize(&mut path, settings, sound_type, language, exists);
            path
        };
        if !info.attack_sounds.is_empty() {
            self.attack_name = pick(&info.attack_sounds, rng);
        } else {
            self.portion = Portion::Sound;
        }
        if !info.decay_sounds.is_empty() {
            self.decay_name = pick(&info.decay_sounds, rng);
        }
    }

    /// `decreaseLoopCount`.
    pub fn decrease_loop_count(&mut self) {
        if self.loop_count == 1 {
            self.loop_count = -1;
        } else if self.loop_count > 1 {
            self.loop_count -= 1;
        }
    }

    /// `hasMoreLoops`.
    pub fn has_more_loops(&self) -> bool {
        self.loop_count >= 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(sounds: &[&str], control: u32) -> Arc<AudioEventInfo> {
        Arc::new(AudioEventInfo {
            audio_name: "Test".into(),
            sound_type: zh_assets::client_ini::audio::AT_SOUND_EFFECT,
            sounds: sounds.iter().map(|s| s.to_string()).collect(),
            control,
            type_flags: ST_WORLD,
            volume: 0.8,
            pitch_shift: [0.9, 1.1],
            volume_shift: -0.2,
            loop_count: 1,
            ..AudioEventInfo::default()
        })
    }

    fn settings() -> AudioSettings {
        AudioSettings {
            audio_root: "Data\\Audio".into(),
            sounds_folder: "Sounds".into(),
            streaming_folder: "Speech".into(),
            music_folder: "Tracks".into(),
            sounds_extension: "wav".into(),
            ..AudioSettings::default()
        }
    }

    fn no_files(_: &str) -> bool {
        false
    }

    #[test]
    fn a_sequential_event_plays_its_sounds_in_turn() {
        let mut ev = AudioEventRTS::new("Test");
        ev.info = Some(info(&["a", "b", "c"], 0));
        let mut rng = PrngState::new();
        let mut names = Vec::new();
        for _ in 0..4 {
            ev.generate_filename(&settings(), "English", &mut rng, &no_files);
            names.push(ev.filename.clone());
        }
        assert_eq!(names[0], "Data\\Audio\\Sounds\\a.wav");
        assert_eq!(names[1], "Data\\Audio\\Sounds\\b.wav");
        assert_eq!(names[2], "Data\\Audio\\Sounds\\c.wav");
        assert_eq!(names[3], "Data\\Audio\\Sounds\\a.wav");
    }

    #[test]
    fn a_random_event_never_repeats_the_last_sound_when_it_has_more_than_two() {
        let mut ev = AudioEventRTS::new("Test");
        ev.info = Some(info(&["a", "b", "c", "d"], AC_RANDOM));
        let mut rng = PrngState::new();
        rng.init_random_with_seed(7);
        let mut last = String::new();
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..60 {
            ev.generate_filename(&settings(), "English", &mut rng, &no_files);
            assert_ne!(ev.filename, last);
            last = ev.filename.clone();
            seen.insert(last.clone());
        }
        assert_eq!(seen.len(), 4);
    }

    #[test]
    fn the_localized_file_is_preferred_when_it_exists() {
        let mut ev = AudioEventRTS::new("Test");
        ev.info = Some(info(&["hello"], 0));
        let mut rng = PrngState::new();
        let exists = |p: &str| p == "Data\\Audio\\Sounds\\English\\hello.wav";
        ev.generate_filename(&settings(), "English", &mut rng, &exists);
        assert_eq!(ev.filename, "Data\\Audio\\Sounds\\English\\hello.wav");
    }

    #[test]
    fn play_info_stays_inside_the_ranges_and_picks_attack_and_decay() {
        let mut ev = AudioEventRTS::new("Test");
        let mut i = (*info(&["a"], 0)).clone();
        i.attack_sounds = vec!["up".into()];
        i.decay_sounds = vec!["down".into()];
        i.loop_count = 3;
        ev.info = Some(Arc::new(i));
        let mut rng = PrngState::new();
        rng.init_random_with_seed(3);
        for _ in 0..50 {
            ev.generate_play_info(&settings(), "English", &mut rng, &no_files);
            assert!((0.9..=1.1).contains(&ev.pitch_shift));
            assert!((0.8..=1.0).contains(&ev.volume_shift));
            assert_eq!(ev.loop_count, 3);
            assert_eq!(ev.attack_name, "Data\\Audio\\Sounds\\up.wav");
            assert_eq!(ev.decay_name, "Data\\Audio\\Sounds\\down.wav");
            assert_eq!(ev.portion, Portion::Attack);
        }
    }

    #[test]
    fn loop_counts_run_down_as_the_reference_does() {
        let mut ev = AudioEventRTS::new("Test");
        ev.loop_count = 2;
        ev.decrease_loop_count();
        assert!(ev.has_more_loops() && ev.loop_count == 1);
        ev.decrease_loop_count();
        assert!(!ev.has_more_loops());
        ev.loop_count = 0;
        ev.decrease_loop_count();
        assert!(ev.has_more_loops(), "a loop count of 0 loops for ever");
    }

    #[test]
    fn positional_needs_a_world_sound_and_a_place() {
        let mut ev = AudioEventRTS::at("Test", Coord3D::new(1.0, 2.0, 3.0));
        assert!(ev.is_positional());
        ev.info = Some(info(&["a"], 0));
        assert!(ev.is_positional());
        let mut ui = (*info(&["a"], 0)).clone();
        ui.type_flags = ST_UI;
        ev.info = Some(Arc::new(ui));
        assert!(!ev.is_positional());
        assert!(!AudioEventRTS::new("x").is_positional());
    }
}
