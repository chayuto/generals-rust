#!/usr/bin/env python3
"""
Writes the `SimView`/`SimApi` implementation that lets a ported module run inside the
C++ engine. `crates/zh_ffi/build.rs` runs it on every build and `include!`s the result
from `OUT_DIR`, so the file is never committed and never goes stale when a trait gains
a method.

`SimView` and `SimApi` (`crates/zh_logic/src/sim/mod.rs`) are unions: each lists its
per-topic sub-traits as supertraits and has a blanket impl. Every sub-trait is declared
in a topic file under `crates/zh_logic/src/sim/`, so the adapter implements each
sub-trait and gets the unions from the blanket impls. Methods listed in `WIRED` forward
to a hand-written `EngineSim::engine_<name>` in `crates/zh_ffi/src/engine_sim.rs`;
every other method aborts with its name.

  python3 scripts/gen_engine_sim.py --out PATH  # write the file (what build.rs does)
  python3 scripts/gen_engine_sim.py --check     # fail if the traits cannot be rendered or
                                                # a WIRED name has no `engine_<name>`
"""

from __future__ import annotations

import argparse
import pathlib
import re
import sys

REPO_ROOT = pathlib.Path(__file__).resolve().parent.parent
SIM_DIR = REPO_ROOT / "crates/zh_logic/src/sim"
ENGINE_SIM = REPO_ROOT / "crates/zh_ffi/src/engine_sim.rs"
TRAITS = ("SimView", "SimApi")

# Methods the engine really answers. Add a name here, then write `engine_<name>`.
WIRED = (
    "frame",
    "object_is_kind_of",
    "object_max_health",
    "hulk_max_lifetime_override",
    "rng_logic_int",
    "set_wake_frame",
    "attempt_damage",
    "object_has_drawable",
    "set_model_condition_state",
    "clear_model_condition_state",
    "set_armor_set_flag",
    "register_supply_warehouse",
    "object_transform",
    "object_orientation",
    "object_layer",
    "get_layer_height",
    "set_object_position",
    "set_object_orientation",
    "set_object_layer",
    "pathfinder_add_object",
    "has_ai",
    "ai_is_doing_ground_movement",
    "pathfinder_adjust_destination",
    "ai_follow_exit_production_path",
)


class GenError(Exception):
    pass


def use_statements(source: str) -> list[str]:
    """The file's top-level `use` items, rewritten for use from outside `zh_logic`."""
    found = re.findall(r"^use [^;]+;", source, flags=re.MULTILINE)
    return [statement.replace("use crate::", "use zh_logic::") for statement in found]


def use_leaves(source: str) -> dict[str, str]:
    """{name: path} for every name the file's top-level `use` items bring in."""
    leaves: dict[str, str] = {}

    def walk(prefix: list[str], tree: str) -> None:
        if tree.startswith("{"):
            depth, part = 0, ""
            for char in tree[1:-1] + ",":
                depth += char == "{"
                depth -= char == "}"
                if char == "," and depth == 0:
                    if part:
                        walk(prefix, part)
                    part = ""
                else:
                    part += char
            return
        if "{" in tree:
            head, rest = tree.split("{", 1)
            walk(prefix + head.rstrip(":").split("::"), "{" + rest)
            return
        path, _, alias = tree.partition("@")
        segments = prefix + path.split("::")
        if segments[-1] == "*":
            return
        if segments[-1] == "self":
            segments.pop()
        leaves[alias or segments[-1]] = "::".join(segments)

    for statement in re.findall(r"^use ([^;]+);", source, flags=re.MULTILINE):
        statement = re.sub(r"//[^\n]*", "", statement)
        walk([], "".join(re.sub(r"\s+as\s+", "@", statement).split()))
    return leaves


def trait_body(source: str, name: str) -> str:
    """The text between the braces of `pub trait <name>`."""
    match = re.search(rf"^pub trait {name}\b[^\n]*\{{\n(.*?)^\}}", source, re.MULTILINE | re.DOTALL)
    if not match:
        raise GenError(f"trait {name} not found")
    return match.group(1)


def supertraits(source: str, name: str) -> list[str]:
    """The sub-traits a union trait lists, without the other union."""
    match = re.search(rf"^pub trait {name}:([^{{]*)\{{", source, re.MULTILINE)
    if not match:
        raise GenError(f"union trait {name} not found")
    bounds = [bound.strip() for bound in match.group(1).split("+")]
    return [bound for bound in bounds if bound and bound not in TRAITS]


def declaring_file(files: dict[str, str], name: str) -> str:
    found = [f for f, text in files.items() if re.search(rf"^pub trait {name}\b", text, re.MULTILINE)]
    if len(found) != 1:
        raise GenError(f"sub-trait {name} is declared in {len(found)} files")
    return found[0]


