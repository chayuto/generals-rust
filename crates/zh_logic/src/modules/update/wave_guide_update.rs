//! `PKT-387`: `WaveGuideUpdate` (`WaveGuideUpdate.h`, `.cpp` in
//! `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Source/GameLogic/Object/Update/`): the
//! flood wave of the GLA dam mission. Once enabled it follows the waypoint path that
//! starts at `WaveGuide1`, pushes the water up along its front, topples and damages
//! what it reaches, and replaces a bridge it hits with a wrecked one (`TerrainLogic::
//! deleteBridge`).
//!
//! Packet doc: none. Tests: this module (`wave_guide_sim.rs` in `crates/zh_logic/tests`
//! runs it over a map with a path and a bridge).
//!
//! Particle systems, sounds, the water grid and the radar are client state: they go to
//! [`crate::sim::ClientSink::on_wave_guide`] as [`WaveGuideEvent`]. The saved particle
//! system ids of the wave front (`m_shapeEffects`) are therefore always 0, the invalid
//! id. `m_shapePoints` and the other arrays are saved at their full size, as the reference
//! does with `xferUser`.

use std::any::Any;

use zh_common::math::{reference_div_f32, Coord2D, Coord3D, Matrix3D};
use zh_common::types::{
    Bool, Int, NameKeyType, ObjectId, Real, UnsignedInt, UpdateSleepTime, FALSE, TRUE,
};
use zh_common::xfer::{Xfer, XferError};

use crate::arena::{ModuleContext, ObjectSlot};
use crate::combat::damage::DamageInfo;
use crate::modules::behavior::behavior_module::{xfer_module_version, UpdateScheduleTracker};
use crate::modules::module::{BehaviorModule, CommandSourceType, ModuleData, UpdateFacet};
use crate::modules::module_data::module_data;
use crate::modules::module_data::parse::{
    angle, audio, duration_real, int, particle_system, real, velocity,
};
use crate::modules::update::topple_update::{TOPPLE_OPTIONS_NO_BOUNCE, TOPPLE_OPTIONS_NO_FX};
use crate::pathfinder::pathfind_constants::PATHFIND_CELL_SIZE_F;
use crate::rules::combat_types::{DamageType, DeathType};
use crate::rules::disabled_types::DisabledType;
use crate::rules::kind_of::KindOfType;
use crate::rules::model_state::ModelConditionFlagType;
use crate::rules::object_status_types::ObjectStatusType;
use crate::sim::{SimApi, SimView, WaveGuideEvent};
use crate::terrain::TerrainLogic;

module_data! {
    /// `WaveGuideUpdateModuleData`.
    WaveGuideUpdateModuleData = "WaveGuideUpdate";
    "WaveDelay" => wave_delay: Real = 0.0, duration_real;
    "YSize" => y_size: Real = 0.0, real;
    "LinearWaveSpacing" => linear_wave_spacing: Real = 0.0, real;
    "WaveBendMagnitude" => wave_bend_magnitude: Real = 0.0, real;
    "WaterVelocity" => water_velocity: Real = 0.0, velocity;
    "PreferredHeight" => preferred_height: Real = 0.0, real;
    "ShorelineEffectDistance" => shoreline_effect_distance: Real = 0.0, real;
    "DamageRadius" => damage_radius: Real = 0.0, real;
    "DamageAmount" => damage_amount: Real = 0.0, real;
    "ToppleForce" => topple_force: Real = 0.0, real;
    "RandomSplashSound" => random_splash_sound: String = String::new(), audio;
    "RandomSplashSoundFrequency" => random_splash_sound_frequency: Int = 0, int;
    "BridgeParticle" => bridge_particle: Option<String> = None, particle_system;
    "BridgeParticleAngleFudge" => bridge_particle_angle_fudge: Real = 0.0, angle;
    "LoopingSound" => looping_sound: String = String::new(), audio;
}

