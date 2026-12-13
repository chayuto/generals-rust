#!/usr/bin/env python3
"""Records the `SkirmishGameInfo` block of a skirmish save (`env:local-full`).

The stock headless engine starts the replay `macos_2p_vanilla_map.rep` under lldb, as
`gen_save_game.py` does. Once the game is loading, `gen_skirmish_game_info.cpp` writes
three blocks with the engine's own `xfer`; this script stores them, as hex, in
`docs/golden_vectors/SkirmishGameInfo.json`. The blocks hold only the values the C++ sets
(no game data, no game text).

    python3 tests/cpp_harness/gen_skirmish_game_info.py <scratch dir>
"""

import argparse
import json
import os
import pathlib
import subprocess
import sys

import gen_game_start as start

ROOT = pathlib.Path(__file__).resolve().parents[2]
GOLDEN = ROOT / "docs/golden_vectors/SkirmishGameInfo.json"
REPLAY = "macos_2p_vanilla_map.rep"
FILES = ("populated", "fresh", "reloaded")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("scratch", type=pathlib.Path)
    args = parser.parse_args()
    scratch = args.scratch.resolve()
    scratch.mkdir(parents=True, exist_ok=True)
    dylib = scratch / "zh_skirmish_info.dylib"
    out = scratch / "blocks"
    out.mkdir(exist_ok=True)
    for name in FILES:
        (out / f"{name}.bin").unlink(missing_ok=True)
    start.SOURCE = pathlib.Path(__file__).resolve().with_suffix(".cpp")
    start.build_dylib(dylib)
    env = dict(os.environ)
    env.update(SDL_VIDEODRIVER="dummy", SDL_AUDIODRIVER="dummy",
               CNC_GENERALS_ZH_PATH=str(start.ASSETS), ZH_SAVE_DIR=str(out))
    env.pop("ZH_DUMP_PATH", None)
    call = '((unsigned(*)())dlsym((void*)-2, "zh_dump_skirmish_info"))()'
    commands = [
        # The first call of a game only asks to be run again; the second loads.
        "breakpoint set --name GameLogic::tryStartNewGame",
        "run",
        "continue",
        "breakpoint disable",
        "thread step-out",
        f"process load {dylib}",
        f"expression -- (unsigned){call}",
        "kill",
        "quit",
    ]
    argv = ["lldb", "--batch"]
    for command in commands:
        argv += ["-o", command]
    argv += ["-k", "bt 15", "-k", "quit", "-o", "quit", "--", str(start.BINARY), "-headless",
             "-assetPath", str(start.ASSETS), "-ignoreReplaySyncErrors", "-replay", REPLAY]
    done = subprocess.run(argv, env=env, cwd=start.BINARY.parent, capture_output=True,
                          text=True, errors="replace", timeout=1800)
    (scratch / "lldb.log").write_text(done.stdout + done.stderr)
    missing = [name for name in FILES if not (out / f"{name}.bin").exists()]
    if missing:
        sys.stderr.write(done.stdout[-2000:] + done.stderr[-2000:])
        raise SystemExit(f"no block for {missing}")
    blocks = {name: (out / f"{name}.bin").read_bytes().hex() for name in FILES}
    GOLDEN.write_text(json.dumps({
        "source": "tests/cpp_harness/gen_skirmish_game_info.cpp",
        "wide_chars_32": True,
        **blocks,
    }, indent=1) + "\n")
    print(f"wrote {GOLDEN.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
