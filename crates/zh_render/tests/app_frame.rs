//! The frame the game window draws, on a generated map (no retail content): the layers
//! `zh_client_core::frame_scene::build_frame_layers` builds (roads, water, the shroud of the local
//! player) and the 2D overlay (health bars, the drag box), each showing in the pixels. Decal
//! shadows and particles are drawn by the same renderer and are covered by `image_regression`.
//!
//! Skips the pixel checks when there is no GPU adapter.

use std::collections::BTreeMap;

use zh_client_core::frame_scene::{
    build_frame_layers, FrameSource, LayerToggles, MapLayers, WaterRules,
};
use zh_client_core::live_client::LiveClient;
use zh_client_core::roads::{build_roads, road_draw, RoadTerrain, RoadType};
use zh_client_core::shroud::ShroudTracker;
use zh_client_core::terrain_mesh::{build_terrain_mesh, synthetic_map, MeshOptions};
use zh_client_core::water::{WaterPolygon, WaterStyle};
use zh_logic::sim::SimContext;
use zh_render::{
    build_atlas, default_tactical_camera, frame_extras, procedural_class_image, texture_key,
    view_projection, Extras, Image, OverlayQuad, Renderer, Scene,
};

const WIDTH: u32 = 160;
const HEIGHT: u32 = 120;

struct Level;

impl RoadTerrain for Level {
    fn max_cell_height(&self, _: f32, _: f32) -> f32 {
        90.0
    }
    fn height_range(&self) -> (f32, f32) {
        (90.0, 90.0)
    }
    fn static_diffuse(&self, _: i32, _: i32) -> u32 {
        0xff_ffff
    }
    fn border_size(&self) -> i32 {
        0
    }
}

fn white() -> Image {
    Image {
        width: 2,
        height: 2,
        rgba: [255, 255, 255, 255].repeat(4),
    }
}

/// How many pixels of `b` differ from `a` by more than `by` in summed channels.
fn changed(a: &[u8], b: &[u8], by: u32) -> usize {
    a.chunks_exact(4)
        .zip(b.chunks_exact(4))
        .filter(|(p, q)| {
            let sum = |x: &[u8]| u32::from(x[0]) + u32::from(x[1]) + u32::from(x[2]);
            sum(p).abs_diff(sum(q)) > by
        })
        .count()
}

