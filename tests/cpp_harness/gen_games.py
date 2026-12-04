#!/usr/bin/env python3
"""Makes many new test games from a seed, records the stock engine on each, and runs
the port on them (`env:local-full`).

Step 1 of `docs/ROI_PLAN.md`. The 24 corpus games all match, so they no longer find
bugs; this makes as many more as wanted. A game is the options string of
`macos_2p_vanilla_map.rep` (see `gen_game_start.py`) swapped for a generated one, plus
an optional later end: the replay's last command, `MSG_CLEAR_GAME_DATA`, is moved to a
later frame so that the game plays on (computers only, once the recorded human orders
have run out). Nothing but the generator and the digests is kept: a game is rebuilt
from `--seed` and its index, and `.rep` files exist only in a scratch directory.

What a seed chooses, for each game (`make_games`):

- the map, from the multiplayer maps of `MapsZH.big` (`MAPS`: start positions each),
  dealt from a shuffled deck so that a batch uses as many different maps as it can;
- the number of players, 2 up to the map's start positions (at most 8), and a template
  for each computer player dealt from a shuffled deck of the 12 playable factions
  (America, China, GLA and each of the nine generals), never random;
- a difficulty (easy, medium or hard) for each computer player, start positions and
  colours (explicit or left to the game's own random choice), teams, starting cash,
  the engine's random seed and the length of the game;
- 85 percent of games are computer-only: the human slot is an observer (template -2).

usage: gen_games.py list    --count N --seed S
       gen_games.py record  --count N --seed S <scratch dir> [--jobs J] [--only a,b]
       gen_games.py compare --count N --seed S [--only a,b] [--jobs J]
       gen_games.py saves   --count N --seed S [--only a,b] [--jobs J] [--log FILE | --from-log FILE]
       gen_games.py triage  --count N --seed S [--only a,b] [--jobs J] [--scratch DIR]
       gen_games.py maps [--check]     (the table `MAPS`, from the retail archive)
       gen_games.py self-test

`record` writes one file per game to `docs/golden_vectors/generated/<game>.json`: the
engine's digests are the rows of `gen_game_crc.py --long` (see its header). `compare`
runs `golden_game_crc_long.rs` on them (`ZH_GEN_CRC`) and prints the table. Run with
`SDL_VIDEODRIVER=dummy`; the engine is always started `-headless`.

`saves` is the save condition of `docs/ROI_PLAN.md` on the same games: it runs
`golden_game_crc_long.rs`'s `generated_games_save_and_continue`, which plays each game
saving it at a quarter, a half and three quarters of its length (to a multiple of 100
frames), loads each save into a fresh game, saves again right away and plays on to the end.
The table gives, per game and save frame, whether the second save equals the first, block
by block (`ok`, or the first differing block and byte), and whether the continued game's
checkpoints all equal the engine's digests (`ok`, or `differs@<frame>`). The test's lines go
to `--log` (default `target/saves.log`) as they come, so that a long run can be read
meanwhile; `--from-log FILE` only tabulates a log. A game that already differs from the
engine without a load (`base=differs@..`) is not loaded.

`triage` writes the games' replays to `<scratch>/stock/home` (default `target/triage`,
the home `gen_game_crc.py` plays from) and runs `scripts/crc_diff.py` on them with the
recorded digests as its `--golden`: it names, for each game that differs, the first
differing checkpoint down to section, object, module and field, and groups the games.
The stock engine is run again for each differing game (to its first differing
checkpoint); the full findings are in `<scratch>/crc_diff_report.json`.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import json
import os
import pathlib
import re
import struct
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
ROOT = HERE.parents[1]
OUT_DIR = ROOT / "docs/golden_vectors/generated"
BASE_REPLAY = "macos_2p_vanilla_map.rep"
# `PlayerTemplate.ini`'s order: 0 civilian, 1 observer, 14 the boss are not playable.
FACTIONS = [
    (2, "America"), (3, "China"), (4, "GLA"),
    (5, "AmericaSuperWeaponGeneral"), (6, "AmericaLaserGeneral"),
    (7, "AmericaAirForceGeneral"), (8, "ChinaTankGeneral"),
    (9, "ChinaInfantryGeneral"), (10, "ChinaNukeGeneral"),
    (11, "GLAToxinGeneral"), (12, "GLADemolitionGeneral"), (13, "GLAStealthGeneral"),
]
OBSERVER = -2
DIFFICULTIES = "EMH"
CASH = [5000, 10000, 10000, 20000, 50000]
# The base replay ends at this frame (its header), with `MSG_CLEAR_GAME_DATA`.
BASE_END = 11026
# Game lengths, in frames: most games are the replay's own length, the rest run longer
# so that hard players reach superweapons (0 means the replay's own end).
LENGTHS = [0, 0, 18000, 27000, 36000, 45000]
REPLAYS_UNDER_HOME = pathlib.Path("Library/Application Support/GeneralsX/GeneralsZH/Replays")
HUMAN_SHARE = 15  # percent of games the human slot plays

# Multiplayer maps of `MapsZH.big` and their start positions (`maps --check` rebuilds it).
MAPS = {
    "alpine assault": 2, "barrenbadlands": 2, "bear town beatdown": 4,
    "bitter winter": 2, "bombardment beach": 2, "cairo commandos": 3,
    "dark mountain": 4, "dark night": 4, "death valley": 8, "defcon6": 6,
    "desert fury": 2, "destruction station": 8, "dogsofwar": 4, "dust devil": 2,
    "eastern everglades": 4, "el scorcho": 4, "fallen empire": 4, "final crusade": 2,
    "flash effect": 3, "flash fire": 2, "floodedplains": 4, "forgottenforestzh": 2,
    "fortress avalanche": 8, "free fire zone": 6, "golden oasis": 4,
    "green pastures": 6, "heartland shield": 2, "homeland alliance": 4,
    "hostile dawn": 6, "iron dragon": 8, "killing fields": 2, "leipzig lowlands": 2,
    "lights out": 4, "lone eagle": 4, "manic aggression": 4, "mountain guns": 5,
    "mountainfox": 4, "northamerica": 2, "overland": 4, "red rock": 6,
    "rocky rampage": 4, "rogue agent": 4, "sand serpent": 2, "seaside mutiny": 2,
    "silent river": 2, "thefrontline": 2, "tournament city": 6,
    "tournament continent": 4, "tournament desert": 2, "tournament island": 4,
    "tournament lake": 4, "tournament plains": 2, "tournament tundra": 4,
    "tournament urban": 4, "tournamenta": 4, "tournamentb": 4, "twilight flame": 8,
    "victory valley": 4, "wasteland warlords": 2, "whiteout": 8, "winding river": 2,
    "winter wolf": 2,
}


class Rng:
    """splitmix64, so that a seed gives the same games on every Python."""

    def __init__(self, seed: int) -> None:
        self.state = seed & 0xFFFFFFFFFFFFFFFF

    def next(self) -> int:
        self.state = (self.state + 0x9E3779B97F4A7C15) & 0xFFFFFFFFFFFFFFFF
        z = self.state
        z = ((z ^ (z >> 30)) * 0xBF58476D1CE4E5B9) & 0xFFFFFFFFFFFFFFFF
        z = ((z ^ (z >> 27)) * 0x94D049BB133111EB) & 0xFFFFFFFFFFFFFFFF
        return z ^ (z >> 31)

    def below(self, bound: int) -> int:
        return self.next() % bound

    def pick(self, items):
        return items[self.below(len(items))]

    def shuffled(self, items) -> list:
        items = list(items)
        for i in range(len(items) - 1, 0, -1):
            j = self.below(i + 1)
            items[i], items[j] = items[j], items[i]
        return items


class Deck:
    """Deals every item once, in a shuffled order, before dealing any twice."""

    def __init__(self, rng: Rng, items) -> None:
        self.rng, self.items, self.cards = rng, list(items), []

    def deal(self):
        if not self.cards:
            self.cards = self.rng.shuffled(self.items)
        return self.cards.pop()


class Game:
    def __init__(self, name, map_name, seed, cash, slots, end_frame, players, human, spec):
        self.name, self.map, self.seed, self.cash = name, map_name, seed, cash
        self.slots, self.end_frame, self.players = slots, end_frame, players
        self.human, self.spec = human, spec

    @property
    def options(self) -> str:
        return (f"US=1;M=07maps/{self.map};MC=0;MS=0;SD={self.seed};C=100;SR=0;"
                f"SC={self.cash};O=N;S={self.slots};")


def make_games(count: int, seed: int) -> list[Game]:
    """The first `count` games of `seed`. A longer batch starts with the shorter one."""
    rng = Rng(seed * 0x10001 + 0x5EED)
    maps = Deck(rng, sorted(MAPS))
    factions = Deck(rng, [number for number, _ in FACTIONS])
    games = []
    for index in range(count):
        name = f"g{seed}_{index:03d}"
        map_name = maps.deal()
        starts = min(MAPS[map_name], 8)
        human = rng.below(100) < HUMAN_SHARE
        players = 2 + rng.below(starts - 1)
        # The observer takes a slot of the eight, so eight players need the human.
        human = human or players == 8
        computers = players - 1 if human else players
        engine_seed = 1 + rng.below(2_000_000_000)
        cash = rng.pick(CASH)
        end_frame = rng.pick(LENGTHS)
        explicit_starts = rng.below(100) < 25
        explicit_colors = rng.below(100) < 40
        team_mode = rng.pick(["free", "free", "two", "random"])
        order = rng.shuffled(range(starts))
        colors = rng.shuffled(range(8))
        entries = []
        for position in range(players):
            if human and position == 0:
                template, difficulty = rng.pick([-1, factions.deal()]), None
            else:
                template, difficulty = factions.deal(), rng.pick(DIFFICULTIES)
            start = order[position] if explicit_starts else -1
            color = colors[position] if explicit_colors else -1
            team = {"free": -1, "two": rng.below(2),
                    "random": rng.pick([-1, 0, 1, 2, 3])}[team_mode]
            entries.append((difficulty, color, template, start, team))
        slots = []
        if human:
            _, color, template, start, team = entries[0]
            slots.append(f"Hprobe,0,0,TT,{color},{template},{start},{team},1")
            rest = entries[1:]
        else:
            slots.append(f"Hprobe,0,0,TT,{rng.pick([-1, 2])},{OBSERVER},-1,-1,1")
            rest = entries
        for difficulty, color, template, start, team in rest:
            slots.append(f"C{difficulty},{color},{template},{start},{team}")
        slots += ["X"] * (8 - len(slots))
        games.append(Game(name, map_name, engine_seed, cash, ":".join(slots) + ":",
                          end_frame, players, human, (team_mode, explicit_starts)))
    return games


# The replay file ----------------------------------------------------------------

def extend_replay(data: bytes, end_frame: int) -> bytes:
    """`data` with its last command, `MSG_CLEAR_GAME_DATA` (frame, type 27, player and
    no arguments), and the header's frame count moved to `end_frame`."""
    frames = struct.unpack_from("<I", data, 14)[0]
    tail = struct.pack("<IIIB", frames, 27, 2, 0)
    if not data.endswith(tail):
        raise SystemExit("the replay does not end with MSG_CLEAR_GAME_DATA")
    moved = struct.pack("<IIIB", end_frame, 27, 2, 0)
    patched = bytearray(data[:-len(tail)] + moved)
    struct.pack_into("<I", patched, 14, end_frame)
    return bytes(patched)