/// `MAX_WAVEGUIDE_SHAPE_POINTS`.
pub const MAX_WAVEGUIDE_SHAPE_POINTS: usize = 64;
/// `MAX_SHAPE_EFFECTS`.
pub const MAX_SHAPE_EFFECTS: usize = 3;
/// `PATH_EXTRA_DISTANCE`.
const PATH_EXTRA_DISTANCE: Real = 10.0 * PATHFIND_CELL_SIZE_F;
/// `LOGICFRAMES_PER_SECOND`.
const LOGICFRAMES_PER_SECOND: Real = 30.0;

/// `WaveGuideUpdate`.
#[derive(Clone)]
pub struct WaveGuideUpdate {
    pub data: WaveGuideUpdateModuleData,
    pub schedule: UpdateScheduleTracker,
    /// `m_activeFrame`.
    pub active_frame: UnsignedInt,
    /// `m_needDisable`.
    pub need_disable: Bool,
    /// `m_initialized`.
    pub initialized: Bool,
    /// `m_shapePoints`: the front of the wave in object space.
    pub shape_points: [Coord3D; MAX_WAVEGUIDE_SHAPE_POINTS],
    /// `m_transformedShapePoints`: the same in the world.
    pub transformed_shape_points: [Coord3D; MAX_WAVEGUIDE_SHAPE_POINTS],
    /// `m_shapePointCount`.
    pub shape_point_count: Int,
    /// `m_splashSoundFrame`.
    pub splash_sound_frame: UnsignedInt,
    /// `m_finalDestination`.
    pub final_destination: Coord3D,
}

/// What the waypoint path of the wave looks like to `startMoving`.
#[derive(Debug, Clone, PartialEq)]
enum PathScan {
    /// No waypoint named `WaveGuide1`: the wave is initialised and never moves.
    NoPath,
    /// A node with several links, or no link at the first node: `startMoving` fails.
    Invalid,
    Path {
        /// The id and place of `WaveGuide1`.
        start: (UnsignedInt, Coord3D),
        /// The place of its first link.
        next: Coord3D,
        /// The place of the last node.
        last: Coord3D,
    },
}

/// The checks of `startMoving` over the path, which are made before anything is
/// changed. The loop of the reference follows links without bound; this one stops
/// after one pass over all the waypoints.
fn scan_path(terrain: &TerrainLogic, final_destination: &mut Coord3D) -> PathScan {
    let Some(first) = terrain.waypoint_by_name("WaveGuide1") else {
        return PathScan::NoPath;
    };
    let limit = terrain.waypoints().count() + 1;
    let mut verify = Some(first);
    let mut steps = 0;
    while let Some(w) = verify {
        if terrain.waypoint_links(w).count() > 1 {
            return PathScan::Invalid;
        }
        *final_destination = w.location;
        verify = terrain.waypoint_links(w).next();
        steps += 1;
        if steps > limit {
            break;
        }
    }
    let Some(next) = terrain.waypoint_links(first).next() else {
        return PathScan::Invalid;
    };
    PathScan::Path {
        start: (first.id, first.location),
        next: next.location,
        last: *final_destination,
    }
}

fn position_of(sim: &dyn SimView, slot: ObjectSlot) -> Coord3D {
    sim.object(slot)
        .map_or_else(Coord3D::default, |o| *o.thing.get_position())
}

fn transform_of(sim: &dyn SimView, slot: ObjectSlot) -> Matrix3D {
    sim.object(slot)
        .map_or_else(Matrix3D::identity, |o| *o.thing.get_transform_matrix())
}

fn ground_height(sim: &dyn SimView, x: Real, y: Real) -> Real {
    sim.terrain().get_ground_height(x, y, None)
}

