#!/usr/bin/env python3
"""Self-test of `scripts/obj_trace.py`: the per-frame comparison on synthetic dumps, and
that the stock side's lldb driver and dumper are well formed (the engine is not run)."""

import pathlib
import struct
import subprocess
import sys
import tempfile
import unittest

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(HERE.parent / "tests/cpp_harness"))
import obj_trace as ot  # noqa: E402
from test_crc_diff import write_dump  # noqa: E402

ROOT = HERE.parent
SOURCE = """\
impl Snapshot for PhysicsBehavior {
    fn crc(&self, xfer: &mut dyn Xfer) {
        let _ = xfer.xfer_real(&mut self.velocity_x);
        let _ = xfer.xfer_real(&mut self.velocity_y);
    }
}
"""
SITES = ["crates/x/src/physics.rs:3:22", "crates/x/src/physics.rs:4:22"]


def real(x):
    return struct.pack("<f", x)


class Window(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        root = pathlib.Path(self.tmp.name)
        (root / "crates/x/src").mkdir(parents=True)
        (root / "crates/x/src/physics.rs").write_text(SOURCE)
        self.root = root
        self.stock, self.port = root / "stock", root / "port"

    def tearDown(self):
        self.tmp.cleanup()
        ot.cd.SOURCE.clear()

    def dump(self, frame, port_vy, ids=(519, 520), port_ids=None):
        """Frame `frame`: each object transfers vx = 1.0 and vy = `frame`."""
        def chunks(v, who):
            return [("objects", i, d) for i in who for d in (real(1.0), real(v))]
        write_dump(self.stock, frame, chunks(float(frame), ids),
                   [(i, "Debris") for i in ids])
        who = ids if port_ids is None else port_ids
        write_dump(self.port, frame, chunks(port_vy, who), [(i, "Debris") for i in who],
                   sites=SITES * len(who))

    def compare(self, frames, objects=()):
        return ot.compare_window(self.stock, self.port, frames, objects, self.root)

    def test_agreeing_frames_find_nothing(self):
        for frame in (10, 11, 12):
            self.dump(frame, float(frame))
        self.assertEqual(ot.frames_in(self.stock), [10, 11, 12])
        self.assertIsNone(self.compare([10, 11, 12]))

    def test_the_first_differing_frame_object_and_field_are_named(self):
        self.dump(10, 10.0)
        self.dump(11, 11.0)
        self.dump(12, 12.5)
        self.dump(13, 99.0)
        result = self.compare([10, 11, 12, 13])
        self.assertEqual((result["frame"], result["previous"], result["compared"]), (12, 11, 3))
        first = result["findings"][0]
        self.assertEqual(first["object"], 519)
        self.assertTrue(first["module"].startswith("physics::PhysicsBehavior"), first)
        self.assertEqual(first["field"], "velocity_y")
        self.assertEqual(first["offset"], 6)
        lines = ot.render("g", [10, 11, 12, 13], [], result, 4, 4)
        self.assertLessEqual(len(lines), 30)
        text = "\n".join(lines)
        self.assertIn("first difference at frame 12 (frame 11 agreed", text)
        self.assertIn("stock 00004041 (f32 12", text)
        self.assertIn("port  00004841 (f32 12.5", text)
        self.assertIn("1 more object(s) differ", text)

    def test_objects_that_differ_later_are_listed_with_their_frame(self):
        def put(frame, bad):
            who = [519, 520]
            stock = [("objects", i, d) for i in who for d in (real(1.0), real(5.0))]
            mine = [("objects", i, d) for i in who
                    for d in (real(1.0), real(6.0 if i in bad else 5.0))]
            write_dump(self.stock, frame, stock, [(i, "Debris") for i in who])
            write_dump(self.port, frame, mine, [(i, "Debris") for i in who], sites=SITES * 2)
        put(10, [])
        put(11, [519])
        put(12, [519, 520])
        result = self.compare([10, 11, 12])
        self.assertEqual([o["object"] for o in result["findings"]], [519])
        self.assertEqual([(f, o["object"]) for f, o in result["later"]], [(12, 520)])
        self.assertIn("from frame 12: object 520", "\n".join(
            ot.render("g", [10, 11, 12], [], result, 3, 3)))

    def test_a_transform_shows_the_words_that_moved(self):
        old = struct.pack("<12f", *range(12))
        new = struct.pack("<12f", *[v + (0.5 if n in (3, 7) else 0) for n, v in enumerate(range(12))])
        write_dump(self.stock, 10, [("objects", 519, old)], [(519, "Debris")])
        write_dump(self.port, 10, [("objects", 519, new)], [(519, "Debris")],
                   sites=["crates/x/src/physics.rs:3:22"])
        text = "\n".join(ot.render("g", [10], [], self.compare([10]), 1, 1))
        self.assertIn("word 3 (row 0, position): stock 3  port 3.5", text)
        self.assertIn("word 7 (row 1, position): stock 7  port 7.5", text)

    def test_only_the_chosen_objects_count(self):
        self.dump(10, 10.0)
        # Object 519 differs, 520 does not: choosing 520 sees nothing.
        write_dump(self.port, 10, [("objects", 519, real(1.0)), ("objects", 519, real(7.0)),
                                   ("objects", 520, real(1.0)), ("objects", 520, real(10.0))],
                   [(519, "Debris"), (520, "Debris")], sites=SITES * 2)
        self.assertIsNone(self.compare([10], [520]))
        self.assertEqual(self.compare([10], [519, 520])["findings"][0]["object"], 519)

    def test_an_object_in_one_side_only_is_an_identity_difference(self):
        self.dump(10, 10.0, ids=(519, 520), port_ids=(519,))
        result = self.compare([10])
        self.assertEqual(result["findings"][0]["identity"], "only in stock")
        self.assertEqual(result["findings"][0]["object"], 520)
        self.assertIn("only in stock", "\n".join(ot.render("g", [10], [], result, 1, 1)))

    def test_values_are_read_as_numbers(self):
        self.assertIn("f32 1", ot.values(real(1.0)))
        self.assertEqual(ot.values(b""), "(none)")
        self.assertTrue(ot.values(bytes(40)).endswith("..."))


class Stock(unittest.TestCase):
    def test_the_driver_and_the_dumper_are_well_formed(self):
        import gen_game_crc as g
        compile(g.DRIVER, "driver", "exec")
        self.assertIn("def window(", g.DRIVER)
        self.assertIn("zh_dump_objects", g.DRIVER)
        source = (ROOT / "tests/cpp_harness/gen_game_crc.cpp").read_text()
        for name in ("zh_frame", "zh_dump_objects", "ZH_WINDOW", "ZH_OBJECTS"):
            self.assertIn(name, source)

    def test_the_breakpoint_line_is_found_when_the_reference_is_there(self):
        import gen_game_crc as g
        source = (g.start.ROOT / "vendor/GeneralsX/GeneralsMD/Code/GameEngine/Source/"
                  "GameLogic/System/GameLogic.cpp")
        if not source.is_file():
            self.skipTest("no vendor/GeneralsX")
        line = g.checkpoint_line()
        self.assertIn("generateForMP", source.read_text(errors="replace").splitlines()[line - 1])

    def test_the_usage_names_the_options(self):
        out = subprocess.run([sys.executable, str(HERE / "obj_trace.py"), "--help"],
                             capture_output=True, text=True).stdout
        self.assertIn("--frames", out)
        self.assertIn("--objects", out)


if __name__ == "__main__":
    unittest.main()
