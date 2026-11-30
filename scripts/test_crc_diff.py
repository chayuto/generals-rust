#!/usr/bin/env python3
"""Self-test of crc_diff.py: the comparison, the field names, the grouping and the line
limit, on small made-up dumps; and, when `zh-sim` is built with `--features call-sites`
and the game is installed, on a real checkpoint of the port with one stock byte changed.
"""

import json
import os
import pathlib
import subprocess
import sys
import tempfile
import unittest

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import crc_diff as cd  # noqa: E402

ROOT = HERE.parent
REPLAY = "macos_2p_vanilla_map.rep"


def write_dump(directory, frame, chunks, objects, sites=None):
    directory = pathlib.Path(directory)
    directory.mkdir(parents=True, exist_ok=True)
    rows = [f"{s}\t{k}\t{d.hex()}\n" for s, k, d in chunks]
    (directory / f"f{frame:04}.chunks").write_text("".join(rows))
    (directory / f"f{frame:04}.txt").write_text(
        "".join(f"obj\t{i}\t{t}\t00000000\n" for i, t in objects))
    if sites is not None:
        (directory / f"f{frame:04}.sites").write_text("".join(s + "\n" for s in sites))


SOURCE = """\
impl Snapshot for Weapon {
    fn crc(&self, xfer: &mut dyn Xfer) {
        let mut ammo = self.ammo_in_clip;
        let _ = xfer.xfer_unsigned_int(&mut ammo);
        let mut v = self.last_fire_frame; let _ = xfer.xfer_unsigned_int(&mut v);
        let mut transform = [0u8; 48];
        xfer.xfer_user(&mut transform)?;
        xfer.xfer_real(&mut self.speed)?;
    }
}
"""