#[test]
fn an_app_frame_draws_roads_water_shroud_and_the_overlay() {
    let map = synthetic_map(24, 20);
    let mesh = build_terrain_mesh(&map, MeshOptions::default()).unwrap();
    let bt = map.blend_tile_data.as_ref().unwrap();
    let widths: Vec<i32> = bt.texture_classes.iter().map(|c| c.width).collect();
    let images: Vec<_> = (0..widths.len())
        .map(|k| Some(procedural_class_image(k, 128)))
        .collect();
    let atlas = build_atlas(&mesh.atlas, &widths, &images);
    let camera = default_tactical_camera(
        [115.0, 95.0, 60.0],
        340.0,
        WIDTH as f32 / HEIGHT as f32,
        3000.0,
    );
    let view_proj = view_projection(&camera, 5.0);

    // The map's layers: a road across the middle and a lake.
    let object = |x: f32, flags: i32| zh_assets::map::MapObjectEntry {
        location: [x, 95.0, 0.0],
        angle: 0.0,
        flags,
        name: "Road".into(),
        properties: Vec::new(),
    };
    let find = |name: &str| {
        (name == "Road").then(|| RoadType {
            id: 1,
            texture: "road.tga".into(),
            width: 24.0,
            width_in_texture: 1.0,
        })
    };
    let road = build_roads(&[object(60.0, 2), object(170.0, 4)], &find, &Level);
    let layers_of_map = MapLayers {
        height_map: map.height_map.clone(),
        roads: road.iter().map(road_draw).collect(),
        road_focus: None,
        water_polygons: vec![WaterPolygon {
            points: vec![[70, 20, 90], [160, 20, 90], [160, 50, 90], [70, 50, 90]],
            is_river: false,
            river_start: 0,
        }],
        water_style: Some(WaterStyle {
            texture: "Water.tga".into(),
            additive: false,
            standing_color: [0.0, 0.5, 1.0],
            water_diffuse: [255, 255, 255, 255],
            ambient: [0.0; 3],
            lights: Vec::new(),
        }),
        ..MapLayers::default()
    };
    let _ = WaterRules::default();

    let sim = SimContext::new();
    let client = LiveClient::new();
    let tracker = ShroudTracker::default();
    let build = |toggles: LayerToggles, player: Option<i32>| {
        build_frame_layers(
            &FrameSource {
                sim: &sim,
                frame: 0,
                local_player: player,
                map: &layers_of_map,
                mesh: &mesh,
                client: &client,
                tracker: &tracker,
                effects: None,
                toggles,
                cull: None,
            },
            None,
        )
    };
    let none = LayerToggles {
        roads: false,
        water: false,
        shadows: false,
    };
    let base = build(none, None);
    let with_roads = build(
        LayerToggles {
            roads: true,
            ..none
        },
        None,
    );
    let with_water = build(
        LayerToggles {
            water: true,
            ..none
        },
        None,
    );
    assert!(base.objects.is_empty());
    assert_eq!(with_roads.objects.len(), 1, "one road layer");
    assert_eq!(with_water.objects.len(), 1, "one water draw");
    // With no player every cell is clear, and the border beyond the map is black, as
    // `W3DShroud` draws it for any viewer.
    let clear = base.shroud.as_ref().expect("the shroud texture is always drawn");
    let px = |x: u32, y: u32| clear.rgba[((y * clear.width + x) * 4) as usize];
    assert_eq!((px(0, 0), px(1, 1)), (0, 255), "black border, clear cells");
    let seen = build(none, Some(1));
    assert!(seen.shroud.is_some(), "the local player has a shroud");

    let Some(renderer) = Renderer::new() else {
        eprintln!("no GPU adapter: skipped the pixel checks");
        return;
    };
    let mut textures = BTreeMap::new();
    textures.insert(texture_key("road.tga", 0), white());
    textures.insert(texture_key("water.tga", 0), white());
    let draw = |layers: &zh_client_core::frame_scene::FrameLayers, extras: &Extras| {
        let scene = Scene {
            mesh: &mesh,
            atlas: &atlas,
            boxes: &[],
            objects: &layers.objects,
            textures: &textures,
            view_proj,
            width: WIDTH,
            height: HEIGHT,
            clear: [0.05, 0.07, 0.12],
        };
        renderer.render_with(&scene, extras)
    };
    let plain = draw(&base, &frame_extras(&base));
    let roads = draw(&with_roads, &frame_extras(&with_roads));
    let water = draw(&with_water, &frame_extras(&with_water));
    assert!(changed(&plain, &roads, 60) > 200, "road pixels");
    assert!(changed(&plain, &water, 60) > 200, "water pixels");

    // The overlay: a health bar as `drawHealthBar` makes it, an outline and a filled part.
    let mut quads = Vec::new();
    quads.extend(OverlayQuad::open(
        20.0,
        10.0,
        40.0,
        5.0,
        1.0,
        [0.0, 0.5, 0.0, 1.0],
    ));
    quads.push(OverlayQuad::fill(
        21.0,
        11.0,
        19.0,
        3.0,
        [0.0, 1.0, 0.0, 1.0],
    ));
    let extras = Extras {
        overlay: &quads,
        ..frame_extras(&base)
    };
    let with_bar = draw(&base, &extras);
    let at = |x: u32, y: u32| {
        let i = ((y * WIDTH + x) * 4) as usize;
        [with_bar[i], with_bar[i + 1], with_bar[i + 2]]
    };
    assert_eq!(at(30, 12), [0, 255, 0], "the filled part");
    assert_eq!(
        at(50, 12),
        plain[((12 * WIDTH + 50) * 4) as usize..][..3],
        "the empty part shows the frame"
    );
    assert_eq!(at(20, 12), [0, 128, 0], "the outline");

    // The shroud darkens what the local player has not seen: a new world has seen nothing.
    let shrouded = draw(&seen, &frame_extras(&seen));
    assert!(changed(&plain, &shrouded, 30) > 500, "shroud pixels");
}
