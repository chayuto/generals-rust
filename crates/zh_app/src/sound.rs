//! The game's sound in the app: what plays, and when (stage 5 of
//! `docs/CLIENT_ARCHITECTURE_PLAN.md`; the manager, the decoder, the mixer and the output are in
//! `zh_audio`).
//!
//! Where each sound comes from, in the reference and here:
//! * **Weapon fire and the FX lists' sound nuggets.** `FiringTracker::shotFired` plays the weapon's
//!   `FireSound` (looping while `FireSoundLoopTime` runs on); `SoundFXNugget` plays its sound. Both
//!   reach this module as [`SoundRequest`]s from `LiveEffects`.
//! * **Death.** `Object::onDie` plays the template's `SoundDie` at the place of death, and tells
//!   the announcer (`EVA_BuldingLost`, `EVA_UnitLost`) when the object was the viewer's.
//! * **Unit voices.** `pickAndPlayUnitVoiceResponse`: `VoiceSelect` of the first selected object
//!   when a selection is made, `VoiceMove` for a move order, `VoiceAttack` for an attack order.
//!   `VoiceCreate` of a new unit or structure of the viewer's (`ProductionUpdate`,
//!   `BuildAssistant`).
//! * **EVA.** `Eva::update` (`zh_audio::eva`): low power, base under attack (the radar's under
//!   attack reaction), unit and building lost, insufficient funds.
//! * **The radar's under attack sounds** (`Radar::tryUnderAttackEvent`, `MiscAudio`).
//! * **UI clicks:** `MiscAudio::GUIClickSound` when the control bar takes a click.
//! * **Music:** the side's `Game_*` tracks, shuffled, the next one when a track ends.
//! * **Ambient sounds:** a template's `SoundAmbient`, looping at the object, for the objects near
//!   the microphone.
//!
//! The microphone (`AudioManager::update`) sits on the line from the ground point the camera
//! looks at to the camera. Not done: the speech events of scripts, the `SoundDieFire` and
//! `SoundDieToxin` variants, the ambient sound's damaged variants, music from the shell and the
//! map's scripts, crossfades, and the low pass filter of off screen sounds.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use zh_assets::client_ini::audio::{AudioEventInfo, AudioSettings, MiscAudio};
use zh_assets::client_ini::game::EvaCheckInfo;
use zh_audio::eva::{Eva, EvaFrame};
use zh_audio::event::{AudioHandle, AHSV_FIRST_HANDLE};
use zh_audio::library::{ArchiveSource, SoundLibrary};
use zh_audio::manager::AudioManager;
use zh_audio::music::{game_tracks, Playlist};
use zh_audio::{AudioEventRTS, AudioOutput, Relation};
use zh_client_core::live_effects::SoundRequest;
use zh_client_core::radar::{RadarReaction, UnderAttackReaction};
use zh_common::io::big_file_system::BigFileSystem;
use zh_common::io::recorder::ReplayCommand;
use zh_common::math::Coord3D;
use zh_common::types::{Int, ObjectId, Relationship, UnsignedInt, FALSE};
use zh_logic::gamelogic::message_stream::GameMessageType;
use zh_logic::rules::kind_of::KindOfType;
use zh_logic::sim::SimContext;
use zh_logic::spatial::partition_shroud::CellShroudStatus;

use crate::view::TacticalView;

/// How the app plays sound (`--mute`, `--volume`, `--audio-report`).
#[derive(Debug, Clone, Copy)]
pub struct AudioConfig {
    pub enabled: bool,
    /// Mix and discard instead of playing on the device.
    pub null_output: bool,
    /// The master volume, `0.0` to `1.0`.
    pub master: f32,
}

impl Default for AudioConfig {
    fn default() -> Self {
        AudioConfig {
            enabled: false,
            null_output: false,
            master: 1.0,
        }
    }
}

/// The audio INI stores of the loaded game.
pub struct AudioData {
    pub settings: AudioSettings,
    pub misc: MiscAudio,
    pub events: BTreeMap<String, AudioEventInfo>,
    pub track_names: Vec<String>,
    pub eva: BTreeMap<String, EvaCheckInfo>,
}

