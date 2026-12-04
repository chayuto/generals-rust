//! The client's effects kept in step with a running simulation: the particle systems of weapon
//! fire, hits, deaths and damaged models, run on a [`ParticleSystemManager`] beside the
//! [`LiveClient`](crate::live_client::LiveClient).
//!
//! Where the effects come from, in the reference and here:
//! * **Weapon fire and detonation.** `WeaponTemplate::fireWeaponTemplate` plays the template's
//!   `FireFX` (or `ProjectileDetonationFX` for a detonation) of the shooter's veterancy level
//!   with `FXList::doFXPos` at the shooter's drawable (`Weapon.cpp` line 943, the path
//!   `W3DModelDraw::handleWeaponFireFX` leaves when it has no FX bone), or at the target for a
//!   contact weapon. The logic reports each shot through `ClientSink::on_weapon_fire`;
//!   [`EventQueue`] is a sink that keeps them, and [`LiveEffects::update`] plays them.
//! * **Death and special effects.** `SimWorld::triggered_fx_lists` records every
//!   `FXList::doFXPos` the logic asks for (death FX, slow death, OCL effects); each new entry
//!   is played at its position.
//! * **Damage FX.** `ActiveBody::doDamageFX` is `SimWorld::triggered_damage_fx`: the
//!   `DamageFX` table gives the FX list by damage type, amount and the source's veterancy, played
//!   with `FXList::doFXObj` (the victim primary, the source secondary).
//! * **Smoke and fire on models.** A `ConditionState` of a draw module names `ParticleSysBone`
//!   systems; the drawable makes them when it enters the state and destroys them when it
//!   leaves it (`W3DModelDraw::recalcBonesForClientParticleSystems`, `stopClientParticleSystems`),
//!   attached to the drawable at the bone's rest position and heading. The damage states of
//!   units and buildings carry the smoke this way.
//!
//! `FXList::doFXPos` and `doFXObj` do nothing when the local player has the position or object
//! fogged or shrouded (`FXList.cpp` line 810); with no local player nothing is hidden. A system
//! attached to a shrouded object stops emitting ([`ParticleHost`]).
//!
//! The client random stream is the manager's own ([`ParticleSystemManager::rng`]); nothing here
//! writes to the simulation, which is read through a shared reference.
//!
//! Tracers and scorch marks are kept (`tracers`, `scorches`; drawn by `tracer` and `scorch`).
//!
//! Sounds are not played here: the `SoundFXNugget` calls of [`FxHost`] and the weapon's
//! `FireSound` are queued as [`SoundRequest`]s in [`LiveEffects::sounds`] for the app's audio
//! (`zh_audio`) to play. `AudioManager::addAudioEvent` is the C++ call.
//!
//! Not done: light pulses and view shakes (the [`FxHost`] calls are
//! dropped), the weapon FX bone (shots play at the drawable's origin), the `FxListAtBonePos` and
//! ray effect nuggets, welding sparks, and following a bone's animation after a state's systems
//! are made.
//!
//! Tests: the unit tests below; the replay run is the `render_replay` example.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use zh_assets::client_ini::fx_list::FxList;
use zh_assets::client_ini::particle::ParticleSystemTemplate;
use zh_common::math::{Coord3D, RGBColor};
use zh_common::types::{Int, ObjectId, Real, UnsignedInt, FALSE};
use zh_logic::object::model_bones::draw_specs;
use zh_logic::object::model_draw::{ModelDrawSpec, StateId};
use zh_logic::sim::{ClientSink, ObjectRecord, ObjectShroud, SimContext, SimView};

use crate::fx_nuggets::{do_fx_obj, do_fx_pos, FxContext, FxHost, FxObject, TracerRequest};
use crate::scorch::Scorches;
use crate::tracer::LiveTracer;
use crate::live_client::LiveClient;
use crate::model_assets::ModelAssets;
use crate::model_scene::pose_model;
use crate::particle_sys::{AttachedState, ParticleHost, ParticleSettings, ParticleSystemManager};
use crate::pose::Matrix3D as PoseMatrix;

