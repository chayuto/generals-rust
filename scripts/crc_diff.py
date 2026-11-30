#!/usr/bin/env python3
"""Names the first difference between the port and the stock engine, down to the field
(`env:local-full`; step 2 of docs/ROI_PLAN.md).

For each replay named it
  1. plays the replay with `zh-sim` and stops at the first checkpoint whose
     `GameLogic::getCRC` differs from the stock digests (`docs/golden_vectors/
     GameCrcLong.json`, or `GameCrc.json`), and names the section that differs there;
  2. gets both sides' transfers for that checkpoint: the stock engine's, from the dumps
     `gen_game_crc.py --long --stop <frame> <replay>` leaves (run on demand, kept in
     `<scratch>/stock/<replay>/`), and the port's, from `zh-sim --trace-crc`;
  3. compares them byte by byte, in the order they were hashed, and reports the section,
     for an object its id and template, the module and field of the port that made the
     first differing bytes, and their offset in that object's transfer.

The field comes from the line that made the transfer: the port is built with
`--features call-sites` (this script builds it), under which every `Xfer` method passes
its caller's place on and `zh-sim --trace-crc` writes it beside the bytes. The name is the
expression on that line (`self.ammo_in_clip`) and the module the file and function.

Several replays are grouped by signature (section, template, module, field): one fix
closes every game of a group. The output is at most 30 lines; the full findings go to
`<scratch>/crc_diff_report.json`.

Checkpoints are 100 frames apart (the stock engine computes a CRC only at those), so the
difference arose in the 100 frames up to the one named.

usage: crc_diff.py [--scratch DIR] [--user-dir DIR] [--jobs N] [--no-stock] [--bin PATH]
                   [--golden FILE ...] replay [replay ...]
"""

import argparse
import concurrent.futures
import json
import os
import pathlib
import re
import signal
import subprocess
import sys
import threading

ROOT = pathlib.Path(__file__).resolve().parents[1]
GOLDENS = [ROOT / "docs/golden_vectors/GameCrcLong.json",
           ROOT / "docs/golden_vectors/GameCrc.json"]
SECTIONS = ["objects", "seed", "partition", "players", "ai"]
MAX_LINES = 30
MAX_GROUPS = 11
CRC_INTERVAL = 100
STOCK_LOCK = threading.Lock()


# ---------------------------------------------------------------- stock digests

def load_golden(paths):
    """{game: {frame: (deep running values [5], plain running values [5])}}."""
    games = {}
    files = []
    for path in paths:
        # A directory is every `*.json` in it (`docs/golden_vectors/generated`).
        if pathlib.Path(path).is_dir():
            files.extend(sorted(pathlib.Path(path).glob("*.json")))
        else:
            files.append(path)
    for path in files:
        if not pathlib.Path(path).is_file():
            continue
        for line in json.loads(pathlib.Path(path).read_text())["frames"]:
            words = line.split()
            game, frame = words[0], int(words[1])
            found = games.setdefault(game, {})
            # `GameCrcLong.json` is read first and wins where both have a frame.
            found.setdefault(frame, (words[2:7], words[7:12]))
    return games


# ----------------------------------------------------------------- the port run

def parse_port_line(line, state):
    """Collects `crc` / `sections` lines of one zh-sim stdout into `state`."""
    words = line.split()
    if not words:
        return None
    fields = dict(w.split("=", 1) for w in words[1:] if "=" in w)
    if words[0] == "crc":
        state["frame"] = int(fields["frame"])
        state["plain"] = fields["plain"].lower()
        return None
    if words[0] == "sections":
        deep = [fields[k].lower() for k in ("objects", "seed", "partition", "players", "ai")]
        return state["frame"], deep, state["plain"]
    return None