/// What the app tells the sound each client frame.
pub struct SoundInput<'a> {
    pub sim: &'a SimContext,
    pub dt: f32,
    pub logic_stepped: bool,
    pub frame: UnsignedInt,
    pub view: &'a TacticalView,
    /// The player whose view it is: the viewer's shroud, side and relations.
    pub viewer: Int,
    pub requests: Vec<SoundRequest>,
    pub selected: &'a [ObjectId],
    /// The commands the translators sent since the last frame.
    pub commands: &'a [(UnsignedInt, ReplayCommand)],
    pub reactions: &'a [(RadarReaction, Coord3D)],
    /// `UiState::eva_insufficient_funds`, a running count.
    pub insufficient_funds: u32,
    /// Clicks the control bar took since the last frame.
    pub clicks: u32,
    /// The EVA messages the superweapon countdowns asked for since the last frame.
    pub eva_events: Vec<String>,
}

/// An object the sound keeps an eye on.
struct Known {
    pos: Coord3D,
    owner: Int,
    die_sound: String,
    structure_for_victory: bool,
    unit: bool,
}

/// The game's sound.
pub struct AppSound {
    pub manager: AudioManager,
    pub output: AudioOutput,
    pub eva: Eva,
    playlist: Playlist,
    playlist_side: Option<String>,
    known: BTreeMap<ObjectId, Known>,
    initialised: bool,
    last_selected: Vec<ObjectId>,
    /// Looping fire sounds: the handle and the frame it stops at, by shooter.
    fire_loops: BTreeMap<ObjectId, (AudioHandle, UnsignedInt)>,
    ambient: BTreeMap<ObjectId, AudioHandle>,
    eva_speech: AudioHandle,
    funds_seen: u32,
    positions: BTreeMap<ObjectId, Coord3D>,
    /// What the headless report counts.
    pub report: SoundReport,
}

/// Sounds asked for, by where they came from.
#[derive(Debug, Clone, Default)]
pub struct SoundReport {
    pub fire: u32,
    pub fx_nuggets: u32,
    pub death: u32,
    pub voices_select: u32,
    pub voices_move: u32,
    pub voices_attack: u32,
    pub voices_created: u32,
    pub eva: u32,
    pub radar: u32,
    pub clicks: u32,
    pub ambient: u32,
    pub music: u32,
}

fn template_sound(
    t: &zh_logic::object::thing_template::ThingTemplate,
    key: &str,
) -> Option<String> {
    let found = t
        .audio_events
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v.clone())
        .or_else(|| {
            let v = t.get_per_unit_sound(key);
            (!v.is_empty()).then(|| v.to_owned())
        })?;
    (!found.is_empty() && !found.eq_ignore_ascii_case("NoSound")).then_some(found)
}

impl AppSound {
    pub fn new(
        data: AudioData,
        fs: Arc<BigFileSystem>,
        output: AudioOutput,
        config: &AudioConfig,
        seed: u32,
    ) -> Self {
        output.set_master(config.master);
        let budget = data.settings.max_cache_size as usize;
        let library = SoundLibrary::new(Box::new(ArchiveSource(fs)), budget);
        let manager = AudioManager::new(
            data.settings,
            data.misc,
            &data.events,
            data.track_names,
            library,
            Arc::clone(&output.mixer),
            seed,
        );
        AppSound {
            manager,
            output,
            eva: Eva::new(&data.eva),
            playlist: Playlist::default(),
            playlist_side: None,
            known: BTreeMap::new(),
            initialised: false,
            last_selected: Vec::new(),
            fire_loops: BTreeMap::new(),
            ambient: BTreeMap::new(),
            eva_speech: 0,
            funds_seen: 0,
            positions: BTreeMap::new(),
            report: SoundReport::default(),
        }
    }

    /// `Player::getRelationship` to the viewer, for the sound types that filter by player.
    fn relation(sim: &SimContext, viewer: Int, player: Option<Int>) -> Relation {
        let Some(p) = player else {
            return Relation::NoPlayer;
        };
        if p == viewer {
            return Relation::Own;
        }
        let team = |i: Int| sim.world.players.player(i).and_then(|pl| pl.default_team);
        let (Some(a), Some(b)) = (team(viewer), team(p)) else {
            return Relation::Neutral;
        };
        match sim.world.relation_of_team(a, b) {
            Relationship::Allies => Relation::Ally,
            Relationship::Enemies => Relation::Enemy,
            Relationship::Neutral => Relation::Neutral,
        }
    }