/// What the logic tells the client through [`ClientSink`] that effects need.
#[derive(Debug, Clone, PartialEq)]
pub enum ClientEvent {
    /// `on_weapon_fire`.
    WeaponFire {
        source: ObjectId,
        weapon: String,
        victim_pos: Coord3D,
        is_detonation: bool,
    },
    /// `on_wave_guide`.
    WaveGuide { guide: ObjectId, event: WaveEvent },
    /// `on_drawable_flash`.
    Flash {
        id: ObjectId,
        color: Option<[Real; 3]>,
    },
    /// `on_special_ability_feedback` with `AbilityFeedback::CaptureFlash`: `SpecialAbilityUpdate`
    /// of `source` flashes the building it captures in the user's colour and ticks.
    CaptureFlash { source: ObjectId, target: ObjectId },
    /// `on_special_ability_feedback` with an `Eva*` line: `TheEva->setShouldPlay`, by its
    /// `Eva.ini` event name.
    Eva(&'static str),
}

/// A [`zh_logic::sim::WaveGuideEvent`] kept past the call.
#[derive(Debug, Clone, PartialEq)]
pub enum WaveEvent {
    LoopingSound(String),
    RandomSplashSound(String),
    Sprays(Vec<Coord3D>),
    ShapeHeights {
        points: Vec<Coord3D>,
        preferred_height: Real,
    },
    WaterVelocity {
        x: Real,
        y: Real,
        preferred_height: Real,
    },
    ShoreSplash {
        right: bool,
        position: Coord3D,
    },
    WaveHit {
        position: Coord3D,
    },
    BridgeFlooded {
        position: Coord3D,
        particle: Option<String>,
        particle_angle: Real,
    },
    Finished {
        transform: zh_common::math::Matrix3D,
    },
}

/// The events of the frames since the last [`drain`](Self::drain), shared with the sink given to
/// the simulation.
#[derive(Debug, Clone, Default)]
pub struct EventQueue(Arc<Mutex<Vec<ClientEvent>>>); // determinism-ok: client-side queue (ClientSink is Send); the simulation never reads it

struct EventSink(EventQueue);

impl ClientSink for EventSink {
    fn on_drawable_flash(&mut self, id: ObjectId, color: Option<[Real; 3]>) {
        self.push(ClientEvent::Flash { id, color });
    }

    fn on_special_ability_feedback(
        &mut self,
        source: ObjectId,
        feedback: &zh_logic::modules::update::special_ability_update::AbilityFeedback<'_>,
    ) {
        use zh_logic::modules::update::special_ability_update::AbilityFeedback as A;
        // The rest of the ability's feedback (sounds, texts) is not the client's yet; the
        // infiltration's message and sound are the radar's (`RadarFeedback`).
        match feedback {
            A::CaptureFlash(target) => self.push(ClientEvent::CaptureFlash {
                source,
                target: *target,
            }),
            A::EvaBuildingBeingStolen => self.push(ClientEvent::Eva("BUILDINGBEINGSTOLEN")),
            A::EvaBuildingStolen => self.push(ClientEvent::Eva("BUILDINGSTOLEN")),
            A::EvaCashStolen => self.push(ClientEvent::Eva("CASHSTOLEN")),
            _ => {}
        }
    }

    fn on_wave_guide(&mut self, guide: ObjectId, event: &zh_logic::sim::WaveGuideEvent<'_>) {
        use zh_logic::sim::WaveGuideEvent as W;
        let event = match event {
            W::LoopingSound { sound } => WaveEvent::LoopingSound((*sound).to_owned()),
            W::RandomSplashSound { sound } => WaveEvent::RandomSplashSound((*sound).to_owned()),
            W::Sprays { points } => WaveEvent::Sprays(points.to_vec()),
            W::ShapeHeights {
                points,
                preferred_height,
            } => WaveEvent::ShapeHeights {
                points: points.to_vec(),
                preferred_height: *preferred_height,
            },
            W::WaterVelocity {
                x,
                y,
                preferred_height,
                ..
            } => WaveEvent::WaterVelocity {
                x: *x,
                y: *y,
                preferred_height: *preferred_height,
            },
            W::ShoreSplash { right, position } => WaveEvent::ShoreSplash {
                right: *right != FALSE,
                position: *position,
            },
            W::WaveHit { position } => WaveEvent::WaveHit { position: *position },
            W::BridgeFlooded {
                position,
                particle,
                particle_angle,
                ..
            } => WaveEvent::BridgeFlooded {
                position: *position,
                particle: particle.map(str::to_owned),
                particle_angle: *particle_angle,
            },
            W::Finished { transform } => WaveEvent::Finished {
                transform: *transform,
            },
        };
        self.push(ClientEvent::WaveGuide { guide, event });
    }

    fn on_weapon_fire(
        &mut self,
        source: ObjectId,
        weapon_name: &str,
        victim_pos: &Coord3D,
        is_detonation: zh_common::types::Bool,
    ) {
        if let Ok(mut q) = (self.0).0.lock() {
            q.push(ClientEvent::WeaponFire {
                source,
                weapon: weapon_name.to_owned(),
                victim_pos: *victim_pos,
                is_detonation: is_detonation != FALSE,
            });
        }
    }
}

impl EventSink {
    fn push(&self, event: ClientEvent) {
        if let Ok(mut q) = (self.0).0.lock() {
            q.push(event);
        }
    }
}

impl EventQueue {
    pub fn new() -> Self {
        Self::default()
    }

    /// A sink to install as `sim.client`; it only records.
    pub fn sink(&self) -> Box<dyn ClientSink> {
        Box::new(EventSink(self.clone()))
    }

    pub fn drain(&self) -> Vec<ClientEvent> {
        self.0
            .lock()
            .map(|mut q| std::mem::take(&mut *q))
            .unwrap_or_default()
    }

