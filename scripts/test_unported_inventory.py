#!/usr/bin/env python3
"""Automated self-tests for scripts/unported_inventory.py."""

from __future__ import annotations

import contextlib
import io
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPTS_DIR = Path(__file__).resolve().parent
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

import unported_inventory as inv

SOURCE = """//! A thing. The rest of it is not
//! ported. Another sentence.
pub trait ThingSeams {}
fn f(x: &mut T) {
    x.missing("A::b");
    x.unported
        .entry("C::d")
        .or_insert(0);
    let r = "module not ported";
    unimplemented!("none");
}
"""


def run(root: Path, mode: str) -> int:
    with contextlib.redirect_stdout(io.StringIO()):
        return inv.main([mode, "--repo-root", str(root)])


class UnportedInventoryTest(unittest.TestCase):
    def test_every_kind_of_marker_is_found(self) -> None:
        self.assertEqual(
            sorted(inv.markers_in(SOURCE)),
            [
                "call: A::b",
                "call: C::d",
                "comment: The rest of it is not ported.",
                "macro: unimplemented!",
                "seam: trait ThingSeams",
                "string: module not ported",
            ],
        )

    def test_check_fails_on_what_the_document_does_not_account_for(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            src = root / "crates/x/src"
            src.mkdir(parents=True)
            (src / "a.rs").write_text(SOURCE, encoding="utf-8")
            doc = root / inv.DOC

            self.assertEqual(run(root, "--check"), 1)
            self.assertEqual(run(root, "--write"), 0)
            # Unclassified entries do not pass.
            self.assertEqual(run(root, "--check"), 1)
            doc.write_text(
                doc.read_text(encoding="utf-8").replace("- unclassified:", "- state:"),
                encoding="utf-8",
            )
            self.assertEqual(run(root, "--check"), 0)

            # A second occurrence of a listed marker is a new marker.
            (src / "a.rs").write_text(
                SOURCE + 'fn g(x: &mut T) {\n    x.missing("A::b");\n}\n',
                encoding="utf-8",
            )
            self.assertEqual(run(root, "--check"), 1)
            self.assertEqual(run(root, "--write"), 0)
            self.assertEqual(run(root, "--check"), 0)

            # So is a marker that went away.
            (src / "a.rs").write_text("fn f() {}\n", encoding="utf-8")
            self.assertEqual(run(root, "--check"), 1)

    def test_write_keeps_the_text_around_the_index(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "docs").mkdir()
            doc = root / inv.DOC
            doc.write_text(f"head\n{inv.BEGIN}\n{inv.END}\ntail\n", encoding="utf-8")
            run(root, "--write")
            text = doc.read_text(encoding="utf-8")
            self.assertTrue(text.startswith("head\n"))
            self.assertTrue(text.endswith("tail\n"))


if __name__ == "__main__":
    unittest.main()
