//! Plays a replay to frame N over the ported simulation and writes a PNG of the tactical view:
//! the terrain of the replay's map with its tile textures, and each object's model (posed, textured, in its player's colour), or a box where it has none.
//!
//!   cargo run --release -p zh_render --example render_replay -- <replay> <frame> <out.png> [width height]
//!
//! Reads the installed game in place (`ZH_DIR`, `ZH_USER_DIR` as `zh-sim` does). Renders offscreen
//! only: no window is created. The PNG shows retail content, so write it outside the repository.

use std::path::{Path, PathBuf};
use std::time::Instant;

use std::collections::BTreeMap;
use std::rc::Rc;
use zh_assets::map;
use zh_client_core::terrain_mesh::{build_terrain_mesh, MeshOptions};
use zh_common::io::archive_file_system::ArchiveFilter;
use zh_common::io::file::OsDiskFileHost;
use zh_common::io::recorder::ReplayReader;
use zh_common::types::ObjectId;
use zh_logic::gamelogic::game_engine::{mount_game_archives, GameDataLoader};
use zh_logic::gamelogic::game_logic::ReplayGameRules;
use zh_logic::gamelogic::session::GameSession;
use zh_logic::gamelogic::start_files::{load_model_bones, start_parms};

use zh_client_core::house_color::{is_colored, is_house_color_texture, recolor_texture};
use zh_client_core::live_client::LiveClient;
use zh_client_core::live_effects::{EventQueue, LiveEffects};
use zh_client_core::particle_draw::gather_batches;
use zh_client_core::particle_sys::ParticleSettings;
use zh_client_core::model_assets::{ModelAssets, Plain};
use zh_client_core::model_draw::{AnimInfo, RenderEnv, RenderKind};
use zh_client_core::model_scene::ObjectDraw;
use zh_client_core::roads::{build_roads, road_draw, MapTerrain, RoadType};
use zh_client_core::shadow::{decal_draw, decal_kind, Decal, DecalKind};
use zh_client_core::shroud::{DrawShroud, ShroudSettings, ShroudTexture, ShroudTracker};
use zh_client_core::water::{water_draw, WaterPolygon, WaterStyle};
use zh_common::types::FALSE;
use zh_logic::object::thing_template::SHADOW_VOLUME;
use zh_logic::spatial::PolygonTriggerList;
use zh_render::texture::{dds_image, tga_image};
use zh_render::{
    build_atlas, default_view_camera, png, procedural_class_image, texture_key, view_projection,
    BoxInstance, Extras, Image, Renderer, Scene, ShroudImage, TextureKey, ViewDefaults,
};

/// The texture a model names, as an RGBA image: `Art\Textures` as a TGA or a DDS, recoloured by
/// the house colour when it is a `ZHC` texture.
fn load_texture(
    fs: &zh_common::io::big_file_system::BigFileSystem,
    name: &str,
    color: i32,
) -> Option<Image> {
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    let mut image = None;
    for dir in ["Art\\Textures", "Data\\English\\Art\\Textures"] {
        for (ext, dds) in [("tga", false), ("dds", true)] {
            let Some(f) = fs.open_file(&format!("{dir}\\{stem}.{ext}"), 0, ArchiveFilter::All)
            else {
                continue;
            };
            image = if dds {
                dds_image(f.as_bytes())
            } else {
                tga_image(f.as_bytes())
            };
            if image.is_some() {
                break;
            }
        }
        if image.is_some() {
            break;
        }
    }
    let mut image = image?;
    if is_colored(color) && is_house_color_texture(name) {
        recolor_texture(name, &mut image.rgba, color);
    }
    Some(image)
}

