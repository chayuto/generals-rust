//! One frame's scene, built the same way for the replay example and the game window: the layers
//! the renderer draws, as data (`zh_render::Scene` and `Extras` take them from here).
//!
//! The layers: the terrain (not here, it is the mesh), the
//! roads (`W3DRoadBuffer`), the decal shadows (`W3DProjectedShadowManager`), the objects' models
//! (`RTS3DScene::renderOneObject` with the shroud status), the water areas
//! (`WaterRenderObjClass::renderWater`), the particles (`W3DParticleSystemManager`) and the
//! shroud texture of the local player (`W3DShroud`). Boxes stand for the objects when no models are loaded at all.
//!
//! What belongs to the map alone (roads, water outlines) is built once, in [`MapLayers`]; the rest
//! is built from the simulation by [`build_frame_layers`] each frame. The example
//! `crates/zh_render/examples/render_replay.rs` and `zh_app::render` both call it, so they cannot
//! drift apart. Presentation only, never part of the lockstep: floating point is free here.

use std::collections::BTreeMap;

use zh_assets::client_ini::world::{WaterSetting, WaterTransparencySetting};
use zh_assets::map::{HeightMapData, MapVisual};
use zh_common::io::map_object::MAP_HEIGHT_SCALE;
use zh_common::math::Coord3D;
use zh_common::types::{ObjectId, FALSE};
use zh_logic::object::thing_template::SHADOW_VOLUME;
use zh_logic::sim::{RulesRegistry, SimContext};
use zh_logic::spatial::PolygonTriggerList;

use crate::live_client::LiveClient;
use crate::live_effects::LiveEffects;
use crate::model_assets::ModelAssets;
use crate::model_scene::ObjectDraw;
use crate::particle_draw::{gather_batches, ParticleBatch};
use crate::pose_trail::move_draw;
use crate::roads::{build_roads, road_draw, MapTerrain, RoadType};
use crate::scorch::scorch_draw;
use crate::shadow::{decal_draw, decal_kind, Decal, DecalKind};
use crate::shadow_volume::{
    draw_bounds, extrusion_floor, light_position, object_volume, SHADOW_EXTRUSION_BUFFER,
};
use crate::shroud::{DrawShroud, ShroudSettings, ShroudTexture, ShroudTracker};
use crate::terrain_mesh::{MeshOptions, TerrainMesh};
use crate::tracer::tracer_draw;
use crate::water::{shoreline_vertices, water_draw_soft, SoftEdge, WaterPolygon, WaterStyle};

/// The water tables of the client INI files (`TheWaterTransparency`, the `WaterSet`s by time of
/// day), which the simulation's rules do not hold.
#[derive(Clone, Debug, Default)]
pub struct WaterRules {
    pub sets: BTreeMap<String, WaterSetting>,
    pub transparency: WaterTransparencySetting,
}

/// Which layers a frame builds (all of them by default).
#[derive(Clone, Copy, Debug)]
pub struct LayerToggles {
    pub roads: bool,
    pub water: bool,
    pub shadows: bool,
}

impl Default for LayerToggles {
    fn default() -> Self {
        Self {
            roads: true,
            water: true,
            shadows: true,
        }
    }
}

/// What a map gives the layers, built once.
#[derive(Clone, Debug, Default)]
pub struct MapLayers {
    /// The terrain's height map, for the decals to lie on.
    pub height_map: Option<HeightMapData>,
    /// The roads, one draw per road type.
    pub roads: Vec<ObjectDraw>,
    /// The first vertex of the middle of the first road layer (for a camera to look at).
    pub road_focus: Option<[f32; 3]>,
    pub water_polygons: Vec<WaterPolygon>,
    pub water_style: Option<WaterStyle>,
    /// The soft shore edge, when on (`ShowSoftWaterEdge`, `TransparentWaterDepth`).
    pub soft_water: Option<SoftEdge>,
    /// The shoreline tiles' triangles (see [`crate::water::shoreline_vertices`]).
    pub shoreline: Vec<([f32; 3], f32)>,
    /// The sun's position for the shadows (`W3DShadowManager::setTimeOfDay`).
    pub sun_position: [f32; 3],
    /// The lowest height of the terrain: where a shadow volume ends.
    pub min_height: f32,
    /// What scorch marks are lit by: the mean of the terrain's ambient and diffuse light
    /// (`W3DScorch::updateScorches`).
    pub terrain_shade: [f32; 3],
}