    pub fn push(&self, event: ClientEvent) {
        if let Ok(mut q) = self.0.lock() {
            q.push(event);
        }
    }
}

/// A sound the effects ask for (`TheAudio->addAudioEvent`): the event name and where it is.
#[derive(Debug, Clone, PartialEq)]
pub struct SoundRequest {
    pub name: String,
    pub position: Option<Coord3D>,
    /// The object the sound follows (a weapon's fire sound follows the shooter).
    pub object: Option<ObjectId>,
    pub player_index: Option<Int>,
    /// `FireSoundLoopTime` in frames: the sound loops while the weapon keeps firing.
    pub loop_frames: UnsignedInt,
}

/// What the run did, for logs and tests.
#[derive(Debug, Clone, Default)]
pub struct EffectStats {
    /// FX lists played, by source: weapon fire, detonation, triggered by the logic, damage.
    pub weapon_fire: u32,
    pub detonation: u32,
    pub triggered: u32,
    pub damage: u32,
    /// Systems made for the bones of a model's state.
    pub model_systems: u32,
    /// Names of FX lists the stores do not have.
    pub missing_lists: BTreeSet<String>,
}

/// The state a drawable's module made its systems for.
#[derive(Debug, Clone)]
struct Tracked {
    state: StateId,
    systems: Vec<u32>,
    /// The bone of each system, in the same order.
    bones: Vec<String>,
}

/// The particle effects of a game.
#[derive(Debug)]
pub struct LiveEffects {
    pub particles: ParticleSystemManager,
    fx_lists: BTreeMap<String, FxList>,
    events: EventQueue,
    fx_cursor: usize,
    damage_cursor: usize,
    tracked: BTreeMap<(ObjectId, usize), Tracked>,
    /// The player whose view it is: the effects of what is fogged or shrouded to them are skipped.
    pub local_player: Option<Int>,
    pub stats: EffectStats,
    /// The tracers in flight (`TracerFXNugget`) and the scorch marks on the ground
    /// (`TerrainScorchFXNugget`).
    pub tracers: Vec<LiveTracer>,
    pub scorches: Scorches,
    /// The sounds asked for since the app last took them (`std::mem::take`).
    pub sounds: Vec<SoundRequest>,
    /// Where the last weapon or triggered effect was played (for a camera to look at).
    pub last_fx: Option<Coord3D>,
    /// The water a flood wave has pushed over the ground (`WaveGuideUpdate`).
    pub flood: crate::flood_water::FloodWater,
    /// The wave front's spray systems of each wave guide: `WaveSpray01`, `02` and `03` per point.
    wave_sprays: BTreeMap<ObjectId, Vec<[Option<u32>; 3]>>,
    /// A wave reached the end of its path: the radar's terrain is to be read again
    /// (`TheRadar->refreshTerrain`). The app takes it with `std::mem::take`.
    pub radar_refresh: bool,
    /// The announcer's lines the logic asked for (`TheEva->setShouldPlay`) since the app last
    /// took them with `std::mem::take`.
    pub eva: Vec<&'static str>,
    /// The drawables the logic asked to flash (`Drawable::flashAsSelected`), until the app takes
    /// them with `std::mem::take`.
    pub flashes: Vec<(ObjectId, Option<[Real; 3]>)>,
    /// `(user, target)` of the captures that flashed their building (`SpecialAbilityUpdate`), until
    /// the app takes them with `std::mem::take`.
    pub capture_flashes: Vec<(ObjectId, ObjectId)>,
}

/// The ground and the shroud as the particle systems ask for them.
struct SimHost<'a> {
    sim: &'a SimContext,
    player: Option<Int>,
}

impl SimHost<'_> {
    fn attached(&self, id: u32) -> Option<AttachedState> {
        let world = &self.sim.world;
        let slot = world.objects.slot_by_id(ObjectId(id as i32))?;
        let rec = world.objects.get(slot)?;
        Some(AttachedState {
            transform: *rec.thing.get_transform_matrix(),
            position: *rec.thing.get_position(),
            shrouded: self
                .player
                .is_some_and(|p| {
                    !matches!(
                        self.sim.object_shroud_status(slot, p),
                        ObjectShroud::Clear | ObjectShroud::PartialClear
                    )
                }),
        })
    }
}

impl ParticleHost for SimHost<'_> {
    fn ground_height(&self, x: Real, y: Real) -> Real {
        self.sim.terrain.get_ground_height(x, y, None)
    }
    fn drawable(&self, id: u32) -> Option<AttachedState> {
        self.attached(id)
    }
    fn object(&self, id: u32, _local_player_index: Int) -> Option<AttachedState> {
        self.attached(id)
    }
}

/// The calls of the nuggets that are not particles: tracers and scorches are kept, sounds are
/// queued, the rest is dropped (see the module comment).
struct DroppedFx<'a> {
    sim: &'a SimContext,
    frame: UnsignedInt,
    tracers: &'a mut Vec<LiveTracer>,
    scorches: &'a mut Scorches,
    sounds: &'a mut Vec<SoundRequest>,
}