class Describe(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        path = pathlib.Path(self.tmp.name) / "crates/x/src"
        path.mkdir(parents=True)
        (path / "weapon.rs").write_text(SOURCE)

    def tearDown(self):
        self.tmp.cleanup()
        cd.SOURCE.clear()

    def name(self, line, col):
        return cd.describe_site(self.tmp.name, f"crates/x/src/weapon.rs:{line}:{col}")

    def test_a_local_is_named_by_its_value(self):
        self.assertEqual(self.name(4, 22), ("weapon::Weapon::crc", "ammo_in_clip"))

    def test_the_column_picks_the_statement_on_a_shared_line(self):
        col = SOURCE.splitlines()[4].index("xfer_unsigned_int") + 1
        self.assertEqual(self.name(5, col)[1], "last_fire_frame")

    def test_an_array_local_keeps_its_own_name(self):
        col = SOURCE.splitlines()[6].index("xfer_user") + 1
        self.assertEqual(self.name(7, col)[1], "transform")

    def test_a_field_passed_directly(self):
        col = SOURCE.splitlines()[7].index("xfer_real") + 1
        self.assertEqual(self.name(8, col)[1], "speed")

    def test_a_missing_file_is_not_an_error(self):
        self.assertEqual(cd.describe_site(self.tmp.name, "nope.rs:3:1"), ("nope", "?"))


class Compare(unittest.TestCase):
    def setUp(self):
        self.tmp = pathlib.Path(tempfile.mkdtemp())

    def dumps(self, stock, port, objects_s, objects_p, sites):
        write_dump(self.tmp / "s", 100, stock, objects_s)
        write_dump(self.tmp / "p", 100, port, objects_p, sites)
        return cd.Dump(self.tmp / "s", 100), cd.Dump(self.tmp / "p", 100, sites=True)

    def test_equal_dumps_have_no_difference(self):
        chunks = [("objects", 0, b"M"), ("objects", 7, b"\x01\x02"), ("seed", 0, b"\x09")]
        s, p = self.dumps(chunks, chunks, [(7, "T")], [(7, "T")], ["a:1:1"] * 3)
        self.assertEqual(cd.compare_dumps(s, p), [])

    def test_the_first_differing_byte_names_its_transfer_and_offset(self):
        s_chunks = [("objects", 0, b"M"), ("objects", 7, b"\x01"), ("objects", 7, b"\x02\x03\x04\x05"),
                    ("objects", 5, b"\x00"), ("seed", 0, b"\x09")]
        p_chunks = list(s_chunks)
        p_chunks[2] = ("objects", 7, b"\x02\x03\x04\x06")
        p_chunks[3] = ("objects", 5, b"\xff")
        sites = ["f:1:1", "f:2:1", "f:3:1", "f:4:1", "f:5:1"]
        s, p = self.dumps(s_chunks, p_chunks, [(7, "Tank"), (5, "Jet")], [(7, "Tank"), (5, "Jet")], sites)
        (section, found), = cd.compare_dumps(s, p)
        self.assertEqual((section, found["object"], found["template"]), ("objects", 7, "Tank"))
        self.assertEqual((found["offset"], found["chunk"], found["site"] if "site" in found else None),
                         (4, 2, None))
        self.assertEqual((found["stock"], found["port"]), ("02030405", "02030406"))
        self.assertEqual(found["position"], 0)

    def test_an_object_only_the_port_has(self):
        chunks = [("objects", 0, b"M"), ("objects", 7, b"\x01")]
        port = chunks + [("objects", 8, b"\x02")]
        s, p = self.dumps(chunks, port, [(7, "T")], [(8, "Extra"), (7, "T")],
                          ["a:1:1"] * 3)
        found = cd.compare_objects(s, p)
        self.assertEqual((found["identity"], found["object"], found["template"]),
                         ("only in port", 8, "Extra"))

    def test_other_sections_are_compared_in_stream_order_and_all_reported(self):
        s_chunks = [("objects", 0, b"M"), ("players", 0, b"\x01\x02"), ("players", 1, b"\x03"),
                    ("ai", 0, b"\x04")]
        p_chunks = [("objects", 0, b"M"), ("players", 0, b"\x01\x02"), ("players", 1, b"\x33"),
                    ("ai", 0, b"\x44")]
        s, p = self.dumps(s_chunks, p_chunks, [], [], ["a:1:1"] * 4)
        found = cd.compare_dumps(s, p)
        self.assertEqual([n for n, _ in found], ["players", "ai"])
        self.assertEqual((found[0][1]["key"], found[0][1]["offset"]), (1, 2))

    def test_a_shorter_port_stream_is_a_difference(self):
        s, p = self.dumps([("seed", 0, b"\x01\x02")], [("seed", 0, b"\x01")], [], [], ["a:1:1"])
        (_, found), = cd.compare_dumps(s, p)
        self.assertEqual((found["offset"], found["stock_len"], found["port_len"]), (1, 2, 1))


class Digests(unittest.TestCase):
    def test_the_first_differing_section_is_named(self):
        golden = {200: (["a", "b", "c", "d", "e"], ["p", "q", "r", "s", "t"])}
        self.assertIsNone(cd.first_mismatch(200, list("abcde"), "t", golden))
        self.assertEqual(cd.first_mismatch(200, list("abXdY"), "t", golden), ("deep", "partition"))
        self.assertEqual(cd.first_mismatch(200, list("abcde"), "z", golden), ("plain", "ai"))
        self.assertIsNone(cd.first_mismatch(300, list("zzzzz"), "z", golden))

    def test_zh_sim_lines_are_read(self):
        state = {}
        self.assertIsNone(cd.parse_port_line("crc frame=100 total=0000000A plain=0000000B", state))
        found = cd.parse_port_line(
            "sections frame=100 objects=0000000A seed_value=1 seed=2 partition=3 players=4 ai=5", state)
        self.assertEqual(found, (100, ["0000000a", "2", "3", "4", "5"], "0000000b"))

    def test_golden_lines_of_both_layouts(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = pathlib.Path(tmp) / "g.json"
            path.write_text(json.dumps({"frames": [
                "g.rep 100 " + " ".join(f"d{i}" for i in range(5)) + " "
                + " ".join(f"p{i}" for i in range(5)) + " 1 2 3"]}))
            got = cd.load_golden([path, pathlib.Path(tmp) / "none.json"])
        self.assertEqual(got["g.rep"][100][0][4], "d4")
        self.assertEqual(got["g.rep"][100][1][0], "p0")


class Replays(unittest.TestCase):
    def test_a_directory_of_golden_files_is_read(self):
        with tempfile.TemporaryDirectory() as tmp:
            for name in ("a", "b"):
                (pathlib.Path(tmp) / f"{name}.json").write_text(json.dumps({"frames": [
                    f"{name}.rep 0 " + " ".join(str(i) for i in range(10))]}))
            got = cd.load_golden([tmp])
        self.assertEqual(sorted(got), ["a.rep", "b.rep"])

    def test_names_and_paths_of_replays(self):
        names, paths = cd.replay_names(["x", "y.rep", "/some/dir/z.rep"], "/user")
        self.assertEqual(names, ["x.rep", "y.rep", "z.rep"])
        self.assertEqual(paths["x.rep"], "/user/Replays/x.rep")
        self.assertEqual(paths["z.rep"], "/some/dir/z.rep")

    def test_a_replay_that_does_not_exist_is_a_missing_file(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = subprocess.run(
                [sys.executable, str(HERE / "crc_diff.py"), "--bin", "/none", "--user-dir", tmp,
                 "--scratch", tmp, "--golden", tmp, "no_such_game", f"{tmp}/dir/other.rep"],
                capture_output=True, text=True)
        self.assertEqual(out.stdout.count("] missing-file / - / - / "), 2, out.stdout)
        self.assertNotIn("no-stock-digests", out.stdout)


class Output(unittest.TestCase):
    def result(self, game, field, frame=100, template="T"):
        finding = {"section": "objects", "template": template, "module": "weapon::crc",
                   "field": field, "object": 5, "position": 1, "count": 9, "offset": 8,
                   "chunk_len": 4, "stock": "00000000", "port": "01000000",
                   "stock_len": 20, "port_len": 20, "site": "x.rs:1:1"}
        return {"game": game, "status": "differs", "frame": frame, "finding": finding,
                "also": []}

    def test_games_with_one_signature_are_one_group(self):
        results = [self.result("a.rep", "ammo"), self.result("b.rep", "ammo", 300),
                   self.result("c.rep", "clip")]
        lines = cd.render(results, 24)
        self.assertIn("3 of 24 games differ, 2 signatures", lines[0])
        self.assertTrue(lines[1].startswith("[2 games] objects / T / weapon::crc / ammo"))
        self.assertIn("a.rep", lines[2])

    def test_the_output_is_never_longer_than_thirty_lines(self):
        results = [self.result(f"g{i}.rep", f"field{i}") for i in range(100)]
        lines = cd.render(results, 100)
        self.assertLessEqual(len(lines), cd.MAX_LINES)
        self.assertIn("more signatures", lines[-1])
        single = cd.render(results[:1], 24)
        self.assertLessEqual(len(single), cd.MAX_LINES)

    def test_games_without_a_finding_are_grouped_by_why(self):
        lines = cd.render([{"game": "a.rep", "status": "port-stopped"},
                           {"game": "b.rep", "status": "port-stopped"}], 24)
        self.assertIn("[2 games] port-stopped", lines[1])


@unittest.skipUnless(
    os.environ.get("ZH_CRC_DIFF_BIN") or (ROOT / "target/release/zh-sim").is_file(),
    "no zh-sim built with --features call-sites")
class RealCheckpoint(unittest.TestCase):
    """The port's own dump of frame 0 as the "stock" side, with one byte of one weapon
    transfer changed: the tool must name that weapon field."""

    def test_a_changed_weapon_byte_is_named(self):
        binary = os.environ.get("ZH_CRC_DIFF_BIN") or str(ROOT / "target/release/zh-sim")
        with tempfile.TemporaryDirectory() as tmp:
            done = subprocess.run(
                [binary, REPLAY, "--frames", "1", "--trace-crc", tmp, "--trace-frame", "0"],
                capture_output=True, text=True, env=dict(os.environ, SDL_VIDEODRIVER="dummy"))
            if not (pathlib.Path(tmp) / "f0000.chunks").is_file():
                self.skipTest("the game is not installed: " + done.stderr[-200:])
            port = cd.Dump(tmp, 0, sites=True)
            if "xfer/mod.rs" in port.sites[5]:
                self.skipTest("zh-sim was built without --features call-sites")
            # The last weapon transfer of an object: `pitch_limited` or its neighbours.
            hit = next(i for i, s in reversed(list(enumerate(port.sites)))
                       if "weapon.rs" in s and port.chunks[i][0] == "objects" and port.chunks[i][2])
            self.assertTrue(hit)
            stock = cd.Dump(tmp, 0, sites=True)
            section, key, data = stock.chunks[hit]
            stock.chunks[hit] = (section, key, bytes([data[0] ^ 1]) + data[1:])
            (name, found), = cd.compare_dumps(stock, port)[:1]
            cd.name_finding(name, found, port, ROOT)
            self.assertEqual(name, "objects")
            self.assertTrue(found["module"].startswith("weapon::"), found)
            self.assertNotEqual(found["field"], "?")


if __name__ == "__main__":
    unittest.main()
