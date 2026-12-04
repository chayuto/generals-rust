#!/usr/bin/env python3
"""Gate: every test that skips for missing retail data goes through the shared gate.

A test that needs the installed game must call `zh_common::retail_skip!(..)` (or
`zh_common::retail_gate::require_or_skip(..)`) where it finds the data missing, so that
`ZH_REQUIRE_RETAIL=1` turns the skip into a failure. This script fails on:

  * a `let Some(..) / Ok(..) = <retail lookup> else { .. }` whose `else` body returns or
    continues without calling the gate;
  * a bare `eprintln!("skipped ..")` / `("... not installed")` / `("retail data absent ..")`
    in a test or example that returns afterwards.

Usage: python3 scripts/check_retail_skips.py [--self-test]
"""
import glob
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

# Lookups whose caller owns the skip. The test-support helpers `retail_root` (zh_assets),
# `retail_dirs` (zh_logic) and `game_dir` (zh_client_core) call the gate themselves.
LOOKUP = r"(?:Retail::open|retail_dir|install_dirs)\s*\(\s*\)"
LET_ELSE = re.compile(
    r"let\s+(?:Some|Ok)\s*\([^=]*\)\s*=\s*[^;{]*?" + LOOKUP + r"[^;{]*?\s+else\s*\{(?P<body>[^}]*)\}",
    re.S,
)
BARE_EPRINTLN = re.compile(
    r'eprintln!\(\s*"(?P<msg>(?:[^"\\]|\\.)*(?:not installed|retail data absent|no retail data|no replay)(?:[^"\\]|\\.)*)"',
    re.S,
)
GATE = re.compile(r"retail_skip!|require_or_skip")
EXITS = re.compile(r"\breturn\b|\bcontinue\b|\bbreak\b")


def problems(path, text):
    out = []
    for m in LET_ELSE.finditer(text):
        body = m.group("body")
        if EXITS.search(body) and not GATE.search(body):
            line = text.count("\n", 0, m.start()) + 1
            out.append(f"{path}:{line}: retail lookup exits without retail_skip!/require_or_skip")
    for m in BARE_EPRINTLN.finditer(text):
        line = text.count("\n", 0, m.start()) + 1
        out.append(f"{path}:{line}: bare eprintln! skip message; use zh_common::retail_skip!")
    return out


def scan_files():
    pats = ["crates/*/tests/**/*.rs", "crates/*/examples/*.rs"]
    for p in pats:
        yield from sorted(glob.glob(os.path.join(ROOT, p), recursive=True))


def check():
    found = []
    for f in scan_files():
        with open(f, encoding="utf-8") as fh:
            found += problems(os.path.relpath(f, ROOT), fh.read())
    return found


def self_test():
    good = 'let Ok(r) = Retail::open() else {\n zh_common::retail_skip!("x");\n return;\n};'
    bad = 'let Ok(r) = Retail::open() else {\n return;\n};'
    bad2 = 'let Some(d) = zh_video::retail_dir() else { return };'
    msg = 'let Some(x) = foo() else {\n eprintln!("skipped: the game is not installed");\n return;\n};'
    ok_other = 'let Some(x) = gpu() else {\n eprintln!("skipped: no GPU adapter");\n return;\n};'
    assert not problems("g", good), problems("g", good)
    assert problems("g", bad), "bare return after Retail::open must be flagged"
    assert problems("g", bad2), "one-line else return must be flagged"
    assert problems("g", msg), "bare skip message must be flagged"
    assert not problems("g", ok_other), "non-retail skips are not this gate's business"
    print("check_retail_skips self-test: ok")


if __name__ == "__main__":
    if "--self-test" in sys.argv:
        self_test()
        sys.exit(0)
    found = check()
    for p in found:
        print(p)
    print(f"check_retail_skips: {len(found)} problem(s)")
    sys.exit(1 if found else 0)
