//! `AudioManager`: the audio events, which of them play, and how loud and from where.
//!
//! Ported from `vendor/GeneralsX/Core/GameEngine/Source/Common/Audio/GameAudio.cpp`
//! (`addAudioEvent`, `shouldPlayLocally`, `update`'s microphone), `GameSounds.cpp`
//! (`SoundManager::canPlayNow`) and `Core/GameEngineDevice/Source/MilesAudioDevice/
//! MilesAudioManager.cpp` (`playAudioEvent`, `doesViolateLimit`, `findLowestPrioritySound`,
//! `getEffectiveVolume`, `startNextLoop`, `processRequestList`).
//!
//! What is different: Miles' sample pools (`SampleCount2D`, `SampleCount3D`) are counted but the
//! samples are voices of the [`Mixer`](crate::mixer::Mixer); the loops are queued ahead on the
//! voice, so a loop has no gap; a 3D sound is panned by the listener's heading in the manager
//! (Miles does that inside `AIL_set_3D_position`); the low pass filter of an off screen sound
//! (`AIL_set_3D_sample_occlusion`) is not made.
//!
//! The audio random stream is the manager's own [`PrngState`].

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use zh_assets::client_ini::audio::{
    AudioEventInfo, AudioSettings, MiscAudio, AT_MUSIC, AT_SOUND_EFFECT, AT_STREAMING,
};
use zh_common::math::Coord3D;
use zh_common::random_value::PrngState;
use zh_common::types::ObjectId;

use crate::event::*;
use crate::library::SoundLibrary;
use crate::mixer::{pan_gains, Mixer, VoiceId};

/// The mixer shared with the output's callback.
pub type SharedMixer = Arc<Mutex<Mixer>>; // determinism-ok: the output stream's thread mixes while the app adds voices; audio is presentation and never read by the simulation

/// `AudioAffect`: the volume groups.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Affect {
    Music,
    Sound,
    Sound3D,
    Speech,
}

/// The listener (`setListenerPosition`): the microphone's place and heading.
#[derive(Debug, Clone, Copy)]
pub struct Listener {
    pub position: Coord3D,
    /// The unit vector the microphone faces, on the ground.
    pub forward: (f32, f32),
}

/// What the manager did, for logs, tests and the app's headless report.
#[derive(Debug, Clone, Default)]
pub struct AudioStats {
    pub requested: u32,
    pub played: u32,
    pub unknown_events: BTreeMap<String, u32>,
    pub culled_distance: u32,
    pub culled_shroud: u32,
    pub culled_voice: u32,
    pub culled_limit: u32,
    pub culled_channels: u32,
    pub culled_not_local: u32,
    pub culled_muted: u32,
    pub culled_off: u32,
    pub no_file: u32,
    pub killed_lower_priority: u32,
    /// Events that started, by name.
    pub played_by_event: BTreeMap<String, u32>,
    /// Events that started, by kind: "sound", "sound3d", "speech", "music".
    pub played_by_kind: BTreeMap<&'static str, u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Sample2D,
    Sample3D,
    Stream,
    Music,
}

struct Playing {
    event: AudioEventRTS,
    voice: VoiceId,
    kind: Kind,
    /// The next part to put on the voice.
    next: Portion,
    /// The voice's last buffer has been queued: nothing more to add.
    all_queued: bool,
    /// The attack is playing and the first sound (already chosen) is not yet queued.
    first_sound_pending: bool,
}

/// The frame length the reference measures delays against (`MSEC_PER_LOGICFRAME_REAL`).
pub const MSEC_PER_LOGIC_FRAME: f32 = 1000.0 / 30.0;

pub struct AudioManager {
    pub settings: AudioSettings,
    pub misc: MiscAudio,
    events: BTreeMap<String, Arc<AudioEventInfo>>,
    /// `addTrackName` order.
    pub track_names: Vec<String>,
    rng: PrngState,
    /// `m_musicVolume`, `m_soundVolume`, `m_sound3DVolume`, `m_speechVolume`.
    pub volume_music: f32,
    pub volume_sound: f32,
    pub volume_sound_3d: f32,
    pub volume_speech: f32,
    pub on_music: bool,
    pub on_sound: bool,
    pub on_speech: bool,
    /// `m_zoomVolume`: the 3D volume's adjustment for the camera's height.
    pub zoom_volume: f32,
    listener: Listener,
    pending: Vec<AudioEventRTS>,
    playing: Vec<Playing>,
    next_handle: AudioHandle,
    /// `m_adjustedVolumes`: `setAudioEventVolumeOverride`.
    volume_overrides: BTreeMap<String, f32>,
    /// `m_disabledEvents`.
    disabled: BTreeMap<String, bool>,
    /// The index chosen last for each event name (the reference keeps it in the template).
    last_index: BTreeMap<String, i32>,
    pub library: SoundLibrary,
    pub mixer: SharedMixer,
    pub language: String,
    pub stats: AudioStats,
    /// `m_disallowSpeech`.
    disallow_speech: bool,
}

impl AudioManager {
    pub fn new(
        settings: AudioSettings,
        misc: MiscAudio,
        events: &BTreeMap<String, AudioEventInfo>,
        track_names: Vec<String>,
        library: SoundLibrary,
        mixer: SharedMixer,
        seed: u32,
    ) -> Self {
        let mut rng = PrngState::new();
        rng.init_random_with_seed(seed);
        let events = events
            .iter()
            .map(|(k, v)| (k.to_ascii_lowercase(), Arc::new(v.clone())))
            .collect();
        AudioManager {
            volume_music: settings.default_music_volume,
            volume_sound: settings.default_sound_volume,
            volume_sound_3d: settings.default_3d_sound_volume,
            volume_speech: settings.default_speech_volume,
            on_music: true,
            on_sound: true,
            on_speech: true,
            zoom_volume: 1.0,
            settings,
            misc,
            events,
            track_names,
            rng,
            listener: Listener {
                position: Coord3D::new(0.0, 0.0, 0.0),
                forward: (0.0, 1.0),
            },
            pending: Vec::new(),
            playing: Vec::new(),
            next_handle: AHSV_FIRST_HANDLE,
            volume_overrides: BTreeMap::new(),
            disabled: BTreeMap::new(),
            last_index: BTreeMap::new(),
            library,
            mixer,
            language: "English".into(),
            stats: AudioStats::default(),
            disallow_speech: false,
        }
    }