def first_mismatch(frame, deep, plain, golden):
    """`(kind, section)` of the first difference at a checkpoint, or None."""
    want = golden.get(frame)
    if want is None:
        return None
    for name, mine, theirs in zip(SECTIONS, deep, want[0]):
        if mine != theirs.lower():
            return "deep", name
    if plain != want[1][4].lower():
        return "plain", "ai"
    return None


def run_port(binary, replay, golden, user_dir):
    """Plays the replay until the first checkpoint that differs from `golden`.

    Returns {status, frame, kind, section, unported: [(frame, what)], played}."""
    env = dict(os.environ)
    if user_dir:
        env["ZH_USER_DIR"] = str(user_dir)
    env.update(SDL_VIDEODRIVER="dummy", SDL_AUDIODRIVER="dummy")
    err_path = (pathlib.Path(os.environ.get("TMPDIR", "/tmp"))
                / f"crc_diff_{os.getpid()}_{pathlib.Path(replay).name}.err")
    result = {"status": "agree", "frame": None, "kind": None, "section": None,
              "unported": [], "played": 0, "checkpoints": 0}
    with open(err_path, "w") as err:
        proc = subprocess.Popen(
            [str(binary), str(replay), "--dump-crc-sections", "--keep-going"],
            stdout=subprocess.PIPE, stderr=err, text=True, env=env, start_new_session=True)
        state = {}
        for line in proc.stdout:
            if line.startswith("played "):
                result["played"] = int(line.split()[1])
            found = parse_port_line(line, state)
            if not found:
                continue
            frame, deep, plain = found
            result["checkpoints"] += 1
            mismatch = first_mismatch(frame, deep, plain, golden)
            if mismatch:
                result.update(status="differs", frame=frame, kind=mismatch[0],
                              section=mismatch[1])
                os.killpg(proc.pid, signal.SIGKILL)
                break
        proc.wait()
    errors = err_path.read_text(errors="replace")
    err_path.unlink(missing_ok=True)
    for line in errors.splitlines():
        m = re.match(r"zh-sim: UNPORTED at (\S+(?: \d+)?): (.*)", line)
        if m:
            result["unported"].append((m.group(1), m.group(2)))
    if result["status"] == "agree":
        last = max(golden) if golden else 0
        if proc.returncode not in (0, 2):
            result.update(status="port-failed", detail=errors.strip().splitlines()[-1:] or [""])
        elif result["checkpoints"] == 0 or result["played"] and result["played"] < last:
            result.update(status="port-stopped")
    return result


# ------------------------------------------------------------------------ dumps

class Dump:
    """What one side transferred at one checkpoint."""

    def __init__(self, directory, frame, sites=False):
        base = pathlib.Path(directory) / f"f{frame:04}"
        self.chunks = []
        for row in base.with_suffix(".chunks").read_bytes().split(b"\n")[:-1]:
            section, key, data = row.split(b"\t")
            self.chunks.append((section.decode(), int(key), bytes.fromhex(data.decode())))
        self.objects = []
        for row in base.with_suffix(".txt").read_text().splitlines():
            cells = row.split("\t")
            if cells[0] == "obj":
                self.objects.append((int(cells[1]), cells[2]))
        self.sites = None
        if sites:
            self.sites = base.with_suffix(".sites").read_text().splitlines()

    def section(self, name):
        """[(index in `chunks`, key, bytes)] of a section."""
        return [(i, k, d) for i, (s, k, d) in enumerate(self.chunks) if s == name]


def first_difference(a, b):
    """Index of the first byte at which the streams differ, or None."""
    if a == b:
        return None
    n = min(len(a), len(b))
    for i in range(n):
        if a[i] != b[i]:
            return i
    return n


def locate(parts, offset):
    """`(part index, start of the part, length)` of the part holding `offset`; an offset
    past the end names the last part."""
    start = 0
    for i, (_, _, data) in enumerate(parts):
        if offset < start + len(data):
            return i, start, len(data)
        start += len(data)
    last = parts[-1][2] if parts else b""
    return max(len(parts) - 1, 0), start - len(last), len(last)


