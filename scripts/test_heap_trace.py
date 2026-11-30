#!/usr/bin/env python3
"""Self-test of `scripts/heap_trace.py`: the per-frame comparison of sleepy update heaps on
synthetic dumps, and that the stock side's dumper and driver are wired (the engine is not
run)."""

import ast
import pathlib
import subprocess
import sys
import tempfile
import unittest

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(HERE.parent / "tests/cpp_harness"))
import heap_trace as ht  # noqa: E402

ROOT = HERE.parent

A = (333, "ModuleTag_AI", 7016, 2)
B = (291, "ModuleTag_AI", 7016, 2)
C = (301, "ModuleTag_Dock", 7017, 1)
D = (305, "ModuleTag_AI", 7016, 2)


def write(directory, frame, entries):
    lines = [f"heap\t{i}\t{o}\t{t}\t{f}\t{p}" for i, (o, t, f, p) in enumerate(entries)]
    (pathlib.Path(directory) / f"f{frame:04d}.heap").write_text("\n".join(lines) + "\n")


class Compare(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.stock = pathlib.Path(self.tmp.name) / "stock"
        self.port = pathlib.Path(self.tmp.name) / "port"
        self.stock.mkdir()
        self.port.mkdir()

    def tearDown(self):
        self.tmp.cleanup()

    def both(self, frame, stock, port):
        write(self.stock, frame, stock)
        write(self.port, frame, port)

    def test_equal_heaps_report_nothing(self):
        for f in (1, 2):
            self.both(f, [A, B, C], [A, B, C])
        self.assertIsNone(ht.compare_window(self.stock, self.port, [1, 2]))
        self.assertIn("agree", ht.render("g", [1, 2], None)[1])

    def test_a_swapped_pair_is_named_at_its_first_index_with_the_other_place(self):
        self.both(1, [A, B, C, D], [A, B, C, D])
        self.both(2, [A, B, C, D], [A, D, C, B])
        result = ht.compare_window(self.stock, self.port, [1, 2])
        self.assertEqual((result["frame"], result["previous"], result["index"]), (2, 1, 1))
        text = "\n".join(ht.render("g", [1, 2], result))
        self.assertIn("object 291", text)
        self.assertIn("the other side has it at index 3", text)

    def test_a_different_schedule_of_the_same_module_is_said_so(self):
        late = (291, "ModuleTag_AI", 7018, 2)
        self.both(1, [A, B], [A, late])
        result = ht.compare_window(self.stock, self.port, [1])
        text = "\n".join(ht.render("g", [1], result))
        self.assertIn("same module, different schedule", text)
        self.assertIn("stock frame 7016 phase 2, port frame 7018 phase 2", text)

    def test_a_module_missing_on_one_side_and_a_shorter_heap_are_found(self):
        self.both(1, [A, B, C], [A, B])
        result = ht.compare_window(self.stock, self.port, [1])
        self.assertEqual(result["index"], 2)
        text = "\n".join(ht.render("g", [1], result))
        self.assertIn("the other side has no such module", text)
        self.assertIn("port : the heap ends", text)

    def test_the_report_is_bounded(self):
        many = [(i, "T", 1, 0) for i in range(500)]
        self.both(1, many, list(reversed(many)))
        result = ht.compare_window(self.stock, self.port, [1])
        self.assertLessEqual(len(ht.render("g", [1], result)), ht.MAX_LINES)


class Harness(unittest.TestCase):
    def test_the_dumper_and_the_driver_are_wired(self):
        import gen_game_crc as g
        names = {n.name for n in ast.walk(ast.parse(g.DRIVER)) if isinstance(n, ast.FunctionDef)}
        self.assertIn("window", names)
        self.assertIn("zh_dump_heap", g.DRIVER)
        cpp = (ROOT / "tests/cpp_harness/gen_game_crc.cpp").read_text()
        self.assertIn("zh_dump_heap()", cpp)
        self.assertIn("m_sleepyUpdates", cpp)

    def test_the_usage_names_the_options(self):
        out = subprocess.run([sys.executable, str(HERE / "heap_trace.py"), "--help"],
                             capture_output=True, text=True).stdout
        self.assertIn("--frames", out)


if __name__ == "__main__":
    unittest.main()
