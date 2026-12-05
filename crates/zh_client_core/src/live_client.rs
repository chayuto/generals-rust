//! The client's drawables kept in step with a running simulation, and the models they
//! pose: `GameClient::update` over the logic's objects.
//!
//! [`LiveClient::update`] runs once per logic frame after the logic step. It makes a
//! drawable for each object that has model draw modules (`ThingFactory::newDrawable`
//! when the object is made), removes the drawables of the objects that are gone
//! (`Drawable::~Drawable` with the object), and feeds each one the object's
//! `ModelConditionFlags` and speed before [`DrawableArena::update`] runs
//! (`Drawable::replaceModelConditionState`, `W3DModelDraw::doDrawModule`).
//!
//! The client reads the simulation through a shared reference and keeps its own client
//! random stream ([`PrngState`]), so nothing it does can reach a logic result.
//!
//! [`LiveClient::object_draws`] poses each module of a drawable for drawing: the animation
//! frame its clock has reached, the turret and barrel bones turned by the logic's turret angle
//! and pitch (`W3DModelDraw::handleClientTurretPositioning`: `Capture_Bone` and
//! `Control_Bone`, the angle about z and the pitch about y, each plus the state's art angle),
//! and a module with `AttachToBoneInAnotherModule` moved by that bone's pristine offset
//! (`adjustTransformMtx` with `CACHE_ATTACH_BONE`).
//!
//! Tests: the unit tests below (turret matrices); the replay run is the `render_replay`
//! example.

use std::collections::BTreeSet;

use zh_common::math::{gm_cosf, gm_sinf};
use zh_common::random_value::PrngState;
use zh_common::math::Coord3D;
use zh_common::types::{Int, ObjectId, Real, UnsignedInt};
use zh_logic::modules::update::ai_update::{AiUpdate, DerivedAi};
use zh_logic::modules::update::supply_warehouse_dock_update::SupplyWarehouseDockUpdate;
use zh_logic::object::model_bones::draw_specs;
use zh_logic::modules::module_factory::BeaconClientUpdateModuleData;
use zh_logic::object::model_draw::{ModelDrawSpec, TurretSpec};
use zh_logic::rules::kind_of::KindOfType;
use zh_logic::rules::model_state::{ModelConditionFlagType, ModelConditionFlags};
use zh_logic::rules::object_status_types::ObjectStatusType;
use zh_logic::sim::{ObjectRecord, SimContext};

use crate::client_update::{
    AnimatedParticleSysBoneClientUpdate, BeaconClientUpdate, ClientFrame, ClientUpdateModule,
    ClientFrameInput, DrawableFacts, RadarPulse, SwayClientUpdate,
};

use crate::drawable::DrawableArena;
use crate::model_assets::ModelAssets;
use crate::model_draw::{DrawInputs, RenderEnv, RenderKind, MSEC_PER_LOGICFRAME_REAL};
use crate::model_scene::{
    draw_posed_sub_objects, pose_model, root_transform, BoneControl, ModelPose, ObjectDraw, Playing,
};
use crate::pose::Matrix3D;
use crate::pose_trail::{Pose, PoseTrail};

/// `Matrix3D::Rotate_Z` on the identity.
pub fn rotation_z(angle: Real) -> Matrix3D {
    let (s, c) = (gm_sinf(angle), gm_cosf(angle));
    Matrix3D([[c, -s, 0.0, 0.0], [s, c, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]])
}

/// `Matrix3D::Rotate_Y` on the identity.
pub fn rotation_y(angle: Real) -> Matrix3D {
    let (s, c) = (gm_sinf(angle), gm_cosf(angle));
    Matrix3D([[c, 0.0, s, 0.0], [0.0, 1.0, 0.0, 0.0], [-s, 0.0, c, 0.0]])
}