impl FxHost for DroppedFx<'_> {
    fn play_sound(&mut self, name: &str, position: Option<&Coord3D>, player_index: Option<Int>) {
        if !name.is_empty() {
            self.sounds.push(SoundRequest {
                name: name.to_owned(),
                position: position.copied(),
                object: None,
                player_index,
                loop_frames: 0,
            });
        }
    }
    fn create_tracer(&mut self, request: &TracerRequest) {
        self.tracers.push(LiveTracer {
            request: request.clone(),
            born: self.frame,
        });
    }
    fn create_light_pulse(
        &mut self,
        _: &Coord3D,
        _: &RGBColor,
        _: Real,
        _: Real,
        _: UnsignedInt,
        _: UnsignedInt,
    ) {
    }
    fn shake_view(&mut self, _: &Coord3D, _: Int) {}
    fn add_scorch(&mut self, pos: &Coord3D, radius: Real, scorch: Int) {
        self.scorches.add([pos.x, pos.y, pos.z], radius, scorch);
    }
    fn layer_height(&self, pos: &Coord3D) -> Real {
        self.sim.terrain.get_ground_height(pos.x, pos.y, None)
    }
}

fn record(sim: &SimContext, id: ObjectId) -> Option<&ObjectRecord> {
    let world = &sim.world;
    world
        .objects
        .slot_by_id(id)
        .and_then(|s| world.objects.get(s))
}

fn fx_object(sim: &SimContext, rec: &ObjectRecord) -> FxObject {
    FxObject {
        id: rec.id.0 as u32,
        position: *rec.thing.get_position(),
        transform: *rec.thing.get_transform_matrix(),
        bounding_circle_radius: rec.geometry.get_bounding_circle_radius(),
        player_index: sim.player_of_team(rec.team_id).map_or(0, |p| p.index),
    }
}

/// `FXList::doFXPos`'s shroud test.
fn position_clear(sim: &SimContext, player: Option<Int>, pos: &Coord3D) -> bool {
    use zh_logic::spatial::partition_manager::CellShroudStatus;
    player.is_none_or(|p| sim.world.partition.shroud_status_at(p, pos) == CellShroudStatus::Clear)
}

impl LiveEffects {
    /// `templates` and `fx_lists` are the client INI stores (`ClientIni::particle_systems`,
    /// `fx_lists`).
    pub fn new(
        templates: &BTreeMap<String, ParticleSystemTemplate>,
        fx_lists: &BTreeMap<String, FxList>,
        settings: ParticleSettings,
        events: EventQueue,
    ) -> Self {
        let mut particles = ParticleSystemManager::new();
        particles.settings = settings;
        for (name, t) in templates {
            particles.add_template(name, t.clone());
        }
        LiveEffects {
            particles,
            fx_lists: fx_lists.clone(),
            events,
            fx_cursor: 0,
            damage_cursor: 0,
            tracked: BTreeMap::new(),
            local_player: None,
            stats: EffectStats::default(),
            tracers: Vec::new(),
            scorches: Scorches::default(),
            sounds: Vec::new(),
            last_fx: None,
            flood: crate::flood_water::FloodWater::default(),
            wave_sprays: BTreeMap::new(),
            radar_refresh: false,
            eva: Vec::new(),
            flashes: Vec::new(),
            capture_flashes: Vec::new(),
        }
    }

    /// The logic's event logs were drained after this frame (`SimWorld::drain_client_events`):
    /// they start empty again, so the cursors into them start at 0.
    pub fn events_drained(&mut self) {
        self.fx_cursor = 0;
        self.damage_cursor = 0;
    }

    /// A different game replaces the one these effects followed (a saved game was loaded): every
    /// system, particle, tracer, scorch, pending sound and flood is dropped, and the cursors into
    /// the logic's logs start at 0, so the new game's first effects are played. The templates,
    /// the FX lists and the event queue stay.
    pub fn reset_for_new_game(&mut self) {
        self.particles.reset();
        self.events.drain();
        self.events_drained();
        self.tracked.clear();
        self.tracers.clear();
        self.scorches = Scorches::default();
        self.sounds.clear();
        self.last_fx = None;
        self.flood = crate::flood_water::FloodWater::default();
        self.wave_sprays.clear();
        self.radar_refresh = false;
        self.eva.clear();
    }

    /// One system of `name` made now, at `position` (world, or the guide's local space when
    /// attached to it).
    fn wave_system(
        &mut self,
        name: &str,
        position: &Coord3D,
        attach: Option<ObjectId>,
    ) -> Option<u32> {
        let id = self.particles.create_particle_system(name, true)?;
        if let Some(s) = self.particles.system_mut(id) {
            s.set_position(position);
            if let Some(g) = attach {
                s.attach_to_object(g.0 as u32);
            }
        }
        Some(id)
    }

