//! Plays a replay to frame N over the ported simulation and writes a PNG of the tactical view:
//! the terrain of the replay's map with its tile textures, and each object's model (posed, textured, in its player's colour), or a box where it has none.
//!
//!   cargo run --release -p zh_render --example render_replay -- <replay> <frame> <out.png> [width height]
//!
//! Reads the installed game in place (`ZH_DIR`, `ZH_USER_DIR` as `zh-sim` does). Renders offscreen
//! only: no window is created. The PNG shows retail content, so write it outside the repository.
//!
//! Pixel comparison with the reference renderer: `ZH_CAMERA_FILE=<ref.cam>` takes the camera that
//! `tests/cpp_harness/gen_render_ref.py shot` recorded, with width and height set to its tactical
//! view (1024 614); `ZH_NO_OBJECTS=1` leaves only terrain, water and roads. Then
//! `gen_render_ref.py compare <ref.png> <port.png> --crop 1024x614` gives the numbers.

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
use zh_client_core::particle_sys::ParticleSettings;
use zh_client_core::model_assets::{ModelAssets, Plain};
use zh_client_core::model_draw::{AnimInfo, RenderEnv, RenderKind};
use zh_client_core::frame_scene::{
    build_frame_layers, FrameSource, LayerToggles, MapLayers, WaterRules,
};
use zh_client_core::shroud::ShroudTracker;
use zh_render::texture::{dds_image, tga_image};
use zh_render::{
    build_atlas, default_view_camera, png, procedural_class_image, texture_key, view_projection,
    box_instances, frame_extras, Image, Renderer, Scene, TextureKey, ViewDefaults,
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

    let game_dir = zh_common::install_dirs::game_dir()
        .to_string_lossy()
        .into_owned();
    let user_dir = zh_common::install_dirs::user_dir()
        .to_string_lossy()
        .into_owned();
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
    let water_sets = loader.stores.client.water_sets.clone();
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
    eprintln!("replay frame count {}", reader.header.frame_count);
    let occupied = options.slots.iter().filter(|s| s.is_human() || s.is_ai()).count();
    // The map's `map.ini` may override the water's transparency (the soft shore edge).
    let water_transparency =
        loader.map_water_transparency(&fs, &String::from_utf8_lossy(&options.map));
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
    client.load_draws = zh_client_core::live_client::load_screen_draws(occupied);
    // `ZH_LOAD_DRAWS=n`: another count of load screen draws (the animation clock's lead).
    if let Some(n) = std::env::var("ZH_LOAD_DRAWS").ok().and_then(|v| v.parse().ok()) {
        client.load_draws = n;
    }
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
            // No view is drawn on the way to the frame: every animation moves as if it were
            // seen (the reference's camera before the shot is not reproduced here).
            client.sync_all();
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
            // `ZH_FIRE_LOG=n`: every n frames, the shots and detonations so far and the objects
            // alive, to find where a replay fights.
            if let Some(n) = std::env::var("ZH_FIRE_LOG").ok().and_then(|v| v.parse::<u32>().ok()) {
                if session.frame() % n.max(1) == 0 {
                    let alive = (1..session.state.sim.world.next_object_id)
                        .filter(|&i| session.state.sim.world.objects.slot_by_id(ObjectId(i)).is_some())
                        .count();
                    eprintln!(
                        "firelog {} fire {} det {} alive {alive}",
                        session.frame(),
                        effects.stats.weapon_fire,
                        effects.stats.detonation
                    );
                }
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

    // The layers of the frame: models (or boxes), roads, decal shadows, water, particles and the
    // shroud, built by the function the game window calls too.
    let t_models = Instant::now();
    let mut map_layers = MapLayers::build(
        &visual,
        &raw_map,
        &mesh,
        &session.state.sim.rules,
        &WaterRules {
            sets: water_sets,
            transparency: water_transparency,
        },
    );
    // `ZH_NO_SOFT_WATER=1`: the water's edge hard, as with `ShowSoftWaterEdge = no`.
    if std::env::var("ZH_NO_SOFT_WATER").is_ok() {
        map_layers.soft_water = None;
        map_layers.shoreline.clear();
    }
    eprintln!(
        "soft water edge: {:?}, {} shoreline vertices",
        map_layers.soft_water,
        map_layers.shoreline.len()
    );
    let toggles = LayerToggles {
        roads: std::env::var("ZH_NO_ROADS").is_err(),
        water: std::env::var("ZH_NO_WATER").is_err(),
        shadows: std::env::var("ZH_NO_SHADOWS").is_err(),
    };
    let layers = build_frame_layers(
        &FrameSource {
            sim: &session.state.sim,
            frame: session.frame(),
            local_player,
            map: &map_layers,
            mesh: &mesh,
            client: &client,
            tracker: &tracker,
            effects: Some(&effects),
            toggles,
            cull: None,
        },
        Some(&mut assets),
    );
    eprintln!(
        "roads: {} layers; water: {} polygons, {} rivers",
        map_layers.roads.len(),
        map_layers.water_polygons.len(),
        map_layers.water_polygons.iter().filter(|p| p.is_river).count()
    );
    let mut boxes = box_instances(&layers);
    let mut objects = layers.objects.clone();
    let positions = layers.focus.clone();
    let hidden = layers.hidden;
    let road_focus = map_layers.road_focus;
    let polygons = map_layers.water_polygons.clone();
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
    // The light map and the cloud map over the terrain. `ZH_LIGHT_MAP=0|1` and `ZH_CLOUD_MAP=0|1`
    // turn them off or on whatever `GameData.ini` says (the reference's LOD preset decides);
    // `ZH_CLOUD_OFFSET=x,y` puts the clouds where the reference's `TerrainShader2Stage` had them.
    let mut noise = layers.terrain_noise.clone();
    let flag = |var: &str| std::env::var(var).ok().map(|v| v == "1");
    if let Some(on) = flag("ZH_LIGHT_MAP") {
        noise.light_map = on.then(|| zh_client_core::frame_scene::LIGHT_MAP_TEXTURE.to_owned());
    }
    if let Some(on) = flag("ZH_CLOUD_MAP") {
        noise.cloud = on.then(|| zh_client_core::frame_scene::CLOUD_MAP_TEXTURE.to_owned());
    }
    if let Ok(v) = std::env::var("ZH_CLOUD_OFFSET") {
        let v: Vec<f32> = v.split(',').filter_map(|n| n.trim().parse().ok()).collect();
        if v.len() == 2 {
            noise.cloud_offset = [v[0], v[1]];
        }
    }
    for name in noise.light_map.iter().chain(noise.cloud.iter()) {
        let key = texture_key(&name.to_ascii_lowercase(), 0);
        match load_texture(&fs, name, 0) {
            Some(img) => {
                textures.insert(key, img);
            }
            None => eprintln!("no texture {name}"),
        }
    }
    eprintln!("terrain noise: {noise:?}");
    // The particles: their batches, and the textures they name.
    let batches = layers.batches.clone();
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
    eprintln!("tracers in flight: {}, scorch marks: {}", effects.tracers.len(), effects.scorches.len());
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
    // `ZH_LIST_OBJECTS=1`: every object's id, template, position and model condition state
    // count with `HideSubObject`/`ShowSubObject` (to pick a view for a comparison).
    if std::env::var("ZH_LIST_OBJECTS").is_ok() {
        let sim = &session.state.sim;
        for b in sim.bridge_list().into_iter().flat_map(|l| l.iter()) {
            let g = &b.geometry;
            eprintln!(
                "bridge {} object {} from {:.1},{:.1},{:.1} to {:.1},{:.1},{:.1} damage {:?}",
                b.template_name, b.object_id.0, g.from.x, g.from.y, g.from.z, g.to.x, g.to.y,
                g.to.z, b.damage_state
            );
        }
        for id in 1..sim.world.next_object_id {
            let Some(rec) = sim
                .world
                .objects
                .slot_by_id(ObjectId(id))
                .and_then(|s| sim.world.objects.get(s))
            else {
                continue;
            };
            let template = rec.thing.get_template(&sim.rules.thing_factory);
            let hide_show = zh_logic::object::model_bones::draw_specs(&sim.rules, template)
                .flat_map(|(_, s)| s.condition_states.iter())
                .filter(|c| !c.hide_show.is_empty())
                .count();
            let p = rec.thing.get_position();
            eprintln!(
                "object {id} {} at {:.3},{:.3},{:.3} angle {:.4} hide_show_states {hide_show}",
                template.get_name(),
                p.x,
                p.y,
                p.z, rec.thing.get_orientation()
            );
        }
    }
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
            // Every water area's extent, to pick a view.
            for q in &polygons {
                let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
                for p in &q.points {
                    lo = [lo[0].min(p[0] as f32), lo[1].min(p[1] as f32)];
                    hi = [hi[0].max(p[0] as f32), hi[1].max(p[1] as f32)];
                }
                let z = q.points.first().map_or(0.0, |p| p[2] as f32);
                eprintln!(
                    "water from {:.0},{:.0} to {:.0},{:.0} at z {z:.0}",
                    lo[0], lo[1], hi[0], hi[1]
                );
            }
        }
    }
    // `ZH_FOCUS_ROAD=1`: look at the middle of the first road layer.
    if let (Ok(_), Some(p)) = (std::env::var("ZH_FOCUS_ROAD"), road_focus) {
        target = p;
        eprintln!("road focus at {:.0},{:.0},{:.0}", p[0], p[1], p[2]);
    }
    let mut camera =
        default_view_camera(target, view_defaults, width as f32 / height as f32, 8000.0);
    let mut near = 10.0;
    let mut clear = [0.05, 0.07, 0.12];
    // `ZH_CAMERA_FILE=<file>`: the reference renderer's camera, as `gen_render_ref.py shot` writes
    // it (the 3x4 transform rows, the view plane min and max, near, far), and a black clear like
    // the reference's, for a pixel comparison. Pass the tactical view's size as width and height.
    if let Ok(file) = std::env::var("ZH_CAMERA_FILE") {
        let text = std::fs::read_to_string(&file).map_err(|e| format!("{file}: {e}"))?;
        let v: Vec<f32> = text
            .split_whitespace()
            .filter_map(|n| n.parse().ok())
            .collect();
        if v.len() != 18 {
            return Err(format!("{file}: {} numbers, not 18", v.len()));
        }
        for (r, row) in camera.transform.iter_mut().enumerate() {
            row.copy_from_slice(&v[4 * r..4 * r + 4]);
        }
        camera.view_min = [v[12], v[13]];
        camera.view_max = [v[14], v[15]];
        near = v[16];
        camera.far_clip = v[17];
        clear = [0.0, 0.0, 0.0];
    }
    // `ZH_NO_OBJECTS=1`: terrain, water and roads only, no models or boxes.
    if std::env::var("ZH_NO_OBJECTS").is_ok() {
        objects.clear();
        boxes.clear();
    }
    // `ZH_PIXEL_SHIFT=x,y`: move the image by a fraction of a pixel (right, down), on top of the
    // renderer's own half pixel (`d3d9_pixel_centers`), to measure an alignment.
    let mut view_proj = view_projection(&camera, near);
    if let Ok(v) = std::env::var("ZH_PIXEL_SHIFT") {
        let v: Vec<f32> = v.split(',').filter_map(|n| n.trim().parse().ok()).collect();
        if v.len() == 2 {
            let (dx, dy) = (2.0 * v[0] / width as f32, -2.0 * v[1] / height as f32);
            for c in 0..4 {
                view_proj[0][c] += dx * view_proj[3][c];
                view_proj[1][c] += dy * view_proj[3][c];
            }
        }
    }
    let t1 = Instant::now();
    let renderer = Renderer::new().ok_or("no GPU adapter")?;
    let scene = Scene {
        mesh: &mesh,
        atlas: &atlas,
        boxes: &boxes,
        objects: &objects,
        textures: &textures,
        view_proj,
        width,
        height,
        clear,
    };
    let extras = zh_render::Extras {
        light_map: noise.light_map.as_deref(),
        cloud_map: noise.cloud.as_deref(),
        cloud_offset: noise.cloud_offset,
        ..frame_extras(&layers)
    };
    if let Some(t) = &layers.shroud {
        eprintln!("shroud {}x{} texels", t.width, t.height);
    }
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