/// The controls `handleClientTurretPositioning` gives one turret of a state, for the turret
/// angle and pitch the logic reports.
pub fn turret_controls(turret: &TurretSpec, angle: Real, pitch: Real) -> Vec<BoneControl> {
    let mut out = Vec::new();
    if !turret.angle_bone.is_empty() {
        out.push(BoneControl {
            bone: turret.angle_bone.clone(),
            transform: rotation_z(angle + turret.art_angle),
        });
    }
    if !turret.pitch_bone.is_empty() {
        out.push(BoneControl {
            bone: turret.pitch_bone.clone(),
            transform: rotation_y(-(pitch + turret.art_pitch)),
        });
    }
    out
}

/// `AIUpdateInterface::getTurretRotAndPitch`: `(0, 0)` without that turret.
pub fn turret_angles(sim: &SimContext, rec: &ObjectRecord, turret: usize) -> (Real, Real) {
    rec.ai_slot
        .and_then(|slot| sim.world.modules.payload(slot))
        .and_then(|m| m.as_any())
        .and_then(|a| a.downcast_ref::<AiUpdate>())
        .and_then(|ai| ai.turrets.get(turret)?.as_deref())
        .map_or((0.0, 0.0), |t| (t.get_turret_angle(), t.get_turret_pitch()))
}

/// `W3DSupplyDraw::updateDrawModuleSupplyStatus` as a `SupplyWarehouseDockUpdate` leaves it: it
/// reports `(startingBoxes, boxesStored)` when the object is made and at every change, so the
/// boxes `<prefix>NN` past `ceil(total * stored / starting)` are hidden. `total` is the count of
/// the model's bones `<prefix>01`, `<prefix>02`, ... (`getPristineBonePositions`). The trucks
/// have no `W3DSupplyDraw` in the retail data, so only the warehouse is read.
fn supply_boxes_hidden(
    sim: &SimContext,
    rec: &ObjectRecord,
    prefix: &str,
    pose: &ModelPose,
) -> Vec<String> {
    let Some(dock) = sim
        .world
        .objects
        .slot_by_id(rec.id)
        .and_then(|slot| sim.dock_slot(slot))
        .and_then(|ds| sim.world.modules.payload(ds))
        .and_then(|m| m.as_any())
        .and_then(|a| a.downcast_ref::<SupplyWarehouseDockUpdate>())
    else {
        return Vec::new();
    };
    let mut total = 0;
    while pose
        .bone_names
        .iter()
        .any(|b| b.eq_ignore_ascii_case(&format!("{prefix}{:02}", total + 1)))
    {
        total += 1;
    }
    crate::derived_draw::SupplyDraw::default()
        .update(prefix, dock.data.starting_boxes, dock.boxes_stored, || total)
        .into_iter()
        .filter(|h| h.hide)
        .map(|h| h.name)
        .collect()
}

/// The condition flags the drawable draws with: the object's, plus `CARRYING` while a supply
/// truck, a worker or a chinook holds boxes. `W3DModelDraw::updateDrawModuleSupplyStatus` sets
/// it on the drawable alone (the logic's flags never have it) when `SupplyTruckAIUpdate` or
/// `WorkerAIUpdate` gains or loses a box; the box count starts at 0, flag clear.
fn drawable_conditions(sim: &SimContext, rec: &ObjectRecord) -> ModelConditionFlags {
    let mut flags = rec.model_condition.clone();
    let boxes = rec
        .ai_slot
        .and_then(|slot| sim.world.modules.payload(slot))
        .and_then(|m| m.as_any())
        .and_then(|a| a.downcast_ref::<AiUpdate>())
        .and_then(|ai| match &ai.derived {
            DerivedAi::SupplyTruck(t) => Some(t.number_boxes),
            DerivedAi::Worker(w) => Some(w.supply.number_boxes),
            DerivedAi::Chinook(c) => Some(c.supply.number_boxes),
            _ => None,
        });
    if boxes.is_some_and(|n| n > 0) {
        flags.set(ModelConditionFlagType::Carrying as Int, 1);
    }
    flags
}