    /// What `WaveGuideUpdate` shows and plays (see [`WaveEvent`]).
    fn wave_event(&mut self, sim: &SimContext, frame: UnsignedInt, guide: ObjectId, event: WaveEvent) {
        let at = record(sim, guide).map(|r| *r.thing.get_position());
        match event {
            WaveEvent::LoopingSound(name) | WaveEvent::RandomSplashSound(name) => {
                if !name.is_empty() {
                    self.sounds.push(SoundRequest {
                        name,
                        position: at,
                        object: Some(guide),
                        player_index: None,
                        loop_frames: 0,
                    });
                }
            }
            WaveEvent::Sprays(points) => {
                let mut all = Vec::with_capacity(points.len());
                for (i, p) in points.iter().enumerate() {
                    let a = self.wave_system("WaveSpray01", p, Some(guide));
                    let b = self.wave_system("WaveSpray02", p, Some(guide));
                    let c = if i % 5 == 0 {
                        self.wave_system("WaveSpray03", p, Some(guide))
                    } else {
                        None
                    };
                    all.push([a, b, c]);
                }
                self.wave_sprays.insert(guide, all);
            }
            WaveEvent::ShapeHeights {
                points,
                preferred_height,
            } => {
                // `doShapeEffects`: the sprays stay just above the ground while it is under the
                // water's height.
                let Some(systems) = self.wave_sprays.get(&guide) else {
                    return;
                };
                for (p, ids) in points.iter().zip(systems) {
                    if p.z < preferred_height {
                        for id in ids.iter().flatten() {
                            if let Some(s) = self.particles.system_mut(*id) {
                                let mut pos = s.position();
                                pos.z = p.z;
                                s.set_position(&pos);
                            }
                        }
                    }
                }
            }
            WaveEvent::WaterVelocity {
                x,
                y,
                preferred_height,
            } => self.flood.add(x, y, preferred_height, frame),
            WaveEvent::ShoreSplash { right, position } => {
                let name = if right {
                    "WaveSplashRight01"
                } else {
                    "WaveSplashLeft01"
                };
                self.wave_system(name, &position, None);
            }
            WaveEvent::WaveHit { position } => {
                self.wave_system("WaveHit01", &position, Some(guide));
            }
            WaveEvent::BridgeFlooded {
                position,
                particle,
                particle_angle,
            } => {
                if let Some(name) = particle {
                    if let Some(id) = self.particles.create_particle_system(&name, true) {
                        if let Some(s) = self.particles.system_mut(id) {
                            s.rotate_local_transform_z(particle_angle);
                            s.set_position(&position);
                        }
                    }
                }
            }
            WaveEvent::Finished { transform } => {
                if let Some(id) = self.particles.create_particle_system("WaveSplash01", true) {
                    if let Some(s) = self.particles.system_mut(id) {
                        s.set_local_transform(&transform);
                    }
                }
                for id in self.wave_sprays.remove(&guide).into_iter().flatten().flatten().flatten() {
                    self.particles.destroy_system(id);
                }
                self.radar_refresh = true;
            }
        }
    }