/// The `Texture =` file of each `Terrain <name>` block of `Terrain.ini`, by lower-case name.
fn terrain_textures(ini: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut current: Option<String> = None;
    for line in ini.lines() {
        let line = line.split(';').next().unwrap_or("").trim();
        let mut words = line.split_whitespace();
        match (words.next(), words.next()) {
            (Some(k), Some(name)) if k.eq_ignore_ascii_case("Terrain") => {
                current = Some(name.to_ascii_lowercase())
            }
            (Some(k), Some("=")) if k.eq_ignore_ascii_case("Texture") => {
                if let (Some(name), Some(file)) = (&current, words.next()) {
                    out.push((name.clone(), file.to_string()));
                }
            }
            (Some(k), None) if k.eq_ignore_ascii_case("End") => current = None,
            _ => {}
        }
    }
    out
}

/// The asset manager as the client's draw modules ask it.
struct AssetsEnv<'a>(&'a mut ModelAssets);

impl RenderEnv for AssetsEnv<'_> {
    fn render_kind(&mut self, model: &str) -> RenderKind {
        let name = model.to_ascii_lowercase();
        if self.0.hlod(&name).is_some() {
            RenderKind::Hlod
        } else if matches!(self.0.plain(&name), Some(Plain::Mesh(_))) {
            RenderKind::Static
        } else {
            RenderKind::None
        }
    }
    fn anim(&mut self, name: &str) -> Option<AnimInfo> {
        let a = self.0.animation(&name.to_ascii_lowercase())?;
        Some(AnimInfo {
            num_frames: a.num_frames,
            frame_rate: a.frame_rate as f32,
        })
    }
}