/// `Drawable::Drawable`'s loop over the template's `ClientUpdate` entries: the modules the client
/// makes something of, in the template's order. A shrubbery gets no sway when `UseTreeSway` is
/// off.
fn make_client_updates(
    sim: &SimContext,
    rec: &ObjectRecord,
    frame: UnsignedInt,
) -> Vec<ClientUpdateModule> {
    let rules = &sim.rules;
    let template = rec.thing.get_template(&rules.thing_factory);
    let mut out = Vec::new();
    for nugget in template.get_client_update_module_info().nuggets() {
        let name = nugget.name.as_str();
        if name.eq_ignore_ascii_case("SwayClientUpdate") {
            // `/// @todo srj -- this is evil, we shouldn't look at the module name directly!`
            if template.is_kind_of(KindOfType::Shrubbery) != 0
                && rules.global_data.use_tree_sway == 0
            {
                continue;
            }
            out.push(ClientUpdateModule::Sway(SwayClientUpdate::default()));
        } else if name.eq_ignore_ascii_case("BeaconClientUpdate") {
            let (frequency, duration) = rules
                .module_data_store
                .get(nugget.data_id)
                .and_then(|d| d.as_any().downcast_ref::<BeaconClientUpdateModuleData>())
                .map_or((30, 15), |d| (d.frames_between_radar_pulses, d.radar_pulse_duration));
            out.push(ClientUpdateModule::Beacon(BeaconClientUpdate::new(
                frame, frequency, duration,
            )));
        } else if name.eq_ignore_ascii_case("AnimatedParticleSysBoneClientUpdate") {
            out.push(ClientUpdateModule::AnimatedParticleSysBone(
                AnimatedParticleSysBoneClientUpdate::default(),
            ));
        }
    }
    out
}

/// The drawables of a running game.
#[derive(Debug, Default)]
pub struct LiveClient {
    drawables: DrawableArena,
    /// The poses of the last two logic frames (see `pose_trail`).
    trail: PoseTrail,
    /// The fraction of the logic step a frame is drawn at, `None` to draw the current pose.
    pub interpolation: Option<f32>,
    /// `GameClientRandomValue`'s stream, apart from the simulation's.
    rng: PrngState,
    /// The load screen's draws after the map's objects are made (see [`load_screen_draws`]):
    /// each moves the W3D clock a logic step, so the animations of the map's objects are that
    /// many steps along when the game starts.
    pub load_draws: UnsignedInt,
    /// Whether [`LiveClient::update`] has run: the drawables of its first call are the map's.
    started: bool,
    /// `WW3D::Get_Logic_Time_Milliseconds` of the frame [`LiveClient::update`] last ran for: the
    /// time the frame is drawn at, which poses the animations.
    now_ms: UnsignedInt,
}

/// The draws of the load screen between the end of `startNewGame`'s object loop and the game:
/// `updateLoadProgress` once for every occupied slot (`placeNetworkBuildingsForPlayer`), then
/// `POST_INITIAL_NETWORK_BUILDINGS`, `POST_PRELOAD_ASSETS`, `POST_STARTING_CAMERA`,
/// `POST_STARTING_CAMERA_2` and `END` (`GameLogic.cpp`); every `LoadScreen::update` draws, and
/// `W3DDisplay::draw` adds `MSEC_PER_LOGICFRAME_REAL` to `WW3D`'s logic time. The loop's own
/// draws (every 500 ms of wall time) are not counted. In the reference on
/// `macos_2p_vanilla_map.rep` (two slots) a map object's animation is 7 steps along at the first
/// frame.
pub fn load_screen_draws(occupied_slots: usize) -> UnsignedInt {
    occupied_slots as UnsignedInt + 5
}

impl LiveClient {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn drawables(&self) -> &DrawableArena {
        &self.drawables
    }