    /// Asks the manager to play `name`.
    fn play(
        &mut self,
        sim: &SimContext,
        viewer: Int,
        name: &str,
        position: Option<Coord3D>,
        object: Option<ObjectId>,
        player: Option<Int>,
    ) -> AudioHandle {
        if name.is_empty() || name.eq_ignore_ascii_case("NoSound") {
            return 0;
        }
        let mut ev = match (object, position) {
            (Some(id), p) => AudioEventRTS::for_object(
                name,
                id,
                p.unwrap_or_else(|| Coord3D::new(0.0, 0.0, 0.0)),
            ),
            (None, Some(p)) => AudioEventRTS::at(name, p),
            (None, None) => AudioEventRTS::new(name),
        };
        if let Some(p) = position {
            ev.shrouded =
                sim.world.partition.shroud_status_at(viewer, &p) != CellShroudStatus::Clear;
        }
        ev.player_index = player.unwrap_or(-1);
        ev.relation = Self::relation(sim, viewer, player);
        self.manager.add_audio_event(&ev)
    }

    fn owner_of(sim: &SimContext, rec: &zh_logic::sim::ObjectRecord) -> Option<Int> {
        sim.player_of_team(rec.team_id).map(|p| p.index)
    }

    /// One client frame.
    pub fn step(&mut self, c: SoundInput<'_>) {
        let sim = c.sim;
        let viewer = c.viewer;

        // The microphone follows the camera.
        let cam = c.view.camera();
        let eye = Coord3D::new(
            cam.transform[0][3],
            cam.transform[1][3],
            cam.transform[2][3],
        );
        self.manager
            .update_microphone(c.view.pos, c.view.angle, eye);

        // Sounds the effects asked for.
        for r in &c.requests {
            if r.loop_frames != 0 {
                if let Some(id) = r.object {
                    // A looping fire sound keeps going while the shots keep coming.
                    if let Some(entry) = self.fire_loops.get_mut(&id) {
                        if self.manager.is_currently_playing(entry.0) {
                            entry.1 = c.frame + r.loop_frames;
                            continue;
                        }
                    }
                    let h = self.play(sim, viewer, &r.name, r.position, r.object, r.player_index);
                    if h >= AHSV_FIRST_HANDLE {
                        self.fire_loops.insert(id, (h, c.frame + r.loop_frames));
                        self.report.fire += 1;
                    }
                    continue;
                }
            }
            let h = self.play(sim, viewer, &r.name, r.position, r.object, r.player_index);
            if h >= AHSV_FIRST_HANDLE {
                if r.object.is_some() {
                    self.report.fire += 1;
                } else {
                    self.report.fx_nuggets += 1;
                }
            }
        }
        // `FiringTracker::update`: the looping fire sound stops when the shots do.
        let due: Vec<ObjectId> = self
            .fire_loops
            .iter()
            .filter(|(_, (_, stop))| c.frame >= *stop)
            .map(|(id, _)| *id)
            .collect();
        for id in due {
            if let Some((h, _)) = self.fire_loops.remove(&id) {
                self.manager.remove_audio_event(h);
            }
        }

        if c.logic_stepped {
            self.watch_objects(&c);
            self.voices(&c);
            self.radar_sounds(&c);
            self.announcer(&c);
            self.ambient_sounds(&c);
        }
        for _ in 0..c.clicks {
            let name = self.manager.misc.gui_click_sound.clone();
            self.play(sim, viewer, &name, None, None, None);
            self.report.clicks += 1;
        }
        self.music(&c);

        // Time passes for the manager and, headless, for the output.
        self.positions.clear();
        for (id, k) in &self.known {
            self.positions.insert(*id, k.pos);
        }
        let positions = std::mem::take(&mut self.positions);
        self.manager
            .update(c.dt * 1000.0, &|id| positions.get(&id).copied());
        self.positions = positions;
        self.output.advance_null(c.dt);
    }

