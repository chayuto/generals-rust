//! `A2` corpus check (`docs/CLIENT_ARCHITECTURE_PLAN.md`): every retail INI is loaded
//! through [`GameDataLoader`] and no client block may be skipped, fail or hold an unknown
//! field. Counts per block kind are printed with `--nocapture`.
//!
//! Needs the game (`ZH_DIR`, default `$HOME/Games/generalszh`) and passes without
//! checking anything when it is absent.

use zh_common::io::file::OsDiskFileHost;
use zh_logic::gamelogic::game_engine::{mount_game_archives, BlockStatus, GameDataLoader};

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

/// The blocks `zh_assets::client_ini` parses: all 30 of `CLIENT_BLOCKS`, plus `FXList`,
/// `ParticleSystem` and the water and weather blocks.
const PARSED: &[&str] = zh_assets::client_ini::ClientIni::HANDLED;

#[test]
fn retail_client_blocks_all_parse() {
    let Some(dir) = game_dir() else {
        zh_common::retail_skip!("retail data absent");
        return;
    };
    let fs = mount_game_archives(&OsDiskFileHost, &dir);
    let mut loader = GameDataLoader::new();
    loader.load_startup(&fs);
    let report = &loader.report;

    let mut bad = Vec::new();
    for ((kind, status), n) in &report.blocks {
        if PARSED.contains(&kind.as_str()) {
            eprintln!("{kind:<20} {:<14} {n}", status.label());
            if *status != BlockStatus::Loaded {
                bad.push(format!("{kind} {} x{n}", status.label()));
            }
        }
    }
    // Every handled kind that retail defines appears; `MapCache` is written by the game.
    for kind in PARSED.iter().filter(|k| **k != "MapCache") {
        assert!(
            report
                .blocks
                .contains_key(&(kind.to_string(), BlockStatus::Loaded)),
            "no {kind} block loaded"
        );
    }
    assert_eq!(
        report.total(BlockStatus::Client),
        0,
        "client blocks are still skipped"
    );
    let mut failures: Vec<String> = report
        .failures
        .iter()
        .filter(|f| PARSED.contains(&f.block.as_str()))
        .take(10)
        .map(|f| format!("{}:{} {} {} {:?}", f.file, f.line, f.block, f.name, f.error))
        .collect();
    failures.sort();
    assert!(
        bad.is_empty() && failures.is_empty(),
        "client blocks not parsed: {bad:?}\n{failures:#?}"
    );
    let client = &loader.stores.client;
    eprintln!(
        "audio_events={} command_map={} campaigns={} videos={} eva_events={} cursors={}",
        client.audio_events.len(),
        client.command_map.len(),
        client.campaigns.len(),
        client.videos.len(),
        client.eva_events.len(),
        client.mouse_cursors.len()
    );
    eprintln!(
        "particle_systems={} fx_lists={} images={} animations={} duplicate_animations={}",
        client.particle_systems.len(),
        client.fx_lists.len(),
        client.images.images.len(),
        client.animations.len(),
        client.duplicate_animations
    );
}