    /// The pose to draw `id` at: between the last two logic frames by `interpolation`, or its
    /// current pose `now` without a phase or a history.
    pub fn interpolated_pose(&self, id: ObjectId, now: Pose) -> Pose {
        match self.interpolation {
            Some(phase) => self.trail.at(id, phase).unwrap_or(now),
            None => now,
        }
    }

    /// `Drawable::flashAsSelected` of the drawable of `id`, with the peak
    /// [`crate::tint_envelope::selection_flash_peak`] gives. `false` without a drawable.
    pub fn flash_as_selected(&mut self, id: ObjectId, peak: [f32; 3]) -> bool {
        self.drawables.get_mut(id).map(|d| d.flash_as_selected(peak)).is_some()
    }

    /// `TintEnvelope::update` of every flash, once per client frame; `time_scale` is the logic
    /// frames that passed since the last one (`getActualLogicTimeScaleOverFpsRatio`).
    pub fn update_tints(&mut self, time_scale: f32) {
        self.drawables.update_tints(time_scale);
    }

    /// `Drawable::updateDrawable`'s client updates: each drawable's modules step once, in object
    /// id order, after `hideBeacon` for the beacons the logic hid from the local player. The
    /// radar events they ask for are returned, in order. `visible` is
    /// `Drawable::isVisible` of an object at a position.
    pub fn update_client_modules(
        &mut self,
        sim: &SimContext,
        input: ClientFrameInput,
        visible: &dyn Fn(ObjectId, &Coord3D) -> bool,
    ) -> Vec<RadarPulse> {
        let mut frame = ClientFrame {
            frame: input.frame,
            time_scale: input.time_scale,
            breeze: input.breeze,
            rng: &mut self.rng,
            particles: input.particles,
            radar_pulses: Vec::new(),
        };
        let frame = &mut frame;
        let ids: Vec<ObjectId> = self
            .drawables
            .iter()
            .filter(|d| !d.client_updates.is_empty())
            .map(|d| d.object)
            .collect();
        for id in ids {
            let world = &sim.world;
            let Some(rec) = world
                .objects
                .slot_by_id(id)
                .and_then(|s| world.objects.get(s))
            else {
                continue;
            };
            let Some(drawable) = self.drawables.get_mut(id) else {
                continue;
            };
            let position = *rec.thing.get_position();
            let owner = sim.player_of_team(rec.team_id);
            let facts = DrawableFacts {
                object: id,
                position,
                indicator_color: crate::house_color::indicator_color(
                    rec.indicator_color,
                    owner.map_or(0, |p| p.color),
                ),
                burned: rec.status.test(ObjectStatusType::Burned.as_i32()) != 0,
                visible: visible(id, &position),
            };
            // `MSG_REMOVE_BEACON` of a teammate's beacon, and the beacons of players the local
            // player does not share a team with: `BeaconClientUpdate::hideBeacon`.
            let hide = world.hidden_beacons.contains(&id) && !drawable.is_effectively_hidden();
            let mut modules = std::mem::take(&mut drawable.client_updates);
            for module in &mut modules {
                if let (true, ClientUpdateModule::Beacon(b)) = (hide, &mut *module) {
                    b.hide_beacon(drawable, &facts, frame);
                }
                module.client_update(drawable, &facts, frame);
            }
            drawable.client_updates = modules;
        }
        std::mem::take(&mut frame.radar_pulses)
    }