impl WaveGuideUpdate {
    pub fn new(data: WaveGuideUpdateModuleData) -> Self {
        Self {
            data,
            schedule: UpdateScheduleTracker::new(),
            active_frame: 0,
            need_disable: TRUE,
            initialized: FALSE,
            shape_points: [Coord3D::default(); MAX_WAVEGUIDE_SHAPE_POINTS],
            transformed_shape_points: [Coord3D::default(); MAX_WAVEGUIDE_SHAPE_POINTS],
            shape_point_count: 0,
            splash_sound_frame: 0,
            final_destination: Coord3D::default(),
        }
    }

    fn count(&self) -> usize {
        self.shape_point_count
            .clamp(0, MAX_WAVEGUIDE_SHAPE_POINTS as Int) as usize
    }

    /// `startMoving`: false when the path cannot be followed.
    fn start_moving(&mut self, sim: &mut dyn SimApi, owner: ObjectSlot) -> Bool {
        let id = sim.object(owner).map_or(ObjectId::INVALID, |o| o.id);
        sim.client().on_wave_guide(
            id,
            &WaveGuideEvent::LoopingSound {
                sound: &self.data.looping_sound,
            },
        );
        let scan = match sim.terrain().terrain_logic() {
            Some(terrain) => scan_path(terrain, &mut self.final_destination),
            None => PathScan::NoPath,
        };
        let (start, next) = match scan {
            PathScan::NoPath => return TRUE,
            PathScan::Invalid => return FALSE,
            PathScan::Path { start, next, .. } => (start, next),
        };
        // Orient the guide along the first leg.
        let v = Coord2D {
            x: next.x - start.1.x,
            y: next.y - start.1.y,
        };
        sim.set_object_orientation(owner, v.to_angle());
        if sim.object_has_ai(owner) != FALSE {
            // Move to the first waypoint on the ground, then follow the path.
            let pos = Coord3D {
                x: start.1.x,
                y: start.1.y,
                z: ground_height(sim, start.1.x, start.1.y),
            };
            sim.set_object_position(owner, &pos);
            sim.ai_follow_waypoint_path(owner, start.0, CommandSourceType::FromAi);
            // Neither stop nor slow down at the waypoints between.
            sim.ai_set_path_extra_distance(owner, PATH_EXTRA_DISTANCE);
        }
        TRUE
    }

    /// `computeWaveShapePoints`.
    fn compute_wave_shape_points(&mut self) {
        let half_y = (self.data.y_size / 2.0) as Int;
        let mut y = -half_y;
        while y < half_y {
            if self.shape_point_count >= MAX_WAVEGUIDE_SHAPE_POINTS as Int {
                break;
            }
            let i = self.shape_point_count as usize;
            // A bend is a parabola `x = -y^2 / bend`; none is a straight line.
            self.shape_points[i].x = if self.data.wave_bend_magnitude != 0.0 {
                reference_div_f32(-(y.wrapping_mul(y)) as Real, self.data.wave_bend_magnitude)
            } else {
                0.0
            };
            self.shape_points[i].y = y as Real;
            self.shape_points[i].z = 0.0;
            self.shape_point_count += 1;
            y = (y as Real + self.data.linear_wave_spacing) as Int;
        }
    }

    /// `initWaveGuide`: false when the wave cannot begin.
    fn init_wave_guide(&mut self, sim: &mut dyn SimApi, owner: ObjectSlot) -> Bool {
        if self.start_moving(sim, owner) == FALSE {
            return FALSE;
        }
        self.compute_wave_shape_points();
        let id = sim.object(owner).map_or(ObjectId::INVALID, |o| o.id);
        let count = self.count();
        sim.client().on_wave_guide(
            id,
            &WaveGuideEvent::Sprays {
                points: &self.shape_points[..count],
            },
        );
        TRUE
    }

    /// `transformWaveShape`: the shape in the world, on the ground.
    fn transform_wave_shape(&mut self, sim: &dyn SimView, owner: ObjectSlot) {
        let m = transform_of(sim, owner);
        for i in 0..self.count() {
            let mut p = Matrix3D::transform_vector(&m, &self.shape_points[i]);
            p.z = ground_height(sim, p.x, p.y);
            self.transformed_shape_points[i] = p;
        }
    }

