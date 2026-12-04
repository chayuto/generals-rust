#!/usr/bin/env python3
"""Measure how far the port is from finished, from files in the repository.

Writes the measured part of `docs/PROGRESS.md` (between the `progress:begin` and
`progress:end` markers) and keeps one row per commit in `docs/progress_history.csv`, so
progress can be followed over time. It runs no engine and no tests: it reads the
manifest, the port map, the generated games' results, the corpus agreement file and the
unported inventory.

Usage:
  python3 scripts/progress.py             # print the measured section
  python3 scripts/progress.py --write     # rewrite it in docs/PROGRESS.md
  python3 scripts/progress.py --record    # also add a row to docs/progress_history.csv
  python3 scripts/progress.py --self-test
"""

import csv
import datetime
import json
import pathlib
import re
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
BEGIN, END = "<!-- progress:begin -->", "<!-- progress:end -->"
GENERATED_TARGET = 200  # ROI_PLAN.md "When Stage 1 is done"
TOKENS_PER_LINE = (300, 450)  # ROI_PLAN.md, rate seen so far
# C++ lines (comments included) still to be ported or rewritten outside the manifest,
# from FULL_PORT_PLAN.md section 2: GameClient 125,197 and GameEngineDevice 96,189 for
# stages 3 to 5; the LAN and lockstep part of GameNetwork for stage 6.
CLIENT_LINES = 125_197 + 96_189
NETWORK_LINES = 20_700
HISTORY_FIELDS = ["date", "commit", "packets_done", "packets_total", "cpp_lines_done",
                  "cpp_lines_stage1", "generated_recorded", "generated_matching",
                  "corpus_matching", "corpus_total", "state_markers_open", "rust_lines",
                  "client_rust_lines"]


def packets(root):
    manifest = json.loads((root / "docs/MODULE_MANIFEST.json").read_text())
    items = manifest["packets"]
    items = items if isinstance(items, list) else list(items.values())
    status = {}
    # Rows of the "Implemented & Seeded" table: | Packet | Module | Phase | WP | Status |...
    for line in (root / "docs/PORT_MAP.md").read_text().splitlines():
        cells = [c.strip().strip("`") for c in line.split("|")]
        if len(cells) > 5 and re.fullmatch(r"PKT-\d+", cells[1]):
            status[cells[1]] = cells[5]
    is_done = lambda p: status.get(p["packet_id"], "").startswith("implemented")
    done = sum(1 for p in items if is_done(p))
    lines = sum(p["est_loc"] or 0 for p in items)
    lines_done = sum(p["est_loc"] or 0 for p in items if is_done(p))
    return {"packets_done": done, "packets_total": len(items),
            "cpp_lines_done": lines_done, "cpp_lines_stage1": lines}


