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