def write_replay(home: pathlib.Path, game: Game) -> int:
    """Writes the game's replay under `home`; returns its end frame."""
    import gen_game_start as start
    start.write_variant(home, game.name, game.options)
    path = home / start.REPLAYS.relative_to(pathlib.Path.home()) / f"{game.name}.rep"
    if game.end_frame > BASE_END:
        path.write_bytes(extend_replay(path.read_bytes(), game.end_frame))
        return game.end_frame
    return BASE_END


# Recording ------------------------------------------------------------------------

def game_file(game: Game) -> pathlib.Path:
    return OUT_DIR / f"{game.name}.json"


def write_game_file(game: Game, end: int, rows: list[str], note: str) -> None:
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    head = {
        "game": game.name, "map": game.map, "players": game.players,
        "human": "plays" if game.human else "observes", "engine_seed": game.seed,
        "end_frame": end, "options": game.options, "note": note,
    }
    lines = [f'  {json.dumps(k)}: {json.dumps(v)},' for k, v in head.items()]
    body = ",\n".join(f'    "{row}"' for row in rows)
    game_file(game).write_text("{\n" + "\n".join(lines) + '\n  "frames": [\n' + body + "\n  ]\n}\n")


def record(args) -> int:
    import gen_game_crc as crc
    import gen_game_start as start
    scratch = pathlib.Path(args.scratch).resolve()
    scratch.mkdir(parents=True, exist_ok=True)
    dylib, driver = scratch / "zh_game_crc.dylib", scratch / "zh_crc_driver.py"
    crc.start.SOURCE = pathlib.Path(crc.__file__).resolve().with_suffix(".cpp")
    start.build_dylib(dylib)
    driver.write_text(crc.DRIVER)
    home = scratch / "home"
    games = select(args)
    ends = {g.name: write_replay(home, g) for g in games}

    def one(game: Game) -> str:
        out = scratch / game.name
        replay = f"{game.name}.rep"
        # A game may end early (a side wins): its rows are those the engine reached.
        stopped = crc.run_game(dylib, driver, replay, out, home, long=True,
                               allow_short=True)
        frames = sorted(int(p.stem[1:]) for p in out.glob("f*.txt"))
        rows = [f"{replay} {crc.frame_line(out, f, True)}" for f in frames]
        note = f"engine stopped at frame {stopped}" if stopped is not None else ""
        write_game_file(game, ends[game.name], rows, note)
        return f"{game.name} {game.map} players={game.players} checkpoints={len(frames)} {note}"

    with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
        futures = {pool.submit(one, g): g for g in games}
        failed = 0
        for future in concurrent.futures.as_completed(futures):
            try:
                print(future.result(), flush=True)
            except BaseException as why:  # a failed game must not end the batch
                failed += 1
                print(f"{futures[future].name} FAILED: {why}", flush=True)
    return 1 if failed else 0


