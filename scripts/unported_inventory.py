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

`--check` also holds the ranked table of game-state gaps to the sources. A row that
does not start with "Ported" or "Partly ported" says something is not ported, and it
fails when that is contradicted: a module it names in backticks is registered in a
module factory with a create function, or a C++ function it names in its C++ column
is cited in a sentence of a source comment that does not itself say "not ported".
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
CLASSES = ("state", "client", "not-needed")
# How far a `state` marker is from a generated game: `state/skirmish` (a computer or
# human player can reach it), `state/campaign` (only a campaign map's scripts or
# objects reach it) or `state/out-of-reach` (compiled out, unused by the retail data,
# or a path no game takes). A bare `state` is rejected.
REACHES = ("skirmish", "campaign", "out-of-reach")
REACH_HEADING = "## Reach of the game-state markers"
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
INDEX_ROW = re.compile(r"^- ([a-z/-]+): (.*)$")
RANKED_HEADING = "## Game-state gaps, ranked"
TICKED = re.compile(r"`([A-Za-z_][\w:]*)`")
# A module registered with a create function: `"Name", ..., create_name`.
REGISTERED = re.compile(r'"(\w+)"\s*,[^"]{0,500}?\bcreate_\w+')
CLAIMS_PORTED = re.compile(r"^(?:Partly )?[Pp]orted\b")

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


def ranked_rows(doc: str) -> List[Tuple[str, str, str]]:
    """The (number, gap, C++) cells of each row of the ranked table."""
    if RANKED_HEADING not in doc:
        return []
    section = doc.split(RANKED_HEADING, 1)[1].split("\n## ", 1)[0]
    rows = []
    for line in section.splitlines():
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        if len(cells) >= 3 and cells[0].isdigit():
            rows.append((cells[0], cells[1], cells[2]))
    return rows


def registered_modules(repo_root: Path) -> set:
    """The names the module factories register with a create function."""
    names = set()
    for path in repo_root.glob("crates/*/src/modules/**/*.rs"):
        names.update(REGISTERED.findall(path.read_text(encoding="utf-8")))
    return names


def cited_as_ported(repo_root: Path) -> List[str]:
    """Every sentence of a source comment that cites code and does not say it is unported."""
    out: List[str] = []
    for path in repo_root.glob("crates/*/src/**/*.rs"):
        block: List[str] = []

        def flush() -> None:
            text = " ".join(block)
            block.clear()
            for sentence in re.split(r"(?<=\.)\s+", text):
                if "`" in sentence and not PHRASE.search(sentence):
                    out.append(sentence)

        for line in path.read_text(encoding="utf-8").splitlines():
            match = COMMENT.match(line)
            if match and match.group(1).strip():
                block.append(match.group(1).strip())
            else:
                flush()
        flush()
    return out


def stale_rows(doc: str, repo_root: Path) -> List[str]:
    """Rows that say something is not ported when the sources say it is."""
    rows = [r for r in ranked_rows(doc) if not CLAIMS_PORTED.match(r[1])]
    if not rows:
        return []
    modules = registered_modules(repo_root)
    sentences = cited_as_ported(repo_root)
    out: List[str] = []
    for number, gap, cpp in rows:
        for name in sorted(set(TICKED.findall(gap + " " + cpp)) & modules):
            out.append(f"ranked row {number} says `{name}` is not ported; a module factory registers it")
        for token in sorted(set(TICKED.findall(cpp))):
            last = token.split("::")[-1]
            if len(last) < 8 or last in modules or "_" in last:
                continue
            cite = re.compile(r"`[\w:]*" + re.escape(last) + r"`")
            hit = next((x for x in sentences if cite.search(x)), None)
            if hit:
                out.append(
                    f"ranked row {number} says `{token}` is not ported; a comment cites it: {clip(hit)}"
                )
    return out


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


def class_ok(cls: str) -> bool:
    if cls.startswith("state/"):
        return cls[len("state/"):] in REACHES
    return cls in CLASSES and cls != "state"


def reach_rows(doc: str) -> List[Tuple[str, str, str]]:
    """The (file, marker start, reach) cells of the reach table."""
    if REACH_HEADING not in doc:
        return []
    section = doc.split(REACH_HEADING, 1)[1].split("\n## ", 1)[0]
    rows = []
    for line in section.splitlines():
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        if len(cells) >= 4 and cells[0].startswith("`") and cells[2] in REACHES:
            rows.append((cells[0].strip("`"), cells[1].strip("`"), cells[2]))
    return rows


def reach_problems(doc: str, index: Dict[Key, List[str]]) -> List[str]:
    """Every `state` marker needs one row of the reach table, with the same reach."""
    rows = reach_rows(doc)
    out: List[str] = []
    used = set()
    for (name, marker), classes in sorted(index.items()):
        for n, cls in enumerate(c for c in classes if c.startswith("state/")):
            hits = [i for i, r in enumerate(rows) if name.endswith(r[0]) and marker.startswith(r[1])]
            if not hits:
                out.append(f"no row in the reach table: {name}: {marker}")
                continue
            i = hits[min(n, len(hits) - 1)]
            used.add(i)
            if rows[i][2] != cls[len("state/"):]:
                out.append(f"reach table says {rows[i][2]}, index says {cls}: {name}: {marker}")
    for i, row in enumerate(rows):
        if i not in used:
            out.append(f"reach table row matches no state marker: {row[0]}: {row[1]}")
    return out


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
            if not class_ok(cls):
                allowed = [c for c in CLASSES if c != "state"] + [f"state/{r}" for r in REACHES]
                out.append(f"class `{cls}` is not one of {', '.join(allowed)}: {where}")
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

    found = stale_rows(doc, args.repo_root) + problems(counts, index) + reach_problems(doc, index)
    if found:
        print("\n".join(found[:40]))
        print(f"FAIL: {len(found)} problems; run --write, classify and fix the rows in {DOC}")
        return 1
    totals = collections.Counter(c for classes in index.values() for c in classes)
    names = [f"state/{r}" for r in REACHES] + [c for c in CLASSES if c != "state"]
    summary = ", ".join(f"{c} {totals[c]}" for c in names)
    print(f"PASS: {sum(counts.values())} markers accounted for ({summary})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
