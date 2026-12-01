//! Slice A1: every retail file of each kind read with the asset readers, with no
//! error and nothing left unread. Counts are printed per kind. Skipped when the
//! game is not installed.

mod support;

use support::{each_entry, retail_root};
use zh_assets::str_file;

#[test]
fn every_retail_str_file_reads_clean() {
    let Some(root) = retail_root() else { return };
    let mut files = 0;
    let mut entries = 0;
    let mut ignored = 0;
    let mut failing = 0;
    each_entry(&root, &[".str"], |archive, path, data| {
        let f = str_file::parse(data);
        // One retail file comments out its last entries with `;` and so ends inside
        // an entry: the engine's parse returns FALSE for it too, with the entries
        // before kept.
        if path.ends_with("md_gla05\\map.str") {
            assert!(!f.ok, "{path}");
            failing += 1;
        } else {
            assert!(
                f.ok && f.notes.is_empty(),
                "{archive}:{path}: {:?}",
                f.notes
            );
        }
        files += 1;
        entries += f.entries.len();
        ignored += f.ignored;
    });
    eprintln!(".str: {files} files, {entries} entries, {ignored} skipped lines");
    assert!(files > 0);
    assert_eq!(failing, 1);
}

#[test]
fn every_retail_wnd_file_reads_clean() {
    use zh_assets::wnd::{self, Field};
    let Some(root) = retail_root() else { return };
    let (mut files, mut windows, mut fields) = (0, 0, 0);
    each_entry(&root, &[".wnd"], |archive, path, data| {
        let f = wnd::parse(data).unwrap_or_else(|e| panic!("{archive}:{path}: {e}"));
        assert!(
            f.anomalies.is_empty(),
            "{archive}:{path}: {:?}",
            f.anomalies
        );
        files += 1;
        let counted: usize = f.windows().map(wnd::Window::count).sum();
        // Every window opens with one WINDOWTYPE line: an independent count.
        let opened = data.windows(10).filter(|w| *w == b"WINDOWTYPE").count();
        assert_eq!(counted, opened, "{archive}:{path}");
        windows += counted;
        fn walk(w: &wnd::Window, n: &mut usize, path: &str) {
            for field in &w.fields {
                assert!(!matches!(field, Field::Unknown { .. }), "{path}: {field:?}");
                *n += 1;
            }
            w.windows().for_each(|c| walk(c, n, path));
        }
        f.windows().for_each(|w| walk(w, &mut fields, path));
    });
    eprintln!(".wnd: {files} files, {windows} windows, {fields} fields");
    assert!(files > 0);
}

#[test]
fn every_retail_map_reads_clean() {
    use std::collections::BTreeMap;
    use zh_assets::map;
    let Some(root) = retail_root() else { return };
    let mut maps = 0;
    let mut zlib = 0;
    let (mut objects, mut removed, mut patched) = (0, 0, 0u32);
    let mut versions: BTreeMap<(&str, u16), u32> = BTreeMap::new();
    each_entry(&root, &[".map"], |archive, path, data| {
        let bytes = map::decompress(data).unwrap_or_else(|e| panic!("{archive}:{path}: {e}"));
        zlib += usize::from(bytes.len() != data.len() && data.starts_with(b"ZL"));
        let m = map::parse(&bytes).unwrap_or_else(|e| panic!("{archive}:{path}: {e}"));
        assert!(m.unread.is_empty(), "{archive}:{path}: {:?}", m.unread);
        assert!(
            m.unknown_chunks.is_empty(),
            "{archive}:{path}: {:?}",
            m.unknown_chunks
        );
        let (hm, bt) = (
            m.height_map.as_ref().unwrap(),
            m.blend_tile_data.as_ref().unwrap(),
        );
        assert_eq!(hm.data.len() as i32, hm.width * hm.height, "{path}");
        assert_eq!(bt.tile_ndxes.len(), hm.data.len(), "{path}");
        assert_eq!(
            bt.blended_tiles.len() as i32,
            bt.num_blended_tiles,
            "{path}"
        );
        assert_eq!(
            bt.cliff_info.len() as i32,
            bt.num_cliff_info.max(1),
            "{path}"
        );
        assert!(m.lighting.is_some() && !m.world_info.is_empty(), "{path}");
        for l in ["SidesList", "PolygonTriggers", "WaypointsList"] {
            assert!(m.logic_chunks.iter().any(|c| c == l), "{path}: no {l}");
        }
        maps += 1;
        objects += m.objects.len();
        removed += m.removed_objects;
        patched += bt.patched_indices;
        *versions.entry(("HeightMapData", hm.version)).or_default() += 1;
        *versions.entry(("BlendTileData", bt.version)).or_default() += 1;
        *versions
            .entry(("GlobalLighting", m.lighting.as_ref().unwrap().version))
            .or_default() += 1;
    });
    eprintln!(
        ".map: {maps} files ({zlib} zlib), {objects} objects ({removed} removed), {patched} patched cell indices, versions {versions:?}"
    );
    assert!(maps > 0);
}

#[test]
fn every_retail_wak_file_reads_clean() {
    use zh_assets::wak;
    let Some(root) = retail_root() else { return };
    let (mut files, mut tracks) = (0, 0);
    each_entry(&root, &[".wak"], |archive, path, data| {
        let w = wak::parse(data).unwrap_or_else(|_| panic!("{archive}:{path}: truncated"));
        assert_eq!(w.unread, 0, "{archive}:{path}");
        for t in &w.tracks {
            assert!(
                (0..wak::WAVE_TYPE_NAMES.len() as i32).contains(&t.wave_type),
                "{path}"
            );
        }
        files += 1;
        tracks += w.tracks.len();
    });
    eprintln!(".wak: {files} files, {tracks} tracks");
    assert!(files > 0);
}

#[test]
fn every_retail_cursor_reads_clean() {
    use zh_assets::cursor;
    let Some(root) = retail_root() else { return };
    let (mut anis, mut frames, mut curs) = (0, 0, 0);
    let mut check_ani = |name: &str, data: &[u8]| {
        let a = cursor::parse_ani(data).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(a.frames.len() as u32, a.header.frames, "{name}");
        assert!(
            a.sequence.is_empty() || a.sequence.len() as u32 == a.header.steps,
            "{name}"
        );
        assert!(
            a.rates.is_empty() || a.rates.len() as u32 == a.header.steps,
            "{name}"
        );
        for f in &a.frames {
            // The header's size fields are 0 in retail files; the frames carry the size.
            assert!(f.width > 0 && f.width == f.height, "{name}");
            assert!(
                u32::from(f.hot_x) < f.width && u32::from(f.hot_y) < f.height,
                "{name}"
            );
        }
        anis += 1;
        frames += a.frames.len();
    };
    // The cursors the game reads are loose files; archives are searched too.
    for (name, data) in support::loose_files(&root, "Data/Cursors", ".ani") {
        check_ani(&name, &data);
    }
    each_entry(&root, &[".ani"], |a, path, data| {
        check_ani(&format!("{a}:{path}"), data)
    });
    each_entry(&root, &[".cur"], |a, path, data| {
        cursor::parse_icon(data).unwrap_or_else(|e| panic!("{a}:{path}: {e}"));
        curs += 1;
    });
    eprintln!(".ani: {anis} files, {frames} frames; .cur in archives: {curs}");
    assert!(anis > 0);
}
