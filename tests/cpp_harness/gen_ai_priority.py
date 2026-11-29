#!/usr/bin/env python3
"""Records which attack priority set every unit of the stock headless engine has at
one frame of a game (`env:local-full`).

The game is a variant of `gen_game_start.py` playing the commands of its replay, with
a computer team that is given a set by a script and gains members afterwards. Under
lldb the engine runs to the entry of logic update `FRAME`, where
`gen_ai_priority.cpp` lists the units. Set names are map content, so only a digest of
each is written to `docs/golden_vectors/AiPriority.json`:

    <game> <frame> <id>:<digest of the set's name, or -> ...

The comparison is `golden_ai_priority.rs`. The rows are read out of the running stock
engine, so there is no `-O0` or sanitizer build to compare.

usage: gen_ai_priority.py <scratch dir>
"""

import os
import pathlib
import subprocess
import sys

import gen_game_start as start

ROOT = pathlib.Path(__file__).resolve().parents[2]
GOLDEN = ROOT / "docs/golden_vectors/AiPriority.json"
GAME = "chosen_spots.rep"
FRAME = 3330

DRIVER = """\
import lldb

def drive(debugger, command, result, internal_dict):
    debugger.SetAsync(False)
    target = debugger.GetSelectedTarget()
    process = target.GetProcess()
    symbol = target.FindSymbols("zh_dump_priority")[0].symbol
    address = symbol.GetStartAddress().GetLoadAddress(target)
    breakpoint = target.BreakpointCreateByName("GameLogic::update")
    breakpoint.SetIgnoreCount(int(command) - 1)
    options = lldb.SBExpressionOptions()
    options.SetIgnoreBreakpoints(True)
    options.SetOneThreadTimeoutInMicroSeconds(1000 * 1000)
    options.SetTimeoutInMicroSeconds(120 * 1000 * 1000)
    # The ignore count can leave the stop a frame or two early: go on to the frame.
    while True:
        process.Continue()
        thread = process.GetSelectedThread()
        if (process.GetState() != lldb.eStateStopped
                or thread.GetStopReason() != lldb.eStopReasonBreakpoint):
            print("zh: stopped early")
            return
        value = thread.GetFrameAtIndex(0).EvaluateExpression(
            "((unsigned(*)())0x%x)()" % address, options)
        if value.GetError().Fail():
            print("zh: %s" % value.GetError())
            return
        if value.GetValueAsUnsigned() >= int(command):
            return
"""


def digest(name: bytes) -> str:
    value = 0xCBF29CE484222325
    for byte in name:
        value = ((value ^ byte) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return f"{value & 0xFFFFFFFF:08x}" if name else "-"


def main() -> int:
    if len(sys.argv) != 2:
        raise SystemExit(__doc__)
    scratch = pathlib.Path(sys.argv[1]).resolve()
    scratch.mkdir(parents=True, exist_ok=True)
    dylib = scratch / "zh_ai_priority.dylib"
    driver = scratch / "zh_priority_driver.py"
    start.SOURCE = pathlib.Path(__file__).resolve().with_suffix(".cpp")
    start.build_dylib(dylib)
    driver.write_text(DRIVER)
    home = scratch / "home"
    for name, map_name, seed, slots in start.VARIANTS:
        start.write_variant(home, name, start.variant_options(map_name, seed, slots))
    env = dict(os.environ)
    env.update(HOME=str(home), SDL_VIDEODRIVER="dummy", SDL_AUDIODRIVER="dummy",
               CNC_GENERALS_ZH_PATH=str(start.ASSETS), ZH_PRIORITY_DIR=str(scratch))
    env.pop("ZH_DUMP_PATH", None)
    commands = [
        # The first call of a game only asks to be run again; the second loads.
        "breakpoint set --name GameLogic::tryStartNewGame",
        "run",
        "continue",
        "breakpoint disable",
        "thread step-out",
        f"process load {dylib}",
        f"command script import {driver}",
        f"command script add -f {driver.stem}.drive zh_drive",
        f"zh_drive {FRAME}",
        "kill",
        "quit",
    ]
    argv = ["lldb", "--batch"]
    for command in commands:
        argv += ["-o", command]
    argv += ["-k", "bt 15", "-k", "kill", "-k", "quit", "--", str(start.BINARY), "-headless",
             "-assetPath", str(start.ASSETS), "-ignoreReplaySyncErrors", "-replay", GAME]
    done = subprocess.run(argv, env=env, cwd=start.BINARY.parent, capture_output=True,
                          text=True, errors="replace", timeout=3600)
    found = scratch / f"f{FRAME:04}.txt"
    if not found.exists():
        sys.stderr.write(done.stdout[-3000:] + done.stderr[-3000:])
        raise SystemExit(f"{GAME}: stopped before frame {FRAME}")
    rows = [row.split(b"\t") for row in found.read_bytes().split(b"\n")[:-1]]
    rows.sort(key=lambda row: int(row[0]))
    line = f"{GAME} {FRAME} " + " ".join(
        f"{int(number)}:{digest(name)}" for number, name in rows)
    GOLDEN.write_text(f'{{\n  "units": [\n    "{line}"\n  ]\n}}\n')
    print(len(rows), "units,", sum(bool(name) for _, name in rows), "with a set")
    return 0


if __name__ == "__main__":
    sys.exit(main())
