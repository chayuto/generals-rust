//! A frame of the game as pixels: the terrain of the map, each object's model (or a box), and the
//! particles, drawn by `zh_render` offscreen from the app's view.
//!
//! The scene is built by `zh_client_core::frame_scene::build_frame_layers`, the function
//! `crates/zh_render/examples/render_replay.rs` calls too, so the example and the app draw the same
//! layers: models or boxes, roads, decal shadows, water, particles and the shroud of the viewing
//! player. Over it come the selection health bars and the drag box (`crate::selection_ui`).
//! A frame shows retail content, so never commit one.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use zh_assets::map;
use zh_client_core::frame_scene::{build_frame_layers, FrameSource, MapLayers, WaterRules};
use zh_client_core::house_color::{is_colored, is_house_color_texture, recolor_texture};
use zh_client_core::placement_ghost::ghost_draws;
use zh_client_core::terrain_mesh::{build_terrain_mesh, MeshOptions, TerrainMesh};
use zh_logic::sim::RulesRegistry;
use zh_render::texture::{dds_image, tga_image};
use zh_render::{
    box_instances, build_atlas, frame_extras, procedural_class_image, texture_key, view_projection,
    Extras, Image, Renderer, TextureKey,
};

use crate::app::{App, Logic};
use crate::selection_ui::{placement_ghosts, selection_overlay};

/// Reads a file of the installed game by its archive path (`Art\Textures\x.tga`).
pub type FileReader = Arc<dyn Fn(&str) -> Option<Vec<u8>>>;

/// Where the game looks for a texture: the language's folder first, because art with baked-in
/// text is localised (`GameFileClass::Set_Name`, `W3DFileSystem.cpp`), then the main one.
pub const TEXTURE_DIRS: [&str; 2] = ["Data\\English\\Art\\Textures", "Art\\Textures"];

/// The texture a file name stands for (`name` with any extension), as a TGA or a DDS from the
/// first of [`TEXTURE_DIRS`] that holds one that decodes.
pub fn texture_image(
    read: &dyn Fn(&str) -> Option<Vec<u8>>,
    name: &str,
) -> Option<zh_render::Image> {
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    for dir in TEXTURE_DIRS {
        for (ext, dds) in [("tga", false), ("dds", true)] {
            let Some(bytes) = read(&format!("{dir}\\{stem}.{ext}")) else {
                continue;
            };
            let image = if dds {
                dds_image(&bytes)
            } else {
                tga_image(&bytes)
            };
            if image.is_some() {
                return image;
            }
        }
    }
    None
}