def generated(root):
    path = root / "docs/golden_vectors/generated/RESULTS.txt"
    rows = [l for l in path.read_text().splitlines() if re.match(r"g\d+_\d+\s", l)] \
        if path.exists() else []
    matching = sum(1 for l in rows if l.rstrip().endswith("match"))
    firsts = sorted(int(m.group(1)) for l in rows
                    if (m := re.search(r"first difference at frame (\d+)", l)))
    median = firsts[len(firsts) // 2] if firsts else None
    return {"generated_recorded": len(rows), "generated_matching": matching,
            "generated_median_first": median}


def corpus(root):
    path = root / "crates/zh_logic/tests/game_crc_long_agreement.txt"
    rows = [l for l in path.read_text().splitlines() if l and not l.startswith("#")]
    matching = sum(1 for l in rows
                   if all(f.endswith("=-") for f in l.split()[1:]))
    return {"corpus_matching": matching, "corpus_total": len(rows)}


def markers(inventory_output):
    """The inventory's counts. Since 2026-12-05 a game-state marker carries its reach
    (`state/skirmish`, `state/campaign`, `state/out-of-reach`); only the skirmish ones are
    open Stage 1 work. Older output has one `state` count and maybe `unknown`."""
    reach = re.search(r"state/skirmish (\d+), state/campaign (\d+), "
                      r"state/out-of-reach (\d+), client (\d+)", inventory_output)
    if reach:
        return {"state_markers_open": int(reach.group(1)),
                "client_markers": int(reach.group(4)), "unknown_markers": 0}
    m = re.search(r"state (\d+), client (\d+), not-needed (\d+)(?:, unknown (\d+))?",
                  inventory_output)
    if not m:
        raise SystemExit(f"cannot read the inventory counts from: {inventory_output!r}")
    return {"state_markers_open": int(m.group(1)), "client_markers": int(m.group(2)),
            "unknown_markers": int(m.group(4) or 0)}


CLIENT_CRATES = ("zh_assets", "zh_client_core", "zh_net", "zh_render", "zh_audio", "zh_video", "zh_app")  # stages 2 to 6 so far


def rust_lines(root):
    count = lambda pattern: sum(len(p.read_text(errors="replace").splitlines())
                                for p in (root / "crates").glob(pattern))
    return {"rust_lines": count("*/src/**/*.rs"),
            "client_rust_lines": sum(count(f"{c}/src/**/*.rs") for c in CLIENT_CRATES)}


def collect(root, inventory_output):
    out = {}
    for part in (packets(root), generated(root), corpus(root), markers(inventory_output),
                 rust_lines(root)):
        out.update(part)
    return out


def render(s):
    total = s["cpp_lines_stage1"] + CLIENT_LINES + NETWORK_LINES
    left = total - s["cpp_lines_done"]
    lo, hi = (left * t / 1e6 for t in TOKENS_PER_LINE)
    pct = lambda a, b: f"{100 * a / b:.0f}%" if b else "-"
    median = s["generated_median_first"]
    return "\n".join([
        "| Measure | Now | Done when |",
        "|---|---|---|",
        f"| Stage 1 packets ported | {s['packets_done']} of {s['packets_total']} "
        f"({pct(s['packets_done'], s['packets_total'])}) | all needed ones |",
        f"| Stage 1 C++ lines in ported packets | {s['cpp_lines_done']:,} of "
        f"{s['cpp_lines_stage1']:,} ({pct(s['cpp_lines_done'], s['cpp_lines_stage1'])}) | all needed ones |",
        f"| Corpus games matching over their whole length | {s['corpus_matching']} of "
        f"{s['corpus_total']} | all |",
        f"| Generated games matching over their whole length | {s['generated_matching']} of "
        f"{s['generated_recorded']} recorded"
        + (f"; median first difference at frame {median:,}" if median else "")
        + f" | at least {GENERATED_TARGET} recorded, all matching |",
        f"| Game-state markers still open in the inventory | {s['state_markers_open']} "
        f"(and {s['unknown_markers']} not yet examined) | 0, or out of reach of every game |",
        f"| Rust lines in `crates/*/src` | {s['rust_lines']:,} | - |",
        f"| of which client (`{'`, `'.join(CLIENT_CRATES)}`) | {s['client_rust_lines']:,} | "
        f"the client's C++ ({CLIENT_LINES:,} lines) rewritten |",
        "",
        f"Whole port, by C++ lines (rough: stage 1 from the manifest, stages 3 to 6 from "
        f"the census in `FULL_PORT_PLAN.md` §2, stage 2 not measured): "
        f"{s['cpp_lines_done']:,} of {total:,} lines are in ported code "
        f"(**{pct(s['cpp_lines_done'], total)}**). The {left:,} left would take roughly "
        f"{lo:.0f}M to {hi:.0f}M tokens at the rate seen so far "
        f"({TOKENS_PER_LINE[0]} to {TOKENS_PER_LINE[1]} per line); the client "
        f"(stages 3 to 5) is {pct(CLIENT_LINES, left)} of them.",
    ])


def write(doc, section):
    text = doc.read_text()
    head, rest = text.split(BEGIN, 1)
    _, tail = rest.split(END, 1)
    doc.write_text(f"{head}{BEGIN}\n{section}\n{END}{tail}")


def record(history, s, commit, date):
    rows = list(csv.DictReader(history.open())) if history.exists() else []
    if rows and rows[-1]["commit"] == commit:
        rows.pop()
    rows.append({"date": date, "commit": commit, **{k: s[k] for k in HISTORY_FIELDS[2:]}})
    with history.open("w", newline="") as f:
        w = csv.DictWriter(f, HISTORY_FIELDS, lineterminator="\n")
        w.writeheader()
        w.writerows(rows)


def self_test():
    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp)
        (root / "docs/golden_vectors/generated").mkdir(parents=True)
        (root / "crates/zh_logic/tests").mkdir(parents=True)
        (root / "crates/zh_x/src").mkdir(parents=True)
        (root / "docs/MODULE_MANIFEST.json").write_text(json.dumps({"packets": [
            {"packet_id": "PKT-001", "est_loc": 300},
            {"packet_id": "PKT-002", "est_loc": 100}]}))
        (root / "docs/PORT_MAP.md").write_text(
            "| `PKT-001` | `crc` | 1 | `WP` | `implemented` | `a.rs` | `d.md` |\n"
            "| `PKT-002` | `x` | 1 | `WP` | `unported` | - | - |\n")
        (root / "docs/golden_vectors/generated/RESULTS.txt").write_text(
            "game map\ng1_000  m  2  100  s  match\n"
            "g1_001  m  2  100  s  first difference at frame 3400 (objects)\n")
        (root / "crates/zh_logic/tests/game_crc_long_agreement.txt").write_text(
            "# x\na.rep objects=- total=-\nb.rep objects=300 total=300\n")
        (root / "crates/zh_x/src/lib.rs").write_text("fn a() {}\nfn b() {}\n")
        s = collect(root, "PASS: 9 markers accounted for (state 4, client 1, "
                          "not-needed 2, unknown 2)")
        assert (s["packets_done"], s["packets_total"]) == (1, 2), s
        assert (s["cpp_lines_done"], s["cpp_lines_stage1"]) == (300, 400), s
        assert (s["generated_recorded"], s["generated_matching"]) == (2, 1), s
        assert s["generated_median_first"] == 3400, s
        assert markers("PASS: 243 markers accounted for (state 51, client 77, "
                       "not-needed 115)")["unknown_markers"] == 0
        assert markers("PASS: 239 markers accounted for (state/skirmish 11, state/campaign 11, "
                       "state/out-of-reach 23, client 79, not-needed 115)")["state_markers_open"] == 11
        assert (s["corpus_matching"], s["corpus_total"]) == (1, 2), s
        assert (s["state_markers_open"], s["rust_lines"]) == (4, 2), s
        assert s["client_rust_lines"] == 0, s
        doc = root / "docs/PROGRESS.md"
        doc.write_text(f"# P\n{BEGIN}\nold\n{END}\nkept\n")
        write(doc, render(s))
        text = doc.read_text()
        assert "old" not in text and text.endswith(f"{END}\nkept\n"), text
        assert "| Stage 1 packets ported | 1 of 2 (50%)" in text, text
        history = root / "docs/progress_history.csv"
        record(history, s, "abc", "2026-11-30")
        record(history, s, "abc", "2026-11-30")
        record(history, s, "def", "2026-12-01")
        rows = list(csv.DictReader(history.open()))
        assert [r["commit"] for r in rows] == ["abc", "def"], rows
    print("PASS: progress self-test")
    return 0


def main(argv):
    if argv == ["--self-test"]:
        return self_test()
    inventory = subprocess.run([sys.executable, str(ROOT / "scripts/unported_inventory.py"),
                                "--check"], capture_output=True, text=True, cwd=ROOT)
    s = collect(ROOT, inventory.stdout + inventory.stderr)
    section = render(s)
    if "--write" in argv or "--record" in argv:
        write(ROOT / "docs/PROGRESS.md", section)
    else:
        print(section)
    if "--record" in argv:
        commit = subprocess.run(["git", "rev-parse", "--short", "HEAD"], cwd=ROOT,
                                capture_output=True, text=True).stdout.strip()
        record(ROOT / "docs/progress_history.csv", s, commit,
               datetime.date.today().isoformat())
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
