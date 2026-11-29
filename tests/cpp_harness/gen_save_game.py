#!/usr/bin/env python3
"""Records the saved game the reference engine writes of a running game
(`env:local-full`).

The games, the stock headless engine and the commands are those of
`gen_game_start.py`. Under lldb the engine stops where it enters `getCRC` with
`CRC_RECALC`, and at the frames of `FRAMES` `gen_save_game.cpp` runs the engine's own
`GameState` over its `SNAPSHOT_SAVELOAD` blocks into a file in the scratch directory.

The files hold game data and are never committed. `docs/golden_vectors/SaveGame.json`
holds one line per game, frame and block, in file order:

    <game> <frame> <index> <block> <size> <fnv64>
    <game> <frame> drawables <counter>
    <game> <frame> part logic-header <size> <fnv64>

`docs/golden_vectors/SaveGameObjects.json` holds one line per object of
`CHUNK_GameLogic`, in the order the reference saves them:

    <game> <frame> <index> <drawable id> <size> <fnv64> [<size>:<fnv64> per module]

The first size and digest are of the object without its module blocks (see
`object_parts`); the rest are of the module blocks. The drawable id is a client
counter, which a port without a client has to be told.

and, for a game of `gen_game_start.VARIANTS`, its options string, percent-encoded:

    <game> options <string>

The digest is of the block's payload (after its size word). In `CHUNK_GameState` the
sixteen date bytes are zeroed first. The `end` line gives the file's length.

usage: gen_save_game.py <scratch dir> [--no-run] [--jobs N] [replay.rep ...]
"""

import argparse
import concurrent.futures
import os
import pathlib
import shutil
import struct
import subprocess
import sys
import urllib.parse

import gen_game_start as start

ROOT = pathlib.Path(__file__).resolve().parents[2]
GOLDEN = ROOT / "docs/golden_vectors/SaveGame.json"
OBJECTS = ROOT / "docs/golden_vectors/SaveGameObjects.json"
FRAMES = (0, 300)
GAMES = ("macos_2p_vanilla_map.rep", "defcon6.rep", "alpine_assault.rep")

# Runs inside lldb: at each entry of `getCRC(CRC_RECALC)` at a wanted frame, save.
DRIVER = """\
import lldb

def drive(debugger, command, result, internal_dict):
    wanted = [int(w) for w in command.split()]
    debugger.SetAsync(False)
    target = debugger.GetSelectedTarget()
    process = target.GetProcess()
    symbol = target.FindSymbols("zh_dump_save")[0].symbol
    address = symbol.GetStartAddress().GetLoadAddress(target)
    debugger.HandleCommand("breakpoint set --name GameLogic::getCRC --skip-prologue false")
    options = lldb.SBExpressionOptions()
    options.SetIgnoreBreakpoints(True)
    options.SetOneThreadTimeoutInMicroSeconds(1000 * 1000)
    options.SetTimeoutInMicroSeconds(120 * 1000 * 1000)
    frame_of = "(unsigned)TheGameLogic->getFrame()"
    while True:
        process.Continue()
        thread = process.GetSelectedThread()
        if (process.GetState() != lldb.eStateStopped
                or thread.GetStopReason() != lldb.eStopReasonBreakpoint):
            print("zh: stopped early")
            return
        mode = thread.GetFrameAtIndex(0).FindRegister("x1").GetValueAsUnsigned()
        if mode & 0xffffffff != 1:
            continue
        this = thread.GetFrameAtIndex(0).FindRegister("x0").GetValueAsUnsigned()
        probe = thread.GetFrameAtIndex(0).EvaluateExpression(
            "((GameLogic*)0x%x)->m_frame" % this, options)
        if probe.GetError().Fail():
            print("zh: %s" % probe.GetError())
            return
        frame = probe.GetValueAsUnsigned()
        if frame in wanted:
            value = thread.GetFrameAtIndex(0).EvaluateExpression(
                "((unsigned(*)())0x%x)()" % address, options)
            if value.GetError().Fail() or value.GetValueAsUnsigned() != frame:
                print("zh: save failed: %s" % value.GetError())
                return
            print("zh: save %d" % frame)
        if frame >= max(wanted):
            return
"""


