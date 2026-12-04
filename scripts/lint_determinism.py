#!/usr/bin/env python3
"""
Gate V1: Static Determinism Linter for generals-rust.

Scans Rust source files (.rs) in crates/zh_common, crates/zh_logic, crates/zh_ffi,
and crates/zh_sim for constructs that break cross-platform replay determinism:
  1. Randomized hash containers (std::collections::HashMap, HashSet, RandomState)
  2. Standard library BinaryHeap (violates GameLogic::m_sleepyUpdates tie-breaking)
  3. Non-deterministic libm float transcendentals (.sin(), .cos(), .tan(), .asin(),
     .acos(), .atan(), .atan2(), .sqrt(), .floor(), .ceil(), .powf(), .powi(),
     .exp(), .exp2(), .ln(), .log2(), .log10(), .cbrt(), .hypot()), and the float
     operations that only look harmless (DET003 as well): .exp_m1(), .ln_1p(), .recip(),
     .to_degrees(), .to_radians(), whose results differ in the last bit from the C++
     expression (`1.0 / x`, `x * (180.0 / PI)`) they stand in for
  3b. DET012: float min/max. `f32::min`/`f32::max` return either zero for (-0.0, +0.0)
     and treat NaN differently from the C++ `a < b ? a : b`; write the comparison out.
     This is a heuristic: it flags `f32::`/`f64::` paths and a float literal as the
     receiver or the argument, and it cannot see the type of a variable, so a float
     `x.min(y)` between two variables passes the linter and must be caught in review.
  4. Fused multiply-add (.mul_add() / fmaf) which violates -ffp-contract=off
  5. Architecture-dependent pointer-width types (usize/isize) passed to Xfer
  6. BTreeMap / BTreeSet keyed by raw pointer (*const T / *mut T)
  7. Prohibited attribution trailers or session links

Lines explicitly annotated with `// determinism-ok: <reason>` are exempted.

The renderer crates (zh_render, zh_app, zh_audio, zh_video) are exempt from DET003, DET011
and DET012 (RENDER_EXEMPT_RULES): they read the simulation by shared reference and write
nothing back, so the last bit of a float there changes no CRC.
"""

from __future__ import annotations

import argparse
import pathlib
import re
import sys
from dataclasses import dataclass
from typing import Iterable, List, Pattern, Tuple


@dataclass(frozen=True)
class LintRule:
    code: str
    description: str
    pattern: Pattern[str]


RULES: Tuple[LintRule, ...] = (
    LintRule(
        code="DET001",
        description="Randomized HashMap/HashSet is forbidden in simulation logic; use BTreeMap/BTreeSet or slot arenas.",
        pattern=re.compile(r"\b(HashMap|HashSet|RandomState)\b"),
    ),
    LintRule(
        code="DET002",
        description="std::collections::BinaryHeap is forbidden; use SleepyUpdateHeap with strict '>' left-child tie-breaking.",
        pattern=re.compile(r"\bBinaryHeap\b"),
    ),
    LintRule(
        code="DET003",
        description="Non-deterministic std float transcendental or rounding method; use zh_common::gamemath::gm_*f instead.",
        pattern=re.compile(
            r"(?:\bf32::|\bf64::|\.)"
            r"(sin|cos|tan|asin|acos|atan|atan2|sinh|cosh|tanh|asinh|acosh|atanh|"
            r"sqrt|cbrt|hypot|floor|ceil|round|trunc|powf|powi|exp|exp2|exp_m1|ln|ln_1p|log|log2|log10|sin_cos|"
            r"recip|to_degrees|to_radians)\s*\("
        ),
    ),
    LintRule(
        code="DET012",
        description=(
            "f32/f64 min/max: Rust may return either zero for (-0.0, +0.0) and treats NaN differently from the C++ "
            "`a < b ? a : b`; write the comparison out. Heuristic: flags f32::min/max, a float literal as the "
            "receiver or as the argument; it cannot see the type of a variable."
        ),
        pattern=re.compile(
            r"(?:\bf32::|\bf64::)(?:min|max)\s*\("
            r"|\.(?:min|max)\s*\(\s*[-+(]*\s*(?:\d+\.\d*|\.\d+|f32::|f64::)"
            r"|\b\d+\.\d*(?:_?f(?:32|64))?\s*\.(?:min|max)\s*\("
        ),
    ),
    LintRule(
        code="DET004",
        description="Fused multiply-add (.mul_add) violates -ffp-contract=off parity; use unfused `a * b + c`.",
        pattern=re.compile(r"(?:\bf32::|\bf64::|\.)mul_add\s*\("),
    ),
    LintRule(
        code="DET005",
        description="Pointer-keyed BTreeMap/BTreeSet is non-deterministic across ASLR runs; key by ObjectId/NameKeyType/Slot.",
        pattern=re.compile(r"\bBTree(?:Map|Set)\s*<\s*\*(?:const|mut)\b"),
    ),
    LintRule(
        code="DET006",
        description="Architecture-sized usize/isize serialized in Xfer/CRC; cast to fixed-width u32/i32/u16/u8.",
        pattern=re.compile(r"\bxfer[A-Za-z0-9_]*\s*\([^)]*\b(?:usize|isize)\b"),
    ),
    LintRule(
        code="DET007",
        description="Prohibited attribution trailer or session link.",
        pattern=re.compile(
            r"(?:Co-Authored-" + r"By:|Generated[- ]" + r"by:|Generated[- ]" + r"with:|conversation" + r"://)",
            re.IGNORECASE,
        ),
    ),
    LintRule(
        code="DET008",
        description="c_long/c_ulong is 32-bit on 64-bit Windows (LLP64) vs 64-bit on Linux/macOS (LP64); use explicit i32/u32/i64/u64.",
        pattern=re.compile(r"\b(?:c_long|c_ulong)\b"),
    ),
    LintRule(
        code="DET009",
        description="c_char is unsigned (u8) on Linux aarch64 vs signed (i8) on Windows/macOS/x86_64; use explicit i8 (Byte) or u8 (UnsignedByte).",
        pattern=re.compile(r"\bc_char\b"),
    ),
    LintRule(
        code="DET010",
        description="RefCell/Rc/Mutex/RwLock is forbidden in simulation state; use SimWorld arenas (ObjectArena/ModuleArena) and slot handles.",
        pattern=re.compile(r"\b(?:RefCell|Mutex|RwLock|Rc)\s*<"),
    ),
    LintRule(
        code="DET011",
        description="Rust str::parse::<f32/i32/u32> differs from SAGE INI scanners on trailing tokens/overflow; use zh_common::ini::scan_*.",
        pattern=re.compile(r"\.parse\s*::\s*<\s*(?:f32|f64|i32|u32|i16|u16|i8|u8)\s*>\s*\("),
    ),
)