    /// `doShoreEffects`: where the ground under the points just behind the front crosses
    /// the preferred height, a splash.
    fn do_shore_effects(&self, sim: &mut dyn SimApi, owner: ObjectSlot, id: ObjectId) {
        if sim.frame() & 1 != 0 {
            return;
        }
        let m = transform_of(sim, owner);
        let count = self.count();
        let mut points = [Coord3D::default(); MAX_WAVEGUIDE_SHAPE_POINTS];
        for i in 0..count {
            let behind = Coord3D {
                x: self.shape_points[i].x - self.data.shoreline_effect_distance,
                y: self.shape_points[i].y,
                z: self.shape_points[i].z,
            };
            points[i] = Matrix3D::transform_vector(&m, &behind);
        }
        let mut under_water = TRUE;
        for i in 0..count {
            let point = points[i];
            let terrain_z = ground_height(sim, point.x, point.y);
            if terrain_z > self.data.preferred_height {
                if under_water == TRUE && i != 0 {
                    // The previous point is on the water.
                    sim.client().on_wave_guide(
                        id,
                        &WaveGuideEvent::ShoreSplash {
                            right: TRUE,
                            position: points[i - 1],
                        },
                    );
                }
                under_water = FALSE;
            } else {
                if under_water == FALSE && i != 0 {
                    sim.client().on_wave_guide(
                        id,
                        &WaveGuideEvent::ShoreSplash {
                            right: FALSE,
                            position: point,
                        },
                    );
                }
                under_water = TRUE;
            }
        }
    }

    /// `doDamage`: topples and damages what the front of the wave reaches, and breaks a
    /// bridge.
    fn do_damage(&mut self, sim: &mut dyn SimApi, owner: ObjectSlot, id: ObjectId) {
        for i in 0..self.count() {
            let at = self.transformed_shape_points[i];
            for obj in sim.find_objects_in_range(&at, self.data.damage_radius) {
                if sim.object(obj).is_none() {
                    continue;
                }
                if sim.object_is_kind_of(obj, KindOfType::WaveGuide) != FALSE {
                    continue;
                }
                if sim.object_is_kind_of(obj, KindOfType::BridgeTower) != FALSE {
                    continue;
                }
                let obj_pos = position_of(sim, obj);
                let is_bridge = sim.object_is_kind_of(obj, KindOfType::Bridge) != FALSE;
                // Only what is under the water, except a bridge.
                if obj_pos.z > self.data.preferred_height && !is_bridge {
                    continue;
                }
                // Which side of the front: the dot product, as the reference computes it
                // (with the wave's position, not a normal).
                let mut v = Coord3D {
                    x: obj_pos.x - at.x,
                    y: obj_pos.y - at.y,
                    z: 0.0,
                };
                v.normalize();
                let side = v.x * at.x + v.y * at.y + v.z * at.z;
                if side >= 0.0 {
                    continue;
                }
                let wet = sim
                    .object(obj)
                    .is_some_and(|o| o.status.test(ObjectStatusType::Wet.as_i32()) != FALSE);
                if wet {
                    continue;
                }
                let hit = Coord3D {
                    x: self.shape_points[i].x,
                    y: self.shape_points[i].y,
                    z: obj_pos.z,
                };
                sim.client()
                    .on_wave_guide(id, &WaveGuideEvent::WaveHit { position: hit });
                // Wet things are not hit again.
                sim.set_status(obj, ObjectStatusType::Wet);

                let topple = Coord3D {
                    x: obj_pos.x - at.x,
                    y: obj_pos.y - at.y,
                    z: 0.0,
                };
                sim.topple_object(
                    obj,
                    &topple,
                    self.data.topple_force,
                    TOPPLE_OPTIONS_NO_BOUNCE | TOPPLE_OPTIONS_NO_FX,
                );

                let mut damage = DamageInfo::default();
                damage.input.damage_type = DamageType::Water;
                damage.input.death_type = DeathType::Flooded;
                damage.input.source_id = id;
                damage.input.amount = self.data.damage_amount;
                sim.attempt_damage(obj, &mut damage);

                if sim.object_has_drawable(obj) != FALSE {
                    sim.set_model_condition_state(obj, ModelConditionFlagType::Flooded);
                }

                if is_bridge {
                    self.flood_bridge(sim, id, obj);
                }
            }
        }
        let _ = owner;
    }