def compare_stream(stock_parts, port_parts):
    """First difference of two lists of `(index, key, bytes)`, in stream order."""
    sb = b"".join(p[2] for p in stock_parts)
    pb = b"".join(p[2] for p in port_parts)
    at = first_difference(sb, pb)
    if at is None:
        return None
    n, start, length = locate(port_parts, at)
    return {"offset": at, "part": n, "chunk": port_parts[n][0] if port_parts else None,
            "key": port_parts[n][1] if port_parts else 0,
            "stock": sb[start:start + length].hex(), "port": pb[start:start + length].hex(),
            "stock_len": len(sb), "port_len": len(pb), "chunk_len": length,
            "ahead": start, "before": [p[0] for p in port_parts[:n]]}


def compare_objects(stock, port):
    """The first object, in list order, whose transfer or identity differs."""
    s_by, p_by = {}, {}
    for dump, by in ((stock, s_by), (port, p_by)):
        for i, key, data in dump.section("objects"):
            by.setdefault(key, []).append((i, key, data))
    s_ids, p_ids = stock.objects, port.objects
    order = [(0, "-")] + [o for o in s_ids]
    for pos, (oid, template) in enumerate(order):
        p_at = ([(0, "-")] + p_ids)[pos] if pos < len(p_ids) + 1 else None
        if p_at is None or p_at[0] != oid:
            return list_difference(s_ids, p_ids, pos - 1)
        found = compare_stream(s_by.get(oid, []), p_by.get(oid, []))
        if found:
            found.update(object=oid, template=template or p_at[1], position=pos - 1,
                         count=len(s_ids))
            if template != p_at[1] and oid:
                found["template_port"] = p_at[1]
            return found
        if oid and template != p_at[1]:
            return {"object": oid, "template": template, "template_port": p_at[1],
                    "position": pos - 1, "count": len(s_ids), "identity": "template"}
    if len(p_ids) > len(s_ids):
        return list_difference(s_ids, p_ids, len(s_ids))
    return None


def list_difference(s_ids, p_ids, pos):
    s = s_ids[pos] if pos < len(s_ids) else None
    p = p_ids[pos] if pos < len(p_ids) else None
    if s and [i for i, _ in s_ids[pos + 1:pos + 2]] == [p and p[0]]:
        what = "only in stock"
        who = s
    elif p and [i for i, _ in p_ids[pos + 1:pos + 2]] == [s and s[0]]:
        what = "only in port"
        who = p
    elif s is None:
        what, who = "only in port", p
    elif p is None:
        what, who = "only in stock", s
    else:
        what, who = "order", s
    return {"object": who[0], "template": who[1], "position": pos, "count": len(s_ids),
            "identity": what, "stock_at": s, "port_at": p}


def compare_dumps(stock, port):
    """`[(section, finding)]` for every section whose own transfers differ, in order."""
    found = []
    for name in SECTIONS:
        if name == "objects":
            one = compare_objects(stock, port)
        else:
            one = compare_stream(stock.section(name), port.section(name))
        if one:
            found.append((name, one))
    return found


# ---------------------------------------------------------------- source lines

SOURCE = {}


def source_lines(root, file):
    path = pathlib.Path(root) / file
    if path not in SOURCE:
        try:
            SOURCE[path] = path.read_text(errors="replace").splitlines()
        except OSError:
            SOURCE[path] = []
    return SOURCE[path]


def tidy(expr):
    expr = expr.strip().rstrip(";").strip()
    expr = re.sub(r"\.(to_le_bytes|to_bits|clone|as_i32|as_u32)\(\)", "", expr)
    expr = re.sub(r"^(&|\*)", "", expr)
    expr = expr.removeprefix("self.")
    return expr if len(expr) <= 44 else expr[:41] + "..."