def select(args) -> list[Game]:
    games = make_games(args.count, args.seed)
    if args.only:
        wanted = set(args.only.split(","))
        games = [g for g in games if g.name in wanted]
    return games


# Comparing --------------------------------------------------------------------------

LONG_LINE = re.compile(r"long crc (\S+) (.*?); through (\S+) of (\d+), (\d+) of (\d+) checkpoints equal"
                       r"(?:; gaps: (.*?))?(?:; stopped: (.*))?$")


def compare(args) -> int:
    """Runs the port on the recorded games with the Rust comparison and tabulates it."""
    env = dict(os.environ, ZH_GEN_CRC=",".join(g.name for g in select(args)),
               ZH_LONG_CRC_JOBS=str(args.jobs))
    done = subprocess.run(
        ["cargo", "test", "--release", "-p", "zh_logic", "--test", "golden_game_crc_long",
         "generated_games_are_reported", "--", "--nocapture"],
        cwd=ROOT, env=env, capture_output=True, text=True, errors="replace")
    found = {}
    if args.log:
        pathlib.Path(args.log).write_text(done.stderr)
    for line in done.stderr.splitlines():
        m = LONG_LINE.search(line)
        if m:
            found[m.group(1).removesuffix(".rep")] = m.groups()
    print(table(select(args), found))
    if done.returncode != 0 and not found:
        sys.stderr.write(done.stderr[-3000:])
    # A game that reached a hidden gap fails the comparison (the test fails too).
    gapped = sorted(name for name, got in found.items() if got[6])
    if gapped:
        sys.stderr.write(f"hidden gaps reached by: {', '.join(gapped)}\n")
        return 1
    return 0


