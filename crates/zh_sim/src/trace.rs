//! `--trace-crc`: writes every transfer of a checkpoint's `GameLogic::getCRC` the way
//! `tests/cpp_harness/gen_game_crc.cpp` writes the reference's, and beside it the
//! line of the port that made each one. `scripts/crc_diff.py` compares the two.
//!
//! In `<dir>`, for a checkpoint at frame `F`:
//! - `fFFFF.chunks`: `section TAB key TAB hex bytes`, one line per transfer;
//! - `fFFFF.sites`: `file:line:column` of the transfer on the same line of `.chunks`
//!   (only meaningful when built with `--features call-sites`);
//! - `fFFFF.txt`: `obj TAB id TAB template TAB running crc` per object in list order,
//!   then the `deep.*` section values.

use std::fmt::Write as _;
use std::path::Path;

use zh_logic::gamelogic::game_crc::{game_crc_sites, CrcChunk, CrcSite, CrcStrings};
use zh_logic::gamelogic::session::Checkpoint;
use zh_logic::sim::SimContext;

/// The checkpoint of `sim`, with its transfers written into `dir`. With `objects`, only
/// those objects' transfers and rows are written (nothing of the other sections).
pub fn capture(
    sim: &SimContext,
    frame: u32,
    dir: &Path,
    objects: &[u32],
) -> Result<Checkpoint, String> {
    let mut chunks: Vec<CrcChunk> = Vec::new();
    let mut sites: Vec<CrcSite> = Vec::new();
    let deep = game_crc_sites(
        sim,
        CrcStrings::LengthPrefixed,
        Some(&mut chunks),
        Some(&mut sites),
    )
    .map_err(|e| format!("frame {frame}: {e:?}"))?;
    let plain = game_crc_sites(sim, CrcStrings::Plain, None, None)
        .map_err(|e| format!("frame {frame}: {e:?}"))?;

    let mut rows = String::new();
    for (id, crc) in &deep.objects {
        if !objects.is_empty() && !objects.contains(&(id.0 as u32)) {
            continue;
        }
        let template = sim
            .world
            .objects
            .slot_by_id(*id)
            .and_then(|slot| sim.world.objects.get(slot))
            .map_or("?", |o| {
                o.thing.get_template(&sim.rules.thing_factory).get_name()
            });
        let _ = writeln!(rows, "obj\t{}\t{template}\t{crc:08x}", id.0);
    }
    for (name, value) in [
        ("objects", deep.after_objects),
        ("seed", deep.after_seed),
        ("partition", deep.after_partition),
        ("players", deep.after_players),
        ("ai", deep.after_ai),
    ] {
        let _ = writeln!(rows, "deep.{name}\t{value:08x}");
    }

    let mut data = String::new();
    let mut places = String::new();
    for ((section, key, bytes), site) in chunks.iter().zip(&sites) {
        if !objects.is_empty() && (*section != "objects" || !objects.contains(key)) {
            continue;
        }
        let _ = write!(data, "{section}\t{key}\t");
        for byte in bytes {
            let _ = write!(data, "{byte:02x}");
        }
        data.push('\n');
        let _ = writeln!(places, "{}:{}:{}", site.file(), site.line(), site.column());
    }

    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for (suffix, text) in [("chunks", data), ("sites", places), ("txt", rows)] {
        let path = dir.join(format!("f{frame:04}.{suffix}"));
        std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(Checkpoint { frame, deep, plain })
}