fn main() -> Result<(), String> {
    // `--player N`: show what player N sees (the shroud and fog of war, the enemies hidden).
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut local_player: Option<i32> = None;
    if let Some(at) = args.iter().position(|a| a == "--player") {
        local_player = args.get(at + 1).and_then(|n| n.parse().ok());
        args.drain(at..(at + 2).min(args.len()));
    }
    let mut args = args.into_iter();
    let (replay, frames, out) = match (args.next(), args.next(), args.next()) {
        (Some(r), Some(f), Some(o)) => (
            r,
            f.parse::<u32>().map_err(|e| e.to_string())?,
            PathBuf::from(o),
        ),
        _ => return Err("usage: render_replay <replay> <frame> <out.png> [width height]".into()),
    };
    let width: u32 = args.next().and_then(|a| a.parse().ok()).unwrap_or(1280);
    let height: u32 = args.next().and_then(|a| a.parse().ok()).unwrap_or(720);

    let home = std::env::var("HOME").unwrap_or_default();
    let game_dir = std::env::var("ZH_DIR").unwrap_or_else(|_| format!("{home}/Games/generalszh"));
    let user_dir = std::env::var("ZH_USER_DIR")
        .unwrap_or_else(|_| format!("{home}/Library/Application Support/GeneralsX/GeneralsZH"));
    let path = if Path::new(&replay).is_file() {
        PathBuf::from(&replay)
    } else {
        Path::new(&user_dir).join("Replays").join(&replay)
    };
    let bytes = std::fs::read(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;

    let t0 = Instant::now();
    let fs = Rc::new(mount_game_archives(&OsDiskFileHost, &game_dir));
    let mut loader = GameDataLoader::new();
    loader.load_startup(&fs);
    let view_defaults = ViewDefaults {
        pitch_degrees: loader.rules.global_data.camera_pitch,
        yaw_degrees: loader.rules.global_data.camera_yaw,
        max_camera_height: loader.rules.global_data.max_camera_height,
    };
    let road_types: Vec<_> = loader.rules.terrain_roads.roads.clone();
    let shroud_settings = ShroudSettings::from_global(&loader.rules.global_data);
    let water_sets = loader.stores.client.water_sets.clone();
    let water_transparency = loader.stores.client.water_transparency.clone();
    let water_extent = (
        loader.rules.global_data.water_extent_x,
        loader.rules.global_data.water_extent_y,
    );
    let particle_templates = loader.stores.client.particle_systems.clone();
    let fx_lists = loader.stores.client.fx_lists.clone();
    let particle_settings = ParticleSettings {
        max_particle_count: loader.rules.global_data.max_particle_count.max(500),
        max_field_particle_count: loader.rules.global_data.max_field_particle_count,
        particle_scale: loader.rules.global_data.particle_scale,
        ..ParticleSettings::default()
    };
    let rules = ReplayGameRules::new(&loader);
    let reader =
        ReplayReader::open(&bytes, &rules).map_err(|e| format!("not a usable replay: {e:?}"))?;
    let options = reader.options.clone();
    let mut parms = start_parms(&fs, &loader, options, &game_dir, &user_dir)
        .ok_or("the replay's map is not installed")?;
    parms.model_bones = Some(load_model_bones(&fs, &loader, &game_dir));
    let map_bytes = parms.map.bytes.clone();
    let mut session = GameSession::start(loader, parms, Some(reader))
        .map_err(|e| format!("game did not start: {e:?}"))?;
    // The models, and the client's drawables that follow the objects frame by frame.
    let reader = Rc::clone(&fs);
    let mut assets = ModelAssets::new(move |path: &str| {
        reader
            .open_file(path, 0, ArchiveFilter::All)
            .map(|f| f.as_bytes().to_vec())
    });
    let mut client = LiveClient::new();
    // The effects: the logic's weapon fire reaches the client through this sink.
    let events = EventQueue::new();
    if std::env::var("ZH_NO_SINK").is_err() {
        session.state.sim.client = events.sink();
    }
    let mut effects = LiveEffects::new(&particle_templates, &fx_lists, particle_settings, events);
    effects.local_player = local_player;
    if std::env::var("ZH_NO_EFFECTS").is_ok() {
        effects.particles.settings.use_fx = false;
    }
    let mut tracker = ShroudTracker::default();
    let mut frozen = 0;
    // `ZH_WAIT_FIRE=1`: past the requested frame, run on to the first shot and two frames more, so
    // the picture has muzzle flashes in it.
    let wait_fire = std::env::var("ZH_WAIT_FIRE").is_ok();
    let fired_at_start = |e: &LiveEffects| e.stats.weapon_fire + e.stats.detonation;
    let mut fire_base: Option<u32> = None;
    let mut after_fire = 0;
    loop {
        if session.frame() >= frames {
            if !wait_fire {
                break;
            }
            let base = *fire_base.get_or_insert(fired_at_start(&effects));
            if fired_at_start(&effects) > base {
                after_fire += 1;
            }
            if after_fire > 2 {
                break;
            }
        }
        let before = session.frame();
        session
            .step()
            .map_err(|e| format!("frame {before}: {e:?}"))?;
        if session.frame() != before {
            client.update(
                &session.state.sim,
                &mut AssetsEnv(&mut assets),
                session.frame(),
            );
            if std::env::var("ZH_NO_EFFECTS").is_err() {
                effects.update(
                    &session.state.sim,
                    &client,
                    &mut assets,
                    session.frame(),
                );
            }
            if let Some(player) = local_player {
                tracker.observe(&session.state.sim, player, session.frame());
            }
        }
        frozen = if session.frame() == before {
            frozen + 1
        } else {
            0
        };
        if frozen > 100_000 {
            return Err("the game froze".into());
        }
    }
    let sim_time = t0.elapsed();

    // The terrain.
    let raw_map = map::decompress(&map_bytes).map_err(|e| format!("{e:?}"))?;
    let visual = map::parse(&raw_map).map_err(|e| format!("{e:?}"))?;
    let mesh =
        build_terrain_mesh(&visual, MeshOptions::default()).ok_or("the map has no terrain")?;
    let bt = visual.blend_tile_data.as_ref().unwrap();
    let ini = fs
        .open_file("Data\\INI\\Terrain.ini", 0, ArchiveFilter::All)
        .map(|f| String::from_utf8_lossy(f.as_bytes()).into_owned())
        .unwrap_or_default();
    let textures = terrain_textures(&ini);
    let widths: Vec<i32> = bt.texture_classes.iter().map(|c| c.width).collect();
    let mut missing = 0;
    let images: Vec<Option<Image>> = bt
        .texture_classes
        .iter()
        .enumerate()
        .map(|(k, c)| {
            let file = textures
                .iter()
                .find(|(n, _)| *n == c.name.to_ascii_lowercase())
                .map(|(_, f)| f.clone());
            let img = file
                .and_then(|f| fs.open_file(&format!("Art\\Terrain\\{f}"), 0, ArchiveFilter::All))
                .and_then(|f| zh_render::texture::tga_image(f.as_bytes()));
            if img.is_none() {
                missing += 1;
            }
            Some(img.unwrap_or_else(|| procedural_class_image(k, 128)))
        })
        .collect();
    let atlas = build_atlas(&mesh.atlas, &widths, &images);

    // The objects: each drawable's model for its current condition, posed and coloured by its
    // player; a box where the template has no model.
    let t_models = Instant::now();
    let mut boxes = Vec::new();
    let mut objects: Vec<ObjectDraw> = Vec::new();
    let mut positions = Vec::new();
    let mut focus: Option<i32> = None;
    let mut hidden = 0;
    let mut decals: Vec<Decal> = Vec::new();
    let mut shadow_types: BTreeMap<i32, usize> = BTreeMap::new();
    let world = &session.state.sim.world;
    for id in 1..world.next_object_id {
        let Some(rec) = world
            .objects
            .slot_by_id(ObjectId(id))
            .and_then(|s| world.objects.get(s))
        else {
            continue;
        };
        let p = rec.thing.get_position();
        let yaw = rec.thing.get_orientation();
        let owner = session.state.sim.player_of_team(rec.team_id);
        let color = owner.map_or(0, |pl| pl.color);
        // The camera looks over the first player's objects (the neutral ones are white), or over
        // the local player's own.
        let looked_at = match local_player {
            Some(n) => owner.is_some_and(|pl| pl.index == n),
            None => color & 0xff_ffff != 0xff_ffff && *focus.get_or_insert(color) == color,
        };
        if looked_at {
            positions.push([p.x, p.y, p.z]);
        }
        // What the local player sees of it: nothing under shroud, a ghost of a fogged structure.
        let shown = local_player.map_or(DrawShroud::Clear, |n| {
            tracker.status(&session.state.sim, ObjectId(id), n, session.frame())
        });
        if shown == DrawShroud::Hidden {
            hidden += 1;
            continue;
        }
        // The decal shadow of a template that asks for one (`W3DProjectedShadowManager`).
        let template = rec
            .thing
            .get_template(&session.state.sim.rules.thing_factory);
        *shadow_types.entry(template.get_shadow_type()).or_insert(0) += 1;
        if shown != DrawShroud::Ghost && std::env::var("ZH_NO_SHADOWS").is_err() {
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
        }
        // Stand-in: a template with a volume shadow (`W3DVolumetricShadow`, not ported) gets a
        // multiplicative blob the size of its footprint, under the same decal pipeline.
        if shown != DrawShroud::Ghost
            && std::env::var("ZH_NO_SHADOWS").is_err()
            && template.get_shadow_type() & SHADOW_VOLUME != 0
        {
            let g = &rec.geometry;
            decals.push(Decal {
                position: [p.x, p.y],
                yaw,
                size: [
                    (g.get_major_radius() * 2.2).max(8.0),
                    (g.get_minor_radius() * 2.2).max(8.0),
                ],
                texture: "shadow.tga".into(),
                kind: DecalKind::Multiplicative,
            });
        }
        let mut drawn = client.object_draws(&session.state.sim, ObjectId(id), &mut assets, color);
        for d in &mut drawn {
            d.shrouded = shown == DrawShroud::Partial;
            d.fogged = shown == DrawShroud::Ghost;
        }
        let drew = !drawn.is_empty();
        objects.extend(drawn);
        if !drew {
            let g = &rec.geometry;
            let (major, minor) = (g.get_major_radius().max(3.0), g.get_minor_radius().max(3.0));
            boxes.push(BoxInstance {
                center: [p.x, p.y, p.z],
                size: [
                    major * 2.0,
                    minor * 2.0,
                    g.get_max_height_above_position().max(6.0),
                ],
                yaw,
                color: [0.6, 0.6, 0.6],
            });
        }
    }
    // The roads of the map (`W3DRoadBuffer`).
    let mut road_focus: Option<[f32; 3]> = None;
    if std::env::var("ZH_NO_ROADS").is_err() {
        if let Some(hm) = visual.height_map.as_ref() {
            let find = |name: &str| {
                road_types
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
                mesh: &mesh,
            };
            let layers = build_roads(&visual.objects, &find, &terrain);
            eprintln!(
                "roads: {} layers, {} triangles",
                layers.len(),
                layers.iter().map(|l| l.indices.len() / 3).sum::<usize>()
            );
            road_focus = layers
                .first()
                .and_then(|l| l.vertices.get(l.vertices.len() / 2))
                .map(|v| v.0);
            objects.extend(layers.iter().map(road_draw));
        }
    }
    if let Some(hm) = visual.height_map.as_ref() {
        let terrain = MapTerrain {
            height_map: hm,
            mesh: &mesh,
        };
        eprintln!(
            "shadows: {} decals, template shadow types {shadow_types:?}",
            decals.len()
        );
        objects.extend(decals.iter().map(|d| decal_draw(d, &terrain)));
    }
    // The water areas of the map (`WaterRenderObjClass::renderWater`).
    let mut triggers = PolygonTriggerList::new();
    let _ = triggers.parse_polygon_triggers_chunk_stream(
        &raw_map,
        water_extent.0 as i32,
        water_extent.1 as i32,
    );
    let polygons: Vec<WaterPolygon> = triggers
        .triggers()
        .iter()
        .filter(|t| t.is_water_area != FALSE)
        .map(|t| WaterPolygon {
            points: t.points.iter().map(|p| [p.x, p.y, p.z]).collect(),
            is_river: t.is_river != FALSE,
            river_start: t.river_start,
        })
        .collect();
    let tod = visual.lighting.as_ref().map_or(2, |l| l.time_of_day);
    let tod_name = ["MORNING", "AFTERNOON", "EVENING", "NIGHT"]
        .get((tod - 1).max(0) as usize)
        .copied()
        .unwrap_or("AFTERNOON");
    if !polygons.is_empty() && std::env::var("ZH_NO_WATER").is_err() {
        let set = water_sets.get(tod_name).cloned().unwrap_or_default();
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
        let style = WaterStyle {
            texture: water_transparency.standing_water_texture.clone(),
            additive: water_transparency.additive_blend != FALSE,
            standing_color: [
                water_transparency.standing_water_color.red,
                water_transparency.standing_water_color.green,
                water_transparency.standing_water_color.blue,
            ],
            water_diffuse: [d.red, d.green, d.blue, d.alpha],
            ambient,
            lights,
        };
        let water = water_draw(&polygons, &style, 0.002 * session.frame() as f32);
        eprintln!(
            "water: {} polygons, {} rivers, texture {}",
            polygons.len(),
            polygons.iter().filter(|p| p.is_river).count(),
            style.texture
        );
        objects.push(water);
    }
    let mut textures: BTreeMap<TextureKey, Image> = BTreeMap::new();
    let mut texture_misses = 0;
    for obj in &objects {
        for g in obj.meshes.iter().flat_map(|m| &m.groups) {
            let Some(name) = &g.texture else { continue };
            let key = texture_key(name, obj.house_color);
            if !textures.contains_key(&key) {
                match load_texture(&fs, name, key.1) {
                    Some(img) => {
                        textures.insert(key, img);
                    }
                    None => texture_misses += 1,
                }
            }
        }
    }
    // The particles: their batches, and the textures they name.
    let batches = gather_batches(&effects.particles);
    for b in &batches {
        let key = texture_key(&b.texture.to_ascii_lowercase(), 0);
        if !textures.contains_key(&key) {
            match load_texture(&fs, &b.texture, 0) {
                Some(img) => {
                    textures.insert(key, img);
                }
                None => texture_misses += 1,
            }
        }
    }
    let mut by_blend = [0usize; 5];
    for b in &batches {
        by_blend[b.shader.clamp(0, 4) as usize] += b.points.len();
    }
    eprintln!(
        "effects: {} systems, {} particles ({} additive, {} alpha, {} alpha-test, {} multiply); fx played: {} fire, {} detonation, {} triggered, {} damage, {} model systems; missing lists {:?}; queues: {} triggered, {} damage",
        effects.particles.particle_system_count(),
        effects.particles.particle_count(),
        by_blend[1],
        by_blend[2],
        by_blend[3],
        by_blend[4],
        effects.stats.weapon_fire,
        effects.stats.detonation,
        effects.stats.triggered,
        effects.stats.damage,
        effects.stats.model_systems,
        effects.stats.missing_lists.iter().take(5).collect::<Vec<_>>(),
        session.state.sim.world.triggered_fx_lists.len(),
        session.state.sim.world.triggered_damage_fx.len()
    );
    let model_time = t_models.elapsed();
    let colours: std::collections::BTreeSet<i32> = objects.iter().map(|o| o.house_color).collect();
    eprintln!(
        "house colours: {colours:x?}; camera target over {} objects",
        positions.len()
    );

    let playing: Vec<f32> = client
        .drawables()
        .iter()
        .flat_map(|d| &d.modules)
        .filter_map(|m| m.playing.as_ref().map(|p| p.clock.frame))
        .collect();
    eprintln!(
        "{} drawables, {} playing an animation, frames sum {:.1}",
        client.drawables().len(),
        playing.len(),
        playing.iter().sum::<f32>()
    );

    // The camera: the reference default view over the middle of the objects.
    let n = positions.len().max(1) as f32;
    let target = positions.iter().fold([0.0f32; 3], |a, b| {
        [a[0] + b[0] / n, a[1] + b[1] / n, a[2] + b[2] / n]
    });
    // `ZH_FOCUS_TURRET=1`: look at the first object whose turret is turned away from its rest
    // angle, and say which it is (a check that turrets follow their targets).
    let mut target = target;
    if std::env::var("ZH_FOCUS_TURRET").is_ok() {
        let sim = &session.state.sim;
        for id in 1..sim.world.next_object_id {
            let Some(rec) = sim
                .world
                .objects
                .slot_by_id(ObjectId(id))
                .and_then(|s| sim.world.objects.get(s))
            else {
                continue;
            };
            let (a, pitch) = zh_client_core::live_client::turret_angles(sim, rec, 0);
            if a.abs() > 0.2 {
                let p = rec.thing.get_position();
                eprintln!(
                    "turret of object {id} ({}) at {a:.2} rad, pitch {pitch:.2}, body yaw {:.2}",
                    rec.thing.get_template(&sim.rules.thing_factory).get_name(),
                    rec.thing.get_orientation()
                );
                target = [p.x, p.y, p.z];
                break;
            }
        }
    }
    // `ZH_FOCUS_FX=1`: look at the last weapon or triggered effect; `ZH_FOCUS_AT=x,y`: look at
    // that map position (to follow one place across frames).
    if std::env::var("ZH_FOCUS_FX").is_ok() {
        if let Some(p) = effects.last_fx {
            eprintln!("last effect at {:.0},{:.0},{:.0}", p.x, p.y, p.z);
            target = [p.x, p.y, p.z];
        }
    }
    if let Ok(at) = std::env::var("ZH_FOCUS_AT") {
        let v: Vec<f32> = at.split(',').filter_map(|n| n.parse().ok()).collect();
        if v.len() >= 2 {
            target = [v[0], v[1], v.get(2).copied().unwrap_or(0.0)];
        }
    }
    // `ZH_FOCUS_WATER=1`: look at the first water area.
    if std::env::var("ZH_FOCUS_WATER").is_ok() {
        if let Some(p) = polygons.first() {
            let k = p.points.len().max(1) as f32;
            let sum = p.points.iter().fold([0.0f32; 3], |a, q| {
                [a[0] + q[0] as f32, a[1] + q[1] as f32, a[2] + q[2] as f32]
            });
            target = [sum[0] / k, sum[1] / k, sum[2] / k];
        }
    }
    // `ZH_FOCUS_ROAD=1`: look at the middle of the first road layer.
    if let (Ok(_), Some(p)) = (std::env::var("ZH_FOCUS_ROAD"), road_focus) {
        target = p;
    }
    let camera = default_view_camera(target, view_defaults, width as f32 / height as f32, 8000.0);
    let t1 = Instant::now();
    let renderer = Renderer::new().ok_or("no GPU adapter")?;
    let scene = Scene {
        mesh: &mesh,
        atlas: &atlas,
        boxes: &boxes,
        objects: &objects,
        textures: &textures,
        view_proj: view_projection(&camera, 10.0),
        width,
        height,
        clear: [0.05, 0.07, 0.12],
    };
    let shroud =
        local_player.map(|n| ShroudTexture::from_sim(&session.state.sim, n, shroud_settings));
    let shroud_pixels = shroud.as_ref().map(|t| (t.render_rgba(), t.uv_transform()));
    let extras = Extras {
        shroud: shroud
            .as_ref()
            .zip(shroud_pixels.as_ref())
            .map(|(t, (rgba, (offset, scale)))| ShroudImage {
                width: t.texture_width,
                height: t.texture_height,
                rgba,
                offset: *offset,
                scale: *scale,
            }),
        fog_light: shroud_settings.fogged_light_fraction(),
        particles: &batches,
    };
    if let Some(t) = &shroud {
        let mut counts = [0usize; 256];
        t.data
            .iter()
            .for_each(|&p| counts[zh_client_core::shroud::pixel_level(p) as usize] += 1);
        let list: Vec<_> = counts.iter().enumerate().filter(|(_, c)| **c > 0).collect();
        eprintln!(
            "shroud {}x{} cells, levels {list:?}",
            t.num_cells_x, t.num_cells_y
        );
    }
    // The logic's CRC, to compare runs with and without effects: they must agree.
    if let Ok(crc) = session.game_crc(zh_logic::gamelogic::game_crc::CrcStrings::Plain) {
        eprintln!(
            "game crc after objects {:08x}, seed {:08x}, after seed {:08x}",
            crc.after_objects, crc.seed_value, crc.after_seed
        );
    }
    let rgba = renderer.render_with(&scene, &extras);
    let file = png::encode_rgba(width, height, &rgba);
    std::fs::write(&out, &file).map_err(|e| e.to_string())?;
    eprintln!(
        "player {local_player:?}: {hidden} objects hidden by shroud\nframe {} on {} cells, {} models and {} boxes, {} textures ({} missing), {} of {} tile classes without a texture; sim {:.1}s, models {:.2}s, render {:.2}s on {}; {} bytes to {}",
        session.frame(),
        mesh.cells_x * mesh.cells_y,
        objects.len(),
        boxes.len(),
        textures.len(),
        texture_misses,
        missing,
        bt.texture_classes.len(),
        sim_time.as_secs_f32(),
        model_time.as_secs_f32(),
        t1.elapsed().as_secs_f32(),
        renderer.adapter_name,
        file.len(),
        out.display()
    );
    Ok(())
}
