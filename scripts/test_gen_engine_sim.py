#!/usr/bin/env python3
"""Self-test for `scripts/gen_engine_sim.py` (no vendor tree needed)."""

from __future__ import annotations

import pathlib
import sys
import tempfile
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import gen_engine_sim as gen  # noqa: E402

UNIONS = """use crate::arena::{
    ObjectSlot,
};

pub trait SimView:
    CoreView
    + MoveView
{
}

pub trait SimApi:
    SimView
    + MoveApi
{
}
"""

CORE = """use super::SimContext;
use crate::types::{UnsignedInt as Frame};

pub trait CoreView {
    /// Doc with a `fn decoy();` inside.
    fn frame(&self) -> Frame;
}
"""

MOVES = """use crate::math::Coord3D;

pub trait MoveView {
    fn grid(&self, cells: [Int; 4], at: &crate::math::Coord3D, to: Coord3D) -> Bool;
}

pub trait MoveApi {
    fn many(
        &mut self,
        mut first: Int,
        second: std::vec::Vec<Int>, // trailing; comment
    );
}
"""

FILES = {"mod.rs": UNIONS, "core.rs": CORE, "moves.rs": MOVES}


class GenEngineSimTest(unittest.TestCase):
    def test_signatures_and_argument_names(self) -> None:
        view = gen.methods(gen.trait_body(MOVES, "MoveView"))
        self.assertEqual([m[0] for m in view], ["grid"])
        self.assertEqual(view[0][2], ["cells", "at", "to"])
        self.assertIn("&zh_logic::math::Coord3D", view[0][1])
        api = gen.methods(gen.trait_body(MOVES, "MoveApi"))
        self.assertEqual(api[0][2], ["first", "second"])

    def test_unions_list_their_sub_traits(self) -> None:
        self.assertEqual(gen.supertraits(UNIONS, "SimView"), ["CoreView", "MoveView"])
        self.assertEqual(gen.supertraits(UNIONS, "SimApi"), ["MoveApi"])
        self.assertEqual(gen.declaring_file(FILES, "MoveApi"), "moves.rs")

    def test_wired_methods_forward_and_others_abort(self) -> None:
        out = gen.render(FILES, ("frame", "many"))
        self.assertIn("impl CoreView for EngineSim<'_>", out)
        self.assertIn("impl MoveApi for EngineSim<'_>", out)
        self.assertNotIn("impl SimView for", out)
        self.assertIn("self.engine_frame()", out)
        self.assertIn("self.engine_many(first, second)", out)
        self.assertIn('not_wired("grid")', out)
        self.assertIn("use zh_logic::arena::{", out)
        # A name a topic file imports for its signatures comes along, renamed or not.
        self.assertIn("use zh_logic::types::UnsignedInt as Frame;", out)
        self.assertIn("use zh_logic::math::Coord3D;", out)
        self.assertNotIn("SimContext;", out)

    def test_unknown_wired_name_and_default_body_are_errors(self) -> None:
        with self.assertRaises(gen.GenError):
            gen.render(FILES, ("nope",))
        with self.assertRaises(gen.GenError):
            gen.methods("    fn has_default(&self) -> Int {\n        0\n    }\n")
        with self.assertRaises(gen.GenError):
            gen.render({"mod.rs": UNIONS, "core.rs": CORE}, ())

    def test_live_traits_render_and_wired_methods_exist(self) -> None:
        self.assertEqual(gen.main(["--check"]), 0)

    def test_out_writes_the_rendered_file(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            out = pathlib.Path(tmp) / "engine_sim_generated.rs"
            self.assertEqual(gen.main(["--out", str(out)]), 0)
            self.assertIn("impl CoreApi for EngineSim", out.read_text())


if __name__ == "__main__":
    unittest.main()
