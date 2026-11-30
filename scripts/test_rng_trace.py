#!/usr/bin/env python3
"""Self-test of `scripts/rng_trace.py`: the per-frame comparison of logic random draws on
synthetic logs, and that the stock side's lldb driver and dumper are well formed (the
engine is not run)."""

import ast
import pathlib
import struct
import subprocess
import sys
import tempfile
import unittest

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(HERE.parent / "tests/cpp_harness"))
import rng_trace as rt  # noqa: E402

ROOT = HERE.parent


def bits(x):
    return struct.unpack("<I", struct.pack("<f", x))[0]


def write(directory, frame, seed, draws):
    lines = [f"seed\t{seed:08x}"]
    for n, (kind, lo, hi, result, caller) in enumerate(draws):
        lines.append(f"draw\t{n}\t{kind}\t{lo:08x}\t{hi:08x}\t{result:08x}\t{caller}")
    (pathlib.Path(directory) / f"f{frame:04d}.rng").write_text("\n".join(lines) + "\n")


INT = ("i", 0, 9, 4, "a.cpp:1")
REAL = ("r", bits(0.0), bits(6.5), bits(1.25), "b.cpp:2")


class Compare(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.stock = pathlib.Path(self.tmp.name) / "stock"
        self.port = pathlib.Path(self.tmp.name) / "port"
        self.stock.mkdir()
        self.port.mkdir()

    def tearDown(self):
        self.tmp.cleanup()

    def both(self, frame, stock, port, seeds=(1, 1)):
        write(self.stock, frame, seeds[0], stock)
        write(self.port, frame, seeds[1], port)

    def test_agreeing_frames_report_nothing(self):
        for f in (1, 2):
            self.both(f, [INT, REAL], [INT[:4] + ("x.rs:9",), REAL])
        self.assertIsNone(rt.compare_window(self.stock, self.port, [1, 2]))
        self.assertIn("agree", rt.render("g", [1, 2], None)[1])

    def test_an_extra_draw_in_the_port_is_named_with_both_callers(self):
        self.both(1, [INT], [INT])
        self.both(2, [INT, REAL], [INT, REAL, ("i", 1, 4, 2, "dock.rs:267")], (7, 8))
        found = rt.compare_window(self.stock, self.port, [1, 2])
        self.assertEqual((found["frame"], found["previous"], found["index"]), (2, 1, 2))
        text = "\n".join(rt.render("g", [1, 2], found))
        self.assertIn("frame 2 (frame 1 agreed", text)
        self.assertIn("port  caller: dock.rs:267", text)
        self.assertIn("stock caller: none, its list ends", text)
        self.assertLessEqual(len(text.splitlines()), rt.MAX_LINES)

    def test_a_draw_with_another_range_or_result_differs(self):
        other = ("i", 0, 10, 4, "a.cpp:1")
        self.both(1, [INT, REAL], [INT, other], (7, 8))
        self.assertEqual(rt.compare_window(self.stock, self.port, [1])["index"], 1)
        other = ("r", REAL[1], REAL[2], bits(1.5), "b.cpp:2")
        self.both(1, [REAL], [other], (7, 8))
        self.assertEqual(rt.compare_window(self.stock, self.port, [1])["index"], 0)

    def test_equal_draws_with_another_seed_are_said_so(self):
        self.both(1, [INT], [INT], (7, 8))
        found = rt.compare_window(self.stock, self.port, [1])
        self.assertIsNone(found["index"])
        self.assertIn("yet the seeds differ", "\n".join(rt.render("g", [1], found)))

    def test_numbers_are_signed_ints_or_reals(self):
        self.assertEqual(rt.number("i", 0xFFFFFFFF), "-1")
        self.assertEqual(rt.number("r", bits(1.5)), "1.5")

    def test_the_context_marks_the_draw_and_is_bounded(self):
        draws = [("i", 0, 1, n & 1, "c:1") for n in range(40)]
        lines = rt.context(draws, 20)
        self.assertEqual(len(lines), 2 * rt.CONTEXT + 1)
        self.assertTrue(lines[rt.CONTEXT].startswith(">"))
        self.assertIn("no draw", rt.context(draws[:3], 3)[-1])


class Harness(unittest.TestCase):
    def test_the_lldb_driver_and_dumper_are_well_formed(self):
        import gen_game_crc as g
        tree = ast.parse(g.DRIVER)
        names = {n.name for n in ast.walk(tree) if isinstance(n, ast.FunctionDef)}
        self.assertTrue({"rng_enter_int", "rng_enter_real", "rng_return", "window"} <= names)
        cpp = (ROOT / "tests/cpp_harness/gen_game_crc.cpp").read_text()
        self.assertIn("zh_seed()", cpp)

    def test_the_usage_names_the_options(self):
        out = subprocess.run([sys.executable, str(HERE / "rng_trace.py"), "--help"],
                             capture_output=True, text=True).stdout
        self.assertIn("--frames", out)


if __name__ == "__main__":
    unittest.main()