    /// The world transform of a bone of one draw module of a drawable at the animation frame its
    /// clock has reached (`Get_Bone_Transform` of the render object). The object's place and
    /// heading and the instance matrix are in it; the turrets and attachments are not.
    pub fn module_bone_transform(
        &self,
        sim: &SimContext,
        id: ObjectId,
        module: usize,
        bone: &str,
        assets: &mut ModelAssets,
    ) -> Option<Matrix3D> {
        let world = &sim.world;
        let rec = world
            .objects
            .slot_by_id(id)
            .and_then(|s| world.objects.get(s))?;
        let drawable = self.drawables.get(id)?;
        let m = drawable.modules.get(module)?;
        let template = rec.thing.get_template(&sim.rules.thing_factory);
        let (_, spec) = draw_specs(&sim.rules, template).nth(module)?;
        let name = &spec.state(m.state.cur()?).model_name;
        if m.render == RenderKind::None || name.is_empty() {
            return None;
        }
        let model = name.to_ascii_lowercase();
        let p = rec.thing.get_position();
        let root = Matrix3D::mul(
            &root_transform([p.x, p.y, p.z], rec.thing.get_orientation()),
            &drawable.instance_matrix(),
        );
        let animation = m
            .playing
            .as_ref()
            .map(|pl| (pl.name.to_ascii_lowercase(), pl.frame_at(self.now_ms)));
        let pose = pose_model(
            assets,
            &model,
            animation.as_ref().map(|(n, f)| Playing {
                name: n,
                frame: *f,
            }),
            &root,
            template.get_asset_scale(),
            &[],
        )?;
        pose.bone_transform(bone)
    }

    /// One client frame after logic frame `frame`.
    pub fn update(&mut self, sim: &SimContext, env: &mut dyn RenderEnv, frame: UnsignedInt) {
        self.trail.observe(sim, frame);
        let world = &sim.world;
        let rules = &sim.rules;
        // `WW3D::Get_Logic_Time_Milliseconds` at this frame's draw. The map's drawables set
        // their animations at the load screen (time 0); later ones in the logic step before this
        // frame, at the last frame's draw time.
        let clock = |f: UnsignedInt| {
            ((f + self.load_draws) as f32 * MSEC_PER_LOGICFRAME_REAL) as UnsignedInt
        };
        let now_ms = clock(frame);
        self.now_ms = now_ms;
        let made_ms = if self.started {
            clock(frame.saturating_sub(1))
        } else {
            0
        };
        self.started = true;
        let mut alive = BTreeSet::new();
        for raw in 1..world.next_object_id {
            let id = ObjectId(raw);
            let Some(rec) = world
                .objects
                .slot_by_id(id)
                .and_then(|s| world.objects.get(s))
            else {
                continue;
            };
            let template = rec.thing.get_template(&rules.thing_factory);
            let specs: Vec<&ModelDrawSpec> = draw_specs(rules, template).map(|(_, s)| s).collect();
            if specs.is_empty() {
                continue;
            }
            alive.insert(id);
            let conditions = drawable_conditions(sim, rec);
            if self.drawables.get(id).is_none() {
                let client_updates = make_client_updates(sim, rec, frame);
                let drawable = self.drawables.create(id, specs.len());
                drawable.client_updates = client_updates;
                for (module, spec) in drawable.modules.iter_mut().zip(&specs) {
                    // The draw module is made inside a logic update.
                    module.state.in_logic_update = true;
                    module
                        .state
                        .validate_for_time_and_weather(spec, false, false);
                    module.state.in_logic_update = false;
                }
                self.drawables.sync_conditions(
                    id,
                    &specs,
                    &conditions,
                    env,
                    &mut self.rng,
                    made_ms,
                );
            }
            let inputs = DrawInputs {
                should_animate: true,
                velocity: rec.physics.as_deref().map(|p| p.velocity_magnitude()),
            };
            self.drawables.update(
                id,
                &specs,
                &conditions,
                &inputs,
                env,
                &mut self.rng,
                now_ms,
            );
        }
        let gone: Vec<ObjectId> = self
            .drawables
            .iter()
            .map(|d| d.object)
            .filter(|o| !alive.contains(o))
            .collect();
        for id in gone {
            self.drawables.destroy(id);
        }
    }

