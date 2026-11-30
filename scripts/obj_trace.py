#!/usr/bin/env python3
"""Pins a difference between the port and the stock engine to a frame, an object and a
field, by comparing chosen objects' transfers at every frame of a window
(`env:local-full`; step 2 of docs/ROI_PLAN.md, after `scripts/crc_diff.py`).

`crc_diff.py` can only say that object 519 differs at checkpoint 3400, because the stock
engine computes a CRC every 100 frames. This tool dumps the same transfers at *every*
frame of `A:B`:
  - the stock engine's, with `gen_game_crc.py --window A:B --objects IDS` (the engine runs
    under lldb, stopping once per frame where `GameLogic::update` works out whether a CRC
    is due: the point `getCRC` runs at; one stop in a hundred frames until `A`);
  - the port's, with `zh-sim --trace-crc DIR --trace-frame A:B --trace-objects IDS`
    (built with `--features call-sites`, which names the line that made each transfer);
and prints the first frame at which an object's transfers differ, with the object, the
module and field of the port that made the first differing bytes, and both values. Dumps
are kept in `<scratch>/stock/<replay>.win` and `<scratch>/port/<replay>.win`. Output is at
most 30 lines.

usage: obj_trace.py [--scratch DIR] [--user-dir DIR] [--bin PATH] [--no-stock] [--no-port]
                    --frames A:B [--objects ID,ID] replay
"""

import argparse
import pathlib
import struct
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import crc_diff as cd  # noqa: E402

ROOT = HERE.parent
MAX_LINES = 30
MAX_OTHERS = 8
MAX_MOVED = 4
MAX_WORDS = 6


def frames_in(directory):
    """Frames with a dump in `directory`."""
    return sorted(int(p.stem[1:]) for p in pathlib.Path(directory).glob("f*.txt"))


def values(data):
    """A transfer's bytes as the numbers it may be (little endian)."""
    if not data:
        return "(none)"
    if len(data) > 16:
        return data[:16].hex() + "..."
    text = data.hex()
    if len(data) == 4:
        real, = struct.unpack("<f", data)
        text += f" (f32 {real:.9g}, i32 {struct.unpack('<i', data)[0]})"
    elif len(data) == 1:
        text += f" ({data[0]})"
    elif len(data) == 2:
        text += f" ({struct.unpack('<H', data)[0]})"
    elif len(data) == 8:
        a, b = struct.unpack("<ff", data)
        text += f" (f32 {a:.9g}, {b:.9g})"
    return text


def compare_window(stock_dir, port_dir, frames, objects=(), root=ROOT):
    """First frame of `frames` at which the dumps differ in a chosen object (all if none).

    Returns None when they agree, else {frame, previous, compared, findings, later, note}:
    `findings` has a named finding (`crc_diff.name_finding`) for each object that differs
    at that frame, in list order, the first with `stock`/`port` bytes of its transfers;
    `later` is `[(frame, finding)]` for the other objects, at the frame each first differs
    (the rest of the window is read for that)."""
    chosen = set(objects)
    previous = None
    compared = 0
    note = None
    result = None
    seen = set()
    for frame in frames:
        stock = cd.Dump(stock_dir, frame)
        port = cd.Dump(port_dir, frame, sites=True)
        if port.sites and all("xfer/mod.rs" in s for s in port.sites):
            note = "port built without --features call-sites: no field names"
            port.sites = None
        if result is None:
            compared += 1
        found = [one for one in differing_objects(stock, port, chosen)
                 if one["object"] not in seen]
        for one in found:
            seen.add(one["object"])
            cd.name_finding("objects", one, port, root)
            one["moved"] = moved_fields(one, port, root)
        if found and result is None:
            result = {"frame": frame, "previous": previous, "compared": compared,
                      "findings": found, "later": [], "note": note}
        elif found:
            result["later"].extend((frame, one) for one in found)
        previous = frame
    return result