    /// `findAudioEventInfo`.
    pub fn find_info(&self, name: &str) -> Option<&Arc<AudioEventInfo>> {
        self.events.get(&name.to_ascii_lowercase())
    }

    /// `isValidAudioEvent`: the name has an entry.
    pub fn is_valid_event(&self, name: &str) -> bool {
        !name.is_empty() && !name.eq_ignore_ascii_case("NoSound") && self.find_info(name).is_some()
    }

    pub fn rng(&mut self) -> &mut PrngState {
        &mut self.rng
    }

    pub fn set_volume(&mut self, affect: Affect, v: f32) {
        match affect {
            Affect::Music => self.volume_music = v,
            Affect::Sound => self.volume_sound = v,
            Affect::Sound3D => self.volume_sound_3d = v,
            Affect::Speech => self.volume_speech = v,
        }
    }

    /// `setAudioEventEnabled`.
    pub fn set_event_enabled(&mut self, name: &str, enabled: bool) {
        self.disabled.insert(name.to_ascii_lowercase(), enabled);
    }

    /// `setAudioEventVolumeOverride`.
    pub fn set_event_volume_override(&mut self, name: &str, volume: f32) {
        self.volume_overrides.insert(name.to_owned(), volume);
    }

    pub fn listener(&self) -> Listener {
        self.listener
    }

    /// `setListenerPosition`.
    pub fn set_listener(&mut self, position: Coord3D, forward: (f32, f32)) {
        self.listener = Listener { position, forward };
    }

    /// `AudioManager::update`'s microphone: on the line from the ground point the camera looks at
    /// to the camera, at the desired height above the terrain, never more than
    /// `MicrophoneMaxPercentageBetweenGroundAndCamera` of the way; and the zoom volume, louder
    /// the closer the camera is to the microphone.
    pub fn update_microphone(&mut self, pivot: Coord3D, angle: f32, camera: Coord3D) {
        let s = &self.settings;
        let forward = (-angle.sin(), angle.cos()); // determinism-ok: client-only audio maths
        let desired_rel = s.microphone_desired_height_above_terrain;
        let desired_abs = desired_rel + pivot.z;
        let max_percentage = s.microphone_max_percentage_between_ground_and_camera;
        let to_camera = (camera.x - pivot.x, camera.y - pivot.y, camera.z - pivot.z);
        let scale = if camera.z <= desired_abs || to_camera.2 <= 0.0 {
            max_percentage
        } else {
            max_percentage.min(desired_rel / to_camera.2)
        };
        let mic = Coord3D::new(
            pivot.x + to_camera.0 * scale,
            pivot.y + to_camera.1 * scale,
            pivot.z + to_camera.2 * scale,
        );
        let boost = s.zoom_sound_volume_percentage_amount;
        let (min_dist, max_dist) = (s.zoom_min_distance, s.zoom_max_distance);
        let mut zoom = 1.0 - boost;
        if boost > 0.0 {
            let d = ((camera.x - mic.x).powi(2)
                + (camera.y - mic.y).powi(2)
                + (camera.z - mic.z).powi(2))
            .sqrt(); // determinism-ok: client-only audio maths
            if d < min_dist {
                zoom = 1.0;
            } else if d < max_dist {
                zoom = 1.0 - (d - min_dist) / (max_dist - min_dist) * boost;
            }
        }
        self.zoom_volume = zoom;
        self.set_listener(mic, forward);
    }

    fn alloc_handle(&mut self) -> AudioHandle {
        let h = self.next_handle;
        self.next_handle += 1;
        h
    }

    /// `getInfoForAudioEvent`.
    fn attach_info(&mut self, ev: &mut AudioEventRTS) -> bool {
        if ev.info.as_ref().is_some_and(|i| i.audio_name == ev.name) {
            return true;
        }
        ev.info = self.find_info(&ev.name).cloned();
        ev.info.is_some()
    }

    /// `shouldPlayLocally`.
    fn should_play_locally(ev: &AudioEventRTS) -> bool {
        let Some(info) = &ev.info else { return true };
        if info.sound_type == AT_MUSIC {
            return true;
        }
        let t = info.type_flags;
        if t & (ST_PLAYER | ST_ALLIES | ST_ENEMIES | ST_EVERYONE) == 0 || t & ST_EVERYONE != 0 {
            return true;
        }
        if ev.relation == Relation::NoPlayer {
            // A player based UI sound with no player is the local player's.
            return t & ST_PLAYER != 0 && t & ST_UI != 0;
        }
        if t & ST_PLAYER != 0 {
            return ev.relation == Relation::Own;
        }
        if t & ST_ALLIES != 0 {
            return ev.relation == Relation::Ally;
        }
        if t & ST_ENEMIES != 0 {
            return ev.relation == Relation::Enemy;
        }
        false
    }

    /// `AudioManager::getAudioLengthMS`: the lengths of the attack, main and decay files the
    /// event would play. An event without info is 0.
    pub fn audio_length_ms(&mut self, name: &str) -> f32 {
        let mut ev = AudioEventRTS::new(name);
        if name.is_empty() || !self.attach_info(&mut ev) {
            return 0.0;
        }
        {
            let lib = &self.library;
            let exists = |p: &str| lib.exists(p);
            ev.generate_filename(&self.settings, &self.language, &mut self.rng, &exists);
            ev.generate_play_info(&self.settings, &self.language, &mut self.rng, &exists);
        }
        let mut total = 0.0;
        for path in [ev.attack_name.clone(), ev.filename.clone(), ev.decay_name.clone()] {
            if !path.is_empty() {
                total += self.library.length_ms(&path);
            }
        }
        total
    }