impl MapLayers {
    /// The roads and water of a map. `raw_map` is the decompressed map file (the water outlines
    /// are polygon triggers).
    pub fn build(
        visual: &MapVisual,
        raw_map: &[u8],
        mesh: &TerrainMesh,
        rules: &RulesRegistry,
        water: &WaterRules,
    ) -> Self {
        let mut out = MapLayers {
            height_map: visual.height_map.clone(),
            ..MapLayers::default()
        };
        // The sun of the object lighting of the map's time of day, and the floor under it.
        let tod = visual.lighting.as_ref().map_or(2, |l| l.time_of_day);
        out.sun_position = light_position(visual.lighting.as_ref().map_or(
            [-0.6, 0.4, -0.7],
            |g| g.terrain_objects_lighting[(tod - 1).clamp(0, 3) as usize][0].light_pos,
        ));
        out.terrain_shade = visual.lighting.as_ref().map_or([0.5; 3], |g| {
            let l = &g.terrain_lighting[(tod - 1).clamp(0, 3) as usize][0];
            [0, 1, 2].map(|c| (l.ambient[c] + l.diffuse[c]) / 2.0)
        });
        if let Some(hm) = visual.height_map.as_ref() {
            let lowest = hm.data.iter().copied().min().unwrap_or(0);
            out.min_height = f32::from(lowest) * MAP_HEIGHT_SCALE;
        }
        // The roads of the map (`W3DRoadBuffer`).
        if let Some(hm) = visual.height_map.as_ref() {
            let find = |name: &str| {
                rules
                    .terrain_roads
                    .roads
                    .iter()
                    .find(|r| r.name == name)
                    .map(|r| RoadType {
                        id: r.id,
                        texture: r.texture.clone(),
                        width: r.road_width,
                        width_in_texture: r.road_width_in_texture,
                    })
            };
            let terrain = MapTerrain {
                height_map: hm,
                mesh,
            };
            let layers = build_roads(&visual.objects, &find, &terrain);
            out.road_focus = layers
                .first()
                .and_then(|l| l.vertices.get(l.vertices.len() / 2))
                .map(|v| v.0);
            out.roads = layers.iter().map(road_draw).collect();
        }
        // The water areas (`PolygonTrigger::isWaterArea`).
        let (ex, ey) = (
            rules.global_data.water_extent_x as i32,
            rules.global_data.water_extent_y as i32,
        );
        let mut triggers = PolygonTriggerList::new();
        let _ = triggers.parse_polygon_triggers_chunk_stream(raw_map, ex, ey);
        out.water_polygons = triggers
            .triggers()
            .iter()
            .filter(|t| t.is_water_area != FALSE)
            .map(|t| WaterPolygon {
                points: t.points.iter().map(|p| [p.x, p.y, p.z]).collect(),
                is_river: t.is_river != FALSE,
                river_start: t.river_start,
            })
            .collect();
        let tod_name = ["MORNING", "AFTERNOON", "EVENING", "NIGHT"]
            .get((tod - 1).max(0) as usize)
            .copied()
            .unwrap_or("AFTERNOON");
        // The style is made even for a map with no water areas: a flood wave brings its own.
        {
            let set = water.sets.get(tod_name).cloned().unwrap_or_default();
            let d = set.water_diffuse_color;
            let (ambient, lights) = visual
                .lighting
                .as_ref()
                .map_or(([0.0; 3], Vec::new()), |g| {
                    let l = &g.terrain_lighting[(tod - 1).clamp(0, 3) as usize];
                    (
                        l[0].ambient,
                        (0..MeshOptions::default().num_global_lights)
                            .map(|i| (l[i].diffuse, -l[i].light_pos[2]))
                            .collect(),
                    )
                });
            let t = &water.transparency;
            out.soft_water = SoftEdge::of(
                rules.global_data.show_soft_water_edge != 0,
                t.transparent_water_depth,
                t.min_water_opacity,
            );
            if let (Some(edge), Some(hm)) = (out.soft_water, visual.height_map.as_ref()) {
                out.shoreline = shoreline_vertices(
                    &out.water_polygons,
                    edge,
                    (hm.width - 1, hm.height - 1),
                    hm.border_size,
                    |i, j| f32::from(hm.get_height(i, j)) * MAP_HEIGHT_SCALE,
                    |i, j| mesh.flip_state(i, j),
                );
            }
            out.water_style = Some(WaterStyle {
                texture: t.standing_water_texture.clone(),
                additive: t.additive_blend != FALSE,
                standing_color: [
                    t.standing_water_color.red,
                    t.standing_water_color.green,
                    t.standing_water_color.blue,
                ],
                water_diffuse: [d.red, d.green, d.blue, d.alpha],
                ambient,
                lights,
            });
        }
        out
    }
}