    /// The bridge half of `doDamage`: a wrecked bridge in its place, and the real one
    /// deleted from the terrain.
    fn flood_bridge(&self, sim: &mut dyn SimApi, id: ObjectId, bridge_obj: ObjectSlot) {
        let neutral = sim.neutral_team_id();
        let team = sim.player_default_team(neutral);
        let Some(new_bridge) = sim.new_object_from_template("WaterWaveBridge", team) else {
            return;
        };
        let pos = position_of(sim, bridge_obj);
        let old_bridge = sim.find_bridge_at(&pos);
        let mut angle = 0.0;
        if let Some(old) = &old_bridge {
            let v = Coord2D {
                x: old.geometry.to.x - old.geometry.from.x,
                y: old.geometry.to.y - old.geometry.from.y,
            };
            angle = v.to_angle();
        }
        sim.set_object_position(new_bridge, &pos);
        sim.set_object_orientation(new_bridge, angle);
        sim.client().on_wave_guide(
            id,
            &WaveGuideEvent::BridgeFlooded {
                position: pos,
                angle,
                particle: self.data.bridge_particle.as_deref(),
                particle_angle: angle + self.data.bridge_particle_angle_fudge,
            },
        );
        if let Some(old) = old_bridge {
            sim.delete_bridge(old.object_id);
        }
    }
}

impl UpdateFacet for WaveGuideUpdate {
    /// `WaveGuideUpdate::update`.
    fn update(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
        let owner = ctx.owner_slot;
        let Some(id) = sim.object(owner).map(|o| o.id) else {
            return UpdateSleepTime::NONE;
        };

        // Wave objects are disabled when made, and a script enables them.
        if self.need_disable != FALSE {
            self.need_disable = FALSE;
            sim.set_disabled(owner, DisabledType::Default);
            return UpdateSleepTime::NONE;
        }
        if sim.object(owner).is_some_and(|o| o.is_disabled() != FALSE) {
            return UpdateSleepTime::NONE;
        }

        let now = sim.frame();
        if self.active_frame == 0 {
            self.active_frame = now;
        }
        if (now.wrapping_sub(self.active_frame) as Real) < self.data.wave_delay {
            return UpdateSleepTime::NONE;
        }

        if self.initialized == FALSE {
            if self.init_wave_guide(sim, owner) == FALSE {
                sim.destroy_object(owner);
                return UpdateSleepTime::NONE;
            }
            self.initialized = TRUE;
        }

        // A random splash every half second.
        if (now.wrapping_sub(self.splash_sound_frame) as Real) > LOGICFRAMES_PER_SECOND / 2.0 {
            self.splash_sound_frame = now;
            if sim.rng_logic_int(1, 100) > self.data.random_splash_sound_frequency {
                sim.client().on_wave_guide(
                    id,
                    &WaveGuideEvent::RandomSplashSound {
                        sound: &self.data.random_splash_sound,
                    },
                );
            }
        }

        self.transform_wave_shape(sim, owner);

        // At the end of the path the wave is spent.
        let current = position_of(sim, owner);
        let v = Coord2D {
            x: self.final_destination.x - current.x,
            y: self.final_destination.y - current.y,
        };
        if v.x * v.x + v.y * v.y <= PATH_EXTRA_DISTANCE * PATH_EXTRA_DISTANCE {
            let transform = transform_of(sim, owner);
            sim.client()
                .on_wave_guide(id, &WaveGuideEvent::Finished { transform });
            sim.destroy_object(owner);
            return UpdateSleepTime::NONE;
        }

        let count = self.count();
        sim.client().on_wave_guide(
            id,
            &WaveGuideEvent::ShapeHeights {
                points: &self.transformed_shape_points[..count],
                preferred_height: self.data.preferred_height,
            },
        );
        for i in 0..count {
            let p = self.transformed_shape_points[i];
            sim.client().on_wave_guide(
                id,
                &WaveGuideEvent::WaterVelocity {
                    x: p.x,
                    y: p.y,
                    velocity: self.data.water_velocity,
                    preferred_height: self.data.preferred_height,
                },
            );
        }
        self.do_shore_effects(sim, owner, id);
        self.do_damage(sim, owner, id);
        UpdateSleepTime::NONE
    }
}