def describe_site(root, site):
    """`(module, field)` for a `file:line:col` site of the port."""
    file, line, col = site.rsplit(":", 2)
    line, col = int(line), int(col)
    lines = source_lines(root, file)
    stem = pathlib.Path(file).stem
    if not lines or line > len(lines):
        return stem, "?"
    text = lines[line - 1]
    call = re.match(r"(\w+)\s*\(\s*(?:&mut\s+|&\s*)?([\w\.\[\]]+)", text[col - 1:])
    field = call.group(2) if call else text.strip()[:40]
    if call and re.fullmatch(r"\w+", field):
        # A local: its value is on the `let` that made it, nearest before the call.
        pattern = re.compile(r"let\s+mut\s+%s\b(?:\s*:[^=]+)?\s*=\s*([^;]+);" % re.escape(field))
        value = None
        for n in range(line - 1, max(line - 10, 0) - 1, -1):
            row = lines[n] if n != line - 1 else lines[n][:col - 1]
            hits = pattern.findall(row)
            if hits:
                value = hits[-1]
                break
        if value and not re.search(r"\[|;|collect|iter\(|vec!|Vec", value):
            field = tidy(value)
    elif call:
        field = tidy(field)
    # The function around the line, and the type it belongs to.
    fn_name, kind = "?", None
    for n in range(line - 1, -1, -1):
        m = re.match(r"\s*(?:pub(?:\([^)]*\))?\s+)?fn\s+(\w+)", lines[n])
        if m:
            fn_name = m.group(1)
            for k in range(n, -1, -1):
                t = re.match(r"impl(?:<[^>]*>)?\s+(?:[\w:<>', ]+\s+for\s+)?(\w+)", lines[k])
                if t:
                    kind = t.group(1)
                    break
            break
    return (f"{stem}::{kind}::{fn_name}" if kind else f"{stem}::{fn_name}"), field


# -------------------------------------------------------------------- findings

def name_finding(section, found, port, root):
    """Adds the module, field and place of the port's transfer to a finding."""
    found["section"] = section
    found.setdefault("template", "-")
    if "chunk" not in found or found["chunk"] is None or port.sites is None:
        found.setdefault("module", "-")
        found.setdefault("field", found.get("identity", "?"))
        return found
    site = port.sites[found["chunk"]]
    found["site"] = site
    found["module"], found["field"] = describe_site(root, site)
    # How often the same line had already transferred in this stream: the loop turn.
    same = sum(1 for i in found["before"] if port.sites[i] == site)
    found["turn"] = same
    if found["ahead"] is not None and "object" in found:
        found["offset_note"] = found["offset"]
    return found


def signature(result):
    f = result.get("finding")
    if not f:
        return (result["status"], "-", "-", result.get("detail", "-"))
    if f.get("identity"):
        return (f["section"], f["template"], "object list", f["identity"])
    return (f["section"], f["template"], f["module"], f["field"])


def analyse(args, game, golden, port_run):
    """Full finding of one game, or why there is none."""
    result = {"game": game, "status": port_run["status"], "unported": port_run["unported"]}
    if port_run["status"] != "differs":
        if port_run["status"] in ("port-failed", "port-stopped"):
            result["detail"] = " ".join(port_run.get("detail", [""]))[:60] or port_run["status"]
        return result
    frame = port_run["frame"]
    result.update(frame=frame, kind=port_run["kind"], first_section=port_run["section"])
    stem = game.removesuffix(".rep")
    stock_dir = pathlib.Path(args.scratch) / "stock" / stem
    port_dir = pathlib.Path(args.scratch) / "port" / stem
    if not (stock_dir / f"f{frame:04}.chunks").is_file() and not args.no_stock:
        run_stock(args, game, frame)
    if not (stock_dir / f"f{frame:04}.chunks").is_file():
        result["status"] = "no-stock-dump"
        result["detail"] = f"section {port_run['section']}"
        return result
    run_trace(args, game, frame, port_dir)
    stock, port = Dump(stock_dir, frame), Dump(port_dir, frame, sites=True)
    if port.sites and sum("xfer/mod.rs" in s or "game_crc.rs" in s for s in port.sites) > len(port.sites) // 2:
        result["note"] = "binary built without --features call-sites: no field names"
        port.sites = None
    found = compare_dumps(stock, port)
    if not found:
        result["status"] = "no-byte-difference"
        result["detail"] = "digests differ, transfers do not"
        return result
    result["finding"] = name_finding(found[0][0], found[0][1], port, args.root)
    result["also"] = [name for name, _ in found[1:]]
    # Unported code reached no later than the checkpoint explains it better than a field.
    early = [u for u in port_run["unported"]
             if u[0].startswith("frame ") and int(u[0].split()[1]) <= frame or u[0] in ("load", "game start")]
    if early:
        result["unported_first"] = early[0][1]
    return result


