#!/usr/bin/env python3
"""Records the reference engine's answers to probe orders (`env:local-full`).

The stock headless engine plays `REPLAY`; after five logic frames
`gen_game_orders.cpp` gives rally point and group move orders and writes what the
objects hold after each. `docs/golden_vectors/GameOrders.json` keeps the row count
and one digest per block of `BLOCK` rows of each kind: counts and digests only. Like
`gen_game_frames.py` this reads the running engine, so there is no `-O0` or
sanitizer build to compare.

usage: gen_game_orders.py <scratch dir>
"""

import os
import pathlib
import subprocess
import sys

import gen_game_frames as frames
import gen_game_start as start

ROOT = pathlib.Path(__file__).resolve().parents[2]
GOLDEN = ROOT / "docs/golden_vectors/GameOrders.json"
REPLAY = "macos_2p_vanilla_map.rep"
# The driver's last frame: `PROBE_FRAME` of the harness.
PROBE_FRAME = 6
BLOCK = 8


def main() -> int:
    if len(sys.argv) != 2:
        raise SystemExit(__doc__)
    scratch = pathlib.Path(sys.argv[1]).resolve()
    scratch.mkdir(parents=True, exist_ok=True)
    dylib = scratch / "zh_game_orders.dylib"
    driver = scratch / "zh_frames_driver.py"
    out = scratch / "orders.txt"
    out.unlink(missing_ok=True)
    start.SOURCE = pathlib.Path(__file__).resolve().with_suffix(".cpp")
    start.build_dylib(dylib)
    driver.write_text(frames.DRIVER)
    env = dict(os.environ)
    env.update(SDL_VIDEODRIVER="dummy", SDL_AUDIODRIVER="dummy",
               CNC_GENERALS_ZH_PATH=str(start.ASSETS), ZH_ORDERS_PATH=str(out))
    env.pop("ZH_DUMP_PATH", None)
    commands = [
        "breakpoint set --name GameLogic::tryStartNewGame",
        "run",
        "continue",
        "breakpoint disable",
        "thread step-out",
        f"process load {dylib}",
        f"command script import {driver}",
        f"command script add -f {driver.stem}.drive zh_drive",
        f"zh_drive 0 {PROBE_FRAME}",
        "kill",
        "quit",
    ]
    argv = ["lldb", "--batch"]
    for command in commands:
        argv += ["-o", command]
    argv += ["-k", "bt 15", "-k", "quit", "-o", "quit", "--", str(start.BINARY),
             "-headless", "-assetPath", str(start.ASSETS), "-ignoreReplaySyncErrors",
             "-replay", REPLAY]
    done = subprocess.run(argv, env=env, cwd=start.BINARY.parent, capture_output=True,
                          text=True, errors="replace", timeout=900)
    if not out.exists():
        sys.stderr.write(done.stdout[-3000:] + done.stderr[-3000:])
        raise SystemExit("no rows")
    rows = out.read_bytes().split(b"\n")[:-1]
    lines = []
    for kind in ("probed", "rally", "move"):
        found = [r for r in rows if r.split(b"\t")[0] == kind.encode()]
        blocks = " ".join(frames.digest32(found[i:i + BLOCK])
                          for i in range(0, len(found), BLOCK))
        lines.append(f"{kind} {len(found)} {blocks}")
    body = ",\n".join(f'    "{line}"' for line in lines)
    GOLDEN.write_text(f'{{\n  "replay": "{REPLAY}",\n  "block": {BLOCK},\n'
                      f'  "rows": [\n{body}\n  ]\n}}\n')
    print("\n".join(lines))
    rallies = [r.split(b"\t") for r in rows if r.startswith(b"rally\t")]
    moves = [r.split(b"\t") for r in rows if r.startswith(b"move\t")]
    print("distinct rally points", len({tuple(r[2:5]) for r in rallies}),
          "distinct goal cells", len({tuple(r[5:7]) for r in moves}))
    return 0


if __name__ == "__main__":
    sys.exit(main())