EXEMPT_MARKER = "determinism-ok:"

# Rendering is presentation only and is not part of the lockstep simulation (docs/CLIENT_ARCHITECTURE_PLAN.md
# R2), so `zh_render` may use std float methods (sin_cos, ...) and `str::parse` in its example. The
# exemption is scoped to that one crate and to these two rules; every other rule still applies there
# (no HashMap, BinaryHeap, mul_add, ...) and no other crate is exempt.
#
# `zh_app` (the game loop, the window and the camera) is exempt in the same way and for the same
# reason: it is presentation and input, not part of the lockstep simulation. It reads the
# simulation by shared reference and reaches it only through the command list.
# `zh_audio` (sound: the mixer, pan and distance maths, decoding) is exempt in the same way: it is
# presentation, reads the simulation by shared reference and writes nothing back.
#
# `zh_video` (the Bink decoders and the movie player) is exempt too: the audio transform is
# floating point and the movie clock is wall time, and nothing in it reaches the simulation.
RENDER_CRATE_SEGMENTS = ("crates/zh_render/", "crates/zh_app/", "crates/zh_audio/", "crates/zh_video/")
RENDER_EXEMPT_RULES = frozenset({"DET003", "DET011", "DET012"})


@dataclass(frozen=True)
class Violation:
    path: pathlib.Path
    line_no: int
    code: str
    description: str
    line_text: str


def strip_line_comment(line: str) -> Tuple[str, str]:
    """Splits a Rust source line into (code_part, comment_part)."""
    idx = line.find("//")
    if idx == -1:
        return line, ""
    return line[:idx], line[idx:]


def lint_source_text(text: str, path: pathlib.Path) -> List[Violation]:
    violations: List[Violation] = []
    for line_no, raw_line in enumerate(text.splitlines(), start=1):
        code_part, comment_part = strip_line_comment(raw_line)
        if EXEMPT_MARKER in comment_part:
            continue

        for rule in RULES:
            if rule.code in RENDER_EXEMPT_RULES and any(
                seg in path.as_posix() for seg in RENDER_CRATE_SEGMENTS
            ):
                continue
            target = raw_line if rule.code == "DET007" else code_part
            if rule.pattern.search(target):
                violations.append(
                    Violation(
                        path=path,
                        line_no=line_no,
                        code=rule.code,
                        description=rule.description,
                        line_text=raw_line.strip(),
                    )
                )
    return violations


def collect_rust_files(paths: Iterable[pathlib.Path]) -> List[pathlib.Path]:
    files: List[pathlib.Path] = []
    for p in paths:
        if p.is_file() and p.suffix == ".rs":
            files.append(p)
        elif p.is_dir():
            files.extend(sorted(p.rglob("*.rs")))
    return files


def main(argv: List[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Gate V1: Static Determinism Linter for generals-rust."
    )
    parser.add_argument(
        "paths",
        nargs="*",
        default=["crates"],
        help="Files or directories to scan (defaults to 'crates').",
    )
    args = parser.parse_args(argv)

    root = pathlib.Path.cwd()
    target_paths = [root / p for p in args.paths if (root / p).exists()]
    rs_files = collect_rust_files(target_paths)

    all_violations: List[Violation] = []
    for rs_file in rs_files:
        text = rs_file.read_text(encoding="utf-8")
        all_violations.extend(lint_source_text(text, rs_file))

    if all_violations:
        for v in all_violations:
            print(
                f"{v.path}:{v.line_no}: [{v.code}] {v.description}\n  > {v.line_text}",
                file=sys.stderr,
            )
        print(
            f"\nGate V1 FAILED: {len(all_violations)} determinism violation(s) found across {len(rs_files)} file(s).",
            file=sys.stderr,
        )
        return 1

    print(f"Gate V1 PASSED: {len(rs_files)} Rust file(s) scanned, 0 violations.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