SAVE_LINE = re.compile(r"^saves (\S+?)(?:\.rep)? base=(\S+)((?: \d+:\S+:\S+)*)\s*$")


def parse_saves(text: str) -> dict:
    """`{game: (base, [(frame, bytes, continued)])}` from the test's `saves` lines."""
    found = {}
    for line in text.splitlines():
        m = SAVE_LINE.match(line)
        if m:
            checkpoints = [tuple(word.split(":", 2)) for word in m.group(3).split()]
            found[m.group(1)] = (m.group(2), checkpoints)
    return found


def saves_table(games: list, found: dict) -> str:
    """One row per game: its base result and, per save frame, `frame bytes/continued`."""
    rows = [("game", "base", "save 1", "save 2", "save 3")]
    good = 0
    for g in games:
        got = found.get(g.name)
        if got is None:
            rows.append((g.name, "not run", "", "", ""))
            continue
        base, saves = got
        cells = [f"{n} {b}/{c}" for n, b, c in saves]
        good += base == "ok" and len(saves) == 3 and all(b == c == "ok" for _, b, c in saves)
        rows.append((g.name, base, *cells, *[""] * (3 - len(cells))))
    widths = [max(len(r[i]) for r in rows) for i in range(5)]
    body = "\n".join("  ".join(c.ljust(w) for c, w in zip(r, widths)).rstrip() for r in rows)
    return f"{body}\n{good} of {len(games)} games: all three saves equal after a load and the continued game matches"


