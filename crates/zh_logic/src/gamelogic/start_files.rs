//! What a new game reads from an installed game and its user data directory: the
//! `StartParms` of an options string (`GameLogic::startNewGame`'s map, map INI,
//! skirmish script, challenge mode and model files). Packet `PKT-440`; used by
//! `zh-sim` and by `tests/game_start_support`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use zh_common::io::archive_file_system::ArchiveFilter;
use zh_common::io::big_file_system::BigFileSystem;
use zh_common::io::game_text::csf_fetch;
use zh_common::io::recorder::GameOptions;

use crate::gamelogic::game_engine::GameDataLoader;
use crate::gamelogic::game_logic::{MapSource, StartParms, GENERAL_NAME_LABEL};
use crate::object::model_bones::ModelBoneCatalog;
use crate::terrain::BridgeModels;

/// The `%XX` escapes of a portable map path or an options string.
pub fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Some(value) = std::str::from_utf8(&bytes[i + 1..i + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok())
            {
                out.push(value);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A file of `dir` by name, ignoring case.
fn find_ignoring_case(dir: &Path, name: &str) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case(name))
        })
}

/// A loose file in the game directory is read before the archives.
fn read_game_file(fs: &BigFileSystem, game_dir: &str, path: &str) -> Option<Vec<u8>> {
    std::fs::read(Path::new(game_dir).join(path.replace('\\', "/")))
        .ok()
        .or_else(|| {
            fs.open_file(path, 0, ArchiveFilter::All)
                .map(|f| f.as_bytes().to_vec())
        })
}

/// The map of the options string's portable path (`maps/<name>` or
/// `userdata/maps/<name>`), with the INI files beside it.
pub fn map_source(fs: &BigFileSystem, portable: &[u8], user_dir: &str) -> Option<MapSource> {
    let portable = percent_decode(&String::from_utf8_lossy(portable)).replace('\\', "/");
    let mut parts: Vec<&str> = portable.split('/').filter(|p| !p.is_empty()).collect();
    if parts
        .last()
        .is_some_and(|p| p.to_ascii_lowercase().ends_with(".map"))
    {
        parts.pop();
    }
    let name = *parts.last()?;
    let user = parts.first()?.eq_ignore_ascii_case("userdata");
    let mut source = MapSource::default();
    if user {
        let maps = find_ignoring_case(Path::new(user_dir), "Maps")?;
        let dir = find_ignoring_case(&maps, name)?;
        let file = find_ignoring_case(&dir, &format!("{name}.map"))?;
        source.path = file.to_string_lossy().into_owned();
        source.bytes = std::fs::read(&file).ok()?;
        for leaf in ["map.ini", "solo.ini"] {
            if let Some(path) = find_ignoring_case(&dir, leaf) {
                source
                    .inis
                    .push((leaf.to_owned(), std::fs::read(path).ok()?));
            }
        }
    } else {
        let read = |path: &str| {
            fs.open_file(path, 0, ArchiveFilter::All)
                .map(|f| f.as_bytes().to_vec())
        };
        source.path = format!("Maps\\{name}\\{name}.map");
        source.bytes = read(&source.path)?;
        for leaf in ["map.ini", "solo.ini"] {
            let path = format!("Maps\\{name}\\{leaf}");
            if let Some(bytes) = read(&path) {
                source.inis.push((path, bytes));
            }
        }
    }
    Some(source)
}

/// The model bones of the installed game's templates. Slow, and the same for every
/// game of one install: a caller playing several keeps it.
pub fn load_model_bones(
    fs: &BigFileSystem,
    loader: &GameDataLoader,
    game_dir: &str,
) -> Arc<ModelBoneCatalog> {
    Arc::new(ModelBoneCatalog::load(&loader.rules, |path: &str| {
        read_game_file(fs, game_dir, path)
    }))
}

/// What starting the game of `options` reads, without `StartParms::model_bones`
/// (see [`load_model_bones`]). `None` when the map is not installed.
pub fn start_parms(
    fs: &BigFileSystem,
    loader: &GameDataLoader,
    options: GameOptions,
    game_dir: &str,
    user_dir: &str,
) -> Option<StartParms> {
    let read = |path: &str| read_game_file(fs, game_dir, path);
    let map = map_source(fs, &options.map, user_dir)?;
    Some(StartParms {
        map,
        seed: options.seed as u32,
        difficulty: 1,
        single_player: false,
        game: Some(options),
        skirmish_scripts: read("Data\\Scripts\\SkirmishScripts.scb"),
        multiplayer_scripts: read("Data\\Scripts\\MultiplayerScripts.scb"),
        // The reference takes the installed language's table; this reads English.
        general_name: read("Data\\English\\Generals.csf")
            .and_then(|table| csf_fetch(&table, GENERAL_NAME_LABEL)),
        challenge_mode_ini: read("Data\\INI\\ChallengeMode.ini").unwrap_or_default(),
        bridge_models: BridgeModels::load(loader.rules.terrain_roads.bridges.iter(), read),
        model_bones: None,
    })
}