/// The map's terrain, and the textures the frames have loaded.
pub struct MapScene {
    pub mesh: TerrainMesh,
    pub atlas: Image,
    /// The roads and water of the map.
    pub layers: MapLayers,
    /// The mean colour of each source tile (`TileData::getRGBDataForWidth(1)`), by tile index, and
    /// the tile of each cell with the map's size and border, for the radar's terrain colours
    /// (`WorldHeightMap::getTerrainColorAt`).
    pub tile_means: Vec<[u8; 3]>,
    pub cell_tiles: Vec<i16>,
    pub cell_dims: (i32, i32, i32),
    read: FileReader,
    /// The client INI's water tables the scene was built with, for [`MapScene::rebuilt`].
    water: WaterRules,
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
    pub fn build(
        map_bytes: &[u8],
        read: FileReader,
        rules: &RulesRegistry,
        water: &WaterRules,
    ) -> Result<Self, String> {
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
        let layers = MapLayers::build(&visual, &raw, &mesh, rules, water);
        let side = (zh_client_core::terrain_mesh::TILE_PIXEL_EXTENT / zh_render::ATLAS_SCALE) as u32;
        let tile_means: Vec<[u8; 3]> = (0..mesh.atlas.tile_loc.len())
            .map(|t| {
                if !mesh.atlas.tile_present[t] {
                    return [0; 3];
                }
                let (px, py) = mesh.atlas.tile_loc[t];
                let (x0, y0) = (
                    (px / zh_render::ATLAS_SCALE) as u32,
                    (py / zh_render::ATLAS_SCALE) as u32,
                );
                let mut sum = [0u32; 3];
                for y in y0..(y0 + side).min(atlas.height) {
                    for x in x0..(x0 + side).min(atlas.width) {
                        let i = ((y * atlas.width + x) * 4) as usize;
                        for c in 0..3 {
                            sum[c] += u32::from(atlas.rgba[i + c]);
                        }
                    }
                }
                let n = (side * side).max(1);
                [(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8]
            })
            .collect();
        let hm = visual.height_map.as_ref();
        let cell_dims = hm.map_or((0, 0, 0), |h| (h.width, h.height, h.border_size));
        Ok(Self {
            tile_means,
            cell_tiles: bt.tile_ndxes.clone(),
            cell_dims,
            mesh,
            atlas,
            layers,
            read,
            water: water.clone(),
            textures: BTreeMap::new(),
            missing: BTreeSet::new(),
        })
    }

    /// The scene of another map (or of the same map again) with this scene's file reader and
    /// water tables: a loaded game's terrain.
    pub fn rebuilt(&self, map_bytes: &[u8], rules: &RulesRegistry) -> Result<Self, String> {
        Self::build(map_bytes, Arc::clone(&self.read), rules, &self.water)
    }

    /// Loads the texture a model names (`Art\Textures` as a TGA or a DDS), recoloured by the house
    /// colour when it is a `ZHC` texture, unless the cache has it.
    pub fn ensure_texture(&mut self, name: &str, color: i32) {
        let key = texture_key(name, color);
        if self.textures.contains_key(&key) || self.missing.contains(&key) {
            return;
        }
        let image = texture_image(&*self.read, name);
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

/// The objects of the game whose model is named and does not load, as `Template (model)`: the
/// frame draws nothing for them. Nothing is culled or hidden by shroud, so this lists every object.
pub fn unmodelled_objects<L: Logic>(app: &mut App<L>) -> Vec<(zh_common::types::ObjectId, String)> {
    let App {
        logic,
        client,
        effects,
        models,
        scene,
        tracker,
        toggles,
        ..
    } = app;
    let (Some(sim), Some(scene)) = (logic.sim(), scene.as_mut()) else {
        return Vec::new();
    };
    build_frame_layers(
        &FrameSource {
            sim,
            frame: logic.frame(),
            local_player: None,
            map: &scene.layers,
            mesh: &scene.mesh,
            client,
            tracker,
            effects: effects.as_ref(),
            toggles: *toggles,
            cull: None,
        },
        models.as_mut().map(|m| &mut m.assets),
    )
    .unmodelled
}

/// Builds one frame's scene for the app's view and hands it, with its extras, to `f`: the
/// offscreen path reads the pixels back, the window path draws into its surface.
pub fn with_frame<L: Logic, R>(
    app: &mut App<L>,
    width: u32,
    height: u32,
    f: impl FnOnce(&zh_render::Scene, &Extras) -> R,
) -> Result<R, String> {
    with_frame_over(app, width, height, None, f)
}

/// The shell's quads and their textures, drawn over the whole frame (the in-game quit menu).
pub type OverFrame<'a> = (
    &'a [zh_render::OverlayQuad],
    Vec<zh_render::OverlayTexture<'a>>,
);

/// [`with_frame`] with a 2D layer of the shell over the control bar and the selection feedback.
pub fn with_frame_over<L: Logic, R>(
    app: &mut App<L>,
    width: u32,
    height: u32,
    over: Option<OverFrame<'_>>,
    f: impl FnOnce(&zh_render::Scene, &Extras) -> R,
) -> Result<R, String> {
    // Objects are drawn between the last two logic frames by the frame's phase of the step
    // (`zh_client_core::pose_trail`).
    app.client.interpolation = Some(app.logic_frame_phase());
    let App {
        logic,
        view,
        client,
        effects,
        models,
        scene,
        tracker,
        shroud_player,
        toggles,
        ui,
        control_bar,
        radar,
        input,
        movies,
        time_ms,
        ..
    } = app;
    let sim = logic.sim().ok_or("this game has no simulation to draw")?;
    let scene = scene.as_mut().ok_or("this game has no map to draw")?;
    view.resize(width as i32, height as i32);
    let camera = view.camera();
    let mut layers = build_frame_layers(
        &FrameSource {
            sim,
            frame: logic.frame(),
            local_player: *shroud_player,
            map: &scene.layers,
            mesh: &scene.mesh,
            client,
            tracker,
            effects: effects.as_ref(),
            toggles: *toggles,
            cull: Some(view_projection(&camera, 10.0)),
        },
        models.as_mut().map(|m| &mut m.assets),
    );
    // The drawn objects' animations store the frame they were posed at; the others' clocks
    // stand still (`Animatable3DObjClass::Render`).
    client.sync_drawn(&layers.drawn);
    // The building being placed, at the cursor (`InGameUI::m_placeIcon`).
    if let Some(m) = models.as_mut() {
        let opacity = sim.rules.global_data.object_placement_opacity;
        for ghost in placement_ghosts(sim, ui, view, input.mouse.position()) {
            layers
                .objects
                .extend(ghost_draws(sim, &mut m.assets, &ghost, opacity));
        }
    }
    let t_tex = zh_client_core::prof::scope("textures_ensure");
    for obj in &layers.objects {
        for g in obj.meshes.iter().flat_map(|m| &m.groups) {
            if let Some(name) = &g.texture {
                scene.ensure_texture(name, obj.house_color);
            }
        }
    }
    for b in &layers.batches {
        scene.ensure_texture(&b.texture.to_ascii_lowercase(), 0);
    }
    // The light map and the cloud map over the terrain (`Extras::light_map`, `cloud_map`).
    let noise = &layers.terrain_noise;
    for name in noise.light_map.iter().chain(noise.cloud.iter()) {
        scene.ensure_texture(&name.to_ascii_lowercase(), 0);
    }
    drop(t_tex);
    let boxes = box_instances(&layers);
    let t_ui = zh_client_core::prof::scope("overlay_ui");
    let mut overlay = selection_overlay(sim, ui, view);
    // The control bar under the selection feedback's rectangles, over the frame.
    let bar_textures;
    let mut radar_window = None;
    if let Some(bar) = control_bar.as_mut() {
        let mouse = input.mouse.position();
        bar.set_hover_at(Some((mouse.x, mouse.y)), *time_ms);
        bar.feed_messages(&ui.messages, sim.world.frame);
        radar_window = bar.radar_rect();
        let mut quads = bar.quads(width as i32, height as i32);
        bar.floating_text_quads(view, &mut quads);
        if let Some(radar) = radar.as_mut() {
            radar.hero_reticle = bar.hero_reticle();
        }
        let mut textures = bar.overlay_textures();
        if let (Some(radar), Some(window)) = (radar.as_mut(), bar.radar_rect()) {
            radar.quads(sim, view, *shroud_player, window, sim.world.frame, &mut quads);
            textures.push(zh_render::OverlayTexture {
                id: crate::radar_ui::RADAR_TEXTURE_ID,
                version: radar.terrain_version,
                image: &radar.terrain,
            });
        }
        quads.append(&mut overlay);
        overlay = quads;
        bar_textures = textures;
    } else {
        bar_textures = Vec::new();
    }
    let mut bar_textures = bar_textures;
    if let Some((quads, textures)) = over {
        overlay.extend_from_slice(quads);
        bar_textures.extend(textures);
    }
    // A movie over everything: the whole screen, or the radar window.
    if let Some((mut quads, image)) = movies
        .as_ref()
        .and_then(|m| m.overlay(width as i32, height as i32, radar_window))
    {
        overlay.append(&mut quads);
        bar_textures.push(zh_render::OverlayTexture {
            id: crate::movie_ui::MOVIE_TEXTURE_ID,
            version: 0,
            image,
        });
    }
    drop(t_ui);
    let frame = zh_render::Scene {
        mesh: &scene.mesh,
        atlas: &scene.atlas,
        boxes: &boxes,
        objects: &layers.objects,
        textures: &scene.textures,
        view_proj: view_projection(&camera, 10.0),
        width,
        height,
        clear: [0.05, 0.07, 0.12],
    };
    let extras = Extras {
        overlay: &overlay,
        overlay_textures: &bar_textures,
        ..frame_extras(&layers)
    };
    Ok(f(&frame, &extras))
}

/// Draws the app's view of the game into `width` by `height` RGBA pixels, offscreen.
pub fn draw<L: Logic>(
    app: &mut App<L>,
    renderer: &Renderer,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, String> {
    with_frame(app, width, height, |scene, extras| {
        let _t = zh_client_core::prof::scope("gpu_render+readback");
        renderer.render_with(scene, extras)
    })
}

#[cfg(test)]
mod texture_dir_tests {
    use super::*;

    fn tga(rgba: [u8; 4]) -> Vec<u8> {
        // An uncompressed 1x1 32-bit TGA, bottom-left origin with 8 alpha bits.
        let mut v = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 1, 0, 32, 8];
        v.extend_from_slice(&[rgba[2], rgba[1], rgba[0], rgba[3]]);
        v
    }

    /// The localised folder wins over the main one (`GameFileClass::Set_Name`): the observer
    /// icons are blank in the main `SSUserInterface512_001` and drawn in the English one.
    #[test]
    fn the_language_folder_is_searched_before_the_main_one() {
        let read = |path: &str| -> Option<Vec<u8>> {
            match path {
                "Art\\Textures\\Pic.tga" => Some(tga([0, 0, 0, 0])),
                "Data\\English\\Art\\Textures\\Pic.tga" => Some(tga([9, 8, 7, 255])),
                _ => None,
            }
        };
        let image = texture_image(&read, "Pic.tga").expect("found");
        assert_eq!(image.rgba, vec![9, 8, 7, 255]);
        let only_main =
            |path: &str| (path == "Art\\Textures\\Pic.tga").then(|| tga([1, 2, 3, 255]));
        assert_eq!(
            texture_image(&only_main, "Pic.dds").unwrap().rgba,
            vec![1, 2, 3, 255]
        );
        assert!(texture_image(&|_: &str| None, "Pic.tga").is_none());
    }
}