/// `xferUser` of an array of `Coord3D`: the raw floats.
fn xfer_points(
    xfer: &mut dyn Xfer,
    points: &mut [Coord3D; MAX_WAVEGUIDE_SHAPE_POINTS],
) -> Result<(), XferError> {
    let mut bytes = Vec::with_capacity(MAX_WAVEGUIDE_SHAPE_POINTS * 12);
    for p in points.iter() {
        for c in [p.x, p.y, p.z] {
            bytes.extend_from_slice(&c.to_le_bytes());
        }
    }
    xfer.xfer_user(&mut bytes)?;
    for (i, p) in points.iter_mut().enumerate() {
        let at = |k: usize| {
            let o = (i * 3 + k) * 4;
            Real::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]])
        };
        *p = Coord3D {
            x: at(0),
            y: at(1),
            z: at(2),
        };
    }
    Ok(())
}

impl BehaviorModule for WaveGuideUpdate {
    fn module_name_key(&self) -> NameKeyType {
        self.data.module_name_key()
    }

    fn on_object_created(&mut self, _sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.schedule.bind(ctx);
    }

    /// `UpdateModule::crc`.
    fn crc(&self, xfer: &mut dyn Xfer) {
        self.schedule.crc(xfer);
    }

    /// Version 1, `UpdateModule::xfer`, then the members.
    fn xfer(&mut self, xfer: &mut dyn Xfer, sim: &dyn SimView) -> Result<(), XferError> {
        let _ = xfer_module_version(xfer, 1)?;
        self.schedule.xfer_update_header(xfer, sim)?;
        xfer.xfer_unsigned_int(&mut self.active_frame)?;
        xfer.xfer_bool(&mut self.need_disable)?;
        xfer.xfer_bool(&mut self.initialized)?;
        xfer_points(xfer, &mut self.shape_points)?;
        xfer_points(xfer, &mut self.transformed_shape_points)?;
        // `m_shapeEffects`: particle system ids, which are client state (0 here).
        let mut effects = [0u8; MAX_WAVEGUIDE_SHAPE_POINTS * MAX_SHAPE_EFFECTS * 4];
        xfer.xfer_user(&mut effects)?;
        xfer.xfer_int(&mut self.shape_point_count)?;
        xfer.xfer_unsigned_int(&mut self.splash_sound_frame)?;
        xfer.xfer_coord3d(&mut self.final_destination)
    }

    fn load_post_process(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.schedule.load_post_process(sim, ctx);
    }

    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        Some(self)
    }

    fn as_update(&self) -> Option<&dyn UpdateFacet> {
        Some(self)
    }

    fn as_update_mut(&mut self) -> Option<&mut dyn UpdateFacet> {
        Some(self)
    }
}

