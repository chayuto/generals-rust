//! The garrison fire points of a retail building at night
//! (`GarrisonContain::loadGarrisonPoints`, `Drawable::getPristineBonePositions`;
//! `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Source/GameLogic/Object/Contain/GarrisonContain.cpp`,
//! `vendor/GeneralsX/Core/GameEngineDevice/Source/W3DDevice/GameClient/Drawable/Draw/W3DModelDraw.cpp`).
//!
//! The values are what the reference engine placed units at in the generated game
//! `g1_156` (the `Lights Out` map, whose lighting chunk names the night): a wood tower
//! garrisoned there has the 12 fire points of its night model `cbtower_ng`, not the 40 of
//! `cbtower_g`. The tests read the game's archives (`ZH_DIR`, default
//! `$HOME/Games/generalszh`) and pass without checking anything when they are absent.

use zh_common::core::name_key_generator::NameKeyGenerator;
use zh_common::io::file::OsDiskFileHost;
use zh_common::math::{ICoord2D, Matrix3D};
use zh_common::types::{Real, TRUE};
use zh_logic::gamelogic::game_engine::{mount_game_archives, GameDataLoader};
use zh_logic::gamelogic::start_files::{load_model_bones, map_source};
use zh_logic::object::model_bones::DrawableBones;
use zh_logic::rules::model_state::{ModelConditionFlagType, ModelConditionFlags};
use zh_logic::sim::RulesRegistry;
use zh_logic::terrain::TerrainLogic;

fn game_dir() -> Option<String> {
    let dir = std::env::var("ZH_DIR").unwrap_or_else(|_| {
        format!(
            "{}/Games/generalszh",
            std::env::var("HOME").unwrap_or_default()
        )
    });
    std::path::Path::new(&dir)
        .join("INIZH.big")
        .exists()
        .then_some(dir)
}

/// The height of each of the first 12 `FIREPOINT` bones of the tower's night model, as the
/// reference put units at them (the building's own height taken off).
const STOCK_Z: [Real; 12] = [
    22.039, 23.515, 26.041, 17.737, 20.766, 21.424, 21.638, 26.218, 23.436, 25.489, 23.130, 18.362,
];

fn fire_points(rules: &RulesRegistry, flags: &[ModelConditionFlagType]) -> Vec<Matrix3D> {
    let template = rules
        .thing_factory
        .templates_in_first_order()
        .find(|t| t.get_name() == "WoodTower")
        .expect("WoodTower");
    let mut conditions = ModelConditionFlags::default();
    for f in flags {
        conditions.set(f.as_i32(), 1);
    }
    DrawableBones::new(rules, template, conditions)
        .expect("models loaded")
        .pristine_bone_transforms("FIREPOINT", 1, 40)
}

#[test]
fn a_wood_tower_garrisoned_at_night_has_the_fire_points_of_its_night_model() {
    let Some(dir) = game_dir() else {
        zh_common::retail_skip!("retail data absent");
        return;
    };
    let fs = mount_game_archives(&OsDiskFileHost, &dir);
    let mut loader = GameDataLoader::new();
    loader.load_startup(&fs);
    let catalog = load_model_bones(&fs, &loader, &dir);
    loader.rules.model_bones = Some(catalog);
    let rules = &loader.rules;

    use ModelConditionFlagType::{Garrisoned, Night};
    let night = fire_points(rules, &[Garrisoned, Night]);
    assert_eq!(night.len(), STOCK_Z.len());
    for (i, (bone, z)) in night.iter().zip(STOCK_Z).enumerate() {
        let got = bone.get_translation().z;
        assert!((got - z).abs() < 2e-3, "fire point {i}: {got} against {z}");
    }
    // By day the garrisoned model has 40 of them, at other heights: the table depends on
    // the map's time of day.
    let day = fire_points(rules, &[Garrisoned]);
    assert_eq!(day.len(), 40);
    assert!((day[0].get_translation().z - STOCK_Z[0]).abs() > 1.0);
}

#[test]
fn the_lights_out_map_names_the_night() {
    let Some(dir) = game_dir() else {
        zh_common::retail_skip!("retail data absent");
        return;
    };
    let fs = mount_game_archives(&OsDiskFileHost, &dir);
    let Some(map) = map_source(&fs, b"maps/lights out", "") else {
        zh_common::retail_skip!("map absent");
        return;
    };
    let mut terrain = TerrainLogic::new();
    let mut keys = NameKeyGenerator::default();
    terrain
        .load_map(&map.bytes, &map.path, &mut keys, ICoord2D::new(0, 0), TRUE)
        .expect("map loads");
    // `TIME_OF_DAY_NIGHT`.
    assert_eq!(terrain.lighting_time_of_day(), Some(4));
}
