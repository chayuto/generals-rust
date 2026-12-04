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
                doc.read_text(encoding="utf-8").replace("- unclassified:", "- client:"),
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

    def test_a_state_marker_needs_its_reach_in_the_index_and_the_table(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            src = root / "crates/x/src"
            src.mkdir(parents=True)
            (src / "a.rs").write_text(
                'fn f(x: &mut T) {\n    x.missing("A::b");\n}\n', encoding="utf-8"
            )
            run(root, "--write")
            doc = root / inv.DOC
            listed = doc.read_text(encoding="utf-8")

            def check(cls: str, table: str) -> int:
                doc.write_text(
                    listed.replace("- unclassified:", f"- {cls}:") + table, encoding="utf-8"
                )
                return run(root, "--check")

            head = (
                f"\n{inv.REACH_HEADING}\n\n"
                "| File | Marker | Reach | Why |\n|---|---|---|---|\n"
            )
            row = "| `x/src/a.rs` | `call: A::b` | {} | a test |\n"
            # A bare `state` says nothing of its reach.
            self.assertEqual(check("state", ""), 1)
            self.assertEqual(check("state/somewhere", ""), 1)
            # A reach needs its row in the table, with the same reach.
            self.assertEqual(check("state/skirmish", ""), 1)
            self.assertEqual(check("state/skirmish", head + row.format("campaign")), 1)
            self.assertEqual(check("state/campaign", head + row.format("campaign")), 0)
            self.assertEqual(check("state/out-of-reach", head + row.format("out-of-reach")), 0)
            # A row for a marker that is gone, or no longer `state`, fails.
            self.assertEqual(check("client", head + row.format("campaign")), 1)

    def test_unknown_is_not_a_class(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            src = root / "crates/x/src"
            src.mkdir(parents=True)
            (src / "a.rs").write_text(SOURCE, encoding="utf-8")
            run(root, "--write")
            doc = root / inv.DOC
            doc.write_text(
                doc.read_text(encoding="utf-8").replace("- unclassified:", "- unknown:"),
                encoding="utf-8",
            )
            self.assertEqual(run(root, "--check"), 1)

    def test_a_ranked_row_that_the_sources_contradict_fails(self) -> None:
        factory = (
            "pub fn register(reg: &mut Reg) {\n"
            '    reg.register_module("WidgetUpdate", Kind::Behavior, parse_widget, create_widget);\n'
            "}\n"
        )
        comments = (
            "/// `Thing::frobnicateWidget`: the whole of it.\n"
            "fn frobnicate() {}\n"
            "// `Thing::spinGadget` is not ported.\n"
            "fn spin() {}\n"
        )

        def table(*rows: str) -> str:
            return (
                f"{inv.RANKED_HEADING}\n\n| # | Gap | C++ | Reach |\n|---|---|---|---|\n"
                + "\n".join(rows)
                + f"\n\n{inv.BEGIN}\n{inv.END}\n"
            )

        def check(*rows: str) -> int:
            with tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                mods = root / "crates/x/src/modules"
                mods.mkdir(parents=True)
                (mods / "mod.rs").write_text(factory, encoding="utf-8")
                (root / "crates/x/src/b.rs").write_text(comments, encoding="utf-8")
                (root / "docs").mkdir()
                (root / inv.DOC).write_text(table(*rows), encoding="utf-8")
                run(root, "--write")
                (root / inv.DOC).write_text(
                    (root / inv.DOC)
                    .read_text(encoding="utf-8")
                    .replace("- unclassified:", "- client:"),
                    encoding="utf-8",
                )
                return run(root, "--check")

        # A module the factory registers is not missing.
        self.assertEqual(check("| 1 | Behaviours that had data only | `WidgetUpdate` | maps |"), 1)
        # A function a comment cites without saying it is unported is not missing.
        self.assertEqual(check("| 2 | Not done | `Thing::frobnicateWidget` | maps |"), 1)
        # What a comment itself says is unported stays missing.
        self.assertEqual(check("| 3 | Not done | `Thing::spinGadget` | maps |"), 0)
        # A row that says it is ported, or partly, may name both.
        self.assertEqual(
            check(
                "| 4 | Ported (`t.rs`): the widgets | `WidgetUpdate` | maps |",
                "| 5 | Partly ported (`t.rs`). Left: the call | `Thing::frobnicateWidget` | maps |",
            ),
            0,
        )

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