pub fn create_wave_guide_update(
    data: &dyn ModuleData,
    _ctx: ModuleContext,
) -> Box<dyn BehaviorModule> {
    let typed = data
        .as_any()
        .downcast_ref::<WaveGuideUpdateModuleData>()
        .expect("WaveGuideUpdate data type mismatch")
        .clone();
    Box::new(WaveGuideUpdate::new(typed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use zh_common::xfer::{XferLoad, XferSave};

    fn used() -> WaveGuideUpdate {
        let mut data = <WaveGuideUpdateModuleData as crate::modules::module_data::DataOnly>::new(
            NameKeyType(0),
            NameKeyType(0),
        );
        data.y_size = 100.0;
        data.linear_wave_spacing = 10.0;
        data.wave_bend_magnitude = 200.0;
        let mut guide = WaveGuideUpdate::new(data);
        guide.compute_wave_shape_points();
        guide.active_frame = 77;
        guide.need_disable = FALSE;
        guide.initialized = TRUE;
        guide.splash_sound_frame = 12;
        guide.final_destination = Coord3D::new(1.0, 2.0, 3.0);
        guide.transformed_shape_points[3] = Coord3D::new(4.0, 5.0, 6.0);
        guide
    }

    #[test]
    fn the_shape_is_a_bent_line_of_evenly_spaced_points() {
        let guide = used();
        // y runs from -50 up to but not including 50 in steps of 10.
        assert_eq!(guide.shape_point_count, 10);
        assert_eq!(guide.shape_points[0].y, -50.0);
        assert_eq!(guide.shape_points[9].y, 40.0);
        // x = -(y * y) / bend.
        assert_eq!(guide.shape_points[0].x, -(2500.0 / 200.0));
        assert_eq!(guide.shape_points[5].x, 0.0);
    }

    #[test]
    fn the_shape_stops_at_sixty_four_points() {
        let mut data = <WaveGuideUpdateModuleData as crate::modules::module_data::DataOnly>::new(
            NameKeyType(0),
            NameKeyType(0),
        );
        data.y_size = 1000.0;
        data.linear_wave_spacing = 1.0;
        let mut guide = WaveGuideUpdate::new(data);
        guide.compute_wave_shape_points();
        assert_eq!(guide.shape_point_count, 64);
        // A straight line has no bend.
        assert_eq!(guide.shape_points[10].x, 0.0);
    }

    #[test]
    fn the_members_save_and_load_back() {
        let mut guide = used();
        let mut save = XferSave::new();
        guide.xfer_members_for_test(&mut save);
        let bytes = save.into_bytes();
        let mut back = WaveGuideUpdate::new(guide.data.clone());
        let mut load = XferLoad::new(&bytes);
        back.xfer_members_for_test(&mut load);
        assert_eq!(back.active_frame, 77);
        assert_eq!(back.need_disable, FALSE);
        assert_eq!(back.initialized, TRUE);
        assert_eq!(back.shape_points, guide.shape_points);
        assert_eq!(
            back.transformed_shape_points[3],
            Coord3D::new(4.0, 5.0, 6.0)
        );
        assert_eq!(back.shape_point_count, 10);
        assert_eq!(back.splash_sound_frame, 12);
        assert_eq!(back.final_destination, Coord3D::new(1.0, 2.0, 3.0));
    }

    impl WaveGuideUpdate {
        /// The members of `xfer` without the header, which needs a world.
        fn xfer_members_for_test(&mut self, xfer: &mut dyn Xfer) {
            xfer.xfer_unsigned_int(&mut self.active_frame).unwrap();
            xfer.xfer_bool(&mut self.need_disable).unwrap();
            xfer.xfer_bool(&mut self.initialized).unwrap();
            xfer_points(xfer, &mut self.shape_points).unwrap();
            xfer_points(xfer, &mut self.transformed_shape_points).unwrap();
            xfer.xfer_int(&mut self.shape_point_count).unwrap();
            xfer.xfer_unsigned_int(&mut self.splash_sound_frame)
                .unwrap();
            xfer.xfer_coord3d(&mut self.final_destination).unwrap();
        }
    }
}