/// A plain box for an object whose template has no model: `center` is the middle of the base.
#[derive(Clone, Copy, Debug)]
pub struct FrameBox {
    pub center: [f32; 3],
    pub size: [f32; 3],
    pub yaw: f32,
    pub color: [f32; 3],
}

/// The shroud texture of the local player, as pixels with its transform.
#[derive(Clone, Debug)]
pub struct ShroudFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub offset: [f32; 2],
    pub scale: [f32; 2],
}

/// Everything one frame draws besides the terrain.
#[derive(Clone, Debug, Default)]
pub struct FrameLayers {
    pub boxes: Vec<FrameBox>,
    /// The objects whose model is named and did not load, as `Template (model)`: nothing is drawn
    /// for them. Objects with no model to draw (`W3DDefaultDraw`) are not listed.
    pub unmodelled: Vec<(ObjectId, String)>,
    /// Roads, decals, models and water, in that order.
    pub objects: Vec<ObjectDraw>,
    pub batches: Vec<ParticleBatch>,
    pub shroud: Option<ShroudFrame>,
    /// `Extras::fog_light`.
    pub fog_light: f32,
    /// Objects the local player does not see at all.
    pub hidden: usize,
    /// Objects outside the view (see [`FrameSource::cull`]).
    pub culled: usize,
    /// The shoreline tiles' triangles, `[x, y, z, t]` per vertex, and the destination alpha
    /// elsewhere (`TransparentWaterMinOpacity`), when the water's edge is soft.
    pub shoreline: Vec<[f32; 4]>,
    pub water_min_opacity: Option<f32>,
    /// The objects posed this frame (not hidden, not culled), in id order: the caller passes
    /// them to [`crate::live_client::LiveClient::sync_drawn`] once the frame is drawn.
    pub drawn: Vec<ObjectId>,
    /// The shadow volumes of the models with `SHADOW_VOLUME` (`W3DVolumetricShadow`): triangles,
    /// three vertices each, in world space.
    pub shadow_volumes: Vec<[f32; 3]>,
    /// Where the objects of the player the camera looks over stand (the local player's, else the
    /// first coloured player's).
    pub focus: Vec<[f32; 3]>,
    /// The light map and the cloud shadows over the terrain.
    pub terrain_noise: TerrainNoise,
}

/// The two noise textures `HeightMapRenderObjClass::Render` multiplies over the terrain and the
/// extra blend tiles (`terrainnoise2.nvp`: base, times the vertex light, times the cloud, times
/// the light map), each mapped by world x and y over 31.5 tiles (`STRETCH_FACTOR`) and repeated.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TerrainNoise {
    /// `m_stageThreeTexture`, `LightMapTerrainTextureClass`: `TSNoiseUrb.tga` (the macro texture
    /// name is empty unless a script sets it), when `m_useLightMap`.
    pub light_map: Option<String>,
    /// `m_stageTwoTexture`, `CloudMapTerrainTextureClass`: `TSCloudMed.tga`, when `useCloud()`.
    pub cloud: Option<String>,
    /// `TerrainShader2Stage::m_xOffset`, `m_yOffset`: the cloud's uv offset.
    pub cloud_offset: [f32; 2],
}