    /// One client frame after logic frame `frame` and after [`LiveClient::update`].
    pub fn update(
        &mut self,
        sim: &SimContext,
        client: &LiveClient,
        assets: &mut ModelAssets,
        frame: UnsignedInt,
    ) {
        self.particles.frame = frame;
        self.tracers.retain(|t| t.alive(frame));
        let ctx = FxContext { logic_frame: frame };
        let player = self.local_player;

        // Weapon fire.
        for event in self.events.drain() {
            let ClientEvent::WeaponFire {
                source,
                weapon,
                victim_pos,
                is_detonation,
            } = event
            else {
                match event {
                    ClientEvent::WaveGuide { guide, event } => {
                        self.wave_event(sim, frame, guide, event)
                    }
                    ClientEvent::Flash { id, color } => self.flashes.push((id, color)),
                    ClientEvent::CaptureFlash { source, target } => {
                        self.capture_flashes.push((source, target))
                    }
                    ClientEvent::Eva(message) => self.eva.push(message),
                    ClientEvent::WeaponFire { .. } => {}
                }
                continue;
            };
            let Some(rec) = record(sim, source) else {
                continue;
            };
            let Some(t) = sim.rules.weapon_store.find_weapon_template(&weapon) else {
                continue;
            };
            // `FiringTracker::shotFired`: the weapon's fire sound follows the shooter.
            if !is_detonation && !t.fire_sound.is_empty() {
                self.sounds.push(SoundRequest {
                    name: t.fire_sound.clone(),
                    position: Some(*rec.thing.get_position()),
                    object: Some(source),
                    player_index: sim.player_of_team(rec.team_id).map(|p| p.index),
                    loop_frames: t.fire_sound_loop_time,
                });
            }
            let vet = rec.experience_tracker.get_veterancy_level() as usize;
            let name = if is_detonation {
                &t.projectile_detonation_fx[vet]
            } else {
                &t.fire_fx[vet]
            };
            let Some(list) = self.list(name) else {
                continue;
            };
            let pos = if t.is_contact_weapon() != FALSE {
                victim_pos
            } else {
                *rec.thing.get_position()
            };
            if !position_clear(sim, player, &pos) {
                continue;
            }
            let mtx = *rec.thing.get_transform_matrix();
            let mut env = DroppedFx { sim, frame, tracers: &mut self.tracers, scorches: &mut self.scorches, sounds: &mut self.sounds };
            for n in &list.nuggets {
                do_fx_pos(
                    n,
                    &mut self.particles,
                    &mut env,
                    &ctx,
                    Some(&pos),
                    Some(&mtx),
                    t.weapon_speed,
                    Some(&victim_pos),
                    t.primary_damage_radius,
                );
            }
            self.last_fx = Some(pos);
            if is_detonation {
                self.stats.detonation += 1;
            } else {
                self.stats.weapon_fire += 1;
            }
        }

        // `FXList::doFXPos` calls of the logic.
        let triggered = &sim.world.triggered_fx_lists;
        for (name, pos) in triggered.iter().skip(self.fx_cursor) {
            let Some(list) = self.fx_lists.get(name) else {
                self.stats.missing_lists.insert(name.clone());
                continue;
            };
            if !position_clear(sim, player, pos) {
                continue;
            }
            let mut env = DroppedFx { sim, frame, tracers: &mut self.tracers, scorches: &mut self.scorches, sounds: &mut self.sounds };
            for n in &list.nuggets {
                do_fx_pos(
                    n,
                    &mut self.particles,
                    &mut env,
                    &ctx,
                    Some(pos),
                    None,
                    0.0,
                    None,
                    0.0,
                );
            }
            self.stats.triggered += 1;
            self.last_fx = Some(*pos);
        }
        self.fx_cursor = triggered.len();

        // `ActiveBody::doDamageFX`.
        let damage = &sim.world.triggered_damage_fx;
        for (name, damage_type, amount, source, victim) in damage.iter().skip(self.damage_cursor) {
            let rules = &sim.rules;
            let Some(dfx) = rules
                .name_keys
                .lookup_key(name)
                .and_then(|k| rules.damage_fx_store.find_damage_fx(k))
            else {
                continue;
            };
            let (Some(victim_rec), source_rec) = (record(sim, *victim), record(sim, *source))
            else {
                continue;
            };
            let vet = source_rec.map(|r| r.experience_tracker.get_veterancy_level());
            let Some(key) = dfx.get_damage_fx_list(*damage_type, *amount, vet) else {
                continue;
            };
            let list_name = rules.name_keys.key_to_name(key);
            let Some(list) = self.fx_lists.get(list_name) else {
                self.stats.missing_lists.insert(list_name.to_owned());
                continue;
            };
            // `doFXObj`: nothing when the victim is fogged or shrouded.
            let obscured = player.is_some_and(|p| {
                sim.world
                    .objects
                    .slot_by_id(*victim)
                    .is_some_and(|s| {
                        !matches!(
                            sim.object_shroud_status(s, p),
                            ObjectShroud::Clear | ObjectShroud::PartialClear
                        )
                    })
            });
            if obscured {
                continue;
            }
            let primary = fx_object(sim, victim_rec);
            let secondary = source_rec.map(|r| fx_object(sim, r));
            let mut env = DroppedFx { sim, frame, tracers: &mut self.tracers, scorches: &mut self.scorches, sounds: &mut self.sounds };
            for n in &list.nuggets {
                do_fx_obj(
                    n,
                    &mut self.particles,
                    &mut env,
                    &ctx,
                    Some(&primary),
                    secondary.as_ref(),
                );
            }
            self.stats.damage += 1;
        }
        self.damage_cursor = damage.len();

        self.update_model_systems(sim, client, assets);
        self.flood.expire(frame);

        let host = SimHost { sim, player };
        self.particles.update(&host);
        self.particles.draw(1.0, &host);
    }

    fn list(&mut self, name: &str) -> Option<FxList> {
        if name.is_empty() || name.eq_ignore_ascii_case("None") {
            return None;
        }
        let found = self.fx_lists.get(name).cloned();
        if found.is_none() {
            self.stats.missing_lists.insert(name.to_owned());
        }
        found
    }

    /// `AnimatedParticleSysBoneClientUpdate::clientUpdate` for the drawables that have the module:
    /// `W3DModelDraw::updateBonesForClientParticleSystems` puts each bone system of each draw
    /// module on its bone as the animation has it now. The reference sets the position and the
    /// turn about z and then replaces the whole local transform with the bone's world transform
    /// (so that is all this does), and the system stops following its parent. Returns the
    /// systems moved.
    pub fn update_animated_bone_systems(
        &mut self,
        sim: &SimContext,
        client: &LiveClient,
        assets: &mut ModelAssets,
    ) -> usize {
        let mut moved = 0;
        for d in client.drawables().iter() {
            if !d.has_animated_bone_updates() {
                continue;
            }
            for index in 0..d.modules.len() {
                let Some(t) = self.tracked.get(&(d.object, index)) else {
                    continue;
                };
                let pairs: Vec<(u32, String)> =
                    t.systems.iter().copied().zip(t.bones.iter().cloned()).collect();
                for (id, bone) in pairs {
                    // The root is bone 0 in the reference, which it leaves alone.
                    let Some(m) = client.module_bone_transform(sim, d.object, index, &bone, assets)
                    else {
                        continue;
                    };
                    if let Some(system) = self.particles.system_mut(id) {
                        system.set_local_transform(&zh_common::math::Matrix3D { rows: m.0 });
                        system.skip_parent_xfrm = true;
                        moved += 1;
                    }
                }
            }
        }
        moved
    }