def saves(args) -> int:
    """Runs the save-and-continue test on the recorded games and tabulates it."""
    games = select(args)
    if args.from_log:
        print(saves_table(games, parse_saves(pathlib.Path(args.from_log).read_text())))
        return 0
    log = pathlib.Path(args.log or ROOT / "target/saves.log")
    log.parent.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, ZH_GEN_SAVES=",".join(g.name for g in games),
               ZH_LONG_CRC_JOBS=str(args.jobs))
    with log.open("w") as out:
        done = subprocess.run(
            ["cargo", "test", "--release", "-p", "zh_logic", "--test", "golden_game_crc_long",
             "generated_games_save_and_continue", "--", "--nocapture"],
            cwd=ROOT, env=env, stdout=subprocess.DEVNULL, stderr=out)
    print(saves_table(games, parse_saves(log.read_text())))
    return 0 if done.returncode == 0 else 1


def triage_replays(scratch: pathlib.Path, games: list[Game]) -> list[pathlib.Path]:
    """Writes the recorded games' replays where `crc_diff.py` and `gen_game_crc.py` find
    them (the stock run's home, under `scratch`); returns their paths."""
    home = scratch / "stock/home"
    found = []
    for game in games:
        if not game_file(game).is_file():
            print(f"skipped: {game.name} is not recorded", file=sys.stderr)
            continue
        write_replay(home, game)
        found.append(home / REPLAYS_UNDER_HOME / f"{game.name}.rep")
    return found


def triage_command(games: list[Game], scratch: pathlib.Path, jobs: int, replays: list[pathlib.Path]) -> list[str]:
    return [sys.executable, str(ROOT / "scripts/crc_diff.py"), "--scratch", str(scratch),
            "--golden", str(OUT_DIR), "--jobs", str(jobs), *map(str, replays)]


