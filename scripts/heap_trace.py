#!/usr/bin/env python3
"""Finds the first frame at which the sleepy update heap differs between the stock engine
and the port, and the first differing entry (`env:local-full`; for a game whose objects
agree in a frame but whose modules are then updated in a different order).

Update modules that are due in the same frame run in heap order, and the heap breaks ties
only by its layout, so a module with a different next call frame, phase or place in the
array changes who runs first. This tool dumps the heap at the CRC point of every frame
`A..B` (before the module update loop), entry by entry in array order:
  - on the stock engine, with `gen_game_crc.py --window A:B --heap` (`zh_dump_heap` reads
    `GameLogic::m_sleepyUpdates`);
  - on the port, with `zh-sim --trace-crc DIR --trace-frame A:B --trace-heap`.
Both write `<scratch>/{stock,port}/<replay>.heap/f<frame>.heap`, one row per entry:
`heap TAB index TAB owner object id TAB module tag TAB next call frame TAB phase`.
The module tag is the INI `ModuleTag_...` name, which is the same on both sides.

Prints the first frame whose heaps differ, the first differing array index with both
entries, whether the same module is somewhere else in the other heap (and where), the
module sets that differ, and a few entries around it, in at most 30 lines.

usage: heap_trace.py [--scratch DIR] [--user-dir DIR] [--bin PATH] [--no-stock] [--no-port]
                     --frames A:B replay
"""

import argparse
import pathlib
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

ROOT = HERE.parent
MAX_LINES = 30
CONTEXT = 3


def read_heap(path):
    """One `f<frame>.heap`: its entries, each (owner id, tag, next call frame, phase)."""
    entries = []
    for line in pathlib.Path(path).read_text(errors="replace").splitlines():
        part = line.split("\t")
        if part[0] == "heap" and len(part) >= 6:
            entries.append((int(part[2]), part[3], int(part[4]), int(part[5])))
    return entries


def frames_in(directory):
    """Frames with a heap dump in `directory`."""
    return sorted(int(p.stem[1:]) for p in pathlib.Path(directory).glob("f*.heap"))


def key(entry):
    """What names a module on both sides: its owner and its tag."""
    return entry[:2]


def first_difference(stock, port):
    """Index of the first entry at which the heaps differ (the length of the shorter if one
    is a prefix of the other), or None when they are the same."""
    for i, (a, b) in enumerate(zip(stock, port)):
        if a != b:
            return i
    return None if len(stock) == len(port) else min(len(stock), len(port))


def compare_window(stock_dir, port_dir, frames):
    """First frame of `frames` at which the heaps differ.

    Returns None when they agree, else {frame, previous, compared, stock, port, index}."""
    previous = None
    for compared, frame in enumerate(frames, 1):
        stock = read_heap(pathlib.Path(stock_dir) / f"f{frame:04d}.heap")
        port = read_heap(pathlib.Path(port_dir) / f"f{frame:04d}.heap")
        index = first_difference(stock, port)
        if index is not None:
            return {"frame": frame, "previous": previous, "compared": compared,
                    "stock": stock, "port": port, "index": index}
        previous = frame
    return None


def show(entry):
    owner, tag, frame, phase = entry
    return f"object {owner} {tag} next frame {frame} phase {phase}"


def context(entries, index):
    lines = []
    for i in range(max(0, index - CONTEXT), min(len(entries), index + CONTEXT + 1)):
        lines.append(f"{'>' if i == index else ' '} {i:5d}  {show(entries[i])}")
    if index >= len(entries):
        lines.append(f"> {index:5d}  (no entry: the heap ends)")
    return lines


def where(entries, wanted):
    """Index of the module `wanted` names in `entries`, or None."""
    for i, entry in enumerate(entries):
        if key(entry) == key(wanted):
            return i
    return None


