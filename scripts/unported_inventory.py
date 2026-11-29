#!/usr/bin/env python3
"""Holds `docs/UNPORTED_INVENTORY.md` to the sources.

A marker is a "not ported" style remark in a comment, a run-time tally of a call
that has no port, a stand-in macro, or a seam trait. Every marker under
`crates/*/src` must be listed in the document's index with a class.

Usage:
  python3 scripts/unported_inventory.py --check
  python3 scripts/unported_inventory.py --write

`--write` rebuilds the index and keeps the classes already given. A new marker is
written as `unclassified`, which `--check` rejects until someone classifies it.
"""

from __future__ import annotations

import argparse
import collections
import re
import sys
from pathlib import Path
from typing import Dict, List, Tuple

DEFAULT_REPO_ROOT = Path(__file__).resolve().parent.parent
DOC = "docs/UNPORTED_INVENTORY.md"
BEGIN = "<!-- index:begin -->"
END = "<!-- index:end -->"
CLASSES = ("state", "client", "not-needed", "unknown")
KEY_LIMIT = 150

PHRASE = re.compile(
    r"not (?:yet )?ported|unported|\bno port\b|not wired|not modell?ed|\bstubs?\b|"
    r"\bstubbed\b|\bstands?[- ]in\b|\bnot here\b|\bleft out\b|has no port|without a port",
    re.IGNORECASE,
)
# Calls that tally something the port cannot do, by name.
TALLY = re.compile(
    r"(?:\.(?:missing|unported)\(\s*|\bunported\s*\.entry\(\s*)\"([^\"]*)\""
)
MACRO = re.compile(r"\b(todo|unimplemented)!\(")
SEAM_TRAIT = re.compile(r"\btrait\s+(\w*(?:Seams|Callbacks))\b")
STRING = re.compile(r"\"((?:[^\"\\\n]|\\.)*)\"")
COMMENT = re.compile(r"^\s*//[/!]?\s?(.*)$")
INDEX_FILE = re.compile(r"^### `(.+)`$")
INDEX_ROW = re.compile(r"^- ([a-z-]+): (.*)$")

Key = Tuple[str, str]


def clip(text: str) -> str:
    return " ".join(text.split())[:KEY_LIMIT].rstrip()


def markers_in(text: str) -> List[str]:
    """The markers of one source file, in no particular order."""
    found: List[str] = []
    comment: List[str] = []
    code: List[str] = []

    def flush() -> None:
        block = " ".join(comment)
        comment.clear()
        for sentence in re.split(r"(?<=\.)\s+", block):
            if PHRASE.search(sentence):
                found.append("comment: " + clip(sentence))

    for line in text.splitlines():
        match = COMMENT.match(line)
        if match:
            body = match.group(1).strip()
            # A blank comment line ends the paragraph.
            if body:
                comment.append(body)
            else:
                flush()
            continue
        flush()
        code.append(line)
    flush()

    joined = "\n".join(code)
    tallied = set()
    for match in TALLY.finditer(joined):
        tallied.add(match.start(1))
        found.append("call: " + clip(match.group(1)))
    for match in STRING.finditer(joined):
        if match.start(1) not in tallied and PHRASE.search(match.group(1)):
            found.append("string: " + clip(match.group(1)))
    for match in MACRO.finditer(joined):
        found.append(f"macro: {match.group(1)}!")
    for match in SEAM_TRAIT.finditer(joined):
        found.append("seam: trait " + match.group(1))
    return found


def scan(repo_root: Path) -> "collections.Counter[Key]":
    counts: "collections.Counter[Key]" = collections.Counter()
    for path in sorted(repo_root.glob("crates/*/src/**/*.rs")):
        name = path.relative_to(repo_root).as_posix()
        for marker in markers_in(path.read_text(encoding="utf-8")):
            counts[(name, marker)] += 1
    return counts


def read_index(doc: str) -> Dict[Key, List[str]]:
    """The classes listed for each marker, one for each occurrence."""
    if BEGIN not in doc or END not in doc:
        return {}
    index: Dict[Key, List[str]] = {}
    name = ""
    for line in doc.split(BEGIN, 1)[1].split(END, 1)[0].splitlines():
        heading = INDEX_FILE.match(line)
        if heading:
            name = heading.group(1)
            continue
        row = INDEX_ROW.match(line)
        if row and name:
            index.setdefault((name, row.group(2)), []).append(row.group(1))
    return index


def render_index(counts: "collections.Counter[Key]", old: Dict[Key, List[str]]) -> str:
    lines = [BEGIN]
    current = None
    for name, marker in sorted(counts):
        if name != current:
            lines += ["", f"### `{name}`", ""]
            current = name
        classes = old.get((name, marker), [])
        for i in range(counts[(name, marker)]):
            if i < len(classes):
                cls = classes[i]
            else:
                cls = classes[-1] if classes else "unclassified"
            lines.append(f"- {cls}: {marker}")
    lines += ["", END]
    return "\n".join(lines)


def problems(counts: "collections.Counter[Key]", index: Dict[Key, List[str]]) -> List[str]:
    out: List[str] = []
    for key in sorted(set(counts) | set(index)):
        have, listed = counts.get(key, 0), len(index.get(key, []))
        where = f"{key[0]}: {key[1]}"
        if have > listed:
            out.append(f"not in the inventory: {where}")
        elif listed > have:
            out.append(f"listed but gone from the sources: {where}")
        for cls in index.get(key, []):
            if cls not in CLASSES:
                out.append(f"class `{cls}` is not one of {', '.join(CLASSES)}: {where}")
    return out


def main(argv: List[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--write", action="store_true")
    parser.add_argument("--repo-root", type=Path, default=DEFAULT_REPO_ROOT)
    args = parser.parse_args(argv)

    path = args.repo_root / DOC
    doc = path.read_text(encoding="utf-8") if path.is_file() else ""
    counts = scan(args.repo_root)
    index = read_index(doc)

    if args.write:
        block = render_index(counts, index)
        if BEGIN in doc and END in doc:
            head, rest = doc.split(BEGIN, 1)
            doc = head + block + rest.split(END, 1)[1]
        else:
            doc = doc + ("\n" if doc else "") + block + "\n"
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(doc, encoding="utf-8")
        print(f"wrote {DOC}: {sum(counts.values())} markers")
        return 0

    found = problems(counts, index)
    if found:
        print("\n".join(found[:40]))
        print(f"FAIL: {len(found)} problems; run --write and classify in {DOC}")
        return 1
    totals = collections.Counter(c for classes in index.values() for c in classes)
    summary = ", ".join(f"{c} {totals[c]}" for c in CLASSES)
    print(f"PASS: {sum(counts.values())} markers accounted for ({summary})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