/// `LightMapTerrainTextureClass`'s default texture.
pub const LIGHT_MAP_TEXTURE: &str = "TSNoiseUrb.tga";
/// `CloudMapTerrainTextureClass`'s texture.
pub const CLOUD_MAP_TEXTURE: &str = "TSCloudMed.tga";
/// The world size one repeat of either noise texture covers: `1 / STRETCH_FACTOR`, 63 / 2 tiles.
pub const NOISE_WORLD_SIZE: f32 = 63.0 * 10.0 / 2.0;

/// `TerrainShader2Stage::updateCloud` after `seconds` of drawing: the offset moves by -0.02 and
/// -0.03 a second, and its whole part is dropped (towards zero).
pub fn cloud_offset(seconds: f32) -> [f32; 2] {
    let x = -0.02f32 * seconds;
    let y = 1.5 * -0.02f32 * seconds;
    // `m_xOffset -= (Int)m_xOffset`.
    [x - (x as i32) as f32, y - (y as i32) as f32]
}

impl TerrainNoise {
    /// What the reference draws with: the light map when `m_useLightMap`, the clouds when
    /// `BaseHeightMapRenderObjClass::useCloud` (`m_useCloudMap`, and not at night), moved for
    /// `seconds` of play.
    pub fn from_global(g: &zh_logic::gamelogic::global_data::GlobalData, seconds: f32) -> Self {
        use zh_logic::gamelogic::global_data::TimeOfDay;
        let cloud = g.use_cloud_map != 0 && g.time_of_day != TimeOfDay::Night;
        Self {
            light_map: (g.use_light_map != 0).then(|| LIGHT_MAP_TEXTURE.to_owned()),
            cloud: cloud.then(|| CLOUD_MAP_TEXTURE.to_owned()),
            cloud_offset: cloud_offset(seconds),
        }
    }
}

/// What a frame reads.
pub struct FrameSource<'a> {
    pub sim: &'a SimContext,
    pub frame: u32,
    /// The player whose shroud and fog apply, `None` to see everything.
    pub local_player: Option<i32>,
    pub map: &'a MapLayers,
    pub mesh: &'a TerrainMesh,
    pub client: &'a LiveClient,
    pub tracker: &'a ShroudTracker,
    pub effects: Option<&'a LiveEffects>,
    pub toggles: LayerToggles,
    /// The row-major world-to-clip matrix of the view: objects whose bounds lie wholly outside
    /// it are not posed or drawn. `None` draws every object.
    pub cull: Option<[[f32; 4]; 4]>,
}

/// Whether a sphere at `p` of `radius` lies wholly outside the frustum of `m` (a row-major
/// world-to-clip matrix with depth `0..w`). Conservative: a sphere outside two planes' corner
/// region but not wholly behind either one is kept.
pub fn outside_frustum(m: &[[f32; 4]; 4], p: [f32; 3], radius: f32) -> bool {
    // Whether the sphere is wholly on the outer side of the plane `a + sign * b`: the distance
    // to the plane is below `-radius`, compared squared so that no root is taken.
    let beyond = |a: [f32; 4], sign: f32, b: [f32; 4]| -> bool {
        let n = [a[0] + sign * b[0], a[1] + sign * b[1], a[2] + sign * b[2], a[3] + sign * b[3]];
        let dot = n[0] * p[0] + n[1] * p[1] + n[2] * p[2] + n[3];
        let len2 = n[0] * n[0] + n[1] * n[1] + n[2] * n[2];
        dot < 0.0 && dot * dot > radius * radius * len2
    };
    let w = m[3];
    beyond(w, 1.0, m[0])
        || beyond(w, -1.0, m[0])
        || beyond(w, 1.0, m[1])
        || beyond(w, -1.0, m[1])
        || beyond(m[2], 0.0, m[2])
        || beyond(w, -1.0, m[2])
}