def render(game, frames, result):
    head = f"heap_trace: {game} frames {frames[0]}..{frames[-1]}"
    if not result:
        return [head, f"  all {len(frames)} frames agree: same heaps, entry by entry"]
    previous = (f"frame {result['previous']} agreed" if result["previous"] is not None
                else "no earlier frame in the window")
    stock, port, index = result["stock"], result["port"], result["index"]
    lines = [head, f"first difference in the heap at the CRC point of frame {result['frame']}"
             f" ({previous}; {result['compared']} frames compared)",
             f"  entries: stock {len(stock)}, port {len(port)}; first differing index {index}"]
    for side, entries, other in (("stock", stock, port), ("port ", port, stock)):
        if index < len(entries):
            there = where(other, entries[index])
            lines.append(f"  {side}: {show(entries[index])}"
                         + (f"; the other side has it at index {there}" if there is not None
                            else "; the other side has no such module"))
        else:
            lines.append(f"  {side}: the heap ends")
    only_stock = sorted(set(map(key, stock)) - set(map(key, port)))
    only_port = sorted(set(map(key, port)) - set(map(key, stock)))
    if only_stock or only_port:
        lines.append(f"  only in stock: {only_stock[:4]} ({len(only_stock)}); "
                     f"only in port: {only_port[:4]} ({len(only_port)})")
    moved = [(i, a, b) for i, (a, b) in enumerate(zip(stock, port))
             if a != b and key(a) == key(b)]
    if moved:
        i, a, b = moved[0]
        lines.append(f"  same module, different schedule ({len(moved)}), first at index {i}:"
                     f" stock frame {a[2]} phase {a[3]}, port frame {b[2]} phase {b[3]}")
    lines.append("  stock entries:")
    lines += ["  " + line for line in context(stock, index)]
    lines.append("  port entries:")
    lines += ["  " + line for line in context(port, index)]
    return lines[:MAX_LINES]


def run_stock(scratch, game, window):
    script = ROOT / "tests/cpp_harness/gen_game_crc.py"
    cmd = [sys.executable, str(script), str(pathlib.Path(scratch) / "stock"),
           "--window", window, "--heap", game]
    done = subprocess.run(cmd, cwd=script.parent, check=False, capture_output=True, text=True)
    if done.returncode:
        sys.stderr.write((done.stdout + done.stderr)[-1500:])
    return done.returncode


def run_port(binary, replay, directory, window, user_dir):
    import os
    import shutil
    shutil.rmtree(directory, ignore_errors=True)
    env = dict(os.environ)
    if user_dir:
        env["ZH_USER_DIR"] = str(user_dir)
    env.update(SDL_VIDEODRIVER="dummy", SDL_AUDIODRIVER="dummy")
    last = int(window.split(":")[1])
    # `--trace-objects` with an id no object has keeps the transfers out of the directory.
    cmd = [str(binary), str(replay), "--frames", str(last + 1), "--keep-going",
           "--trace-crc", str(directory), "--trace-frame", window, "--trace-objects",
           "4294967295", "--trace-heap"]
    return subprocess.run(cmd, env=env, check=False, capture_output=True, text=True).returncode


def main():
    import crc_diff as cd
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("replay", help="replay name (as in the golden files) or path")
    parser.add_argument("--frames", required=True, help="A:B, the frames to compare")
    parser.add_argument("--scratch", default=str(ROOT / "target/crc_diff"))
    parser.add_argument("--user-dir", help="$ZH_USER_DIR for the port (variants' replays)")
    parser.add_argument("--bin", help="zh-sim (default: built with cargo)")
    parser.add_argument("--no-stock", action="store_true", help="use the stock dumps already there")
    parser.add_argument("--no-port", action="store_true", help="use the port dumps already there")
    args = parser.parse_args()
    try:
        first, last = (int(n) for n in args.frames.split(":"))
    except ValueError:
        parser.error("--frames is A:B")
    if last < first:
        parser.error("--frames A:B needs A <= B")
    names, paths = cd.replay_names([args.replay], args.user_dir)
    game, path = names[0], paths[names[0]]
    stem = game.removesuffix(".rep")
    stock_dir = pathlib.Path(args.scratch) / "stock" / f"{stem}.heap"
    port_dir = pathlib.Path(args.scratch) / "port" / f"{stem}.heap"
    pathlib.Path(args.scratch).mkdir(parents=True, exist_ok=True)
    if not args.no_port:
        if not args.bin:
            if subprocess.run(["cargo", "build", "--release", "-q", "-p", "zh_sim"],
                              cwd=ROOT).returncode:
                return 1
            args.bin = ROOT / "target/release/zh-sim"
        run_port(args.bin, path if pathlib.Path(path).is_file() else game, port_dir,
                 args.frames, args.user_dir)
    if not args.no_stock:
        run_stock(args.scratch, game, args.frames)
    both = sorted(set(frames_in(stock_dir)) & set(frames_in(port_dir)))
    both = [f for f in both if first <= f <= last]
    if not both:
        print(f"heap_trace: no frame of {first}:{last} dumped by both sides "
              f"(stock {len(frames_in(stock_dir))}, port {len(frames_in(port_dir))})")
        return 1
    result = compare_window(stock_dir, port_dir, both)
    for line in render(stem, both, result):
        print(line)
    return 1 if result else 0


if __name__ == "__main__":
    sys.exit(main())
