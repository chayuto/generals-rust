#!/usr/bin/env python3
"""
Automated V&V Unit Test Suite for Gate V1 (scripts/lint_determinism.py).
Verifies that every banned determinism pattern (DET001..DET007) is caught
and that compliant deterministic Rust code and explicit exemptions pass cleanly.
"""

from __future__ import annotations

import pathlib
import sys
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import lint_determinism as linter  # noqa: E402


class TestDeterminismLinter(unittest.TestCase):
    def setUp(self) -> None:
        self.dummy_path = pathlib.Path("crates/zh_logic/src/dummy.rs")

    def test_clean_deterministic_code_passes(self) -> None:
        clean_rs = """
        use std::collections::{BTreeMap, BTreeSet};

        pub fn step_exp(exp: i32, gain: i32, scalar: f32) -> i32 {
            let scaled = ((gain as f32) * scalar) as i32;
            exp.wrapping_add(scaled)
        }

        pub fn calc_wave(x: f32, y: f32) -> f32 {
            let d = gm_sqrtf(x * x + y * y);
            let a = gm_atan2f(y, x);
            gm_sinf(a) * gm_floorf(d)
        }
        """
        violations = linter.lint_source_text(clean_rs, self.dummy_path)
        self.assertEqual(violations, [])

    def test_det001_rejects_hashmap_and_hashset(self) -> None:
        bad_rs = """
        use std::collections::HashMap;
        let mut s = HashSet::new();
        """
        violations = linter.lint_source_text(bad_rs, self.dummy_path)
        codes = [v.code for v in violations]
        self.assertEqual(codes, ["DET001", "DET001"])

    def test_det002_rejects_binary_heap(self) -> None:
        bad_rs = "let mut q: BinaryHeap<u32> = BinaryHeap::new();"
        violations = linter.lint_source_text(bad_rs, self.dummy_path)
        self.assertTrue(any(v.code == "DET002" for v in violations))

    def test_det003_rejects_std_float_transcendentals_and_rounding(self) -> None:
        samples = [
            "let a = angle.sin();",
            "let b = f32::cos(angle);",
            "let c = dist.sqrt();",
            "let d = val.floor();",
            "let e = val.ceil();",
            "let f = y.atan2(x);",
            "let g = base.powf(2.5);",
            "let h = x.exp_m1();",
            "let i = x.ln_1p();",
            "let j = x.recip();",
            "let k = deg.to_radians();",
            "let l = rad.to_degrees();",
        ]
        for line in samples:
            violations = linter.lint_source_text(line, self.dummy_path)
            self.assertEqual(
                len(violations),
                1,
                msg=f"Expected DET003 violation on `{line}`, got {violations}",
            )
            self.assertEqual(violations[0].code, "DET003")

    def test_det012_rejects_float_min_max(self) -> None:
        samples = [
            "let a = f32::max(x, y);",
            "let b = f64::min(x, y);",
            "let c = (dx * 2.2).max(8.0);",
            "let d = v.min(f32::MAX);",
            "let e = 900.0_f32.max(reach);",
            "let f = x.max(-1.5);",
        ]
        for line in samples:
            violations = linter.lint_source_text(line, self.dummy_path)
            self.assertEqual([v.code for v in violations], ["DET012"], msg=line)

    def test_det012_leaves_integer_min_max_and_exempt_crates(self) -> None:
        for line in ["let a = n.max(1);", "let b = idx.min(len - 1);", "let c = x.max(1) as Real;", "let d = a.min(b);"]:
            self.assertEqual(linter.lint_source_text(line, self.dummy_path), [], msg=line)
        self.assertEqual(
            linter.lint_source_text("let c = (dx * 2.2).max(8.0);", pathlib.Path("crates/zh_render/src/a.rs")), []
        )
        self.assertEqual(
            linter.lint_source_text("let c = (dx * 2.2).max(8.0); // determinism-ok: drawing", self.dummy_path), []
        )

    def test_zh_render_is_exempt_from_float_rules_only(self) -> None:
        render = pathlib.Path("crates/zh_render/src/view.rs")
        other = pathlib.Path("crates/zh_client_core/src/view.rs")
        trig = "let (s, c) = yaw.sin_cos();"
        self.assertEqual(linter.lint_source_text(trig, render), [])
        self.assertEqual([v.code for v in linter.lint_source_text(trig, other)], ["DET003"])
        # The exemption does not cover the other rules.
        fma = "let x = a.mul_add(b, c);"
        self.assertEqual([v.code for v in linter.lint_source_text(fma, render)], ["DET004"])
        heap = "let m: HashMap<u32, u32> = HashMap::new();"
        self.assertTrue(linter.lint_source_text(heap, render))

    def test_zh_app_is_exempt_from_float_rules_only(self) -> None:
        app = pathlib.Path("crates/zh_app/src/view.rs")
        trig = "let (s, c) = yaw.sin_cos();"
        self.assertEqual(linter.lint_source_text(trig, app), [])
        self.assertEqual([v.code for v in linter.lint_source_text("let x = a.mul_add(b, c);", app)], ["DET004"])
        self.assertTrue(linter.lint_source_text("let m: HashMap<u32, u32> = HashMap::new();", app))

    def test_zh_audio_is_exempt_from_float_rules_only(self) -> None:
        audio = pathlib.Path("crates/zh_audio/src/mixer.rs")
        self.assertEqual(linter.lint_source_text("let g = a.powf(e);", audio), [])
        self.assertEqual([v.code for v in linter.lint_source_text("let x = a.mul_add(b, c);", audio)], ["DET004"])
        self.assertTrue(linter.lint_source_text("let m: HashMap<u32, u32> = HashMap::new();", audio))

    def test_zh_video_is_exempt_from_float_rules_only(self) -> None:
        video = pathlib.Path("crates/zh_video/src/audio.rs")
        self.assertEqual(linter.lint_source_text("let q = (i as f32 * 0.15).exp();", video), [])
        self.assertEqual([v.code for v in linter.lint_source_text("let x = a.mul_add(b, c);", video)], ["DET004"])
        self.assertTrue(linter.lint_source_text("let m: HashMap<u32, u32> = HashMap::new();", video))

    def test_det004_rejects_mul_add_fma(self) -> None:
        bad_rs = "let rval = (rnd * mult).mul_add(delta, lo);"
        violations = linter.lint_source_text(bad_rs, self.dummy_path)
        self.assertEqual([v.code for v in violations], ["DET004"])

    def test_det005_rejects_pointer_keyed_btreemap(self) -> None:
        bad_rs = "let map: BTreeMap<*const Object, i32> = BTreeMap::new();"
        violations = linter.lint_source_text(bad_rs, self.dummy_path)
        self.assertEqual([v.code for v in violations], ["DET005"])

    def test_det006_rejects_usize_in_xfer(self) -> None:
        bad_rs = "xfer.xfer_user(&mut (len as usize));"
        violations = linter.lint_source_text(bad_rs, self.dummy_path)
        self.assertEqual([v.code for v in violations], ["DET006"])

    def test_det008_rejects_c_long_and_c_ulong(self) -> None:
        bad_rs = "pub extern \"C\" fn foo(x: c_long) -> c_ulong { x as c_ulong }"
        violations = linter.lint_source_text(bad_rs, self.dummy_path)
        self.assertTrue(any(v.code == "DET008" for v in violations))

    def test_det009_rejects_c_char(self) -> None:
        bad_rs = "pub struct Obj { pub cond: c_char }"
        violations = linter.lint_source_text(bad_rs, self.dummy_path)
        self.assertEqual([v.code for v in violations], ["DET009"])

    def test_det010_rejects_refcell_rc_mutex_in_sim(self) -> None:
        bad_rs = """
        let a: Rc<RefCell<ObjectRecord>> = todo!();
        let b: Mutex<i32> = Mutex::new(0);
        """
        violations = linter.lint_source_text(bad_rs, self.dummy_path)
        codes = [v.code for v in violations]
        self.assertEqual(codes, ["DET010", "DET010"])

    def test_det011_rejects_std_str_parse_numeric(self) -> None:
        bad_rs = "let pct = token.parse::<f32>().unwrap();"
        violations = linter.lint_source_text(bad_rs, self.dummy_path)
        self.assertEqual([v.code for v in violations], ["DET011"])

    def test_exemption_comment_suppresses_rule(self) -> None:
        exempt_rs = (
            "let table: HashMap<u32, u32> = HashMap::new(); "
            "// determinism-ok: read-only CLI lookup table never iterated"
        )
        violations = linter.lint_source_text(exempt_rs, self.dummy_path)
        self.assertEqual(violations, [])


if __name__ == "__main__":
    unittest.main(verbosity=2)