    /// New objects (a created voice), and objects gone (`Object::onDie`'s sound and EVA).
    fn watch_objects(&mut self, c: &SoundInput<'_>) {
        let sim = c.sim;
        let viewer = c.viewer;
        let mut seen: BTreeSet<ObjectId> = BTreeSet::new();
        let mut created: Vec<(String, ObjectId, Coord3D, Int)> = Vec::new();
        for slot in sim.world.objects.world_iter() {
            let Some(rec) = sim.world.objects.get(slot) else {
                continue;
            };
            if rec.is_effectively_dead() != 0 {
                continue;
            }
            seen.insert(rec.id);
            let pos = *rec.thing.get_position();
            if let Some(k) = self.known.get_mut(&rec.id) {
                k.pos = pos;
                continue;
            }
            let t = rec.thing.get_template(&sim.rules.thing_factory);
            let owner = Self::owner_of(sim, rec);
            let known = Known {
                pos,
                owner: owner.unwrap_or(-1),
                die_sound: template_sound(t, "SoundDie").unwrap_or_default(),
                structure_for_victory: t.is_kind_of(KindOfType::Structure) != FALSE
                    && t.is_kind_of(KindOfType::MpCountForVictory) != FALSE,
                unit: t.is_kind_of(KindOfType::Infantry) != FALSE
                    || t.is_kind_of(KindOfType::Vehicle) != FALSE,
            };
            if self.initialised && owner == Some(viewer) {
                if let Some(v) = template_sound(t, "VoiceCreate") {
                    created.push((v, rec.id, pos, viewer));
                }
            }
            self.known.insert(rec.id, known);
        }
        for (name, id, pos, player) in created {
            if self.play(sim, viewer, &name, Some(pos), Some(id), Some(player)) >= AHSV_FIRST_HANDLE
            {
                self.report.voices_created += 1;
            }
        }
        let gone: Vec<ObjectId> = self
            .known
            .keys()
            .filter(|id| !seen.contains(id))
            .copied()
            .collect();
        for id in gone {
            let Some(k) = self.known.remove(&id) else {
                continue;
            };
            if !self.initialised {
                continue;
            }
            if !k.die_sound.is_empty() {
                let owner = (k.owner >= 0).then_some(k.owner);
                if self.play(sim, viewer, &k.die_sound, Some(k.pos), None, owner)
                    >= AHSV_FIRST_HANDLE
                {
                    self.report.death += 1;
                }
            }
            if k.owner == viewer {
                if k.structure_for_victory {
                    self.eva.set_should_play("BUILDINGLOST");
                } else if k.unit {
                    self.eva.set_should_play("UNITLOST");
                }
            }
            self.ambient.remove(&id);
        }
        self.initialised = true;
    }

    /// `pickAndPlayUnitVoiceResponse` for the viewer's selection and orders.
    fn voices(&mut self, c: &SoundInput<'_>) {
        let sim = c.sim;
        let viewer = c.viewer;
        let first = |ids: &[ObjectId]| ids.first().copied();
        let voice_of = |id: ObjectId, key: &str| -> Option<(String, Coord3D, Option<Int>)> {
            let rec = sim
                .world
                .objects
                .slot_by_id(id)
                .and_then(|s| sim.world.objects.get(s))?;
            let t = rec.thing.get_template(&sim.rules.thing_factory);
            let name = template_sound(t, key)?;
            Some((name, *rec.thing.get_position(), Self::owner_of(sim, rec)))
        };
        let mut plays: Vec<(&str, ObjectId)> = Vec::new();
        if c.selected != self.last_selected.as_slice() {
            if let Some(id) = first(c.selected) {
                if !self.last_selected.contains(&id) || c.selected.len() != self.last_selected.len()
                {
                    plays.push(("VoiceSelect", id));
                }
            }
            self.last_selected = c.selected.to_vec();
        }
        let mut moved = false;
        let mut attacked = false;
        for (_, cmd) in c.commands {
            let t = cmd.msg_type;
            if t == GameMessageType::MsgDoMoveto as i32
                || t == GameMessageType::MsgDoAttackmoveto as i32
            {
                moved = true;
            } else if t == GameMessageType::MsgDoAttackObject as i32 {
                attacked = true;
            }
        }
        if let Some(id) = first(c.selected) {
            if moved {
                plays.push(("VoiceMove", id));
            }
            if attacked {
                plays.push(("VoiceAttack", id));
            }
        }
        for (key, id) in plays {
            let Some((name, pos, owner)) = voice_of(id, key) else {
                continue;
            };
            if self.play(sim, viewer, &name, Some(pos), Some(id), owner) >= AHSV_FIRST_HANDLE {
                match key {
                    "VoiceSelect" => self.report.voices_select += 1,
                    "VoiceMove" => self.report.voices_move += 1,
                    _ => self.report.voices_attack += 1,
                }
            }
        }
    }

