#!/usr/bin/env python3
"""Finds the first logic random draw that differs between the stock engine and the port
in a window of frames, and names the caller on both sides (`env:local-full`; step 2 of
docs/ROI_PLAN.md, for a game whose `seed` section differs while every object matches).

The seed is what `GetGameLogicRandomSeedCRC` hashes: it differs when the generator was
called a different number of times, or with ranges that use up different numbers of
values. This tool logs every call of `GetGameLogicRandomValue` and `...Real`, in the
frames `A..B` of a replay:
  - on the stock engine, with `gen_game_crc.py --window A:B --rng` (under lldb, a
    breakpoint on each function records the range, the result and the callers: the
    `file`/`line` arguments, and the two frames above it; the engine stops once per frame
    where `GameLogic::update` works out whether a CRC is due, to write the frame's draws);
  - on the port, with `zh-sim --trace-crc DIR --trace-frame A:B --trace-rng` (built with
    `--features call-sites`, which makes the logic random functions name their caller).
Both write `<scratch>/{stock,port}/<replay>.rng/f<frame>.rng`: the seed's CRC at the frame's
CRC point, then the draws made since the CRC point of the frame before. The first file of
the stock window only gives the seed (nothing is logged before it) and is not compared.

Prints the first frame whose seed or draws differ, the index of the first differing draw in
it, both callers and a few draws around it, in at most 30 lines.

usage: rng_trace.py [--scratch DIR] [--user-dir DIR] [--bin PATH] [--no-stock] [--no-port]
                    --frames A:B replay
"""

import argparse
import pathlib
import struct
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

ROOT = HERE.parent
MAX_LINES = 30
CONTEXT = 5


class Frame:
    """One `f<frame>.rng`: the seed's CRC and the draws, each (kind, lo, hi, result, caller)."""

    def __init__(self, path):
        self.seed = None
        self.draws = []
        for line in pathlib.Path(path).read_text(errors="replace").splitlines():
            part = line.split("\t")
            if part[0] == "seed":
                self.seed = int(part[1], 16)
            elif part[0] == "draw" and len(part) >= 7:
                self.draws.append((part[2], int(part[3], 16), int(part[4], 16),
                                   int(part[5], 16), part[6]))


def frames_in(directory):
    """Frames with a log in `directory`."""
    return sorted(int(p.stem[1:]) for p in pathlib.Path(directory).glob("f*.rng"))


def number(kind, bits):
    """A draw's range or result: a signed integer, or the real `f32` the bits are."""
    if kind == "r":
        return f"{struct.unpack('<f', struct.pack('<I', bits))[0]:.9g}"
    return str(bits - (1 << 32) if bits >= 1 << 31 else bits)


def show(draw):
    kind, lo, hi, result, caller = draw
    return f"{kind}({number(kind, lo)},{number(kind, hi)}) = {number(kind, result)}  {caller}"


def same_draw(a, b):
    """Two draws agree if the range and the result do; the callers are not compared
    (stock names C++ functions, the port Rust lines)."""
    return a[:4] == b[:4]


def first_difference(stock, port):
    """Index of the first draw at which the two lists differ (the length of the shorter if
    one is a prefix of the other), or None if they are the same."""
    for i, (a, b) in enumerate(zip(stock, port)):
        if not same_draw(a, b):
            return i
    return None if len(stock) == len(port) else min(len(stock), len(port))


def compare_window(stock_dir, port_dir, frames):
    """First frame of `frames` at which the seed or the draws differ.

    Returns None when they agree, else {frame, previous, compared, stock, port, index,
    seed_stock, seed_port}, `stock`/`port` being the frame's draws."""
    previous = None
    for compared, frame in enumerate(frames, 1):
        stock = Frame(pathlib.Path(stock_dir) / f"f{frame:04d}.rng")
        port = Frame(pathlib.Path(port_dir) / f"f{frame:04d}.rng")
        index = first_difference(stock.draws, port.draws)
        if index is not None or stock.seed != port.seed:
            return {"frame": frame, "previous": previous, "compared": compared,
                    "stock": stock.draws, "port": port.draws, "index": index,
                    "seed_stock": stock.seed, "seed_port": port.seed}
        previous = frame
    return None


