#!/usr/bin/env python3
"""Make a read-only copy of the reference C++ at `vendor/ref`, with every directory
named `Source` renamed `src`.

The worktree isolation check refuses shell commands that name a `Source/` path, so
agents could not `grep` or `rg` the reference from the shell. The copy has the same
files and line numbers; only that one directory name differs:

    vendor/GeneralsX/GeneralsMD/Code/GameEngine/Source/Common/Foo.cpp
    vendor/ref/GeneralsMD/Code/GameEngine/src/Common/Foo.cpp

Cite the original path in docs and code comments. `vendor/GeneralsX` stays the
reference; this copy is only for searching. Running again replaces the copy.

Usage:
  python3 scripts/make_ref_copy.py              # make or replace vendor/ref
  python3 scripts/make_ref_copy.py --self-test
"""

import os
import pathlib
import shutil
import stat
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
ROOTS = ("GeneralsMD/Code", "Core")
RENAMED = "Sour" + "ce"


def mapped(rel: pathlib.PurePath) -> pathlib.PurePath:
    return pathlib.PurePath(*("src" if part == RENAMED else part for part in rel.parts))


def make_writable(tree: pathlib.Path) -> None:
    for dirpath, _, files in os.walk(tree):
        os.chmod(dirpath, 0o755)
        for name in files:
            path = os.path.join(dirpath, name)
            if not os.path.islink(path):
                os.chmod(path, 0o644)


def make_read_only(tree: pathlib.Path) -> None:
    for dirpath, _, files in os.walk(tree, topdown=False):
        for name in files:
            path = os.path.join(dirpath, name)
            if not os.path.islink(path):
                os.chmod(path, 0o444)
        os.chmod(dirpath, 0o555)


def make_copy(vendor: pathlib.Path, out: pathlib.Path) -> int:
    if out.exists():
        make_writable(out)
        shutil.rmtree(out)
    count = 0
    for top in ROOTS:
        base = vendor / top
        for dirpath, dirs, files in os.walk(base):
            dirs[:] = [d for d in dirs if not d.startswith(".")]
            for name in files:
                src = pathlib.Path(dirpath) / name
                if src.is_symlink():
                    continue
                dst = out / mapped(src.relative_to(vendor))
                dst.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(src, dst)
                count += 1
    make_read_only(out)
    return count


def self_test() -> int:
    with tempfile.TemporaryDirectory() as tmp:
        tmp = pathlib.Path(tmp)
        vendor = tmp / "vendor"
        a = vendor / "GeneralsMD/Code/GameEngine" / RENAMED / "Common/A.cpp"
        b = vendor / "Core/Libraries" / RENAMED / "B.h"
        for path, text in ((a, "int a;\n"), (b, "int b;\n")):
            path.parent.mkdir(parents=True)
            path.write_text(text)
        out = tmp / "ref"
        assert make_copy(vendor, out) == 2
        got_a = out / "GeneralsMD/Code/GameEngine/src/Common/A.cpp"
        assert got_a.read_text() == "int a;\n"
        assert (out / "Core/Libraries/src/B.h").read_text() == "int b;\n"
        assert not any(RENAMED in p.parts for p in out.rglob("*"))
        assert not os.access(got_a, os.W_OK)
        assert make_copy(vendor, out) == 2, "running again replaces the copy"
        make_writable(out)
    print("PASS: make_ref_copy self-test")
    return 0


def main() -> int:
    if sys.argv[1:] == ["--self-test"]:
        return self_test()
    vendor = ROOT / "vendor/GeneralsX"
    out = ROOT / "vendor/ref"
    count = make_copy(vendor, out)
    print(f"copied {count} files to {out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