def triage(args) -> int:
    scratch = pathlib.Path(args.scratch).resolve()
    replays = triage_replays(scratch, select(args))
    if not replays:
        raise SystemExit("no recorded game selected")
    return subprocess.run(triage_command([], scratch, args.jobs, replays)).returncode


def sides(game: Game) -> str:
    """The computer players' factions and difficulties, such as `GLA/H,ChinaTankGeneral/E`."""
    names = dict(FACTIONS)
    found = [s.split(",") for s in game.slots.split(":") if s.startswith("C")]
    return ",".join(f"{names[int(e[2])]}/{e[0][1]}" for e in found)


def table(games: list[Game], found: dict) -> str:
    head = ("game", "map", "players", "frames", "sides", "result")
    rows = [head]
    for g in games:
        path = game_file(g)
        if not path.exists():
            rows.append((g.name, g.map, str(g.players), "-", sides(g), "not recorded"))
            continue
        info = json.loads(path.read_text())
        last = info["frames"][-1].split()[1]
        got = found.get(g.name)
        if got is None:
            result = "not run"
        else:
            _, fields, through, last, equal, total, gaps, why = got
            differing = {f.split("=")[0]: int(f.split("=")[1])
                         for f in fields.split() if not f.endswith("=-")}
            if not differing and not why:
                # Reaching a hidden gap (refused re-entrant call, constant AI seam)
                # is not a match, whatever the CRCs say.
                result = f"gaps reached: {gaps}" if gaps else "match"
            else:
                # The sections that differ at the first checkpoint that differs.
                first = min(differing.values(), default=None)
                early = ",".join(k for k, v in differing.items() if v == first
                                 and k not in ("total", "plain_total"))
                result = f"first difference at frame {first} ({early})"
                if why:
                    result += f"; stopped: {why}"
                if gaps:
                    result += f"; gaps reached: {gaps}"
        rows.append((g.name, g.map, str(g.players), last, sides(g), result))
    widths = [max(len(r[i]) for r in rows) for i in range(6)]
    return "\n".join("  ".join(c.ljust(w) for c, w in zip(r, widths)).rstrip() for r in rows)


# The map table ------------------------------------------------------------------------

def refpack(s: bytes) -> bytes:
    kind = (s[0] << 8) | s[1]
    size = 4 if kind & 0x8000 else 3
    pos = 2 + (size if kind & 0x100 else 0) + size
    out = bytearray()
    while True:
        f = s[pos]
        pos += 1
        if not f & 0x80:
            lit = f & 3
            dist = ((f & 0x60) << 3) + s[pos] + 1
            length = ((f & 0x1C) >> 2) + 3
            pos += 1
        elif not f & 0x40:
            lit = s[pos] >> 6
            dist = ((s[pos] & 0x3F) << 8) + s[pos + 1] + 1
            length = (f & 0x3F) + 4
            pos += 2
        elif not f & 0x20:
            lit = f & 3
            dist = (((f & 0x10) >> 4) << 16) + (s[pos] << 8) + s[pos + 1] + 1
            length = (((f & 0x0C) >> 2) << 8) + s[pos + 2] + 5
            pos += 3
        else:
            block = ((f & 0x1F) << 2) + 4
            if block <= 112:
                out += s[pos:pos + block]
                pos += block
                continue
            out += s[pos:pos + (f & 3)]
            return bytes(out)
        out += s[pos:pos + lit]
        pos += lit
        for _ in range(length):
            out.append(out[-dist])