def run_stock(args, game, frame):
    script = ROOT / "tests/cpp_harness/gen_game_crc.py"
    with STOCK_LOCK:
        subprocess.run([sys.executable, str(script), str(pathlib.Path(args.scratch) / "stock"),
                        "--long", "--stop", str(frame), game],
                       cwd=script.parent, check=False, capture_output=True, text=True)


def run_trace(args, game, frame, directory):
    env = dict(os.environ)
    if args.user_dir:
        env["ZH_USER_DIR"] = str(args.user_dir)
    env.update(SDL_VIDEODRIVER="dummy", SDL_AUDIODRIVER="dummy")
    subprocess.run([str(args.bin), str(args.paths.get(game, game)), "--frames", str(frame + 1), "--keep-going",
                    "--trace-crc", str(directory), "--trace-frame", str(frame)],
                   env=env, check=False, capture_output=True, text=True)


# ---------------------------------------------------------------------- output

def show_hex(text, limit=16):
    return (text[:limit * 2] + "...") if len(text) > limit * 2 else (text or "(none)")


def detail_lines(result):
    """The lines about one example game of a group."""
    f = result.get("finding")
    game, frame = result["game"], result.get("frame")
    if not f:
        extra = f" ({result['detail']})" if result.get("detail") else ""
        return [f"  {game}: {result['status']}{extra}"]
    arose = ("already at the start" if frame == 0 else
             f"in frames {max(frame - CRC_INTERVAL + 1, 0)}..{frame}")
    out = [f"  {game}: first differing checkpoint is frame {frame} (arose {arose})"]
    if f.get("identity"):
        out.append(f"  object {f['object']} {f['template']} {f['identity']} at list position "
                   f"{f['position']} of {f['count']}")
        return out
    where = ""
    if "object" in f:
        where = (f"object {f['object']} (#{f['position']} of {f['count']}), offset {f['offset']} of "
                 f"its transfer, ")
    else:
        where = f"offset {f['offset']} of the section, "
    turn = f" turn {f['turn']}" if f.get("turn") else ""
    out.append(f"  {where}transfer of {f['chunk_len']} bytes{turn}"
               + (f" at {f['site']}" if f.get("site") else ""))
    out.append(f"  stock {show_hex(f['stock'])}   port {show_hex(f['port'])}")
    if f["stock_len"] != f["port_len"]:
        out.append(f"  stream lengths differ: stock {f['stock_len']}, port {f['port_len']}")
    return out


