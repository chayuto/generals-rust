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

/// `--trace-rng`: writes the logic random draws made since the last call into
/// `<dir>/f<frame>.rng` (`seed TAB crc`, then `draw TAB n TAB i|r TAB lo TAB hi TAB result
/// TAB file:line`; a real's three numbers are `f32` bits in hex), or, with `write` false,
/// only drops them. Without `--features call-sites` there are no draws to write.
#[cfg(feature = "call-sites")]
pub fn write_draws(sim: &SimContext, frame: u32, dir: &Path, write: bool) -> Result<(), String> {
    let draws = zh_common::random_value::draw_log::take();
    if !write {
        return Ok(());
    }
    let mut text = format!(
        "seed\t{:08x}\n",
        sim.world.rng.get_game_logic_random_seed_crc()
    );
    for (n, d) in draws.iter().enumerate() {
        let kind = if d.real { 'r' } else { 'i' };
        let _ = writeln!(
            text,
            "draw\t{n}\t{kind}\t{:08x}\t{:08x}\t{:08x}\t{}:{}",
            d.lo,
            d.hi,
            d.result,
            d.place.file(),
            d.place.line()
        );
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join(format!("f{frame:04}.rng"));
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// `--trace-heap`: writes `<dir>/f<frame>.heap`, the sleepy update heap in array order, one
/// `heap TAB index TAB owner id TAB module tag TAB next call frame TAB phase` row per entry
/// (what `zh_dump_heap` of `tests/cpp_harness/gen_game_crc.cpp` writes for the reference).
pub fn write_heap(sim: &SimContext, frame: u32, dir: &Path) -> Result<(), String> {
    let mut text = String::new();
    for (i, slot) in sim.world.sleepy_updates.as_slice().iter().enumerate() {
        let meta = sim.world.modules.meta(*slot);
        // The module's type is only the port's own note, as a last column.
        let kind = sim
            .world
            .modules
            .payload(*slot)
            .map_or("?", |m| sim.rules.name_keys.key_to_name(m.module_name_key()));
        let _ = writeln!(
            text,
            "heap\t{i}\t{}\t{}\t{}\t{}\t{kind}",
            meta.owner_id.0,
            sim.rules.name_keys.key_to_name(meta.tag_key),
            meta.schedule.next_call_frame(),
            meta.schedule.next_call_phase() as u32
        );
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join(format!("f{frame:04}.heap"));
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))
}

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
