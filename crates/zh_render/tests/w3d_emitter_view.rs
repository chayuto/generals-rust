//! A retail W3D emitter (`EXLeafFall`) through the particle pass of the offscreen renderer:
//! the frame must show the particles over the terrain. Needs the game (`ZH_DIR`, default
//! `$HOME/Games/generalszh`) and a GPU adapter; passes without checking anything when either
//! is absent. `W3D_EMITTER_PNG=<file>` writes the frame for a look (never commit it).

use std::collections::BTreeMap;
use std::rc::Rc;

use zh_client_core::model_assets::{ModelAssets, Plain};
use zh_client_core::model_scene::{draw_posed, pose_model, root_transform};
use zh_client_core::terrain_mesh::{build_terrain_mesh, synthetic_map, MeshOptions};
use zh_common::io::archive_file_system::ArchiveFilter;
use zh_common::io::file::OsDiskFileHost;
use zh_logic::gamelogic::game_engine::mount_game_archives;
use zh_render::{
    build_atlas, default_tactical_camera, png, procedural_class_image, texture_key,
    view_projection, Extras, Renderer, Scene,
};

#[test]
fn a_retail_emitter_model_draws_particles_over_the_terrain() {
    let dir = zh_common::install_dirs::game_dir()
        .to_string_lossy()
        .into_owned();
    if !std::path::Path::new(&dir).join("W3DZH.big").exists() {
        zh_common::retail_skip!("retail data absent");
        return;
    }
    let Some(renderer) = Renderer::new() else {
        eprintln!("no GPU adapter: skipped");
        return;
    };
    let fs = Rc::new(mount_game_archives(&OsDiskFileHost, &dir));
    let reader = Rc::clone(&fs);
    let mut assets = ModelAssets::new(move |path: &str| {
        reader
            .open_file(path, 0, ArchiveFilter::All)
            .map(|f| f.as_bytes().to_vec())
    });
    let Some(Plain::Emitter(def)) = assets.plain("exleaffall").cloned() else {
        panic!("EXLeafFall is not an emitter");
    };
    let texture_name = def.texture.to_ascii_lowercase();
    let stem = texture_name
        .rsplit_once('.')
        .map_or(texture_name.as_str(), |(s, _)| s);
    let read = |ext: &str| {
        fs.open_file(
            &format!("Art\\Textures\\{stem}.{ext}"),
            0,
            ArchiveFilter::All,
        )
        .map(|f| f.as_bytes().to_vec())
    };
    let image = read("tga")
        .as_deref()
        .and_then(zh_render::texture::tga_image)
        .or_else(|| {
            read("dds")
                .as_deref()
                .and_then(zh_render::texture::dds_image)
        });
    let Some(image) = image else {
        eprintln!("texture {texture_name} not found: skipped");
        return;
    };

    // The terrain and the camera of the other image tests.
    let map = synthetic_map(24, 20);
    let mesh = build_terrain_mesh(&map, MeshOptions::default()).unwrap();
    let widths: Vec<i32> = map
        .blend_tile_data
        .as_ref()
        .unwrap()
        .texture_classes
        .iter()
        .map(|c| c.width)
        .collect();
    let images: Vec<_> = (0..widths.len())
        .map(|k| Some(procedural_class_image(k, 128)))
        .collect();
    let atlas = build_atlas(&mesh.atlas, &widths, &images);
    let (w, h) = (320u32, 240u32);
    let camera = default_tactical_camera([115.0, 95.0, 60.0], 340.0, w as f32 / h as f32, 3000.0);
    let view_proj = view_projection(&camera, 5.0);

    // The model at the middle of the view; its particles at 2 s.
    let root = root_transform([115.0, 95.0, 62.0], 0.0);
    let pose = pose_model(&mut assets, "exleaffall", None, &root, 1.0, &[]).expect("pose");
    let draw = draw_posed(&mut assets, &pose, 1.0, 0);
    assert_eq!(draw.emitters.len(), 1);
    let batches: Vec<_> = draw
        .emitters
        .iter()
        .filter_map(|e| e.batch(2.0, 1))
        .collect();
    assert!(!batches.is_empty());

    let mut textures = BTreeMap::new();
    textures.insert(texture_key(&texture_name, 0), image);
    let render = |batches: &[zh_client_core::particle_draw::ParticleBatch]| {
        let scene = Scene {
            mesh: &mesh,
            atlas: &atlas,
            boxes: &[],
            objects: &[],
            textures: &textures,
            view_proj,
            width: w,
            height: h,
            clear: [0.05, 0.07, 0.12],
        };
        let extras = Extras {
            particles: batches,
            ..Default::default()
        };
        renderer.render_with(&scene, &extras)
    };
    let base = render(&[]);
    let with = render(&batches);
    let changed = base.iter().zip(&with).filter(|(a, b)| a != b).count();
    assert!(
        changed > 400,
        "the emitter's particles changed {changed} bytes"
    );
    if let Ok(path) = std::env::var("W3D_EMITTER_PNG") {
        std::fs::write(path, png::encode_rgba(w, h, &with)).unwrap();
    }
}