def words(stock, port):
    """The 32-bit words (as numbers) at which two equal-length transfers differ."""
    if len(stock) != len(port) or len(stock) % 4:
        return []
    pairs = []
    for at in range(0, len(stock), 4):
        a, b = stock[at:at + 4], port[at:at + 4]
        if a != b:
            pairs.append((at // 4, struct.unpack("<f", a)[0], struct.unpack("<f", b)[0]))
    return pairs


def moved_fields(one, port, root):
    """Every transfer of the finding's object that differs, not only the first: the
    fields that moved in the same frame. [(module, field, stock, port)], in stream order;
    empty when the object's transfers are not the same list on both sides."""
    stock, mine = one.get("stock_chunks"), one.get("port_chunks")
    if not stock or not mine or len(stock) != len(mine):
        return []
    out = []
    for (_, _, a), (i, _, b) in zip(stock, mine):
        if a == b:
            continue
        module, field = ("-", "?")
        if port.sites is not None:
            module, field = cd.describe_site(root, port.sites[i])
        out.append((module, field, a, b))
    return out


def differing_objects(stock, port, chosen):
    """Findings of every chosen object whose transfers (or presence) differ in a frame."""
    def listed(dump):
        return [o for o in dump.objects if not chosen or o[0] in chosen]

    s_list, p_list = listed(stock), listed(port)
    s_by, p_by = {}, {}
    for dump, by in ((stock, s_by), (port, p_by)):
        for i, key, data in dump.section("objects"):
            by.setdefault(key, []).append((i, key, data))
    s_ids, p_ids = dict(s_list), dict(p_list)
    order = {oid: n for n, (oid, _) in enumerate(s_list)}
    found = []
    for oid in sorted(set(s_ids) | set(p_ids), key=lambda o: (order.get(o, 10 ** 9), o)):
        if oid not in s_ids or oid not in p_ids:
            where = "only in port" if oid in p_ids else "only in stock"
            found.append({"object": oid, "template": s_ids.get(oid) or p_ids.get(oid),
                          "identity": where})
            continue
        one = cd.compare_stream(s_by.get(oid, []), p_by.get(oid, []))
        if one:
            one.update(object=oid, template=s_ids[oid], count=len(s_ids),
                       stock_chunks=s_by.get(oid, []), port_chunks=p_by.get(oid, []))
            if s_ids[oid] != p_ids[oid]:
                one["template_port"] = p_ids[oid]
            found.append(one)
        elif s_ids[oid] != p_ids[oid]:
            found.append({"object": oid, "template": s_ids[oid],
                          "template_port": p_ids[oid], "identity": "template"})
    return found


def describe(one):
    who = f"object {one['object']} {one['template']}"
    if one.get("identity"):
        return who + f" {one['identity']}"
    return (f"{who}: {one['module']}  {one['field']}"
            + (f" (turn {one['turn']})" if one.get("turn") else ""))


def matrix_cell(size, n):
    """` (row r, column c)` of word `n` of a 48-byte transform; column 3 is the position."""
    if size != 48:
        return ""
    return f" (row {n // 4}, {'position' if n % 4 == 3 else 'column ' + str(n % 4)})"


def render(game, frames, objects, result, stock_n, port_n):
    ids = ",".join(map(str, objects)) or "all objects"
    head = f"obj_trace: {game} frames {frames[0]}..{frames[-1]}, {ids}"
    if not result:
        return [head, f"  all {len(frames)} frames agree"
                f" (stock dumped {stock_n} frames, port {port_n})"]
    first = result["findings"][0]
    previous = (f"frame {result['previous']} agreed" if result["previous"] is not None
                else "no earlier frame in the window")
    lines = [head, f"first difference at frame {result['frame']} ({previous};"
             f" {result['compared']} frames compared)"]
    lines.append("  " + describe(first))
    if not first.get("identity"):
        at = first["offset"] - first["ahead"]
        lines.append(f"  offset {first['offset']} of the object's transfer, byte {at} of a "
                     f"{first['chunk_len']}-byte transfer"
                     + (f" at {first['site']}" if first.get("site") else ""))
        moved = first.get("moved") or []
        if len(moved) > 1 or (moved and len(moved[0][2]) > 4 and words(moved[0][2], moved[0][3])):
            lines.append(f"  {len(moved)} transfer(s) of the object differ at that frame:")
            for module, field, a, b in moved[:MAX_MOVED]:
                lines.append(f"    {module} {field}")
                diff = words(a, b)
                if diff:
                    for n, x, y in diff[:MAX_WORDS]:
                        lines.append(f"      word {n}{matrix_cell(len(a), n)}: stock {x:.9g}  port {y:.9g}")
                    if len(diff) > MAX_WORDS:
                        lines.append(f"      ... {len(diff) - MAX_WORDS} more words")
                else:
                    lines.append(f"      stock {values(a)}  port {values(b)}")
            if len(moved) > MAX_MOVED:
                lines.append(f"    ... {len(moved) - MAX_MOVED} more transfers")
        else:
            lines.append(f"  stock {values(bytes.fromhex(first['stock']))}")
            lines.append(f"  port  {values(bytes.fromhex(first['port']))}")
        if first["stock_len"] != first["port_len"]:
            lines.append(f"  streams differ in length: stock {first['stock_len']}, "
                         f"port {first['port_len']}")
    elif first.get("template_port"):
        lines.append(f"  template: stock {first['template']}, port {first['template_port']}")
    others = result["findings"][1:]
    if others:
        lines.append(f"  {len(others)} more object(s) differ at that frame:")
        for one in others[:MAX_OTHERS]:
            lines.append("    " + describe(one))
        if len(others) > MAX_OTHERS:
            lines.append(f"    ... {len(others) - MAX_OTHERS} more")
    later = result.get("later") or []
    if later:
        lines.append(f"  {len(later)} more object(s) differ later in the window:")
        for frame, one in later[:MAX_OTHERS]:
            lines.append(f"    from frame {frame}: " + describe(one))
        if len(later) > MAX_OTHERS:
            lines.append(f"    ... {len(later) - MAX_OTHERS} more")
    if result.get("note"):
        lines.append("  " + result["note"])
    return lines[:MAX_LINES]


def run_stock(scratch, game, window, objects):
    script = ROOT / "tests/cpp_harness/gen_game_crc.py"
    cmd = [sys.executable, str(script), str(pathlib.Path(scratch) / "stock"),
           "--window", window, game]
    if objects:
        cmd += ["--objects", ",".join(map(str, objects))]
    done = subprocess.run(cmd, cwd=script.parent, check=False, capture_output=True, text=True)
    if done.returncode:
        sys.stderr.write((done.stdout + done.stderr)[-1500:])
    return done.returncode


def run_port(binary, replay, directory, window, objects, user_dir):
    import os
    import shutil
    shutil.rmtree(directory, ignore_errors=True)
    env = dict(os.environ)
    if user_dir:
        env["ZH_USER_DIR"] = str(user_dir)
    env.update(SDL_VIDEODRIVER="dummy", SDL_AUDIODRIVER="dummy")
    last = int(window.split(":")[1])
    cmd = [str(binary), str(replay), "--frames", str(last + 1), "--keep-going",
           "--trace-crc", str(directory), "--trace-frame", window]
    if objects:
        cmd += ["--trace-objects", ",".join(map(str, objects))]
    return subprocess.run(cmd, env=env, check=False, capture_output=True, text=True).returncode


def main():
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("replay", help="replay name (as in the golden files) or path")
    parser.add_argument("--frames", required=True, help="A:B, the frames to compare")
    parser.add_argument("--objects", default="", help="object ids, comma separated (default all)")
    parser.add_argument("--scratch", default=str(ROOT / "target/crc_diff"))
    parser.add_argument("--user-dir", help="$ZH_USER_DIR for the port (variants' replays)")
    parser.add_argument("--bin", help="zh-sim built with --features call-sites")
    parser.add_argument("--no-stock", action="store_true", help="use the stock dumps already there")
    parser.add_argument("--no-port", action="store_true", help="use the port dumps already there")
    parser.add_argument("--root", default=str(ROOT), help="where the port's sources are")
    args = parser.parse_args()
    try:
        first, last = (int(n) for n in args.frames.split(":"))
        objects = [int(n) for n in args.objects.split(",") if n]
    except ValueError:
        parser.error("--frames is A:B and --objects a list of numbers")
    if last < first:
        parser.error("--frames A:B needs A <= B")
    names, paths = cd.replay_names([args.replay], args.user_dir)
    game, path = names[0], paths[names[0]]
    stem = game.removesuffix(".rep")
    stock_dir = pathlib.Path(args.scratch) / "stock" / f"{stem}.win"
    port_dir = pathlib.Path(args.scratch) / "port" / f"{stem}.win"
    pathlib.Path(args.scratch).mkdir(parents=True, exist_ok=True)
    if not args.no_port:
        if not args.bin:
            if subprocess.run(["cargo", "build", "--release", "-q", "-p", "zh_sim", "--features",
                               "call-sites"], cwd=ROOT).returncode:
                return 1
            args.bin = ROOT / "target/release/zh-sim"
        run_port(args.bin, path if pathlib.Path(path).is_file() else game, port_dir,
                 args.frames, objects, args.user_dir)
    if not args.no_stock:
        run_stock(args.scratch, game, args.frames, objects)
    both = sorted(set(frames_in(stock_dir)) & set(frames_in(port_dir)))
    both = [f for f in both if first <= f <= last]
    if not both:
        print(f"obj_trace: no frame of {first}:{last} dumped by both sides "
              f"(stock {len(frames_in(stock_dir))}, port {len(frames_in(port_dir))})")
        return 1
    result = compare_window(stock_dir, port_dir, both, objects, args.root)
    for line in render(game.removesuffix(".rep"), both, objects, result,
                       len(frames_in(stock_dir)), len(frames_in(port_dir))):
        print(line)
    return 1 if result else 0


if __name__ == "__main__":
    sys.exit(main())