    /// The `ParticleSysBone` systems of each module's current state: made on entering the
    /// state, destroyed on leaving it or when the drawable goes.
    fn update_model_systems(
        &mut self,
        sim: &SimContext,
        client: &LiveClient,
        assets: &mut ModelAssets,
    ) {
        let mut live: BTreeSet<(ObjectId, usize)> = BTreeSet::new();
        for d in client.drawables().iter() {
            let Some(rec) = record(sim, d.object) else {
                continue;
            };
            let template = rec.thing.get_template(&sim.rules.thing_factory);
            let scale = template.get_asset_scale();
            let specs: Vec<&ModelDrawSpec> =
                draw_specs(&sim.rules, template).map(|(_, s)| s).collect();
            for (index, (module, spec)) in d.modules.iter().zip(&specs).enumerate() {
                let Some(cur) = module.state.cur() else {
                    continue;
                };
                let key = (d.object, index);
                live.insert(key);
                if self.tracked.get(&key).is_some_and(|t| t.state == cur) {
                    continue;
                }
                if let Some(old) = self.tracked.remove(&key) {
                    for id in old.systems {
                        self.particles.destroy_system(id);
                    }
                }
                let info = spec.state(cur);
                let mut systems = Vec::new();
                let mut bones = Vec::new();
                for (bone, system) in &info.particle_bones {
                    let Some(id) = self.particles.create_particle_system(system, true) else {
                        continue;
                    };
                    // The bone at rest in model space: its place and heading about z.
                    let rest = (!info.model_name.is_empty())
                        .then(|| {
                            pose_model(
                                assets,
                                &info.model_name,
                                None,
                                &PoseMatrix::IDENTITY,
                                scale,
                                &[],
                            )
                        })
                        .flatten()
                        .and_then(|p| p.bone_transform(bone));
                    let (pos, rotation) = rest.map_or((Coord3D::new(0.0, 0.0, 0.0), 0.0), |m| {
                        (
                            Coord3D::new(m.0[0][3], m.0[1][3], m.0[2][3]),
                            m.0[1][0].atan2(m.0[0][0]), // determinism-ok: client-only placement
                        )
                    });
                    if let Some(s) = self.particles.system_mut(id) {
                        s.set_position(&pos);
                        s.rotate_local_transform_z(rotation);
                        s.attach_to_drawable(d.object.0 as u32);
                    }
                    systems.push(id);
                    bones.push(bone.clone());
                    self.stats.model_systems += 1;
                }
                self.tracked.insert(
                    key,
                    Tracked {
                        state: cur,
                        systems,
                        bones,
                    },
                );
            }
        }
        let gone: Vec<_> = self
            .tracked
            .keys()
            .filter(|k| !live.contains(k))
            .copied()
            .collect();
        for key in gone {
            if let Some(old) = self.tracked.remove(&key) {
                for id in old.systems {
                    self.particles.destroy_system(id);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zh_common::ini::{IniLoadType, IniReader};

    #[test]
    fn a_capture_flash_of_an_ability_reaches_the_queue_with_its_user_and_target() {
        use zh_logic::modules::update::special_ability_update::AbilityFeedback;
        let queue = EventQueue::new();
        let mut sink = queue.sink();
        sink.on_special_ability_feedback(ObjectId(3), &AbilityFeedback::CaptureFlash(ObjectId(9)));
        sink.on_special_ability_feedback(ObjectId(3), &AbilityFeedback::EvaCashStolen);
        assert_eq!(
            queue.drain(),
            vec![
                ClientEvent::CaptureFlash {
                    source: ObjectId(3),
                    target: ObjectId(9)
                },
                ClientEvent::Eva("CASHSTOLEN"),
            ]
        );
    }

    #[test]
    fn the_stolen_building_warnings_of_both_ability_branches_reach_the_queue() {
        // `SpecialAbilityUpdate.cpp:1035` (the infantry capture) and `:1070` (the Black Lotus
        // capture) say the same line; the ability's own `EvaBuildingStolen` is the other one.
        use zh_logic::modules::update::special_ability_update::AbilityFeedback;
        let queue = EventQueue::new();
        let mut sink = queue.sink();
        sink.on_special_ability_feedback(ObjectId(3), &AbilityFeedback::EvaBuildingBeingStolen);
        sink.on_special_ability_feedback(ObjectId(4), &AbilityFeedback::EvaBuildingBeingStolen);
        sink.on_special_ability_feedback(ObjectId(4), &AbilityFeedback::EvaBuildingStolen);
        assert_eq!(
            queue.drain(),
            vec![
                ClientEvent::Eva("BUILDINGBEINGSTOLEN"),
                ClientEvent::Eva("BUILDINGBEINGSTOLEN"),
                ClientEvent::Eva("BUILDINGSTOLEN"),
            ]
        );
    }

    #[test]
    fn a_drawable_flash_the_logic_asks_for_reaches_the_queue_with_its_colour() {
        let queue = EventQueue::new();
        let mut sink = queue.sink();
        sink.on_drawable_flash(ObjectId(7), None);
        sink.on_drawable_flash(ObjectId(8), Some([1.0, 1.0, 1.0]));
        assert_eq!(
            queue.drain(),
            vec![
                ClientEvent::Flash {
                    id: ObjectId(7),
                    color: None
                },
                ClientEvent::Flash {
                    id: ObjectId(8),
                    color: Some([1.0, 1.0, 1.0])
                },
            ]
        );
    }

    #[test]
    fn particle_sys_bones_of_a_state_are_read_and_copied_from_the_default() {
        let text = "DefaultConditionState\n Model = A\n ParticleSysBone = Smoke01 Dust\nEnd\n\
                    ConditionState = DAMAGED\n Model = B\n ParticleSysBone = Fire02 FireSmall\nEnd\nEnd\n";
        let mut ini = IniReader::new("t.ini", text.as_bytes(), IniLoadType::Overwrite);
        let spec = ModelDrawSpec::parse(&mut ini).expect("spec");
        let bones = |i: usize| spec.state(StateId::Condition(i)).particle_bones.clone();
        assert_eq!(bones(0), vec![("smoke01".to_owned(), "Dust".to_owned())]);
        // A state copies the default's, then adds its own, as the reference's copy does.
        assert_eq!(
            bones(1),
            vec![
                ("smoke01".to_owned(), "Dust".to_owned()),
                ("fire02".to_owned(), "FireSmall".to_owned())
            ]
        );
    }

    /// Effects that follow a game, with one empty FX list `FX_A`, and a sim that triggered it
    /// `n` times.
    fn effects_and_sim(n: usize) -> (LiveEffects, SimContext) {
        let mut lists = BTreeMap::new();
        lists.insert("FX_A".to_owned(), FxList::default());
        let effects = LiveEffects::new(
            &BTreeMap::new(),
            &lists,
            ParticleSettings::default(),
            EventQueue::new(),
        );
        (effects, sim_with_fx(n))
    }

    fn sim_with_fx(n: usize) -> SimContext {
        use zh_logic::sim::SimApi;
        let mut sim = SimContext::default();
        for _ in 0..n {
            sim.trigger_fx_list("FX_A", &Coord3D::new(1.0, 2.0, 0.0));
        }
        sim
    }

    fn step(effects: &mut LiveEffects, sim: &SimContext) {
        let mut assets = ModelAssets::new(|_: &str| None);
        effects.update(sim, &LiveClient::default(), &mut assets, sim.world.frame);
    }

    #[test]
    fn an_effect_triggered_after_a_saved_game_is_loaded_is_played() {
        let (mut effects, old) = effects_and_sim(3);
        step(&mut effects, &old);
        assert_eq!(effects.stats.triggered, 3);

        // The loaded game's log starts empty and is shorter than what the effects had read.
        let new = sim_with_fx(1);
        step(&mut effects, &new);
        assert_eq!(effects.stats.triggered, 3, "the old cursor drops the new effect");

        effects.reset_for_new_game();
        step(&mut effects, &new);
        assert_eq!(effects.stats.triggered, 4, "after the reset the new game's effect plays");
    }

    #[test]
    fn effects_after_the_logic_logs_are_drained_are_played() {
        use zh_logic::sim::SimApi;
        let (mut effects, mut sim) = effects_and_sim(3);
        step(&mut effects, &sim);
        sim.world.drain_client_events();
        effects.events_drained();
        assert_eq!(sim.world.client_event_count(), 0);
        sim.trigger_fx_list("FX_A", &Coord3D::new(0.0, 0.0, 0.0));
        step(&mut effects, &sim);
        assert_eq!(effects.stats.triggered, 4);
    }

    #[test]
    fn the_sink_keeps_weapon_fire_for_the_client() {
        let q = EventQueue::new();
        let mut sink = q.sink();
        sink.on_weapon_fire(ObjectId(7), "Gun", &Coord3D::new(1.0, 2.0, 3.0), 1);
        sink.on_object_destroyed(ObjectId(7));
        let events = q.drain();
        assert_eq!(
            events,
            vec![ClientEvent::WeaponFire {
                source: ObjectId(7),
                weapon: "Gun".into(),
                victim_pos: Coord3D::new(1.0, 2.0, 3.0),
                is_detonation: true,
            }]
        );
        assert!(q.drain().is_empty(), "drained once");
    }
}