    /// The drawables of `ids` were drawn this frame: their render objects store the animation
    /// frame they were posed at (`Animatable3DObjClass::Render`). The reference moves an
    /// animation only when its object renders, so an object out of view keeps its clock, and a
    /// loop unseen for more than two periods starts again at frame 0.
    pub fn sync_drawn(&mut self, ids: &[ObjectId]) {
        for &id in ids {
            self.drawables.sync_transforms(id, self.now_ms);
        }
    }

    /// Every drawable was drawn this frame ([`LiveClient::sync_drawn`] of all of them): for a
    /// caller that draws no view while the game runs, as if the camera saw everything.
    pub fn sync_all(&mut self) {
        let ids: Vec<ObjectId> = self.drawables.iter().map(|d| d.object).collect();
        self.sync_drawn(&ids);
    }

    /// The models the drawable names in its current states and that did not load
    /// (`Create_Render_Obj` returned none): an asset missing from the archives, or one the reader
    /// fails on. A module with no model named, or no `W3DModelDraw` at all (`W3DDefaultDraw`,
    /// which draws nothing), is not listed; neither is a model that loads as a box or an emitter
    /// (the reference makes those render objects, and they have no mesh to draw).
    pub fn missing_models(
        &self,
        sim: &SimContext,
        id: ObjectId,
        assets: &mut ModelAssets,
    ) -> Vec<String> {
        let world = &sim.world;
        let (Some(rec), Some(drawable)) = (
            world.objects.slot_by_id(id).and_then(|s| world.objects.get(s)),
            self.drawables.get(id),
        ) else {
            return Vec::new();
        };
        let template = rec.thing.get_template(&sim.rules.thing_factory);
        drawable
            .modules
            .iter()
            .zip(draw_specs(&sim.rules, template).map(|(_, s)| s))
            .filter_map(|(m, spec)| {
                let name = &spec.state(m.state.cur()?).model_name;
                if m.render != RenderKind::None || name.is_empty() {
                    return None;
                }
                let key = name.to_ascii_lowercase();
                let loads = assets.hlod(&key).is_some() || assets.plain(&key).is_some();
                (!loads).then(|| name.clone())
            })
            .collect()
    }