    /// The radar's sounds and announcer lines: `Radar::tryUnderAttackEvent`'s, the infiltration's
    /// and the `RadarEvent` of an event drawn for the first time (`W3DRadar::drawEvents`).
    fn radar_sounds(&mut self, c: &SoundInput<'_>) {
        for (reaction, _pos) in c.reactions {
            if let Some(eva) = reaction.eva() {
                self.eva.set_should_play(eva);
            }
            let misc = &self.manager.misc;
            let name = match reaction {
                RadarReaction::UnderAttack(UnderAttackReaction::None) => continue,
                RadarReaction::UnderAttack(UnderAttackReaction::Unit { harvester: true }) => {
                    misc.radar_harvester_under_attack_sound.clone()
                }
                // `tryUnderAttackEvent` copies `m_radarStructureUnderAttackSound` for a plain unit,
                // a structure and anything else alike; only a harvester has its own.
                RadarReaction::UnderAttack(_) => misc.radar_structure_under_attack_sound.clone(),
                RadarReaction::Infiltration => misc.radar_infiltration_sound.clone(),
                RadarReaction::EventDrawn => "RadarEvent".to_owned(),
                RadarReaction::StealthDiscovered { .. } => misc.stealth_discovered_sound.clone(),
                RadarReaction::StealthNeutralized { .. } => misc.stealth_neutralized_sound.clone(),
            };
            if self.play(c.sim, c.viewer, &name, None, None, Some(c.viewer)) >= AHSV_FIRST_HANDLE {
                self.report.radar += 1;
            }
        }
    }

    /// `Eva::update`.
    fn announcer(&mut self, c: &SoundInput<'_>) {
        for message in &c.eva_events {
            self.eva.set_should_play(message);
        }
        if c.insufficient_funds != self.funds_seen {
            self.funds_seen = c.insufficient_funds;
            self.eva.set_should_play("INSUFFICIENTFUNDS");
        }
        let Some(player) = c.sim.world.players.player(c.viewer) else {
            return;
        };
        let low_power = player.energy.has_sufficient_power(c.frame) == FALSE;
        let side = player.side.clone();
        let speech_playing = self.manager.is_currently_playing(self.eva_speech);
        let rng = self.manager.rng();
        let mut pick = |n: usize| rng.get_game_audio_random_value(0, n as Int - 1).max(0) as usize;
        let now = EvaFrame {
            frame: c.frame,
            side: &side,
            low_power,
            speech_playing,
        };
        if let Some(name) = self.eva.update(&now, &mut pick) {
            let h = self.play(c.sim, c.viewer, &name, None, None, Some(c.viewer));
            if h >= AHSV_FIRST_HANDLE {
                self.eva_speech = h;
                self.report.eva += 1;
            }
        }
    }

    /// A template's `SoundAmbient` for the objects near the microphone.
    fn ambient_sounds(&mut self, c: &SoundInput<'_>) {
        if c.frame % 30 != 0 {
            return;
        }
        self.ambient
            .retain(|_, h| self.manager.is_currently_playing(*h));
        if self.ambient.len() >= 24 {
            return;
        }
        let mic = self.manager.listener().position;
        let sim = c.sim;
        let mut starts: Vec<(String, ObjectId, Coord3D, Option<Int>)> = Vec::new();
        for slot in sim.world.objects.world_iter() {
            let Some(rec) = sim.world.objects.get(slot) else {
                continue;
            };
            if self.ambient.contains_key(&rec.id) || rec.is_effectively_dead() != 0 {
                continue;
            }
            let pos = *rec.thing.get_position();
            if (pos.x - mic.x).abs() > 1200.0 || (pos.y - mic.y).abs() > 1200.0 {
                continue;
            }
            let t = rec.thing.get_template(&sim.rules.thing_factory);
            let Some(name) = template_sound(t, "SoundAmbient") else {
                continue;
            };
            starts.push((name, rec.id, pos, Self::owner_of(sim, rec)));
            if starts.len() + self.ambient.len() >= 24 {
                break;
            }
        }
        for (name, id, pos, owner) in starts {
            let h = self.play(sim, c.viewer, &name, Some(pos), Some(id), owner);
            if h >= AHSV_FIRST_HANDLE {
                self.ambient.insert(id, h);
                self.report.ambient += 1;
            }
        }
    }