/// Builds the layers of one frame from the simulation (the shared body of the replay example and
/// the game window). `assets` are the models; without them every object is a box.
pub fn build_frame_layers(src: &FrameSource, mut assets: Option<&mut ModelAssets>) -> FrameLayers {
    let _t_all = crate::prof::scope("scene_build");
    let sim = src.sim;
    let world = &sim.world;
    let mut out = FrameLayers::default();
    let mut decals: Vec<Decal> = Vec::new();
    let mut focus_color: Option<i32> = None;
    // The particle emitters of the models, with the object they belong to.
    let mut emitters: Vec<(u32, crate::w3d_emitter::EmitterInstance)> = Vec::new();
    for raw in 1..world.next_object_id {
        let id = ObjectId(raw);
        let Some(rec) = world
            .objects
            .slot_by_id(id)
            .and_then(|s| world.objects.get(s))
        else {
            continue;
        };
        let sim_pos = rec.thing.get_position();
        let sim_pose = ([sim_pos.x, sim_pos.y, sim_pos.z], rec.thing.get_orientation());
        // Between the last two logic frames when the frame is drawn at a phase of the step.
        let pose = src.client.interpolated_pose(id, sim_pose);
        let p = Coord3D::new(pose.0[0], pose.0[1], pose.0[2]);
        let yaw = pose.1;
        let owner = sim.player_of_team(rec.team_id);
        let player_color = owner.map_or(0, |pl| pl.color);
        let color = crate::house_color::indicator_color(rec.indicator_color, player_color);
        let looked_at = match src.local_player {
            Some(n) => owner.is_some_and(|pl| pl.index == n),
            None => {
                player_color & 0xff_ffff != 0xff_ffff
                    && *focus_color.get_or_insert(player_color) == player_color
            }
        };
        if looked_at {
            out.focus.push([p.x, p.y, p.z]);
        }
        // What the local player sees of it: nothing under shroud, a ghost of a fogged structure.
        let shown = src.local_player.map_or(DrawShroud::Clear, |n| {
            src.tracker.status(sim, id, n, src.frame)
        });
        if shown == DrawShroud::Hidden {
            out.hidden += 1;
            continue;
        }
        // `Drawable::draw` returns for a hidden drawable (a beacon hidden from the local player).
        if src.client.drawables().get(id).is_some_and(|d| d.is_effectively_hidden()) {
            out.hidden += 1;
            continue;
        }
        let template = rec.thing.get_template(&sim.rules.thing_factory);
        // Out of sight (with room for its shadow and its tallest part): nothing to pose.
        if let Some(m) = &src.cull {
            let g = &rec.geometry;
            let reach = g
                .get_major_radius()
                .max(g.get_minor_radius())
                .max(template.shadow_size_x)
                .max(template.shadow_size_y);
            let radius = reach * 1.5 + g.get_max_height_above_position() + 60.0;
            if outside_frustum(m, [p.x, p.y, p.z], radius) {
                out.culled += 1;
                continue;
            }
        }
        out.drawn.push(id);
        // The decal shadow of a template that asks for one (`W3DProjectedShadowManager`).
        let mut volume_caster = false;
        if shown != DrawShroud::Ghost && src.toggles.shadows {
            if let Some(kind) = decal_kind(template.get_shadow_type()) {
                if template.shadow_size_x > 0.0 && template.shadow_size_y > 0.0 {
                    let name = template.shadow_texture_name.as_str();
                    decals.push(Decal {
                        position: [p.x, p.y],
                        yaw,
                        size: [template.shadow_size_x, template.shadow_size_y],
                        texture: if name.len() <= 1 {
                            "shadow".into()
                        } else {
                            format!("{name}.tga")
                        },
                        kind,
                    });
                }
            }
            volume_caster = template.get_shadow_type() & SHADOW_VOLUME != 0;
        }
        let have_models = assets.is_some();
        let mut drawn = match assets.as_deref_mut() {
            Some(a) => {
                let _t = crate::prof::scope("  object_draws");
                src.client.object_draws(sim, id, a, color)
            }
            None => Vec::new(),
        };
        for d in &mut drawn {
            move_draw(d, sim_pose, pose);
        }
        if volume_caster {
            if drawn.is_empty() {
                // Without models loaded at all: a multiplicative blob the size of the
                // footprint, under the decal pipeline, as the stand-in of the box.
                if have_models {
                    // No model, no shadow volume.
                } else {
                let g = &rec.geometry;
                decals.push(Decal {
                    position: [p.x, p.y],
                    yaw,
                    size: [
                        (g.get_major_radius() * 2.2).max(8.0), // determinism-ok: client drawing, not logic; a literal bound
                        (g.get_minor_radius() * 2.2).max(8.0), // determinism-ok: client drawing, not logic; a literal bound
                    ],
                    texture: "shadow.tga".into(),
                    kind: DecalKind::Multiplicative,
                });
                }
            } else if src.map.sun_position[2] > 0.0 {
                // `W3DVolumetricShadow`: the volume of each model of the drawable, down to the
                // floor `updateOptimalExtrusionPadding` finds under its reach.
                for d in &drawn {
                    let floor = draw_bounds(d).map_or(
                        src.map.min_height - SHADOW_EXTRUSION_BUFFER,
                        |b| {
                            extrusion_floor(b, p.z, src.map.sun_position, |x, y| {
                                src.sim.terrain.get_ground_height(x, y, None)
                            })
                        },
                    );
                    out.shadow_volumes
                        .extend(object_volume(d, src.map.sun_position, floor));
                }
            }
        }
        for d in &mut drawn {
            emitters.extend(d.emitters.drain(..).map(|e| (id.0 as u32, e)));
            d.shrouded = shown == DrawShroud::Partial;
            d.fogged = shown == DrawShroud::Ghost;
        }
        if drawn.is_empty() && have_models {
            // The reference draws nothing for a drawable without a model: `W3DDefaultDraw` has
            // none, and a missing asset is only asserted on. The list keeps the missing ones.
            for model in src.client.missing_models(sim, id, assets.as_deref_mut().expect("models")) {
                out.unmodelled
                    .push((id, format!("{} ({model})", template.get_name())));
            }
        } else if drawn.is_empty() {
            let g = &rec.geometry;
            let (major, minor) = (g.get_major_radius().max(3.0), g.get_minor_radius().max(3.0)); // determinism-ok: client drawing, not logic; a literal bound
            out.boxes.push(FrameBox {
                center: [p.x, p.y, p.z],
                size: [
                    major * 2.0,
                    minor * 2.0,
                    g.get_max_height_above_position().max(6.0), // determinism-ok: client drawing, not logic; a literal bound
                ],
                yaw,
                color: [0.6, 0.6, 0.6],
            });
        }
        out.objects.extend(drawn);
    }
    // The tracers in flight are drawables of their own (`W3DTracerDraw`).
    if let Some(e) = src.effects {
        out.objects
            .extend(e.tracers.iter().filter_map(|t| tracer_draw(t, src.frame)));
    }
    // After the models, in the order the example always drew them: roads, decals, water.
    if src.toggles.roads {
        out.objects.extend(src.map.roads.iter().cloned());
    }
    // The scorch marks, over the roads (`W3DScorch::drawScorches`).
    if let (Some(e), Some(hm)) = (src.effects, src.map.height_map.as_ref()) {
        let shade = if src.map.terrain_shade == [0.0; 3] {
            [0.5; 3]
        } else {
            src.map.terrain_shade
        };
        out.objects.extend(scorch_draw(&e.scorches, hm, shade, &|x, y| {
            src.mesh.flip_state(x, y)
        }));
    }
    if let Some(hm) = src.map.height_map.as_ref() {
        let terrain = MapTerrain {
            height_map: hm,
            mesh: src.mesh,
        };
        out.objects
            .extend(decals.iter().map(|d| decal_draw(d, &terrain)));
    }
    // The water areas, animated by the frame.
    if src.toggles.water {
        // The water a flood wave has pushed over the ground joins the map's water areas.
        let flood = src.effects.map(|e| e.flood.polygons()).unwrap_or_default();
        if let (false, Some(style)) = (
            src.map.water_polygons.is_empty() && flood.is_empty(),
            &src.map.water_style,
        ) {
            let v_origin = 0.002 * src.frame as f32;
            let soft = src.map.soft_water.is_some();
            if flood.is_empty() {
                out.objects.push(water_draw_soft(
                    &src.map.water_polygons,
                    style,
                    v_origin,
                    soft,
                ));
            } else {
                let mut all = src.map.water_polygons.clone();
                all.extend(flood);
                out.objects.push(water_draw_soft(&all, style, v_origin, soft));
            }
            // The destination alpha the lakes blend by.
            if let Some(edge) = src.map.soft_water {
                out.water_min_opacity = Some(edge.min_opacity);
                out.shoreline = src
                    .map
                    .shoreline
                    .iter()
                    .map(|(p, t)| [p[0], p[1], p[2], *t])
                    .collect();
            }
        }
    }
    let _t = crate::prof::scope("  particles+shroud");
    out.batches = src
        .effects
        .map(|e| gather_batches(&e.particles))
        .unwrap_or_default();
    // The model emitters, a function of the time (see `w3d_emitter`): the logic frame at 30 a
    // second.
    let time = src.frame as f32 / 30.0; // determinism-ok: client drawing, not logic
    for (n, (object, mut e)) in emitters.into_iter().enumerate() {
        e.seed ^= object.wrapping_mul(0x9E37_79B9);
        if let Some(b) = e.batch(time, 0x4000_0000 + n as u32) {
            out.batches.push(b);
        }
    }
    // The noise over the terrain; the clouds move with the time drawn, a logic frame's worth a
    // frame at the normal speed.
    out.terrain_noise = TerrainNoise::from_global(&sim.rules.global_data, src.frame as f32 / 30.0);
    // The shroud of the local player.
    let settings = ShroudSettings::from_global(&sim.rules.global_data);
    out.fog_light = settings.fogged_light_fraction();
    // With no local player every cell is clear, but the texture is still drawn: `W3DShroud` exists
    // whenever the terrain does, and its border pixel (`m_boderShroudLevel`, the shroud level) is
    // what blacks out the terrain beyond the map's playable area, with a bilinear edge one cell
    // wide.
    {
        let t = match src.local_player {
            Some(n) => ShroudTexture::from_sim(sim, n, settings),
            None => ShroudTexture::all_clear(sim, settings),
        };
        let (offset, scale) = t.uv_transform();
        out.shroud = Some(ShroudFrame {
            width: t.texture_width,
            height: t.texture_height,
            rgba: t.render_rgba(),
            offset,
            scale,
        });
    }
    out
}