    /// `AudioManager::addAudioEvent`: the request, the file chosen, the checks, and the handle.
    pub fn add_audio_event(&mut self, template: &AudioEventRTS) -> AudioHandle {
        if template.name.is_empty() || template.name.eq_ignore_ascii_case("NoSound") {
            return AHSV_NO_SOUND;
        }
        self.stats.requested += 1;
        let mut ev = template.clone();
        if !self.attach_info(&mut ev) {
            *self
                .stats
                .unknown_events
                .entry(ev.name.clone())
                .or_default() += 1;
            return AHSV_ERROR;
        }
        let info = ev.info.clone().unwrap_or_default();
        if self.disabled.get(&ev.name.to_ascii_lowercase()) == Some(&false) {
            self.stats.culled_off += 1;
            return AHSV_NO_SOUND;
        }
        match info.sound_type {
            AT_MUSIC => {
                if !self.on_music {
                    self.stats.culled_off += 1;
                    return AHSV_NO_SOUND;
                }
            }
            AT_STREAMING => {
                if self.disallow_speech || !self.on_speech {
                    self.stats.culled_off += 1;
                    return AHSV_NO_SOUND;
                }
            }
            _ => {
                if !self.on_sound {
                    self.stats.culled_off += 1;
                    return AHSV_NO_SOUND;
                }
            }
        }
        if !ev.uninterruptible && !Self::should_play_locally(&ev) {
            self.stats.culled_not_local += 1;
            return AHSV_NOT_FOR_LOCAL;
        }
        ev.handle = self.alloc_handle();
        // Which file: the template's last index continues the sequence.
        if let Some(&i) = self.last_index.get(&ev.name.to_ascii_lowercase()) {
            ev.playing_audio_index = i;
        }
        {
            let lib = &self.library;
            let exists = |p: &str| lib.exists(p);
            ev.generate_filename(&self.settings, &self.language, &mut self.rng, &exists);
            ev.generate_play_info(&self.settings, &self.language, &mut self.rng, &exists);
        }
        self.last_index
            .insert(ev.name.to_ascii_lowercase(), ev.playing_audio_index);
        if let Some(v) = self.volume_overrides.get(&ev.name) {
            ev.volume = Some(*v);
        }
        // Cull what the volume mutes.
        if ev.volume() < self.settings.min_volume {
            self.stats.culled_muted += 1;
            return AHSV_MUTED;
        }
        if info.sound_type == AT_MUSIC {
            self.pending.push(ev.clone());
            return ev.handle;
        }
        if !self.can_play_now(&mut ev) {
            return AHSV_NO_SOUND;
        }
        let handle = ev.handle;
        self.pending.push(ev);
        handle
    }

    fn playing_of_class(&self, positional: bool) -> impl Iterator<Item = &Playing> {
        self.playing.iter().filter(move |p| match p.kind {
            Kind::Sample3D => positional,
            Kind::Sample2D => !positional,
            _ => false,
        })
    }

    /// The distance of the listener to a position.
    fn distance(&self, p: &Coord3D) -> f32 {
        let l = &self.listener.position;
        ((l.x - p.x).powi(2) + (l.y - p.y).powi(2) + (l.z - p.z).powi(2)).sqrt()
        // determinism-ok: client-only audio maths
    }

    /// `SoundManager::canPlayNow`.
    fn can_play_now(&mut self, ev: &mut AudioEventRTS) -> bool {
        let info = ev.info.clone().unwrap_or_default();
        let positional = ev.is_positional();
        if positional && info.type_flags & ST_GLOBAL == 0 && info.priority != AP_CRITICAL {
            if self.distance(&ev.position) >= info.max_distance {
                self.stats.culled_distance += 1;
                return false;
            }
            if info.type_flags & ST_SHROUDED != 0 && ev.shrouded {
                self.stats.culled_shroud += 1;
                return false;
            }
        }
        let interrupting = info.control & AC_INTERRUPT != 0;
        if self.violates_voice(ev) {
            if interrupting {
                return true;
            }
            self.stats.culled_voice += 1;
            return false;
        }
        if self.does_violate_limit(ev) {
            self.stats.culled_limit += 1;
            return false;
        }
        if interrupting {
            return true;
        }
        let (capacity, used) = if positional {
            (
                self.settings.sample_count_3d.max(0) as usize,
                self.playing_of_class(true).count(),
            )
        } else {
            (
                self.settings.sample_count_2d.max(0) as usize,
                self.playing_of_class(false).count(),
            )
        };
        if used < capacity {
            return true;
        }
        if self.is_playing_lower_priority(ev) {
            return true;
        }
        self.stats.culled_channels += 1;
        false
    }

    /// `SoundManager::violatesVoice` with `isObjectPlayingVoice`.
    fn violates_voice(&self, ev: &AudioEventRTS) -> bool {
        let Some(info) = &ev.info else { return false };
        if info.type_flags & ST_VOICE == 0 {
            return false;
        }
        let Some(id) = ev.object_id() else {
            return false;
        };
        self.playing.iter().any(|p| {
            p.event.object_id() == Some(id)
                && p.event
                    .info
                    .as_ref()
                    .is_some_and(|i| i.type_flags & ST_VOICE != 0)
                && matches!(p.kind, Kind::Sample2D | Kind::Sample3D)
        })
    }

    /// `doesViolateLimit`.
    fn does_violate_limit(&self, ev: &mut AudioEventRTS) -> bool {
        let Some(info) = ev.info.clone() else {
            return false;
        };
        let limit = info.limit;
        if limit == 0 {
            return false;
        }
        let mut total = 0;
        let mut kill = AHSV_NO_SOUND;
        for p in self.playing_of_class(ev.is_positional()) {
            if p.event.name == ev.name {
                if total == 0 {
                    kill = p.event.handle;
                }
                total += 1;
            }
        }
        if kill != AHSV_NO_SOUND {
            ev.handle_to_kill = kill;
        }
        let total_requests = self.pending.iter().filter(|r| r.name == ev.name).count() as i32;
        total += total_requests;
        if info.control & AC_INTERRUPT != 0 && total_requests < limit {
            // The oldest of the running ones is replaced.
            return false;
        }
        if total < limit {
            ev.handle_to_kill = AHSV_NO_SOUND;
            return false;
        }
        true
    }