def retail_maps() -> dict[str, int]:
    """Map name (lower case) to its start positions, from `MapsZH.big`: the maps with
    two or more `Player_N_Start` waypoints."""
    import gen_game_start as start
    data = (start.ASSETS / "MapsZH.big").read_bytes()
    count = struct.unpack(">I", data[8:12])[0]
    pos, found = 16, {}
    for _ in range(count):
        offset, size = struct.unpack(">II", data[pos:pos + 8])
        end = data.index(b"\0", pos + 8)
        name = data[pos + 8:end].decode("latin1")
        pos = end + 1
        if not name.lower().endswith(".map"):
            continue
        raw = refpack(data[offset + 8:offset + size])
        starts = {int(n) for n in re.findall(rb"Player_(\d+)_Start", raw)}
        short = name.split("\\")[1].lower()
        # The campaign maps (`md_`) have waypoints of their own and are not skirmish maps.
        if len(starts) >= 2 and not short.startswith("md_"):
            found[short] = len(starts)
    return found


# Self-test ---------------------------------------------------------------------------

def self_test() -> None:
    first, again = make_games(60, 7), make_games(60, 7)
    assert [g.options for g in first] == [g.options for g in again], "same seed, same games"
    assert [g.options for g in make_games(5, 7)] == [g.options for g in first[:5]], "prefix"
    assert [g.options for g in make_games(10, 8)] != [g.options for g in first[:10]]
    seen_templates, seen_maps = set(), set()
    pattern = re.compile(
        r"^US=1;M=07maps/([^;]+);MC=0;MS=0;SD=(\d+);C=100;SR=0;SC=(\d+);O=N;S=(.*);$")
    for g in first:
        m = pattern.match(g.options)
        assert m, g.options
        assert m.group(1) in MAPS and int(m.group(2)) > 0
        slots = m.group(4).split(":")
        assert slots.pop() == "" and len(slots) == 8, g.options
        human = slots[0].split(",")
        assert human[0].startswith("H") and human[3] == "TT" and len(human) == 9, slots[0]
        assert (int(human[5]) == OBSERVER) != g.human, slots[0]
        computers = [s.split(",") for s in slots[1:] if s != "X"]
        playing = len(computers) + (1 if g.human else 0)
        assert 2 <= playing <= min(8, MAPS[g.map]) == min(8, MAPS[m.group(1)]), g.options
        assert g.players == playing
        for entry in computers:
            assert len(entry) == 5 and entry[0] in ("CE", "CM", "CH"), entry
            assert 2 <= int(entry[2]) <= 13, entry  # never random, observer or boss
            seen_templates.add(int(entry[2]))
        starts = [int(e[3]) for e in computers if int(e[3]) >= 0]
        assert len(starts) == len(set(starts)) and all(s < MAPS[g.map] for s in starts)
        colors = [int(e[1]) for e in computers if int(e[1]) >= 0]
        assert len(colors) == len(set(colors))
        assert all(s == "X" for s in slots[1 + len(computers):])
        seen_maps.add(g.map)
    assert seen_templates == {n for n, _ in FACTIONS}, seen_templates
    assert len(seen_maps) >= 40
    assert sum(g.human for g in first) < len(first) // 2, "most games are computer-only"
    # The replay patch.
    base = bytes(14) + struct.pack("<I", 100) + b"body" + struct.pack("<IIIB", 100, 27, 2, 0)
    longer = extend_replay(base, 5000)
    assert struct.unpack_from("<I", longer, 14)[0] == 5000
    assert longer.endswith(struct.pack("<IIIB", 5000, 27, 2, 0)) and b"body" in longer
    try:
        extend_replay(base + b"x", 5000)
    except SystemExit:
        pass
    else:
        raise AssertionError("a replay with another ending must be refused")
    assert Rng(1).next() == 0x910A2DEC89025CC1, "splitmix64"
    # The test's report line: the optional gaps and stopped parts.
    base_line = "long crc g1_000.rep total=- ai=-; through 900 of 900, 9 of 9 checkpoints equal"
    plain = LONG_LINE.search(base_line).groups()
    assert plain[6] is None and plain[7] is None
    both = LONG_LINE.search(base_line + "; gaps: 2 onDamage/Mx1,seam:find_pathx4; stopped: x").groups()
    assert both[6] == "2 onDamage/Mx1,seam:find_pathx4" and both[7] == "x", both
    only = LONG_LINE.search(base_line + "; gaps: 1 seam:find_pathx4").groups()
    assert only[6] == "1 seam:find_pathx4" and only[7] is None, only
    # `triage`: replays go where the stock run's home looks for them, and crc_diff gets
    # them by path with the recorded digests (no engine and no retail data needed).
    import tempfile
    import types
    import gen_game_start as start
    assert start.REPLAYS.relative_to(pathlib.Path.home()) == REPLAYS_UNDER_HOME
    scratch = pathlib.Path(tempfile.gettempdir()) / "triage"
    path = scratch / "stock/home" / REPLAYS_UNDER_HOME / "g1_000.rep"
    command = triage_command([], scratch, 3, [path])
    assert pathlib.PurePath(command[1]).parts[-2:] == ("scripts", "crc_diff.py"), command
    assert command[command.index("--golden") + 1] == str(OUT_DIR)
    assert command[command.index("--jobs") + 1] == "3" and command[-1] == str(path)
    unrecorded = types.SimpleNamespace(name="no_such_game")
    assert triage_replays(scratch, [unrecorded]) == [], "an unrecorded game has no replay"
    log = ("saves g1_000.rep base=ok 11200:ok:ok 22500:CHUNK_Players@264/15691vs15883:differs@23000 33700:ok:ok\n"
           "saves g1_001.rep base=differs@900\nnoise\n")
    parsed = parse_saves(log)
    assert parsed["g1_000"][1][1] == ("22500", "CHUNK_Players@264/15691vs15883", "differs@23000"), parsed
    assert parsed["g1_001"] == ("differs@900", [])
    table_text = saves_table([types.SimpleNamespace(name=n) for n in ("g1_000", "g1_001", "g1_002")], parsed)
    assert "0 of 3 games" in table_text and "not run" in table_text, table_text
    print("gen_games self-test: ok")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    sub = parser.add_subparsers(dest="command", required=True)
    for name in ("list", "record", "compare", "saves", "triage"):
        p = sub.add_parser(name)
        p.add_argument("--count", type=int, required=True)
        p.add_argument("--seed", type=int, required=True)
        p.add_argument("--only", help="comma-separated game names")
        if name == "record":
            p.add_argument("scratch")
        if name != "list":
            p.add_argument("--jobs", type=int, default=1)
        if name == "triage":
            p.add_argument("--scratch", default=str(ROOT / "target/triage"))
        if name in ("compare", "saves"):
            p.add_argument("--log", help="write the test's whole output to this file")
        if name == "saves":
            p.add_argument("--from-log", help="only tabulate this log of an earlier run")
    maps = sub.add_parser("maps")
    maps.add_argument("--check", action="store_true")
    sub.add_parser("self-test")
    args = parser.parse_args()
    if args.command == "self-test":
        self_test()
    elif args.command == "list":
        for g in select(args):
            print(g.name, g.map, f"players={g.players}", f"human={'plays' if g.human else 'observes'}",
                  f"end={g.end_frame or BASE_END}", g.options)
    elif args.command == "record":
        return record(args)
    elif args.command == "compare":
        return compare(args)
    elif args.command == "saves":
        return saves(args)
    elif args.command == "triage":
        return triage(args)
    elif args.command == "maps":
        found = retail_maps()
        if args.check:
            assert found == MAPS, {k: (found.get(k), MAPS.get(k)) for k in set(found) | set(MAPS)
                                   if found.get(k) != MAPS.get(k)}
            print("maps: table matches MapsZH.big")
        else:
            print(json.dumps(found, indent=1, sort_keys=True))
    return 0


if __name__ == "__main__":
    sys.exit(main())