    /// The side's playlist: a track when none plays.
    fn music(&mut self, c: &SoundInput<'_>) {
        let side = c
            .sim
            .world
            .players
            .player(c.viewer)
            .map(|p| p.side.clone())
            .unwrap_or_default();
        if self.playlist_side.as_deref() != Some(side.as_str()) {
            let names = self.manager.track_names.clone();
            let mut tracks = game_tracks(&names, &side);
            // Only the tracks that are installed.
            let settings = self.manager.settings.clone();
            tracks.retain(|name| {
                self.manager.find_info(name).is_some_and(|i| {
                    let path = format!(
                        "{}\\{}\\{}",
                        settings.audio_root, settings.music_folder, i.filename
                    );
                    self.manager.library.exists(&path)
                })
            });
            let rng = self.manager.rng();
            self.playlist = Playlist::shuffled(tracks, &mut |lo, hi| {
                rng.get_game_audio_random_value(lo, hi)
            });
            self.playlist_side = Some(side);
        }
        if self.manager.is_music_playing() || self.playlist.is_empty() {
            return;
        }
        if let Some(track) = self.playlist.next().map(str::to_owned) {
            if self.play(c.sim, c.viewer, &track, None, None, None) >= AHSV_FIRST_HANDLE {
                self.report.music += 1;
            }
        }
    }

    /// A one line summary for the headless report.
    pub fn summary(&self) -> String {
        let s = &self.manager.stats;
        let r = &self.report;
        format!(
            "requested {} played {} (sound {}, 3d {}, speech {}, music {}); fire {} fx {} death {} \
voices select {} move {} attack {} created {}; eva {} radar {} clicks {} ambient {} music {}; \
culled: distance {} shroud {} voice {} limit {} channels {} not-local {} muted {} off {}; \
no file {}; unknown events {}; decoded {} files, {} failed; peak {:.3} rms {:.4}",
            s.requested,
            s.played,
            s.played_by_kind.get("sound").copied().unwrap_or(0),
            s.played_by_kind.get("sound3d").copied().unwrap_or(0),
            s.played_by_kind.get("speech").copied().unwrap_or(0),
            s.played_by_kind.get("music").copied().unwrap_or(0),
            r.fire,
            r.fx_nuggets,
            r.death,
            r.voices_select,
            r.voices_move,
            r.voices_attack,
            r.voices_created,
            r.eva,
            r.radar,
            r.clicks,
            r.ambient,
            r.music,
            s.culled_distance,
            s.culled_shroud,
            s.culled_voice,
            s.culled_limit,
            s.culled_channels,
            s.culled_not_local,
            s.culled_muted,
            s.culled_off,
            s.no_file,
            s.unknown_events.len(),
            self.manager.library.decoded,
            self.manager.library.failures.len(),
            self.output.null_peak,
            self.output.null_rms(),
        )
    }
}

/// The first object with a select voice and its owner, for a script that stands in for a click.
pub fn first_voiced_object(sim: &SimContext) -> Option<(ObjectId, Int)> {
    for slot in sim.world.objects.world_iter() {
        let Some(rec) = sim.world.objects.get(slot) else {
            continue;
        };
        let Some(owner) = owner_index(sim, rec).filter(|o| *o != 0) else {
            continue;
        };
        let t = rec.thing.get_template(&sim.rules.thing_factory);
        if rec.is_effectively_dead() == 0 && template_sound(t, "VoiceSelect").is_some() {
            return Some((rec.id, owner));
        }
    }
    None
}

fn owner_index(sim: &SimContext, rec: &zh_logic::sim::ObjectRecord) -> Option<Int> {
    sim.player_of_team(rec.team_id).map(|p| p.index)
}