    /// `isPlayingLowerPriority`.
    fn is_playing_lower_priority(&self, ev: &AudioEventRTS) -> bool {
        let priority = ev.info.as_ref().map_or(AP_NORMAL, |i| i.priority);
        if priority == AP_LOWEST {
            return false;
        }
        self.playing_of_class(ev.is_positional())
            .any(|p| p.event.info.as_ref().is_some_and(|i| i.priority < priority))
    }

    /// `killLowestPrioritySoundImmediately`.
    fn kill_lowest_priority(&mut self, ev: &AudioEventRTS) -> bool {
        let priority = ev.info.as_ref().map_or(AP_NORMAL, |i| i.priority);
        if priority == AP_LOWEST {
            return false;
        }
        let positional = ev.is_positional();
        let mut best: Option<(usize, i32)> = None;
        for (i, p) in self.playing.iter().enumerate() {
            let class_ok = match p.kind {
                Kind::Sample3D => positional,
                Kind::Sample2D => !positional,
                _ => false,
            };
            let pr = p.event.info.as_ref().map_or(AP_NORMAL, |i| i.priority);
            if class_ok && pr < priority && best.is_none_or(|(_, b)| pr < b) {
                best = Some((i, pr));
            }
        }
        let Some((i, _)) = best else { return false };
        self.stop_index(i);
        self.stats.killed_lower_priority += 1;
        true
    }

    fn stop_index(&mut self, i: usize) {
        let p = self.playing.remove(i);
        if let Ok(mut m) = self.mixer.lock() {
            m.stop(p.voice);
        }
    }

    /// `removeAudioEvent(handle)`: stops a sound, and drops it from the requests.
    pub fn remove_audio_event(&mut self, handle: AudioHandle) {
        self.pending.retain(|r| r.handle != handle);
        if let Some(i) = self.playing.iter().position(|p| p.event.handle == handle) {
            self.stop_index(i);
        }
    }

    /// `isCurrentlyPlaying`.
    pub fn is_currently_playing(&self, handle: AudioHandle) -> bool {
        handle >= AHSV_FIRST_HANDLE
            && (self.pending.iter().any(|r| r.handle == handle)
                || self.playing.iter().any(|p| p.event.handle == handle))
    }

    /// Whether any event of this name is playing or waiting.
    pub fn is_event_playing(&self, name: &str) -> bool {
        self.pending
            .iter()
            .any(|r| r.name.eq_ignore_ascii_case(name))
            || self
                .playing
                .iter()
                .any(|p| p.event.name.eq_ignore_ascii_case(name))
    }