def run_game(dylib: pathlib.Path, driver: pathlib.Path, replay: str,
             out: pathlib.Path, home: pathlib.Path | None) -> None:
    shutil.rmtree(out, ignore_errors=True)
    out.mkdir(parents=True)
    env = dict(os.environ)
    if home:
        env["HOME"] = str(home)
    env.update(SDL_VIDEODRIVER="dummy", SDL_AUDIODRIVER="dummy",
               CNC_GENERALS_ZH_PATH=str(start.ASSETS), ZH_SAVE_DIR=str(out))
    env.pop("ZH_DUMP_PATH", None)
    wanted = " ".join(str(f) for f in FRAMES)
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
        f"zh_drive {wanted}",
        "kill",
        "quit",
    ]
    argv = ["lldb", "--batch"]
    for command in commands:
        argv += ["-o", command]
    argv += ["-k", "bt 15", "-k", "quit", "-o", "quit", "--", str(start.BINARY), "-headless",
             "-assetPath", str(start.ASSETS), "-ignoreReplaySyncErrors", "-replay", replay]
    done = subprocess.run(argv, env=env, cwd=start.BINARY.parent, capture_output=True,
                          text=True, errors="replace", timeout=3600)
    (out / "lldb.log").write_text(done.stdout + done.stderr)
    missing = [f for f in FRAMES if f"zh: save {f}\n" not in done.stdout]
    if missing:
        sys.stderr.write(done.stdout[-2000:] + done.stderr[-2000:])
        raise SystemExit(f"{replay}: no save at frames {missing}")