#[cfg(test)]
mod noise_tests {
    use super::*;
    use zh_logic::gamelogic::global_data::{GlobalData, TimeOfDay};

    #[test]
    fn the_clouds_move_as_update_cloud_moves_them() {
        // Five seconds: the offset the offscreen reference drew frame 150 with.
        let [x, y] = cloud_offset(5.0);
        assert!((x + 0.1).abs() < 1e-6 && (y + 0.15).abs() < 1e-6, "{x} {y}");
        // The whole part is dropped towards zero.
        let [x, _] = cloud_offset(60.0);
        assert!((x + 0.2).abs() < 1e-5, "{x}");
    }

    #[test]
    fn the_options_gate_the_noise_and_night_has_no_clouds() {
        let mut g = GlobalData::default();
        g.use_light_map = 1;
        g.use_cloud_map = 1;
        let n = TerrainNoise::from_global(&g, 0.0);
        assert_eq!(n.light_map.as_deref(), Some(LIGHT_MAP_TEXTURE));
        assert_eq!(n.cloud.as_deref(), Some(CLOUD_MAP_TEXTURE));
        g.time_of_day = TimeOfDay::Night;
        assert_eq!(TerrainNoise::from_global(&g, 0.0).cloud, None);
        g.use_light_map = 0;
        assert_eq!(TerrainNoise::from_global(&g, 0.0).light_map, None);
    }
}