def render(results, total):
    groups = {}
    for r in results:
        groups.setdefault(signature(r), []).append(r)
    order = sorted(groups.items(), key=lambda kv: (-len(kv[1]), kv[0]))
    lines = [f"crc_diff: {len(results)} of {total} games differ, {len(order)} signature"
             f"{'s' if len(order) != 1 else ''} (section / template / module / field)"]
    single = len(results) == 1
    for sig, members in order[:MAX_GROUPS]:
        if len(lines) >= MAX_LINES - 1:
            break
        names = ", ".join(m["game"].removesuffix(".rep") for m in members[:3])
        more = f" +{len(members) - 3}" if len(members) > 3 else ""
        lines.append(f"[{len(members)} game{'s' if len(members) != 1 else ''}] "
                     + " / ".join(str(s) for s in sig) + f"   ({names}{more})")
        # The earliest game of the group is the example.
        example = min(members, key=lambda m: (m.get("frame") or 0))
        room = MAX_LINES - 1 - len(lines)
        if single:
            extra = detail_lines(example)
            if example.get("also"):
                extra.append("  other sections whose own transfers differ: " + ", ".join(example["also"]))
            if example.get("unported_first"):
                extra.append(f"  unported code reached first: {example['unported_first']}")
            if example.get("note"):
                extra.append("  " + example["note"])
        else:
            extra = detail_lines(example)[:2]
        lines.extend(extra[:max(room, 0)])
    if len(order) > MAX_GROUPS:
        lines.append(f"... {len(order) - MAX_GROUPS} more signatures: see the report")
    return lines[:MAX_LINES]


def replay_names(replays, user_dir=None):
    """`(names, paths)`: each argument's game name (a `.rep` file name) and where the port
    finds its replay: a path the argument gives (`paths[name]`), or else the file in the
    user directory's `Replays`, which is where a bare name is looked for."""
    home = pathlib.Path(user_dir or os.environ.get("ZH_USER_DIR") or pathlib.Path.home()
                        / "Library/Application Support/GeneralsX/GeneralsZH")
    names, paths = [], {}
    for arg in replays:
        arg = arg if arg.endswith(".rep") else arg + ".rep"
        name = pathlib.Path(arg).name
        names.append(name)
        paths[name] = arg if os.sep in arg else str(home / "Replays" / name)
    return names, paths


def main():
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("replays", nargs="+",
                        help="replay names (as in the golden files), or paths of replay files")
    parser.add_argument("--scratch", default=str(ROOT / "target/crc_diff"))
    parser.add_argument("--user-dir", help="$ZH_USER_DIR for the port (variants' replays)")
    parser.add_argument("--jobs", type=int, default=2)
    parser.add_argument("--no-stock", action="store_true",
                        help="do not run the stock engine; use dumps already there")
    parser.add_argument("--bin", help="zh-sim built with --features call-sites")
    parser.add_argument("--golden", action="append",
                        help="stock digest file, or a directory of them (repeatable)")
    parser.add_argument("--root", default=str(ROOT), help="where the port's sources are")
    args = parser.parse_args()
    pathlib.Path(args.scratch).mkdir(parents=True, exist_ok=True)
    if not args.bin:
        built = subprocess.run(["cargo", "build", "--release", "-q", "-p", "zh_sim",
                                "--features", "call-sites"], cwd=ROOT)
        if built.returncode:
            return 1
        args.bin = ROOT / "target/release/zh-sim"
    golden = load_golden(args.golden or GOLDENS)
    names, args.paths = replay_names(args.replays, args.user_dir)

    def one(game):
        missing = args.paths.get(game)
        if missing is not None and not pathlib.Path(missing).is_file():
            return {"game": game, "status": "missing-file", "detail": str(missing)}
        known = golden.get(game)
        if not known:
            return {"game": game, "status": "no-stock-digests", "detail": game}
        return analyse(args, game, known,
                       run_port(args.bin, args.paths.get(game, game), known, args.user_dir))

    with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
        results = list(pool.map(one, names))
    (pathlib.Path(args.scratch) / "crc_diff_report.json").write_text(
        json.dumps(results, indent=1, default=str))
    # A game with unported code before any difference is its own signature.
    bad = [r for r in results if r["status"] != "agree"]
    for line in render(bad, len(results)) if bad else [
            f"crc_diff: all {len(results)} games agree with the stock digests"]:
        print(line)
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