def context(draws, index):
    """Lines of the draws around `index` (the draw itself marked), at most 2*CONTEXT+1."""
    lines = []
    for i in range(max(0, index - CONTEXT), min(len(draws), index + CONTEXT + 1)):
        lines.append(f"{'>' if i == index else ' '} {i:4d}  {show(draws[i])}")
    if index >= len(draws):
        lines.append(f"> {index:4d}  (no draw: the list ends)")
    return lines


def render(game, frames, result):
    head = f"rng_trace: {game} frames {frames[0]}..{frames[-1]}"
    if not result:
        return [head, f"  all {len(frames)} frames agree: same seeds, same draws"]
    previous = (f"frame {result['previous']} agreed" if result["previous"] is not None
                else "no earlier frame in the window")
    lines = [head, f"first difference in the draws leading to the CRC point of frame "
             f"{result['frame']} ({previous}; {result['compared']} frames compared)"]
    stock, port, index = result["stock"], result["port"], result["index"]
    lines.append(f"  seed: stock {result['seed_stock']:08x}, port {result['seed_port']:08x};"
                 f" draws: stock {len(stock)}, port {len(port)}")
    if index is None:
        lines.append("  every draw agrees, yet the seeds differ: something other than a"
                     " logic draw moved the generator (a seeding, or the seed's own transfer)")
        return lines
    lines.append(f"  first differing draw: index {index}")
    for side, draws in (("stock", stock), ("port ", port)):
        lines.append(f"  {side} caller: "
                     + (draws[index][4] if index < len(draws) else "none, its list ends"))
    lines.append("  stock draws:")
    lines += ["  " + line for line in context(stock, index)]
    lines.append("  port draws:")
    lines += ["  " + line for line in context(port, index)]
    return lines[:MAX_LINES]


def run_stock(scratch, game, window):
    script = ROOT / "tests/cpp_harness/gen_game_crc.py"
    cmd = [sys.executable, str(script), str(pathlib.Path(scratch) / "stock"),
           "--window", window, "--rng", game]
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
           "4294967295", "--trace-rng"]
    return subprocess.run(cmd, env=env, check=False, capture_output=True, text=True).returncode


def main():
    import crc_diff as cd
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("replay", help="replay name (as in the golden files) or path")
    parser.add_argument("--frames", required=True, help="A:B, the frames to compare")
    parser.add_argument("--scratch", default=str(ROOT / "target/crc_diff"))
    parser.add_argument("--user-dir", help="$ZH_USER_DIR for the port (variants' replays)")
    parser.add_argument("--bin", help="zh-sim built with --features call-sites")
    parser.add_argument("--no-stock", action="store_true", help="use the stock logs already there")
    parser.add_argument("--no-port", action="store_true", help="use the port logs already there")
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
    stock_dir = pathlib.Path(args.scratch) / "stock" / f"{stem}.rng"
    port_dir = pathlib.Path(args.scratch) / "port" / f"{stem}.rng"
    pathlib.Path(args.scratch).mkdir(parents=True, exist_ok=True)
    if not args.no_port:
        if not args.bin:
            if subprocess.run(["cargo", "build", "--release", "-q", "-p", "zh_sim", "--features",
                               "call-sites"], cwd=ROOT).returncode:
                return 1
            args.bin = ROOT / "target/release/zh-sim"
        run_port(args.bin, path if pathlib.Path(path).is_file() else game, port_dir,
                 args.frames, args.user_dir)
    if not args.no_stock:
        run_stock(args.scratch, game, args.frames)
    stock_frames = frames_in(stock_dir)
    # The stock window's first log only gives the seed at its starting point.
    both = sorted(set(stock_frames[1:]) & set(frames_in(port_dir)))
    both = [f for f in both if first <= f <= last]
    if not both:
        print(f"rng_trace: no frame of {first}:{last} logged by both sides "
              f"(stock {len(stock_frames)}, port {len(frames_in(port_dir))})")
        return 1
    result = compare_window(stock_dir, port_dir, both)
    for line in render(stem, both, result):
        print(line)
    return 1 if result else 0


if __name__ == "__main__":
    sys.exit(main())