    /// The triangles of each draw module of an object's drawable at its current state, in
    /// draw module order. Empty without a drawable.
    pub fn object_draws(
        &self,
        sim: &SimContext,
        id: ObjectId,
        assets: &mut ModelAssets,
        house_color: i32,
    ) -> Vec<ObjectDraw> {
        let world = &sim.world;
        let Some(rec) = world
            .objects
            .slot_by_id(id)
            .and_then(|s| world.objects.get(s))
        else {
            return Vec::new();
        };
        let Some(drawable) = self.drawables.get(id) else {
            return Vec::new();
        };
        let template = rec.thing.get_template(&sim.rules.thing_factory);
        let scale = template.get_asset_scale();
        let specs: Vec<&ModelDrawSpec> = draw_specs(&sim.rules, template)
            .map(|(_, s)| s)
            .collect();
        let p = rec.thing.get_position();
        let yaw = rec.thing.get_orientation();
        // The models by module, to look the bones of the other modules up in.
        let models: Vec<Option<String>> = drawable
            .modules
            .iter()
            .zip(&specs)
            .map(|(m, spec)| {
                let cur = m.state.cur()?;
                let name = &spec.state(cur).model_name;
                (m.render != RenderKind::None && !name.is_empty())
                    .then(|| name.to_ascii_lowercase())
            })
            .collect();
        let mut out = Vec::new();
        for (i, (module, spec)) in drawable.modules.iter().zip(&specs).enumerate() {
            let (Some(cur), Some(model)) = (module.state.cur(), &models[i]) else {
                continue;
            };
            let info = spec.state(cur);
            let mut controls = Vec::new();
            if module.state.turrets_valid().contains(&cur) {
                for (slot, turret) in info.turrets.iter().enumerate() {
                    if !turret.angle_bone.is_empty() || !turret.pitch_bone.is_empty() {
                        let (angle, pitch) = turret_angles(sim, rec, slot);
                        controls.extend(turret_controls(turret, angle, pitch));
                    }
                }
            }
            // `Drawable::draw`: the object's transform times the drawable's instance matrix.
            let mut root = root_transform([p.x, p.y, p.z], yaw);
            if !drawable.is_instance_identity() {
                root = Matrix3D::mul(&root, &drawable.instance_matrix());
            }
            if !spec.attach_to_drawable_bone.is_empty() {
                // The pristine position of the bone, in whichever module has it.
                let offset = models.iter().enumerate().find_map(|(j, m)| {
                    let m = m.as_ref().filter(|_| j != i)?;
                    let rest = pose_model(assets, m, None, &Matrix3D::IDENTITY, scale, &[])?;
                    let t = rest.bone_transform(&spec.attach_to_drawable_bone)?;
                    Some([t.0[0][3], t.0[1][3], t.0[2][3]])
                });
                if let Some(o) = offset {
                    for row in root.0.iter_mut() {
                        row[3] += row[0] * o[0] + row[1] * o[1] + row[2] * o[2];
                    }
                }
            }
            let animation = module
                .playing
                .as_ref()
                .map(|pl| (pl.name.to_ascii_lowercase(), pl.frame_at(self.now_ms)));
            let pose = pose_model(
                assets,
                model,
                animation.as_ref().map(|(n, f)| Playing {
                    name: n,
                    frame: *f,
                }),
                &root,
                scale,
                &controls,
            );
            if let Some(pose) = pose {
                // The state's `HideSubObject`/`ShowSubObject`, then `updateSubObjects` (the
                // supply boxes' `showSubObject`).
                let mut ops = module.sub_object_hiding.clone();
                if !spec.supply_bone_prefix.is_empty() {
                    ops.extend(
                        supply_boxes_hidden(sim, rec, &spec.supply_bone_prefix, &pose)
                            .into_iter()
                            .map(|n| (n, true)),
                    );
                }
                let mut d = draw_posed_sub_objects(assets, &pose, scale, house_color, &ops);
                // `getSelectionColor`: the flash is added to the lights of the drawable.
                if let Some(tint) = drawable.selection_color() {
                    crate::tint_envelope::tint_object_draw(&mut d, tint);
                }
                if !d.meshes.is_empty() {
                    out.push(d);
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turret_turns_about_z_and_its_pitch_raises_about_y() {
        let t = TurretSpec {
            angle_bone: "Turret".into(),
            pitch_bone: "TurretEl".into(),
            art_angle: 0.0,
            art_pitch: 0.0,
        };
        let c = turret_controls(&t, std::f32::consts::FRAC_PI_2, 0.5);
        assert_eq!(c.len(), 2);
        // Rotated a quarter turn about z, the x axis maps to y.
        let r = &c[0].transform.0;
        assert!(r[0][0].abs() < 1e-6 && (r[1][0] - 1.0).abs() < 1e-6);
        // `Rotate_Y(-pitch)`: the x axis keeps cos and gains -(-sin) = sin in z.
        let q = &c[1].transform.0;
        assert!((q[2][0] - gm_sinf(0.5)).abs() < 1e-6, "{q:?}");
    }

    #[test]
    fn the_art_angle_adds_and_a_turret_without_bones_controls_nothing() {
        let t = TurretSpec {
            angle_bone: "Turret".into(),
            art_angle: 1.0,
            ..TurretSpec::default()
        };
        let c = turret_controls(&t, 0.5, 0.0);
        assert_eq!(c.len(), 1);
        assert!((c[0].transform.0[1][0] - gm_sinf(1.5)).abs() < 1e-6);
        assert!(turret_controls(&TurretSpec::default(), 1.0, 1.0).is_empty());
    }
}
