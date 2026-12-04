//! The two retail models that hold W3D particle emitters (`scripts/list_w3d_emitters.py`:
//! `EXLeafFall` and `EXDrtExp01`) load as emitters and emit through the particle pass.
//! Reference: `ParticleEmitterDefClass::Load_W3D` (`part_ldr.cpp`). Needs the game (`ZH_DIR`,
//! default `$HOME/Games/generalszh`); passes without checking anything when it is absent.

use std::rc::Rc;

use zh_client_core::model_assets::{ModelAssets, Plain, CLASSID_PARTICLEEMITTER};
use zh_client_core::model_scene::{draw_posed, pose_model, root_transform};
use zh_common::io::archive_file_system::ArchiveFilter;
use zh_common::io::file::OsDiskFileHost;
use zh_logic::gamelogic::game_engine::mount_game_archives;

fn assets() -> Option<ModelAssets> {
    let dir = zh_common::install_dirs::game_dir()
        .to_string_lossy()
        .into_owned();
    if !std::path::Path::new(&dir).join("W3DZH.big").exists() {
        return None;
    }
    let fs = Rc::new(mount_game_archives(&OsDiskFileHost, &dir));
    Some(ModelAssets::new(move |path: &str| {
        fs.open_file(path, 0, ArchiveFilter::All)
            .map(|f| f.as_bytes().to_vec())
    }))
}

#[test]
fn the_retail_emitter_models_emit() {
    let Some(mut assets) = assets() else {
        zh_common::retail_skip!("retail data absent");
        return;
    };
    // `EXLeafFall`: 100 a second in bursts of 7, living 2.5 s, drawn with its own texture.
    let Some(Plain::Emitter(leaf)) = assets.plain("exleaffall").cloned() else {
        panic!("EXLeafFall is not an emitter");
    };
    assert_eq!(
        Plain::Emitter(leaf.clone()).class_id(),
        CLASSID_PARTICLEEMITTER
    );
    assert_eq!(leaf.burst_size, 7);
    assert!((leaf.interval - 0.01).abs() < 1e-6, "{}", leaf.interval);
    assert!((leaf.lifetime - 2.5).abs() < 1e-6);
    assert_eq!(leaf.texture.to_ascii_lowercase(), "exleaffall.tga");
    assert!(leaf.sizes.len() >= 1 && leaf.colors.len() >= 1);

    let Some(Plain::Emitter(dirt)) = assets.plain("exdrtexp01").cloned() else {
        panic!("EXDrtExp01 is not an emitter");
    };
    assert!((dirt.lifetime - 1.8).abs() < 1e-6);
    assert_eq!(dirt.texture.to_ascii_lowercase(), "exdrtexp01.tga");

    // Placed in the world it draws an emitter and no mesh, and its particles fill a batch.
    let root = root_transform([100.0, 200.0, 5.0], 0.0);
    let pose = pose_model(&mut assets, "exleaffall", None, &root, 1.0, &[]).expect("pose");
    let draw = draw_posed(&mut assets, &pose, 1.0, 0);
    assert!(draw.meshes.is_empty());
    assert_eq!(draw.emitters.len(), 1);
    let batch = draw.emitters[0].batch(3.0, 1).expect("particles at 3 s");
    assert!(batch.points.len() > 100, "{}", batch.points.len());
    assert!(batch
        .points
        .iter()
        .all(|p| p.size >= 0.0 && p.rgba.iter().all(|c| (0.0..=1.0).contains(c))));
}
