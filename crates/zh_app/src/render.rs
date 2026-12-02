//! A frame of the game as pixels: the terrain of the map, each object's model (or a box), and the
//! particles, drawn by `zh_render` offscreen from the app's view.
//!
//! The scene is built the way `crates/zh_render/examples/render_replay.rs` builds it, from the
//! live client's drawables each frame. Left out of this first slice (the example has them): the
//! roads, the water areas, the decal and volume shadows, the shroud and fog of war, and the
//! selection circles and health bars. A frame shows retail content, so never commit one.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use zh_assets::map;
use zh_client_core::house_color::{is_colored, is_house_color_texture, recolor_texture};
use zh_client_core::model_scene::ObjectDraw;
use zh_client_core::particle_draw::gather_batches;
use zh_client_core::terrain_mesh::{build_terrain_mesh, MeshOptions, TerrainMesh};
use zh_common::types::ObjectId;
use zh_render::texture::{dds_image, tga_image};
use zh_render::{
    build_atlas, procedural_class_image, texture_key, view_projection, BoxInstance, Extras, Image,
    Renderer, TextureKey,
};

use crate::app::{App, Logic};

/// Reads a file of the installed game by its archive path (`Art\Textures\x.tga`).
pub type FileReader = Arc<dyn Fn(&str) -> Option<Vec<u8>>>;

/// The map's terrain, and the textures the frames have loaded.
pub struct MapScene {
    pub mesh: TerrainMesh,
    pub atlas: Image,
    read: FileReader,
    textures: BTreeMap<TextureKey, Image>,
    /// Textures that could not be read, so they are not asked for again.
    missing: BTreeSet<TextureKey>,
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

impl MapScene {
    /// The terrain of a map's bytes (compressed or not), its tile atlas from the game's textures.
    pub fn build(map_bytes: &[u8], read: FileReader) -> Result<Self, String> {
        let raw = map::decompress(map_bytes).map_err(|e| format!("{e:?}"))?;
        let visual = map::parse(&raw).map_err(|e| format!("{e:?}"))?;
        let mesh =
            build_terrain_mesh(&visual, MeshOptions::default()).ok_or("the map has no terrain")?;
        let bt = visual
            .blend_tile_data
            .as_ref()
            .ok_or("the map has no tile data")?;
        let ini = read("Data\\INI\\Terrain.ini")
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default();
        let textures = terrain_textures(&ini);
        let widths: Vec<i32> = bt.texture_classes.iter().map(|c| c.width).collect();
        let images: Vec<Option<Image>> = bt
            .texture_classes
            .iter()
            .enumerate()
            .map(|(k, c)| {
                let image = textures
                    .iter()
                    .find(|(n, _)| *n == c.name.to_ascii_lowercase())
                    .and_then(|(_, f)| read(&format!("Art\\Terrain\\{f}")))
                    .and_then(|b| tga_image(&b));
                Some(image.unwrap_or_else(|| procedural_class_image(k, 128)))
            })
            .collect();
        let atlas = build_atlas(&mesh.atlas, &widths, &images);
        Ok(Self {
            mesh,
            atlas,
            read,
            textures: BTreeMap::new(),
            missing: BTreeSet::new(),
        })
    }

    /// Loads the texture a model names (`Art\Textures` as a TGA or a DDS), recoloured by the house
    /// colour when it is a `ZHC` texture, unless the cache has it.
    fn ensure_texture(&mut self, name: &str, color: i32) {
        let key = texture_key(name, color);
        if self.textures.contains_key(&key) || self.missing.contains(&key) {
            return;
        }
        let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
        let mut image = None;
        'found: for dir in ["Art\\Textures", "Data\\English\\Art\\Textures"] {
            for (ext, dds) in [("tga", false), ("dds", true)] {
                let Some(bytes) = (self.read)(&format!("{dir}\\{stem}.{ext}")) else {
                    continue;
                };
                image = if dds {
                    dds_image(&bytes)
                } else {
                    tga_image(&bytes)
                };
                if image.is_some() {
                    break 'found;
                }
            }
        }
        match image {
            Some(mut image) => {
                if is_colored(color) && is_house_color_texture(name) {
                    recolor_texture(name, &mut image.rgba, color);
                }
                self.textures.insert(key, image);
            }
            None => {
                self.missing.insert(key);
            }
        }
    }
}

/// Draws the app's view of the game into `width` by `height` RGBA pixels.
pub fn draw<L: Logic>(
    app: &mut App<L>,
    renderer: &Renderer,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, String> {
    let App {
        logic,
        view,
        client,
        effects,
        models,
        scene,
        ..
    } = app;
    let sim = logic.sim().ok_or("this game has no simulation to draw")?;
    let scene = scene.as_mut().ok_or("this game has no map to draw")?;
    view.resize(width as i32, height as i32);
    let camera = view.camera();

    // The objects: each drawable's model for its condition, posed and coloured by its player; a
    // box where the template has no model.
    let mut boxes = Vec::new();
    let mut objects: Vec<ObjectDraw> = Vec::new();
    let world = &sim.world;
    for raw in 1..world.next_object_id {
        let id = ObjectId(raw);
        let Some(rec) = world
            .objects
            .slot_by_id(id)
            .and_then(|s| world.objects.get(s))
        else {
            continue;
        };
        let color = sim.player_of_team(rec.team_id).map_or(0, |pl| pl.color);
        let drawn = match models.as_mut() {
            Some(m) => client.object_draws(sim, id, &mut m.assets, color),
            None => Vec::new(),
        };
        if drawn.is_empty() {
            let p = rec.thing.get_position();
            let g = &rec.geometry;
            let (major, minor) = (g.get_major_radius().max(3.0), g.get_minor_radius().max(3.0));
            boxes.push(BoxInstance {
                center: [p.x, p.y, p.z],
                size: [
                    major * 2.0,
                    minor * 2.0,
                    g.get_max_height_above_position().max(6.0),
                ],
                yaw: rec.thing.get_orientation(),
                color: [0.6, 0.6, 0.6],
            });
        }
        objects.extend(drawn);
    }
    let batches = effects
        .as_ref()
        .map(|e| gather_batches(&e.particles))
        .unwrap_or_default();
    for obj in &objects {
        for g in obj.meshes.iter().flat_map(|m| &m.groups) {
            if let Some(name) = &g.texture {
                scene.ensure_texture(name, obj.house_color);
            }
        }
    }
    for b in &batches {
        scene.ensure_texture(&b.texture.to_ascii_lowercase(), 0);
    }
    let frame = zh_render::Scene {
        mesh: &scene.mesh,
        atlas: &scene.atlas,
        boxes: &boxes,
        objects: &objects,
        textures: &scene.textures,
        view_proj: view_projection(&camera, 10.0),
        width,
        height,
        clear: [0.05, 0.07, 0.12],
    };
    let extras = Extras {
        shroud: None,
        fog_light: 1.0,
        particles: &batches,
    };
    Ok(renderer.render_with(&frame, &extras))
}