    pub fn playing_count(&self) -> usize {
        self.playing.len()
    }

    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }

    /// `stopAllSpeech`.
    pub fn stop_all_speech(&mut self) {
        while let Some(i) = self.playing.iter().position(|p| p.kind == Kind::Stream) {
            self.stop_index(i);
        }
    }

    /// Stops what plays.
    pub fn stop_all(&mut self) {
        self.pending.clear();
        self.playing.clear();
        if let Ok(mut m) = self.mixer.lock() {
            m.stop_all();
        }
    }

    /// Whether a music track plays.
    pub fn is_music_playing(&self) -> bool {
        self.playing.iter().any(|p| p.kind == Kind::Music)
            || self
                .pending
                .iter()
                .any(|r| r.info.as_ref().is_some_and(|i| i.sound_type == AT_MUSIC))
    }

    /// `getEffectiveVolume`: the event's volume and shift, the category's volume, and for a 3D
    /// sound the fade over `MinRange` to `MaxRange` of the distance to the listener.
    pub fn effective_volume(&self, ev: &AudioEventRTS) -> f32 {
        let Some(info) = &ev.info else { return 0.0 };
        let mut volume = ev.volume() * ev.volume_shift;
        match info.sound_type {
            AT_MUSIC => volume *= self.volume_music,
            AT_STREAMING => volume *= self.volume_speech,
            AT_SOUND_EFFECT => {
                if ev.is_positional() {
                    volume *= self.volume_sound_3d * self.zoom_volume;
                    let (min, max) = if info.type_flags & ST_GLOBAL != 0 {
                        (
                            self.settings.global_min_range as f32,
                            self.settings.global_max_range as f32,
                        )
                    } else {
                        (info.min_distance, info.max_distance)
                    };
                    let d = self.distance(&ev.position);
                    if d >= max {
                        volume = 0.0;
                    } else if self.settings.use_3d_sound_range_volume_fade != 0 && d > min {
                        let attenuation = ((d - min) / (max - min))
                            .powf(self.settings.sound_range_volume_fade_exponent_3d); // determinism-ok: client-only audio maths
                        volume *= 1.0 - attenuation;
                    }
                } else {
                    volume *= self.volume_sound;
                }
            }
            _ => {}
        }
        volume.max(0.0)
    }

    /// The pan of a position for the listener: `-1.0` the listener's left, `1.0` its right. Close
    /// sounds are centred.
    pub fn pan_of(&self, ev: &AudioEventRTS) -> f32 {
        if !ev.is_positional() {
            return 0.0;
        }
        let (dx, dy) = (
            ev.position.x - self.listener.position.x,
            ev.position.y - self.listener.position.y,
        );
        let d = (dx * dx + dy * dy).sqrt(); // determinism-ok: client-only audio maths
        if d < 1e-3 {
            return 0.0;
        }
        let (fx, fy) = self.listener.forward;
        // The right hand of the heading (fx, fy) is (fy, -fx).
        let across = (dx * fy - dy * fx) / d;
        let min = ev.info.as_ref().map_or(0.0, |i| i.min_distance).max(1.0);
        across.clamp(-1.0, 1.0) * (d / min).min(1.0)
    }

    fn gains_of(&self, ev: &AudioEventRTS) -> (f32, f32) {
        pan_gains(self.effective_volume(ev), self.pan_of(ev))
    }

    /// One tick of `dt_ms`: the listener and the positions are the caller's. Delayed requests
    /// start when their delay has run out, the voices that ended are dropped, the loops are
    /// queued, and the 3D sounds follow their owners and the listener.
    pub fn update(&mut self, dt_ms: f32, object_position: &dyn Fn(ObjectId) -> Option<Coord3D>) {
        // `processRequestList`.
        let requests = std::mem::take(&mut self.pending);
        for mut ev in requests {
            if ev.delay_ms >= dt_ms.max(MSEC_PER_LOGIC_FRAME) {
                ev.delay_ms -= dt_ms.max(MSEC_PER_LOGIC_FRAME);
                self.pending.push(ev);
                continue;
            }
            self.refresh_position(&mut ev, object_position);
            let is_music = ev.info.as_ref().is_some_and(|i| i.sound_type == AT_MUSIC);
            // `checkForSample`: a delayed request is checked again when it comes due.
            if ev.delay_ms > 0.0 || ev.handle_to_kill != AHSV_NO_SOUND {
                let mut copy = ev.clone();
                if !is_music && !self.can_play_now(&mut copy) {
                    continue;
                }
                ev.handle_to_kill = copy.handle_to_kill;
            }
            self.play_audio_event(ev);
        }
        // Voices that played out.
        let ended = self
            .mixer
            .lock()
            .map(|mut m| m.take_ended())
            .unwrap_or_default();
        if !ended.is_empty() {
            self.playing.retain(|p| !ended.contains(&p.voice));
        }
        // `processPlayingList`.
        for i in 0..self.playing.len() {
            let mut ev = self.playing[i].event.clone();
            if self.playing[i].kind == Kind::Sample3D {
                self.refresh_position(&mut ev, object_position);
                let gains = self.gains_of(&ev);
                let voice = self.playing[i].voice;
                if let Ok(mut m) = self.mixer.lock() {
                    m.set_gain(voice, gains);
                }
                self.playing[i].event.position = ev.position;
                self.playing[i].event.owner = ev.owner;
            }
            self.top_up(i);
        }
    }

    /// `getCurrentPosition`: an object's owner follows it, and the event is dead without it.
    fn refresh_position(
        &self,
        ev: &mut AudioEventRTS,
        object_position: &dyn Fn(ObjectId) -> Option<Coord3D>,
    ) {
        if let Owner::Object(id) = ev.owner {
            match object_position(id) {
                Some(p) => ev.position = p,
                None => ev.owner = Owner::Dead,
            }
        }
    }

    /// `playAudioEvent`: the voice for a request.
    fn play_audio_event(&mut self, ev: AudioEventRTS) {
        let Some(info) = ev.info.clone() else { return };
        let sound_type = info.sound_type;
        let positional = sound_type == AT_SOUND_EFFECT && ev.is_positional();
        let kind = match sound_type {
            AT_MUSIC => Kind::Music,
            AT_STREAMING => Kind::Stream,
            _ if positional => Kind::Sample3D,
            _ => Kind::Sample2D,
        };
        if sound_type == AT_STREAMING && ev.uninterruptible {
            self.stop_all_speech();
        }
        // The sound this one replaces (a limit, or an interrupting event).
        if ev.handle_to_kill != AHSV_NO_SOUND {
            let kill = ev.handle_to_kill;
            if let Some(i) = self.playing.iter().position(|p| p.event.handle == kill) {
                self.stop_index(i);
            }
        }
        if matches!(kind, Kind::Sample2D | Kind::Sample3D) {
            let cap = if kind == Kind::Sample3D {
                self.settings.sample_count_3d
            } else {
                self.settings.sample_count_2d
            }
            .max(0) as usize;
            let used = self.playing.iter().filter(|p| p.kind == kind).count();
            if used >= cap && !self.kill_lowest_priority(&ev) {
                self.stats.culled_channels += 1;
                return;
            }
        }
        // The first part: the attack when there is one.
        let first_is_attack = !ev.attack_name.is_empty();
        let first_path = if first_is_attack {
            ev.attack_name.clone()
        } else {
            ev.filename.clone()
        };
        let Some(first) = self.library.get(&first_path) else {
            self.stats.no_file += 1;
            return;
        };
        let gains = self.gains_of(&ev);
        let pitch = if ev.pitch_shift > 0.0 {
            ev.pitch_shift
        } else {
            1.0
        };
        let voice = match self.mixer.lock() {
            Ok(mut m) => m.play(first, gains, pitch),
            Err(_) => return,
        };
        self.stats.played += 1;
        *self
            .stats
            .played_by_event
            .entry(ev.name.clone())
            .or_default() += 1;
        *self
            .stats
            .played_by_kind
            .entry(match kind {
                Kind::Sample2D => "sound",
                Kind::Sample3D => "sound3d",
                Kind::Stream => "speech",
                Kind::Music => "music",
            })
            .or_default() += 1;
        let mut p = Playing {
            event: ev,
            voice,
            kind,
            next: Portion::Sound,
            all_queued: false,
            first_sound_pending: first_is_attack,
        };
        if !first_is_attack {
            Self::after_sound_part(&mut p);
        }
        self.playing.push(p);
        let i = self.playing.len() - 1;
        self.top_up(i);
    }

    /// What follows a sound part on a voice: the next loop, the decay, or the end
    /// (`notifyOfAudioCompletion`'s loop, decay and done).
    fn after_sound_part(p: &mut Playing) {
        let looping = p
            .event
            .info
            .as_ref()
            .is_some_and(|i| i.control & AC_LOOP != 0);
        if looping {
            p.event.decrease_loop_count();
            if p.event.has_more_loops() {
                p.next = Portion::Sound;
                return;
            }
        }
        p.next = if p.event.decay_name.is_empty() {
            Portion::Done
        } else {
            Portion::Decay
        };
    }

    /// Keeps two parts queued on a voice: the following loop, the decay.
    fn top_up(&mut self, i: usize) {
        for _ in 0..6 {
            let voice = self.playing[i].voice;
            let (queued, rate) = self
                .mixer
                .lock()
                .map_or((0, 44100), |m| (m.queued(voice), m.rate));
            if queued == 0 || queued >= 3 || self.playing[i].all_queued {
                return;
            }
            match self.playing[i].next {
                Portion::Done => {
                    self.playing[i].all_queued = true;
                    return;
                }
                Portion::Attack | Portion::Sound => {
                    let mut silence = None;
                    if self.playing[i].first_sound_pending {
                        self.playing[i].first_sound_pending = false;
                    } else {
                        // A following loop is a new choice of file (`startNextLoop`).
                        let mut ev = self.playing[i].event.clone();
                        if let Some(&last) = self.last_index.get(&ev.name.to_ascii_lowercase()) {
                            ev.playing_audio_index = last;
                        }
                        let lib = &self.library;
                        let exists = |p: &str| lib.exists(p);
                        ev.generate_filename(
                            &self.settings,
                            &self.language,
                            &mut self.rng,
                            &exists,
                        );
                        self.last_index
                            .insert(ev.name.to_ascii_lowercase(), ev.playing_audio_index);
                        if ev.delay_ms > MSEC_PER_LOGIC_FRAME {
                            silence = Some(ev.delay_ms);
                        }
                        let p = &mut self.playing[i].event;
                        p.playing_audio_index = ev.playing_audio_index;
                        p.filename = ev.filename;
                        p.delay_ms = ev.delay_ms;
                    }
                    let path = self.playing[i].event.filename.clone();
                    let Some(sound) = self.library.get(&path) else {
                        self.playing[i].next = Portion::Done;
                        self.playing[i].all_queued = true;
                        return;
                    };
                    if let Ok(mut m) = self.mixer.lock() {
                        if let Some(ms) = silence {
                            m.enqueue(voice, Arc::new(crate::decode::Sound::silence(ms, rate)));
                        }
                        m.enqueue(voice, sound);
                    }
                    Self::after_sound_part(&mut self.playing[i]);
                }
                Portion::Decay => {
                    let path = self.playing[i].event.decay_name.clone();
                    if let Some(sound) = self.library.get(&path) {
                        if let Ok(mut m) = self.mixer.lock() {
                            m.enqueue(voice, sound);
                        }
                    }
                    self.playing[i].next = Portion::Done;
                    self.playing[i].all_queued = true;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::wav_pcm16;
    use crate::library::MemorySource;

    fn settings() -> AudioSettings {
        AudioSettings {
            audio_root: "Data\\Audio".into(),
            sounds_folder: "Sounds".into(),
            streaming_folder: "Speech".into(),
            music_folder: "Tracks".into(),
            sounds_extension: "wav".into(),
            sample_count_2d: 2,
            sample_count_3d: 2,
            default_sound_volume: 1.0,
            default_3d_sound_volume: 1.0,
            default_speech_volume: 1.0,
            default_music_volume: 1.0,
            use_3d_sound_range_volume_fade: 1,
            sound_range_volume_fade_exponent_3d: 1.0,
            global_min_range: 100,
            global_max_range: 600,
            ..AudioSettings::default()
        }
    }

    fn info(name: &str, flags: u32, control: u32) -> AudioEventInfo {
        AudioEventInfo {
            audio_name: name.into(),
            sound_type: AT_SOUND_EFFECT,
            sounds: vec![name.to_ascii_lowercase()],
            type_flags: flags,
            control,
            volume: 1.0,
            pitch_shift: [1.0, 1.0],
            min_distance: 100.0,
            max_distance: 500.0,
            loop_count: 1,
            priority: AP_NORMAL,
            ..AudioEventInfo::default()
        }
    }

    fn manager(events: Vec<AudioEventInfo>, frames: usize) -> AudioManager {
        let mut files = MemorySource::default();
        for e in &events {
            for s in &e.sounds {
                files.0.insert(
                    format!("data\\audio\\sounds\\{s}.wav"),
                    wav_pcm16(1000, 1, &vec![8000; frames]),
                );
            }
        }
        let map: BTreeMap<String, AudioEventInfo> = events
            .into_iter()
            .map(|e| (e.audio_name.to_ascii_lowercase(), e))
            .collect();
        AudioManager::new(
            settings(),
            MiscAudio::default(),
            &map,
            Vec::new(),
            SoundLibrary::new(Box::new(files), 0),
            Arc::new(Mutex::new(Mixer::new(1000))),
            1,
        )
    }

    fn no_objects(_: ObjectId) -> Option<Coord3D> {
        None
    }

    fn mix(m: &AudioManager, frames: usize) -> Vec<f32> {
        let mut out = vec![0.0; frames * 2];
        m.mixer.lock().unwrap().mix(&mut out);
        out
    }

    #[test]
    fn an_unknown_event_is_an_error_and_no_sound_is_nothing() {
        let mut m = manager(vec![info("A", ST_UI, 0)], 100);
        assert_eq!(m.add_audio_event(&AudioEventRTS::new("Nope")), AHSV_ERROR);
        assert_eq!(
            m.add_audio_event(&AudioEventRTS::new("NoSound")),
            AHSV_NO_SOUND
        );
        assert_eq!(m.add_audio_event(&AudioEventRTS::new("")), AHSV_NO_SOUND);
        assert_eq!(m.stats.unknown_events["Nope"], 1);
    }

    #[test]
    fn an_event_plays_at_the_volume_of_its_category() {
        let mut m = manager(vec![info("A", ST_UI, 0)], 100);
        m.volume_sound = 0.5;
        let h = m.add_audio_event(&AudioEventRTS::new("A"));
        assert!(h >= AHSV_FIRST_HANDLE);
        m.update(33.0, &no_objects);
        let out = mix(&m, 10);
        // 8000/32768 at volume 1.0 x volume shift 1.0 x category 0.5.
        assert!((out[0] - 8000.0 / 32768.0 * 0.5).abs() < 1e-3, "{}", out[0]);
        assert_eq!(m.stats.played_by_kind["sound"], 1);
    }

    #[test]
    fn a_limit_keeps_the_count_and_an_interrupting_event_replaces_the_oldest() {
        let mut limited = info("L", ST_UI, 0);
        limited.limit = 1;
        let mut interrupting = info("I", ST_UI, AC_INTERRUPT);
        interrupting.limit = 1;
        let mut m = manager(vec![limited, interrupting], 1000);
        let first = m.add_audio_event(&AudioEventRTS::new("L"));
        m.update(33.0, &no_objects);
        assert!(first >= AHSV_FIRST_HANDLE);
        assert_eq!(m.add_audio_event(&AudioEventRTS::new("L")), AHSV_NO_SOUND);
        assert_eq!(m.stats.culled_limit, 1);
        assert_eq!(m.playing_count(), 1);
        let a = m.add_audio_event(&AudioEventRTS::new("I"));
        m.update(33.0, &no_objects);
        let b = m.add_audio_event(&AudioEventRTS::new("I"));
        m.update(33.0, &no_objects);
        assert!(b > a);
        assert!(!m.is_currently_playing(a), "the older one was replaced");
        assert!(m.is_currently_playing(b));
    }

    #[test]
    fn a_full_pool_takes_a_higher_priority_sound_and_refuses_an_equal_one() {
        let mut low = info("Low", ST_UI, 0);
        low.priority = 1;
        let mut high = info("High", ST_UI, 0);
        high.priority = 3;
        let mut same = info("Same", ST_UI, 0);
        same.priority = 1;
        let mut m = manager(vec![low, high, same], 1000);
        m.add_audio_event(&AudioEventRTS::new("Low"));
        m.add_audio_event(&AudioEventRTS::new("Low"));
        m.update(33.0, &no_objects);
        assert_eq!(m.playing_count(), 2);
        assert_eq!(
            m.add_audio_event(&AudioEventRTS::new("Same")),
            AHSV_NO_SOUND
        );
        assert_eq!(m.stats.culled_channels, 1);
        let h = m.add_audio_event(&AudioEventRTS::new("High"));
        m.update(33.0, &no_objects);
        assert!(m.is_currently_playing(h));
        assert_eq!(m.playing_count(), 2);
        assert_eq!(m.stats.killed_lower_priority, 1);
    }

    #[test]
    fn a_3d_sound_fades_with_distance_and_is_culled_beyond_its_range() {
        let mut m = manager(vec![info("W", ST_WORLD, 0)], 100);
        let w_info = m.find_info("W").cloned();
        let at = |x: f32| {
            let mut e = AudioEventRTS::at("W", Coord3D::new(x, 0.0, 0.0));
            e.info = w_info.clone();
            e.volume_shift = 1.0;
            e
        };
        // MinRange 100, MaxRange 500, exponent 1: halfway (300) is 0.5.
        assert!((m.effective_volume(&at(50.0)) - 1.0).abs() < 1e-5);
        assert!((m.effective_volume(&at(300.0)) - 0.5).abs() < 1e-5);
        assert_eq!(m.effective_volume(&at(500.0)), 0.0);
        let far = at(900.0);
        assert_eq!(m.add_audio_event(&far), AHSV_NO_SOUND);
        assert_eq!(m.stats.culled_distance, 1);
        let h = m.add_audio_event(&at(100.0));
        assert!(h >= AHSV_FIRST_HANDLE);
    }

    #[test]
    fn pan_follows_the_side_of_the_listeners_heading() {
        let mut m = manager(vec![info("W", ST_WORLD, 0)], 100);
        // Facing north (0, 1): east is the right.
        m.set_listener(Coord3D::new(0.0, 0.0, 0.0), (0.0, 1.0));
        let at = |m: &AudioManager, x: f32, y: f32| {
            let mut e = AudioEventRTS::at("W", Coord3D::new(x, y, 0.0));
            e.info = m.find_info("W").cloned();
            m.pan_of(&e)
        };
        assert!((at(&m, 200.0, 0.0) - 1.0).abs() < 1e-5);
        assert!((at(&m, -200.0, 0.0) + 1.0).abs() < 1e-5);
        assert!(at(&m, 0.0, 200.0).abs() < 1e-5);
        // Turned to face east: north is now the left.
        m.set_listener(Coord3D::new(0.0, 0.0, 0.0), (1.0, 0.0));
        assert!((at(&m, 0.0, 200.0) + 1.0).abs() < 1e-5);
        // Close sounds are centred.
        assert!(at(&m, 10.0, 0.0).abs() < 0.2);
        // And the mixer puts it on the side.
        let mut e = AudioEventRTS::at("W", Coord3D::new(0.0, 200.0, 0.0));
        e.info = m.find_info("W").cloned();
        e.volume_shift = 1.0;
        let (l, r) = m.gains_of(&e);
        assert!(l > r);
    }

    #[test]
    fn a_looping_sound_goes_round_the_loop_count_and_a_delay_starts_it_late() {
        let mut looped = info("Loop", ST_UI, AC_LOOP);
        looped.loop_count = 3;
        let mut m = manager(vec![looped], 50);
        m.add_audio_event(&AudioEventRTS::new("Loop"));
        m.update(33.0, &no_objects);
        let mut heard = 0;
        for _ in 0..10 {
            heard += mix(&m, 25).iter().filter(|s| **s > 0.0).count() / 2;
            m.update(25.0, &no_objects);
        }
        assert_eq!(heard, 150, "three plays of 50 frames");
        assert_eq!(m.playing_count(), 0);

        let mut late = info("Late", ST_UI, 0);
        late.delay = [200, 200];
        let mut m = manager(vec![late], 50);
        m.add_audio_event(&AudioEventRTS::new("Late"));
        m.update(33.0, &no_objects);
        assert_eq!(m.playing_count(), 0);
        for _ in 0..6 {
            m.update(33.0, &no_objects);
        }
        m.update(33.0, &no_objects);
        assert_eq!(m.playing_count(), 1);
    }

    #[test]
    fn player_filters_decide_whose_sounds_are_heard() {
        let mut m = manager(
            vec![
                info("Mine", ST_UI | ST_PLAYER, 0),
                info("Allies", ST_UI | ST_ALLIES, 0),
                info("Foes", ST_UI | ST_ENEMIES, 0),
                info("All", ST_UI | ST_EVERYONE, 0),
            ],
            50,
        );
        let with = |name: &str, relation| {
            let mut e = AudioEventRTS::new(name);
            e.relation = relation;
            e
        };
        assert!(m.add_audio_event(&with("Mine", Relation::Own)) >= AHSV_FIRST_HANDLE);
        assert_eq!(
            m.add_audio_event(&with("Mine", Relation::Enemy)),
            AHSV_NOT_FOR_LOCAL
        );
        // A player based UI sound with no player is the local player's.
        assert!(m.add_audio_event(&with("Mine", Relation::NoPlayer)) >= AHSV_FIRST_HANDLE);
        assert_eq!(
            m.add_audio_event(&with("Allies", Relation::Enemy)),
            AHSV_NOT_FOR_LOCAL
        );
        m.update(33.0, &no_objects);
        m.stop_all();
        assert!(m.add_audio_event(&with("Allies", Relation::Ally)) >= AHSV_FIRST_HANDLE);
        assert_eq!(
            m.add_audio_event(&with("Foes", Relation::Ally)),
            AHSV_NOT_FOR_LOCAL
        );
        m.update(33.0, &no_objects);
        m.stop_all();
        assert!(m.add_audio_event(&with("Foes", Relation::Enemy)) >= AHSV_FIRST_HANDLE);
        assert!(m.add_audio_event(&with("All", Relation::Neutral)) >= AHSV_FIRST_HANDLE);
    }

    #[test]
    fn one_voice_per_object_and_an_object_sound_follows_its_object() {
        let mut voice = info("V", ST_WORLD | ST_VOICE, 0);
        voice.sounds = vec!["v".into()];
        let mut m = manager(vec![voice], 1000);
        m.set_listener(Coord3D::new(0.0, 0.0, 0.0), (0.0, 1.0));
        let obj = |name: &str, id: i32| {
            AudioEventRTS::for_object(name, ObjectId(id), Coord3D::new(100.0, 0.0, 0.0))
        };
        let at_east = |_: ObjectId| Some(Coord3D::new(400.0, 0.0, 0.0));
        assert!(m.add_audio_event(&obj("V", 7)) >= AHSV_FIRST_HANDLE);
        m.update(33.0, &at_east);
        assert_eq!(
            m.add_audio_event(&obj("V", 7)),
            AHSV_NO_SOUND,
            "that object is speaking"
        );
        assert_eq!(m.stats.culled_voice, 1);
        assert!(m.add_audio_event(&obj("V", 8)) >= AHSV_FIRST_HANDLE);
        m.update(33.0, &at_east);
        assert_eq!(m.playing_count(), 2);
        // 400 away with a range of 100 to 500: a quarter of the volume, on the right.
        let out = mix(&m, 4);
        assert!(out[1] > out[0]);
        // The object is gone: the sound stays where it was.
        m.update(33.0, &no_objects);
        assert_eq!(m.playing_count(), 2);
    }

    #[test]
    fn the_microphone_sits_between_the_ground_and_the_camera() {
        let mut m = manager(vec![info("A", ST_UI, 0)], 10);
        m.settings.microphone_desired_height_above_terrain = 100.0;
        m.settings
            .microphone_max_percentage_between_ground_and_camera = 0.5;
        m.settings.zoom_sound_volume_percentage_amount = 0.5;
        m.settings.zoom_min_distance = 100.0;
        m.settings.zoom_max_distance = 500.0;
        // The camera 400 above the ground point: the microphone stops at 100 (a quarter of the
        // way), 300 from the camera: the zoom volume is 1 - (300-100)/400*0.5 = 0.75.
        m.update_microphone(
            Coord3D::new(10.0, 20.0, 0.0),
            0.0,
            Coord3D::new(10.0, 20.0, 400.0),
        );
        assert!((m.listener().position.z - 100.0).abs() < 1e-3);
        assert!((m.zoom_volume - 0.75).abs() < 1e-3);
        assert!((m.listener().forward.1 - 1.0).abs() < 1e-5);
        // A camera close to the ground: halfway to it, and louder.
        m.update_microphone(
            Coord3D::new(0.0, 0.0, 0.0),
            0.0,
            Coord3D::new(0.0, -100.0, 60.0),
        );
        assert!((m.listener().position.y + 50.0).abs() < 1e-3);
        assert!((m.zoom_volume - 1.0).abs() < 1e-3);
    }

    #[test]
    fn attack_and_decay_bracket_the_sound() {
        let mut ev = info("AD", ST_UI, 0);
        ev.attack_sounds = vec!["up".into()];
        ev.decay_sounds = vec!["down".into()];
        let mut files = MemorySource::default();
        files.0.insert(
            "data\\audio\\sounds\\up.wav".into(),
            wav_pcm16(1000, 1, &[8000; 10]),
        );
        files.0.insert(
            "data\\audio\\sounds\\ad.wav".into(),
            wav_pcm16(1000, 1, &[16000; 10]),
        );
        files.0.insert(
            "data\\audio\\sounds\\down.wav".into(),
            wav_pcm16(1000, 1, &[24000; 10]),
        );
        let map = BTreeMap::from([("ad".to_owned(), ev)]);
        let mut m = AudioManager::new(
            settings(),
            MiscAudio::default(),
            &map,
            Vec::new(),
            SoundLibrary::new(Box::new(files), 0),
            Arc::new(Mutex::new(Mixer::new(1000))),
            1,
        );
        m.add_audio_event(&AudioEventRTS::new("AD"));
        m.update(33.0, &no_objects);
        let out = mix(&m, 30);
        let level = |i: usize| (out[i * 2] * 32768.0).round() as i32;
        assert_eq!((level(5), level(15), level(25)), (8000, 16000, 24000));
    }
}
