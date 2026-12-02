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
use zh_client_core::model_assets::{ModelAssets, Plain};
use zh_client_core::model_draw::{AnimInfo, RenderEnv, RenderKind};
use zh_client_core::model_scene::ObjectDraw;
use zh_render::texture::{dds_image, tga_image};
use zh_render::{
    build_atlas, default_view_camera, png, procedural_class_image, texture_key, view_projection,
    BoxInstance, Image, Renderer, Scene, TextureKey, ViewDefaults,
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
    let mut args = std::env::args().skip(1);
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
    let mut frozen = 0;
    while session.frame() < frames {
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
    let visual = map::parse(&map::decompress(&map_bytes).map_err(|e| format!("{e:?}"))?)
        .map_err(|e| format!("{e:?}"))?;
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
        let color = session
            .state
            .sim
            .player_of_team(rec.team_id)
            .map_or(0, |pl| pl.color);
        // The camera looks over the first player's objects (the neutral ones are white).
        if color & 0xff_ffff != 0xff_ffff && *focus.get_or_insert(color) == color {
            positions.push([p.x, p.y, p.z]);
        }
        let drawn = client.object_draws(&session.state.sim, ObjectId(id), &mut assets, color);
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
    let rgba = renderer.render(&scene);
    let file = png::encode_rgba(width, height, &rgba);
    std::fs::write(&out, &file).map_err(|e| e.to_string())?;
    eprintln!(
        "frame {} on {} cells, {} models and {} boxes, {} textures ({} missing), {} of {} tile classes without a texture; sim {:.1}s, models {:.2}s, render {:.2}s on {}; {} bytes to {}",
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