def fnv(data: bytes) -> int:
    value = 0xCBF29CE484222325
    for byte in data:
        value = ((value ^ byte) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return value


def blocks(data: bytes):
    """`(token, payload)` of each block up to `SG_EOF`."""
    position = 0
    while True:
        length = data[position]
        token = data[position + 1:position + 1 + length].decode("ascii")
        position += 1 + length
        if token == "SG_EOF":
            if position != len(data):
                raise SystemExit("bytes after SG_EOF")
            return
        size = struct.unpack_from("<i", data, position)[0]
        position += 4
        yield token, data[position:position + size]
        position += size


def masked(token: str, payload: bytes) -> bytes:
    if token != "CHUNK_GameState":
        return payload
    # version, saveFileType, missionMapName, then eight 16-bit date fields.
    date = 1 + 4 + 1 + payload[5]
    return payload[:date] + bytes(16) + payload[date + 16:]


def logic_header(payload: bytes) -> bytes:
    """`CHUNK_GameLogic` up to its first object: version, frame, table of contents
    (a version, a count, then a name and an id each) and object count."""
    position = 10
    for _ in range(struct.unpack_from("<I", payload, 6)[0]):
        position += 1 + payload[position] + 2
    return payload[:position + 4]


def logic_ids_and_tail(payload: bytes) -> tuple[bytes, bytes]:
    """The table ids of the objects of `CHUNK_GameLogic`, and what follows the last
    object."""
    position = len(logic_header(payload))
    ids = bytearray()
    for _ in range(struct.unpack_from("<I", payload, position - 4)[0]):
        ids += payload[position:position + 2]
        position += 6 + struct.unpack_from("<i", payload, position + 2)[0]
    return bytes(ids), payload[position:]


def transfers_of(path: pathlib.Path) -> dict[int, int]:
    """The offset and length of each transfer of a save."""
    found = {}
    for line in path.read_text().splitlines():
        offset, length = line.split()
        if int(length) > 0:
            found[int(offset)] = int(length)
    return found


def object_parts(data: bytes, first: int, transfers: dict[int, int]):
    """`(core, modules)` of each object of the `CHUNK_GameLogic` whose first object
    is at `first`. An object is a table id, a block size and the object; each module
    in it is a name and a block. A block size is the only thing `XferSave` writes that
    is not a transfer, which is how the module blocks are found. `core` is the object
    without the module blocks (their size words too), `modules` their contents."""
    position = first
    for _ in range(struct.unpack_from("<I", data, first - 4)[0]):
        size = struct.unpack_from("<i", data, position + 2)[0]
        at = position + 6
        end = at + size
        core = bytearray()
        modules = []
        while at < end:
            if at in transfers:
                core += data[at:at + transfers[at]]
                at += transfers[at]
            else:
                length = struct.unpack_from("<i", data, at)[0]
                modules.append(data[at + 4:at + 4 + length])
                at += 4 + length
        if at != end:
            raise SystemExit(f"object block ends at {end}, read to {at}")
        position = end
        yield bytes(core), modules


def object_lines(replay: str, frame: int, data: bytes, transfers: dict[int, int]):
    position = 0
    for token, payload in blocks(data):
        # The name's length and bytes and the size word.
        position += 1 + len(token) + 4
        if token == "CHUNK_GameLogic":
            first = position + len(logic_header(payload))
            parts = object_parts(data, first, transfers)
            for index, (core, modules) in enumerate(parts):
                # The version, id, matrix, team, producer and builder come first.
                drawable = struct.unpack_from("<I", core, 66)[0]
                words = [f"{replay} {frame} {index} {drawable} {len(core)} "
                         f"{fnv(core):016x}"]
                words += [f"{len(module)}:{fnv(module):016x}" for module in modules]
                yield " ".join(words)
        position += len(payload)


def write_rows(path: pathlib.Path, key: str, rows: list[str]) -> None:
    body = ",\n".join(f'    "{row}"' for row in rows)
    path.write_text(f'{{\n  "{key}": [\n' + body + "\n  ]\n}\n")


def lines_of(replay: str, out: pathlib.Path) -> tuple[list[str], list[str]]:
    found = []
    objects = []
    for frame in FRAMES:
        data = (out / f"f{frame:04}.sav").read_bytes()
        transfers = transfers_of(out / f"f{frame:04}.transfers")
        objects += object_lines(replay, frame, data, transfers)
        for index, (token, payload) in enumerate(blocks(data)):
            found.append(f"{replay} {frame} {index} {token} {len(payload)} "
                         f"{fnv(masked(token, payload)):016x}")
            if token == "CHUNK_GameLogic":
                header = logic_header(payload)
                found.append(f"{replay} {frame} part logic-header {len(header)} "
                             f"{fnv(header):016x}")
                parts = zip(("logic-ids", "logic-tail"), logic_ids_and_tail(payload))
                for name, part in parts:
                    found.append(f"{replay} {frame} part {name} {len(part)} "
                                 f"{fnv(part):016x}")
            if token == "CHUNK_GameStateMap":
                # A client counter, which a port without a client has to be told. It
                # ends the block of a game that is not a skirmish.
                drawables = struct.unpack_from("<I", payload, len(payload) - 4)[0]
                found.append(f"{replay} {frame} drawables {drawables}")
        found.append(f"{replay} {frame} end SG_EOF {len(data)} -")
    return found, objects


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("scratch", type=pathlib.Path)
    parser.add_argument("replays", nargs="*")
    parser.add_argument("--no-run", action="store_true", help="summarize existing saves")
    parser.add_argument("--jobs", type=int, default=1)
    args = parser.parse_args()
    scratch = args.scratch.resolve()
    scratch.mkdir(parents=True, exist_ok=True)
    dylib = scratch / "zh_save_game.dylib"
    driver = scratch / "zh_save_driver.py"
    if not args.no_run:
        start.SOURCE = pathlib.Path(__file__).resolve().with_suffix(".cpp")
        start.build_dylib(dylib)
        driver.write_text(DRIVER)
    home = scratch / "home"
    variants = {f"{name}.rep": (name, map_name, seed, slots)
                for name, map_name, seed, slots in start.VARIANTS}

    def one(replay):
        out = scratch / replay.removesuffix(".rep")
        if not args.no_run:
            game_home = None
            if replay in variants:
                name, map_name, seed, slots = variants[replay]
                start.write_variant(home, name, start.variant_options(map_name, seed, slots))
                game_home = home
            run_game(dylib, driver, replay, out, game_home)
        print(replay, "saved", flush=True)
        return lines_of(replay, out)

    games = args.replays or list(GAMES)
    lines = [f"{name} options "
             f"{urllib.parse.quote(start.variant_options(*variants[name][1:]))}"
             for name in games if name in variants]
    with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
        results = list(pool.map(one, games))
    lines += [line for found, _ in results for line in found]
    objects = [line for _, found in results for line in found]
    if not args.replays:
        write_rows(GOLDEN, "blocks", lines)
        write_rows(OBJECTS, "objects", objects)
    else:
        print("\n".join(lines + objects))
    return 0


if __name__ == "__main__":
    sys.exit(main())