def methods(body: str) -> list[tuple[str, str, list[str]]]:
    """(name, signature, argument names) for each method; all must lack a default body."""
    code = "\n".join(line.split("//")[0].rstrip() for line in body.splitlines())
    result = []
    position = 0
    while True:
        start = code.find("fn ", position)
        if start < 0:
            return result
        depth = 0
        end = start
        while end < len(code):
            char = code[end]
            if char in "([":
                depth += 1
            elif char in ")]":
                depth -= 1
            elif depth == 0 and char in ";{":
                break
            end += 1
        if end == len(code):
            raise GenError(f"unterminated signature: {code[start:start + 80]}")
        signature = " ".join(code[start:end].split())
        name = re.match(r"fn (\w+)", signature).group(1)
        if code[end] == "{":
            raise GenError(f"{name} has a default body; teach the generator about it")
        params = signature[signature.index("(") + 1 :]
        args = re.findall(r"(?:^|,)\s*(?:mut )?(\w+)\s*:(?!:)", params)
        result.append((name, signature.replace("crate::", "zh_logic::"), args))
        position = end + 1


def sub_traits(files: dict[str, str]) -> list[tuple[str, str]]:
    """(sub-trait, declaring file) for each sub-trait the unions list, in order."""
    return [
        (trait, declaring_file(files, trait))
        for union in TRAITS
        for trait in supertraits(files["mod.rs"], union)
    ]


def render(files: dict[str, str], wired: tuple[str, ...] = WIRED) -> str:
    """`files` maps each `sim/` file name to its text; `mod.rs` holds the unions."""
    union_source = files["mod.rs"]
    known = use_leaves(union_source)
    extra: dict[str, str] = {}
    impls: list[str] = []
    seen: set[str] = set()
    for trait, source_file in sub_traits(files):
        source = files[source_file]
        impls += ["", f"impl {trait} for EngineSim<'_> {{"]
        local = use_leaves(source)
        for name, signature, args in methods(trait_body(source, trait)):
            seen.add(name)
            for ident in set(re.findall(r"(?<![\w:])([A-Za-z_]\w*)", signature)):
                path = local.get(ident)
                if ident in known or not path or path.startswith(("super::", "self::")):
                    continue
                # Two files may reach one type by different paths (a re-export); the
                # first wins, and rustc rejects the impl if they are different types.
                extra.setdefault(ident, path.replace("crate::", "zh_logic::", 1))
            if name in wired:
                body = f"self.engine_{name}({', '.join(args)})"
            else:
                body = f'not_wired("{name}")'
            impls += [f"    {signature} {{", f"        {body}", "    }"]
        impls.append("}")
    missing = sorted(set(wired) - seen)
    if missing:
        raise GenError(f"WIRED names no trait declares: {', '.join(missing)}")
    lines = [
        "// SPDX-License-Identifier: GPL-3.0-or-later",
        "// @generated by scripts/gen_engine_sim.py from crates/zh_logic/src/sim/. Do not edit.",
        "",
        "use crate::engine_sim::{not_wired, EngineSim};",
        "use zh_logic::sim::*;",
        *use_statements(union_source),
        *(f"use {path};" if path.rsplit("::", 1)[-1] == name else f"use {path} as {name};"
          for name, path in sorted(extra.items())),
        *impls,
    ]
    return "\n".join(lines) + "\n"


def all_methods(files: dict[str, str]) -> list[tuple[str, str, list[str]]]:
    """(name, signature, argument names) of every `SimView`/`SimApi` method."""
    return [
        method
        for trait, source_file in sub_traits(files)
        for method in methods(trait_body(files[source_file], trait))
    ]


def read_sim_files(sim_dir: pathlib.Path = SIM_DIR) -> dict[str, str]:
    return {path.name: path.read_text() for path in sorted(sim_dir.glob("*.rs"))}


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Generate the engine-backed SimApi.")
    parser.add_argument("--out", type=pathlib.Path, help="write the generated file here")
    parser.add_argument("--check", action="store_true", help="render and check the WIRED names")
    args = parser.parse_args(argv)
    if not args.out and not args.check:
        parser.error("give --out PATH or --check")
    try:
        text = render(read_sim_files())
    except GenError as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        return 1
    if args.check:
        hand_written = ENGINE_SIM.read_text()
        absent = [n for n in WIRED if f"fn engine_{n}" not in hand_written]
        if absent:
            print(f"ERROR: engine_sim.rs lacks engine_<name> for: {', '.join(absent)}", file=sys.stderr)
            return 1
        print("engine sim renders; every WIRED method has its engine_<name>")
    if args.out:
        args.out.write_text(text)
    return 0


if __name__ == "__main__":
    sys.exit(main())
