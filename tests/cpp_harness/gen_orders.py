#!/usr/bin/env python3
"""Makes test games in which the human player gives scripted orders (`env:local-full`).

Step 5 of `docs/ROI_PLAN.md`. The games of `gen_games.py` are mostly computer-only, so
the human-command paths are checked only by the six recorded games. Here the human slot
plays a chosen faction and its orders are written into the replay:

1. A stock run of the game start (`gen_game_start.py`'s dumper with `ZH_DUMP_ORDERS=1`)
   lists the human's starting objects and ids, their command buttons and special powers,
   what the structures they can build will train, and the garrisonable buildings.
2. The first orders (frames up to `PHASE[1]`) are written; a stock run to `PROBE[1]`
   (`gen_game_crc.cpp` with `ZH_WHO=only`: object owners and holders, no hashing) finds
   the ids of what they made. The second orders use those ids, and so on.
3. The stock engine records the game's digests as `gen_games.py record` does
   (`ZH_WHO=1` adds the owner rows) and the rows show whether each order took effect.

The message shapes (argument types and their order) are those of the six recordings in
the corpus (`MSG_CREATE_SELECTED_GROUP`, `MSG_DOZER_CONSTRUCT`, `MSG_QUEUE_UNIT_CREATE`,
`MSG_SET_RALLY_POINT`, `MSG_ENTER`, `MSG_DO_ATTACK_OBJECT`,
`MSG_DO_SPECIAL_POWER_AT_LOCATION`, `MSG_PURCHASE_SCIENCE`) or, for the messages they do
not hold, those `GameLogicDispatch.cpp` reads (`MSG_DO_ATTACKMOVETO`: a location;
`MSG_SELL` and `MSG_SELECT_TEAMn`: none; `MSG_CREATE_TEAMn`: object ids). The replay
keeps the base replay's camera, retaliation and CRC messages and drops its human orders.

A game file is `docs/golden_vectors/generated_orders/<game>.json`: the rows of
`gen_games.py`, plus the script, the orders (enough to rebuild the replay with no stock
run: `compare` does) and the effects found. Nothing else is kept.

usage: gen_orders.py list    --count N --seed S
       gen_orders.py record  --count N --seed S <scratch dir> [--only a,b]
       gen_orders.py compare --count N --seed S [--only a,b] [--jobs J] [--scratch DIR]
       gen_orders.py effects --count N --seed S [--only a,b]   (the recorded effect table)
       gen_orders.py self-test

The stock engine always runs one game at a time, `-headless` with the dummy SDL drivers.
"""

from __future__ import annotations

import argparse
import json
import math
import os
import re
import pathlib
import struct
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import gen_games as gg  # noqa: E402

ROOT = HERE.parents[1]
OUT_DIR = ROOT / "docs/golden_vectors/generated_orders"
END = gg.BASE_END

# Message types (`GameMessage::Type`) and argument kinds (`GameMessageArgumentDataType`).
MSG = {
    "clear_game_data": 27, "create_selected_group": 1001, "destroy_selected_group": 1003,
    "create_team0": 1006, "select_team0": 1016, "do_special_power": 1040,
    "do_special_power_at_location": 1041, "do_special_power_at_object": 1042,
    "set_rally_point": 1043, "purchase_science": 1044, "queue_unit_create": 1047,
    "dozer_construct": 1049, "sell": 1052, "do_attack_object": 1059, "enter": 1066,
    "do_moveto": 1068, "do_attackmoveto": 1069,
}
# Kept from the base replay: the retaliation switch, the camera and the CRC messages.
KEPT = {1092, 1095, 1097}
INTEGER, REAL, BOOLEAN, OBJECT, LOCATION = 0, 1, 2, 3, 6
SIZES = {0: 4, 1: 4, 2: 1, 3: 4, 4: 4, 5: 4, 6: 12, 7: 8, 8: 16, 9: 4}
INVALID_ANGLE = -100.0
NEED_TARGET_OBJECT, NEED_TARGET_ALLY, NEED_TARGET_POS = 0x3, 0x4, 0x20
GUI_DOZER_CONSTRUCT, GUI_UNIT_BUILD = 1, 3

# When each phase's orders start; the stock run that finds their results stops at the
# probe frame.
PHASE = {1: 30, 2: 2800, 3: 4600}
PROBE = {1: 2700, 2: 4500}
# Where the dozer puts the barracks, `(distance, degrees)` for `Start.spot`, in the order
# tried: a spot the dozer finds illegal to build on (o1_020, defcon6) makes no structure.
BARRACKS_SPOTS = [(210, -55), (210, -125), (260, -15), (170, -90), (290, -75)]
# Frames from the move order to the enter order when the garrison building is first
# walked to (`Plan.walk_to_garrison`).
GARRISON_WALK = 1200

# The order scripts: what each one orders. Every one runs over several maps, factions
# and seeds (`make_games`).
SCRIPTS = {
    "build": ["build"],
    "train": ["train"],
    "infantry": ["build", "infantry"],
    "garrison": ["build", "infantry", "garrison"],
    "attack_move": ["build", "infantry", "attack_move"],
    "attack_object": ["build", "infantry", "attack_object"],
    "power": ["power"],
    "groups": ["train", "groups"],
    "sell": ["build", "sell"],
    "combined": ["build", "train", "infantry", "garrison", "attack_move", "attack_object",
                 "power", "groups", "sell"],
}
SCRIPT_NAMES = list(SCRIPTS)
# What dying leaves behind: not something a special power made.
NOISE = re.compile(r"Hulk|Debris")
# The factions whose command center starts with a special power it can use: one whose
# science a rank 1 player can buy, or one that needs none (`SpecialPowerSpySatellite`).
# China, GLA and the toxin and demolition generals have neither, so the scripts that use
# a power deal the human's faction from these.
POWERED = {"America", "AmericaSuperWeaponGeneral", "AmericaLaserGeneral",
           "AmericaAirForceGeneral", "ChinaTankGeneral", "ChinaInfantryGeneral",
           "ChinaNukeGeneral", "GLAStealthGeneral"}


# Games ---------------------------------------------------------------------------------

def make_games(count: int, seed: int) -> list[gg.Game]:
    """The first `count` games of `seed`: game `i` plays script `i mod 10`, the human a
    faction dealt from its own deck (`POWERED` for the scripts that use a power), against one to three easy or medium computers."""
    rng = gg.Rng(seed * 0x10001 + 0x0DE5)
    maps = gg.Deck(rng, sorted(gg.MAPS))
    factions = gg.Deck(rng, [number for number, _ in gg.FACTIONS])
    humans = gg.Deck(rng, [number for number, _ in gg.FACTIONS])
    powered = gg.Deck(rng, [number for number, name in gg.FACTIONS if name in POWERED])
    games = []
    for index in range(count):
        script = SCRIPT_NAMES[index % len(SCRIPT_NAMES)]
        map_name = maps.deal()
        starts = min(gg.MAPS[map_name], 4)
        players = 2 + rng.below(starts - 1)
        engine_seed = 1 + rng.below(2_000_000_000)
        cash = rng.pick([10000, 20000, 50000])
        faction = (powered if "power" in SCRIPTS[script] else humans).deal()
        slots = [f"Hprobe,0,0,TT,-1,{faction},-1,-1,1"]
        for _ in range(players - 1):
            slots.append(f"C{rng.pick('EM')},-1,{factions.deal()},-1,-1")
        slots += ["X"] * (8 - len(slots))
        games.append(gg.Game(f"o{seed}_{index:03d}", map_name, engine_seed, cash,
                             ":".join(slots) + ":", END, players, True, script))
    return games


def human_faction(game: gg.Game) -> str:
    return dict(gg.FACTIONS)[int(game.slots.split(":")[0].split(",")[5])]


# Orders and the replay ----------------------------------------------------------------

def order(frame: int, kind: str, player: int, *args) -> str:
    """One order as text: `<frame> <type> <player> <args>`, each argument `i<int>`,
    `r<real>`, `b<0|1>`, `o<id>` or `L<x>,<y>,<z>`. Reals are written so that they read
    back to the same 32-bit value."""
    words = [str(frame), str(MSG[kind]), str(player)]
    for arg in args:
        tag, value = arg
        if tag == "L":
            words.append("L" + ",".join(f"{struct.unpack('<f', struct.pack('<f', v))[0]:g}"
                                        for v in value))
        elif tag == "r":
            words.append(f"r{struct.unpack('<f', struct.pack('<f', value))[0]:g}")
        else:
            words.append(f"{tag}{int(value)}")
    return " ".join(words)


def encode(text: str) -> tuple[int, bytes]:
    """`(frame, bytes)` of one order: frame, type, player, the argument-kind runs and the
    arguments, as `RecorderClass::writeArgument` writes them."""
    words = text.split()
    frame, kind, player = int(words[0]), int(words[1]), int(words[2])
    args = []
    for word in words[3:]:
        tag, rest = word[0], word[1:]
        if tag == "i":
            args.append((INTEGER, struct.pack("<i", int(rest))))
        elif tag == "r":
            args.append((REAL, struct.pack("<f", float(rest))))
        elif tag == "b":
            args.append((BOOLEAN, bytes([int(rest)])))
        elif tag == "o":
            args.append((OBJECT, struct.pack("<I", int(rest))))
        elif tag == "L":
            args.append((LOCATION, struct.pack("<fff", *map(float, rest.split(",")))))
        else:
            raise ValueError(f"bad argument {word!r}")
    runs: list[list[int]] = []
    for kind_of, _ in args:
        if runs and runs[-1][0] == kind_of:
            runs[-1][1] += 1
        else:
            runs.append([kind_of, 1])
    body = struct.pack("<IiIB", frame, kind, player, len(runs))
    body += b"".join(bytes(r) for r in runs) + b"".join(data for _, data in args)
    return frame, body


def split_commands(data: bytes) -> tuple[bytes, list[tuple[int, int, bytes]]]:
    """The header (through the four playback words) and `(frame, type, bytes)` of each
    command of a replay."""
    at = data.index(b"\0", data.index(b"US=1;M=")) + 1
    at = data.index(b"\0", at) + 1 + 16
    header, commands = data[:at], []
    while at < len(data):
        frame, kind, _player, count = struct.unpack_from("<IiIB", data, at)
        start = at
        at += 13
        runs = [(data[at + 2 * i], data[at + 2 * i + 1]) for i in range(count)]
        at += 2 * count
        for kind_of, n in runs:
            at += n * (2 if kind_of == 10 else SIZES[kind_of])
        commands.append((frame, kind, data[start:at]))
    return header, commands


def build_replay(base: bytes, options: str, orders: list[str], end: int = END) -> bytes:
    """The base replay with `options`, its own human orders dropped, `orders` added and
    its end (`MSG_CLEAR_GAME_DATA` and the header's frame count) at `end`."""
    start = base.index(b"US=1;M=")
    data = base[:start] + options.encode() + base[base.index(b"\0", start):]
    header, commands = split_commands(data)
    kept = [(f, i, b) for i, (f, kind, b) in enumerate(commands) if kind in KEPT and f < end]
    added = [(f, len(commands) + i, b) for i, (f, b) in enumerate(map(encode, orders))]
    body = b"".join(b for _, _, b in sorted(kept + added))
    tail = struct.pack("<IIIB", end, MSG["clear_game_data"], 2, 0)
    patched = bytearray(header + body + tail)
    struct.pack_into("<I", patched, 14, end)
    return bytes(patched)


def base_replay() -> bytes:
    import gen_game_start as start
    return (start.REPLAYS / gg.BASE_REPLAY).read_bytes()


def write_replay(home: pathlib.Path, game: gg.Game, orders: list[str],
                 options: str | None = None) -> pathlib.Path:
    path = home / gg.REPLAYS_UNDER_HOME / f"{game.name}.rep"
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(build_replay(base_replay(), options or game.options, orders))
    return path


# What the start dump lists ------------------------------------------------------------

def real(bits: str) -> float:
    return struct.unpack("<f", struct.pack("<I", int(bits, 16)))[0]


class Start:
    """The rows of a start dump that the orders need."""

    def __init__(self, text: str) -> None:
        self.players, self.objects = {}, {}
        self.buttons, self.makes, self.powers, self.garrisons = [], [], [], []
        self.human = None
        for line in text.splitlines():
            c = line.split("\t")
            if c[0] == "player":
                self.players[int(c[1])] = c[2]
            elif c[0] == "obj":
                self.objects[int(c[1])] = (c[2], int(c[5]), real(c[6]), real(c[7]), real(c[8]))
            elif c[0] == "button":
                self.buttons.append((int(c[1]), int(c[2]), int(c[3]), c[4], int(c[5]),
                                     int(c[6]), int(c[7]), c[8], int(c[9]), int(c[10])))
            elif c[0] == "makes":
                self.makes.append((c[1], int(c[2]), c[3], int(c[4]), int(c[5])))
            elif c[0] == "power":
                self.powers.append((int(c[1]), c[2], int(c[3]), c[4], int(c[5]), int(c[6]),
                                    int(c[7]), int(c[8])))
            elif c[0] == "garrison":
                self.garrisons.append((int(c[1]), c[2], int(c[3]), int(c[4]),
                                       float(c[5]), float(c[6])))
        self.human = next(i for i, n in self.players.items() if n == "player0")
        slots = {i for i, n in self.players.items() if n.startswith("player")}
        self.enemies = slots - {self.human}
        own = [b for b in self.buttons]
        self.dozer = next(b[0] for b in own if b[2] == GUI_DOZER_CONSTRUCT)
        self.cc = next(b[0] for b in own if b[2] == GUI_UNIT_BUILD)
        self.worker = next(b for b in own if b[0] == self.cc and b[2] == GUI_UNIT_BUILD)
        built = [b for b in own if b[0] == self.dozer and b[2] == GUI_DOZER_CONSTRUCT]
        self.barracks = next(b for b in built if b[3].endswith("Barracks"))
        second = ([b for b in built if b[3].endswith("PowerPlant")]
                  or [b for b in built if b[3].endswith("SupplyStash")]
                  or [b for b in built if b[6] and b is not self.barracks
                      and not b[3].endswith("CommandCenter")])
        self.second = second[0]
        trained = sorted((m for m in self.makes if m[0] == self.barracks[3]),
                         key=lambda m: (m[4], m[1]))
        self.infantry = trained[0] if trained else None
        ccs = [(i, o) for i, o in self.objects.items()
               if o[1] in self.enemies and o[0].endswith("CommandCenter")]
        here = self.pos(self.cc)
        self.target = min(ccs, key=lambda e: dist(here, e[1][2:4]))[0] if ccs else None
        away = [o[2:4] for _, o in ccs] or [(here[0] + 1, here[1])]
        cx = sum(p[0] for p in away) / len(away)
        cy = sum(p[1] for p in away) / len(away)
        length = dist(here, (cx, cy)) or 1.0
        self.dir = ((cx - here[0]) / length, (cy - here[1]) / length)
        civilian = [g for g in self.garrisons if g[2] not in slots]
        self.garrison = min(civilian, key=lambda g: dist(here, g[4:6])) if civilian else None
        # A power whose science can be bought now, else one that needs no science.
        self.power = next((p for p in self.powers if p[0] == self.cc and p[6] == 1),
                          next((p for p in self.powers if p[0] == self.cc and p[3] == "-"),
                               None))

    def pos(self, ident: int) -> tuple[float, float]:
        return self.objects[ident][2:4]

    def z(self) -> float:
        return round(self.objects[self.cc][4])

    def spot(self, distance: float, degrees: float) -> tuple[float, float, float]:
        """A point `distance` from the command center, `degrees` off the way to the
        enemies, in whole units."""
        x, y = self.pos(self.cc)
        a = math.radians(degrees)
        dx = self.dir[0] * math.cos(a) - self.dir[1] * math.sin(a)
        dy = self.dir[0] * math.sin(a) + self.dir[1] * math.cos(a)
        return (float(round(x + distance * dx)), float(round(y + distance * dy)), self.z())


def dist(a, b) -> float:
    return math.hypot(a[0] - b[0], a[1] - b[1])


# What a probe run lists: `.who` rows ---------------------------------------------------

def read_who(path: pathlib.Path) -> dict[int, tuple]:
    rows = {}
    for line in path.read_text(errors="replace").splitlines():
        c = line.split("\t")
        rows[int(c[0])] = (c[1], int(c[2]), int(c[3]), int(c[4]), int(c[5]),
                           float(c[6]), float(c[7]))
    return rows


def who_frames(out: pathlib.Path) -> dict[int, dict[int, tuple]]:
    return {int(p.stem[1:]): read_who(p) for p in sorted(out.glob("f*.who"))}


def owned(rows: dict[int, tuple], player: int, template: str) -> list[int]:
    return [i for i, r in rows.items() if r[1] == player and r[0] == template]


# The orders of each phase --------------------------------------------------------------

class Plan:
    """The orders of one game, written phase by phase as the probes find ids."""

    def __init__(self, game: gg.Game, start: Start) -> None:
        self.game, self.s, self.p = game, start, start.human
        self.wants = set(SCRIPTS[game.spec])
        self.orders: list[str] = []
        self.notes: dict[str, str] = {}
        self.facts: dict = {}
        self.barracks_order: int | None = None  # index in `orders`
        self.garrison_order: int | None = None  # index in `orders`
        self.garrison_walked = False
        self.barracks_tries = 0

    def add(self, frame: int, kind: str, *args) -> None:
        self.orders.append(order(frame, kind, self.p, *args))

    def select(self, frame: int, ids) -> None:
        self.add(frame, "create_selected_group", ("b", 1), *[("o", i) for i in ids])

    def phase1(self) -> None:
        s, f = self.s, PHASE[1]
        if "build" in self.wants or "sell" in self.wants:
            second, barracks = s.second, s.barracks
            self.facts["second"], self.facts["barracks"] = second[3], barracks[3]
            self.select(f, [s.dozer])
            self.add(f + 1, "dozer_construct", ("i", second[4]), ("L", s.spot(200, 55)),
                     ("r", 0.0))
            # A dozer given a new structure leaves the first one unfinished: the
            # second order waits until the slowest first structure is done (frame 900
            # left the tank general's power plant half built).
            self.select(f + 1500, [s.dozer])
            self.barracks_order = len(self.orders)
            self.add(f + 1501, "dozer_construct", ("i", barracks[4]),
                     ("L", s.spot(*BARRACKS_SPOTS[0])), ("r", 0.0))
        if "train" in self.wants:
            self.facts["worker"] = s.worker[3]
            rally = s.spot(160, 0)
            self.facts["cc_rally"] = rally[:2]
            self.select(f + 30, [s.cc])
            self.add(f + 31, "queue_unit_create", ("i", s.worker[4]), ("i", 1))
            self.add(f + 32, "queue_unit_create", ("i", s.worker[4]), ("i", 2))
            self.add(f + 33, "set_rally_point", ("o", s.cc), ("L", rally))
        if "power" in self.wants:
            if s.power is None:
                self.notes["power"] = "no power to purchase"
            else:
                self.facts["power"] = s.power[1]
                if s.power[3] != "-":
                    self.add(f + 60, "purchase_science", ("i", s.power[4]))

    def move_barracks(self, rows: dict[int, tuple]) -> bool:
        """After the first probe: when the barracks was ordered but never appeared (the
        dozer finds the spot illegal to build on and drops the order), moves it to the
        next spot of `BARRACKS_SPOTS` and says so; the probe is then run again."""
        if self.barracks_order is None or owned(rows, self.p, self.s.barracks[3]):
            return False
        self.barracks_tries += 1
        if self.barracks_tries >= len(BARRACKS_SPOTS):
            return False
        frame = int(self.orders[self.barracks_order].split()[0])
        spot = self.s.spot(*BARRACKS_SPOTS[self.barracks_tries])
        self.orders[self.barracks_order] = order(
            frame, "dozer_construct", self.p, ("i", self.s.barracks[4]), ("L", spot), ("r", 0.0))
        return True

    def walk_to_garrison(self) -> bool:
        """After a record in which the squad never entered: the building was in the
        shroud for the human (`ActionManager::canEnterObject` refuses a player's order
        then), so the squad first moves to it and is told to enter `GARRISON_WALK`
        frames later. Says whether the orders changed."""
        if self.garrison_order is None or self.garrison_walked:
            return False
        self.garrison_walked = True
        i, s = self.garrison_order, self.s
        frame = int(self.orders[i].split()[0])
        building = next(g for g in s.garrisons if g[0] == self.facts["building"])
        squad = self.facts["garrison"]
        walk = [order(frame, "do_moveto", self.p, ("L", (*building[4:6], s.z())))]
        self.orders[i:i + 1] = walk
        self.select(frame + GARRISON_WALK - 1, squad)
        self.add(frame + GARRISON_WALK, "enter", ("o", 0), ("o", building[0]))
        self.orders.sort(key=lambda o: int(o.split()[0]))
        return True

    def phase2(self, rows: dict[int, tuple]) -> None:
        s, f = self.s, PHASE[2]
        barracks = owned(rows, self.p, s.barracks[3])
        second = owned(rows, self.p, s.second[3])
        self.facts["barracks_id"] = barracks[0] if barracks else 0
        self.facts["second_id"] = second[0] if second else 0
        if "infantry" in self.wants:
            if not barracks or s.infantry is None:
                self.notes["infantry"] = "no barracks" if not barracks else "nothing to train"
            else:
                self.facts["infantry"] = s.infantry[2]
                count = 6 if self.game.spec == "combined" else 4
                rally = s.spot(330, -30)
                self.facts["rally"] = rally[:2]
                self.select(f, [barracks[0]])
                for n in range(count):
                    self.add(f + 1 + n, "queue_unit_create", ("i", s.infantry[3]), ("i", n + 1))
                self.add(f + 10, "set_rally_point", ("o", barracks[0]), ("L", rally))
        if "sell" in self.wants:
            if not second:
                self.notes["sell"] = "nothing built to sell"
            else:
                self.select(f + 200, [second[0]])
                self.add(f + 201, "sell")
        if "groups" in self.wants:
            workers = sorted(owned(rows, self.p, s.worker[3]))
            team = workers[:3]
            target = s.spot(420, 20)
            self.facts["group"], self.facts["group_target"] = team, target[:2]
            self.select(f + 100, team)
            self.add(f + 101, "create_team0", *[("o", i) for i in team])
            self.add(f + 120, "destroy_selected_group", ("b", 1))
            self.select(f + 130, [s.cc])
            self.add(f + 140, "select_team0")
            self.add(f + 141, "do_moveto", ("L", target))

    def phase3(self, rows: dict[int, tuple]) -> None:
        s, f = self.s, PHASE[3]
        men = sorted(owned(rows, self.p, self.facts.get("infantry", "")))
        self.facts["trained"] = men
        uses = [u for u in ("garrison", "attack_move", "attack_object") if u in self.wants]
        squads = {u: men[i::len(uses)] for i, u in enumerate(uses)} if uses else {}
        for use, squad in squads.items():
            if not squad:
                self.notes[use] = "no infantry"
                continue
            self.facts[use] = squad
            if use == "garrison":
                if s.garrison is None:
                    self.notes[use] = "no garrisonable building"
                    continue
                self.facts["building"] = s.garrison[0]
                self.select(f, squad)
                self.garrison_order = len(self.orders)
                self.add(f + 1, "enter", ("o", 0), ("o", s.garrison[0]))
            elif use == "attack_move":
                target = s.objects[s.target] if s.target else None
                if target is None:
                    self.notes[use] = "no enemy"
                    continue
                self.facts["attack_move_to"] = target[2:4]
                self.select(f + 50, squad)
                self.add(f + 51, "do_attackmoveto",
                         ("L", (float(round(target[2])), float(round(target[3])), s.z())))
            else:
                if s.target is None:
                    self.notes[use] = "no enemy"
                    continue
                self.facts["attack_target"] = s.target
                self.select(f + 100, squad)
                self.add(f + 101, "do_attack_object", ("o", s.target))
        if "power" in self.wants and s.power is not None:
            self.fire_power(rows)

    def fire_power(self, rows) -> None:
        s = self.s
        _, name, ident, *_ = s.power
        button = next((b for b in s.buttons if b[0] == s.cc and b[8] == ident), None)
        options = button[9] if button else NEED_TARGET_POS
        enemy = s.objects[s.target] if s.target else s.objects[s.cc]
        own = s.objects[s.cc]
        frames = [PHASE[3] + 400, PHASE[3] + 2400, PHASE[3] + 4400]
        self.facts["power_frames"] = frames
        for frame in frames:
            if options & NEED_TARGET_POS:
                where = own if options & NEED_TARGET_ALLY or "Repair" in name else enemy
                self.add(frame, "do_special_power_at_location", ("i", ident),
                         ("L", (float(round(where[2])), float(round(where[3])), s.z())),
                         ("r", INVALID_ANGLE), ("o", 0), ("i", options), ("o", s.cc))
            elif options & (NEED_TARGET_OBJECT | NEED_TARGET_ALLY):
                target = s.cc if options & NEED_TARGET_ALLY else (s.target or s.cc)
                self.add(frame, "do_special_power_at_object", ("i", ident), ("o", target),
                         ("i", options), ("o", s.cc))
            else:
                self.add(frame, "do_special_power", ("i", ident), ("i", options), ("o", s.cc))


def needs_probe(plan: Plan, phase: int) -> bool:
    w = plan.wants
    if phase == 1:
        # `build` alone probes too, to move a barracks the dozer could not place.
        return bool(w & {"build", "infantry", "sell", "groups"})
    return bool(w & {"garrison", "attack_move", "attack_object", "power"})


# Did the orders take effect? -------------------------------------------------------------

def effects(plan_facts: dict, wants: list[str], notes: dict, human: int,
            frames: dict[int, dict[int, tuple]]) -> dict[str, str]:
    """`ok`, or what was missing, for each thing the script ordered, from the `.who`
    rows of the recorded run."""
    out = {}
    later = sorted(frames)

    def ever(pred) -> int | None:
        return next((f for f in later if pred(frames[f])), None)

    for want in wants:
        if want in notes:
            out[want] = "not ordered: " + notes[want]
            continue
        if want == "build":
            got = []
            for key in ("second", "barracks"):
                name = plan_facts[key]
                f = ever(lambda r: any(v[1] == human and v[0] == name and v[4] for v in r.values()))
                got.append(f"{name.split('_')[-1]} built at {f}" if f else f"no {name}")
            out[want] = ("ok: " if all("built" in g for g in got) else "FAILED: ") + ", ".join(got)
        elif want == "train":
            name = plan_facts["worker"]
            first = len(owned(frames[later[0]], human, name)) if later else 0
            most = max((len(owned(frames[f], human, name)) for f in later), default=0)
            out[want] = f"{'ok' if most >= first + 2 else 'FAILED'}: {name} {first} -> {most}"
        elif want == "infantry":
            name = plan_facts["infantry"]
            seen = {i for f in later for i in owned(frames[f], human, name)}
            rally = plan_facts["rally"]
            near = ever(lambda r: any(r[i][0] == name and dist(r[i][5:7], rally) < 120
                                      for i in r if r[i][1] == human))
            out[want] = (f"{'ok' if len(seen) >= 4 else 'FAILED'}: {len(seen)} {name}; "
                         f"at the rally point {'at ' + str(near) if near else 'never'}")
        elif want == "garrison":
            b, squad = plan_facts["building"], set(plan_facts["garrison"])
            f = ever(lambda r: any(r.get(i, (0,) * 7)[2] == b for i in squad))
            held = max((frames[g].get(b, (0,) * 7)[3] for g in later), default=0)
            out[want] = f"ok: in building {b} at {f}, {held} held" if f else f"FAILED: never in {b}"
        elif want in ("attack_move", "attack_object"):
            squad = plan_facts[want]
            if want == "attack_move":
                to = plan_facts["attack_move_to"]
            else:
                t = plan_facts["attack_target"]
                at = next((frames[f][t] for f in later if t in frames[f]), None)
                to = at[5:7] if at else (0.0, 0.0)
            begin = next((f for f in later if f >= PHASE[3]), None)

            def mean(f):
                here = [frames[f][i] for i in squad if i in frames[f]]
                return sum(dist(r[5:7], to) for r in here) / len(here) if here else None

            start_d = mean(begin) if begin else None
            closest = min((d for d in (mean(f) for f in later if begin and f > begin)
                           if d is not None), default=None)
            gone = begin is not None and all(i not in frames[later[-1]] for i in squad)
            extra = ""
            if want == "attack_object" and plan_facts["attack_target"] not in frames[later[-1]]:
                extra = "; target destroyed"
            if start_d and closest is not None and closest < 0.6 * start_d:
                out[want] = f"ok: {start_d:.0f} -> {closest:.0f} from the target{extra}"
            elif gone:
                out[want] = f"ok: the squad was lost on the way{extra}"
            else:
                out[want] = f"FAILED: {start_d} -> {closest}"
        elif want == "power":
            known = {plan_facts.get(k) for k in ("worker", "infantry", "second", "barracks")}
            fired = plan_facts["power_frames"][0]
            before = next((frames[f] for f in reversed(later) if f < fired), {})
            new = sorted({r[0] for f in later if f >= fired for i, r in frames[f].items()
                          if r[1] == human and i not in before and r[0] not in known
                          and not NOISE.search(r[0])})
            out[want] = (f"ok: {plan_facts['power']} made {','.join(new)[:80]}" if new else
                         f"no new objects from {plan_facts['power']} (an effect without them)")
        elif want == "groups":
            team, to = plan_facts["group"], plan_facts["group_target"]
            f = ever(lambda r: team and all(i in r and dist(r[i][5:7], to) < 200 for i in team))
            out[want] = (f"ok: group of {len(team)} at the target at {f}" if f
                         else f"FAILED: group {team} never reached {to}")
        elif want == "sell":
            i = plan_facts["second_id"]
            seen = ever(lambda r: i in r)
            gone = next((f for f in later if seen is not None and f > seen and i not in frames[f]),
                        None)
            out[want] = f"ok: {i} sold, gone at {gone}" if gone else f"FAILED: {i} still there"
    return out


# Stock runs --------------------------------------------------------------------------------

class Stock:
    """The dumpers, built once, and the runs of one scratch directory."""

    def __init__(self, scratch: pathlib.Path) -> None:
        import gen_game_crc as crc
        import gen_game_start as start
        self.crc, self.start, self.scratch = crc, start, scratch
        scratch.mkdir(parents=True, exist_ok=True)
        self.home = scratch / "home"
        self.start_dylib = scratch / "zh_game_start.dylib"
        start.build_dylib(self.start_dylib)
        self.dylib, self.driver = scratch / "zh_game_crc.dylib", scratch / "zh_crc_driver.py"
        saved = start.SOURCE
        start.SOURCE = pathlib.Path(crc.__file__).resolve().with_suffix(".cpp")
        try:
            start.build_dylib(self.dylib)
        finally:
            start.SOURCE = saved
        self.driver.write_text(crc.DRIVER)

    def start_dump(self, game: gg.Game, orders: list[str]) -> Start:
        write_replay(self.home, game, orders)
        out = self.scratch / f"{game.name}.start.txt"
        os.environ["ZH_DUMP_ORDERS"] = "1"
        try:
            self.start.dump(self.start_dylib, f"{game.name}.rep", "end", out, self.home)
        finally:
            os.environ.pop("ZH_DUMP_ORDERS")
        return Start(out.read_text(errors="replace"))

    def probe(self, game: gg.Game, orders: list[str], stop: int) -> dict[int, tuple]:
        write_replay(self.home, game, orders)
        out = self.scratch / f"{game.name}.probe"
        env = self.crc.fresh_run(out, self.home)
        env["ZH_WHO"] = "only"
        self.crc.lldb_play(self.dylib, self.driver, f"{game.name}.rep", out, env,
                           f"zh_drive {stop}")
        frames = who_frames(out)
        if not frames:
            raise SystemExit(f"{game.name}: the probe to {stop} wrote nothing")
        return frames[max(frames)]

    def record(self, game: gg.Game, orders: list[str]):
        write_replay(self.home, game, orders)
        out = self.scratch / game.name
        replay = f"{game.name}.rep"
        os.environ["ZH_WHO"] = "1"
        try:
            stopped = self.crc.run_game(self.dylib, self.driver, replay, out, self.home,
                                        long=True, allow_short=True)
        finally:
            os.environ.pop("ZH_WHO")
        frames = sorted(int(p.stem[1:]) for p in out.glob("f*.txt"))
        rows = [f"{replay} {self.crc.frame_line(out, f, True)}" for f in frames]
        return rows, stopped, who_frames(out)


def game_file(game: gg.Game) -> pathlib.Path:
    return OUT_DIR / f"{game.name}.json"


def write_game_file(game: gg.Game, plan: Plan, rows: list[str], note: str,
                    found: dict[str, str]) -> None:
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    head = {
        "game": game.name, "map": game.map, "players": game.players, "human": "plays",
        "faction": human_faction(game), "script": game.spec, "engine_seed": game.seed,
        "end_frame": END, "options": game.options, "note": note,
    }
    lines = [f"  {json.dumps(k)}: {json.dumps(v)}," for k, v in head.items()]
    lines.append(f'  "orders": {json.dumps(plan.orders)},')
    lines.append(f'  "effects": {json.dumps(found)},')
    body = ",\n".join(f'    "{row}"' for row in rows)
    game_file(game).write_text("{\n" + "\n".join(lines) + '\n  "frames": [\n' + body + "\n  ]\n}\n")


def play(stock: Stock, game: gg.Game) -> str:
    plan = Plan(game, stock.start_dump(game, []))
    plan.phase1()
    if needs_probe(plan, 1):
        rows = stock.probe(game, plan.orders, PROBE[1])
        while plan.move_barracks(rows):
            rows = stock.probe(game, plan.orders, PROBE[1])
        plan.phase2(rows)
    if needs_probe(plan, 2):
        plan.phase3(stock.probe(game, plan.orders, PROBE[2]))
    rows, stopped, frames = stock.record(game, plan.orders)
    found = effects(plan.facts, SCRIPTS[game.spec], plan.notes, plan.s.human, frames)
    if found.get("garrison", "").startswith("FAILED") and plan.walk_to_garrison():
        rows, stopped, frames = stock.record(game, plan.orders)
        found = effects(plan.facts, SCRIPTS[game.spec], plan.notes, plan.s.human, frames)
    note = f"engine stopped at frame {stopped}" if stopped is not None else ""
    write_game_file(game, plan, rows, note, found)
    return effect_line(game, found, len(rows), note)


def effect_line(game: gg.Game, found: dict[str, str], checkpoints: int, note: str) -> str:
    words = "; ".join(f"{k} {v}" for k, v in found.items())
    return (f"{game.name} {game.spec:13} {human_faction(game):24} {game.map[:18]:18} "
            f"cp={checkpoints} {note} | {words}")


def select(args) -> list[gg.Game]:
    games = make_games(args.count, args.seed)
    if args.only:
        wanted = set(args.only.split(","))
        games = [g for g in games if g.name in wanted]
    return games


def record(args) -> int:
    stock = Stock(pathlib.Path(args.scratch).resolve())
    failed = 0
    for game in select(args):
        try:
            print(play(stock, game), flush=True)
        except BaseException as why:  # a failed game must not end the batch
            if isinstance(why, KeyboardInterrupt):
                raise
            failed += 1
            print(f"{game.name} FAILED: {why!r}"[:300], flush=True)
    return 1 if failed else 0


def show_effects(args) -> int:
    for game in select(args):
        path = game_file(game)
        if not path.is_file():
            print(f"{game.name} not recorded")
            continue
        data = json.loads(path.read_text())
        print(effect_line(game, data["effects"], len(data["frames"]), data["note"]))
    return 0


def compare(args) -> int:
    """Rebuilds the recorded games' replays from their orders and runs the port on them
    (`golden_game_crc_long.rs`, `ZH_GEN_DIR` and `ZH_GEN_REPLAYS`)."""
    games = [g for g in select(args) if game_file(g).is_file()]
    if not games:
        raise SystemExit("no recorded game selected")
    home = pathlib.Path(args.scratch).resolve() / "compare"
    folder = home / gg.REPLAYS_UNDER_HOME
    for game in games:
        # The file's own options and orders: the replay the stock engine played.
        recorded = json.loads(game_file(game).read_text())
        write_replay(home, game, recorded["orders"], recorded["options"])
    env = dict(os.environ, ZH_GEN_CRC=",".join(g.name for g in games),
               ZH_GEN_DIR=str(OUT_DIR), ZH_GEN_REPLAYS=str(folder),
               ZH_LONG_CRC_JOBS=str(args.jobs))
    done = subprocess.run(
        ["cargo", "test", "--release", "-p", "zh_logic", "--test", "golden_game_crc_long",
         "generated_games_are_reported", "--", "--nocapture"],
        cwd=ROOT, env=env, capture_output=True, text=True, errors="replace")
    found = {}
    if args.log:
        pathlib.Path(args.log).write_text(done.stderr)
    for line in done.stderr.splitlines():
        m = gg.LONG_LINE.search(line)
        if m:
            found[m.group(1).removesuffix(".rep")] = m.groups()
    gg.game_file = game_file  # the table reads this folder's files
    print(gg.table(games, found))
    if done.returncode != 0 and not found:
        sys.stderr.write(done.stderr[-3000:])
    return 0


# Self-test ------------------------------------------------------------------------------

def self_test() -> None:
    first, again = make_games(30, 5), make_games(30, 5)
    assert [g.options for g in first] == [g.options for g in again], "same seed, same games"
    assert [g.options for g in make_games(4, 5)] == [g.options for g in first[:4]], "prefix"
    assert [g.options for g in make_games(10, 6)] != [g.options for g in first[:10]]
    assert {g.spec for g in first} == set(SCRIPTS), "every script"
    assert len({g.map for g in first}) >= 20 and len({human_faction(g) for g in first}) == 12
    for g in first:
        slots = g.options.split(";S=")[1].rstrip(";").split(":")[:-1]
        assert len(slots) == 8 and slots[0].startswith("Hprobe,0,0,TT,-1,"), g.options
        assert 2 <= int(slots[0].split(",")[5]) <= 13, "the human plays a real faction"
        computers = [s for s in slots[1:] if s != "X"]
        assert len(computers) + 1 == g.players and all(s[:2] in ("CE", "CM") for s in computers)
    # Orders: text, then the bytes `ReplayReader` reads.
    text = order(31, "dozer_construct", 2, ("i", 1809), ("L", (1178.0, 665.5, 40.0)), ("r", 0.1))
    assert text == "31 1049 2 i1809 L1178,665.5,40 r0.1", text
    frame, data = encode(text)
    assert frame == 31 and data[:13] == struct.pack("<IiIB", 31, 1049, 2, 3)
    assert data[13:19] == bytes([0, 1, 6, 1, 1, 1]), data[13:19].hex()
    assert struct.unpack_from("<i3ff", data, 19) == (1809, 1178.0, 665.5, 40.0,
                                                     struct.unpack("<f", struct.pack("<f", 0.1))[0])
    _, group = encode(order(5, "create_selected_group", 3, ("b", 1), ("o", 7), ("o", 8)))
    assert group == struct.pack("<IiIB", 5, 1001, 3, 2) + bytes([2, 1, 3, 2, 1]) + \
        struct.pack("<II", 7, 8), group.hex()
    _, sell = encode(order(9, "sell", 2))
    assert sell == struct.pack("<IiIB", 9, 1052, 2, 0)
    # A replay: the base's kept messages stay, its human orders go, the orders come in
    # frame order and the end moves.
    head = b"GENREP" + bytes(8) + struct.pack("<I", 100) + b"US=1;M=x;\0" + b"0\0" + bytes(16)
    camera = struct.pack("<IiIB", 3, 1092, 2, 0)
    crc_msg = struct.pack("<IiIB", 50, 1095, 2, 1) + bytes([0, 1]) + struct.pack("<i", 7)
    human = struct.pack("<IiIB", 40, 1068, 2, 1) + bytes([6, 1]) + bytes(12)
    base = head + camera + human + crc_msg + struct.pack("<IiIB", 100, 27, 2, 0)
    built = build_replay(base, "US=1;M=y;", [text, order(50, "sell", 2)], end=200)
    _, commands = split_commands(built)
    assert [(f, k) for f, k, _ in commands] == [(3, 1092), (31, 1049), (50, 1095),
                                                 (50, 1052), (200, 27)], commands
    assert struct.unpack_from("<I", built, 14)[0] == 200 and b"US=1;M=y;\0" in built
    # The start dump and the plan made from it.
    rows = "\n".join([
        "player\t0\t\t\t0\t3\t0000\t0001", "player\t1\tPlyrCivilian\tCivilian\t0\t4\t0\t0",
        "player\t2\tplayer0\tAmerica\t0\t1\t0\t0", "player\t3\tplayer1\tChina\t0\t5\t0\t0",
        "obj\t10\tAmericaCommandCenter\t1\tteamplayer0\t2\t" + "\t".join(
            f"{struct.unpack('<I', struct.pack('<f', v))[0]:08x}" for v in (100.0, 100.0, 10.0, 0.0)),
        "obj\t11\tAmericaVehicleDozer\t1\tteamplayer0\t2\t" + "\t".join(
            f"{struct.unpack('<I', struct.pack('<f', v))[0]:08x}" for v in (150.0, 100.0, 10.0, 0.0)),
        "obj\t20\tChinaCommandCenter\t5\tteamplayer1\t3\t" + "\t".join(
            f"{struct.unpack('<I', struct.pack('<f', v))[0]:08x}" for v in (1100.0, 100.0, 10.0, 0.0)),
        "button\t11\t0\t1\tAmericaPowerPlant\t500\t800\t1\t-\t0\t0",
        "button\t11\t1\t1\tAmericaBarracks\t501\t500\t1\t-\t0\t0",
        "button\t10\t0\t3\tAmericaVehicleDozer\t502\t1000\t1\t-\t0\t0",
        "button\t10\t1\t21\t-\t0\t0\t0\tSpyDrone\t7\t672",
        "makes\tAmericaBarracks\t1\tAmericaInfantryMissileDefender\t504\t300",
        "makes\tAmericaBarracks\t0\tAmericaInfantryRanger\t503\t225",
        "power\t10\tSpyDrone\t7\tSCIENCE_SpyDrone\t33\t1\t1\t0",
        "garrison\t5\tShack\t1\t10\t400.0\t120.0", "garrison\t6\tShack\t1\t10\t900.0\t500.0",
    ])
    start = Start(rows)
    assert (start.human, start.dozer, start.cc, start.target) == (2, 11, 10, 20)
    assert start.barracks[3] == "AmericaBarracks" and start.second[3] == "AmericaPowerPlant"
    assert start.infantry[2] == "AmericaInfantryRanger" and start.garrison[0] == 5
    assert start.spot(200, 0) == (300.0, 100.0, 10.0) and start.power[1] == "SpyDrone"
    game = make_games(SCRIPT_NAMES.index("combined") + 1, 5)[-1]
    assert game.spec == "combined"
    plan = Plan(game, start)
    plan.phase1()
    assert needs_probe(plan, 1) and needs_probe(plan, 2)
    who = {10: ("AmericaCommandCenter", 2, 0, 0, 1, 100.0, 100.0),
           12: ("AmericaPowerPlant", 2, 0, 0, 1, 280.0, 250.0),
           13: ("AmericaBarracks", 2, 0, 0, 1, 280.0, -50.0),
           11: ("AmericaVehicleDozer", 2, 0, 0, 1, 150.0, 100.0),
           14: ("AmericaVehicleDozer", 2, 0, 0, 1, 160.0, 100.0)}
    assert not plan.move_barracks(who)
    lost = Plan(game, start)
    lost.phase1()
    before = lost.orders[lost.barracks_order]
    assert lost.move_barracks({k: v for k, v in who.items() if k != 13})
    after = lost.orders[lost.barracks_order]
    assert before.split()[:4] == after.split()[:4] and before != after, (before, after)
    assert after.split()[4] == "L" + ",".join(
        f"{v:g}" for v in start.spot(*BARRACKS_SPOTS[1])), after
    plan.phase2(who)
    who.update({30 + n: ("AmericaInfantryRanger", 2, 0, 0, 1, 380.0, -100.0) for n in range(6)})
    plan.phase3(who)
    kinds = {int(o.split()[1]) for o in plan.orders}
    for kind in ("dozer_construct", "queue_unit_create", "set_rally_point", "purchase_science",
                 "sell", "create_team0", "select_team0", "enter", "do_attackmoveto",
                 "do_attack_object", "do_special_power_at_location"):
        assert MSG[kind] in kinds, kind
    frames_in_order = [int(o.split()[0]) for o in plan.orders]
    assert all(f < END for f in frames_in_order)
    assert plan.facts["garrison"] == [30, 33] and plan.facts["building"] == 5
    count = len(plan.orders)
    assert plan.walk_to_garrison() and not plan.walk_to_garrison()
    walked = [o for o in plan.orders
              if o.split()[1] in ("1068", "1066") and int(o.split()[0]) >= PHASE[3]]
    assert len(plan.orders) == count + 2 and walked[0].split()[3] == "L400,120,10", walked
    assert int(walked[-1].split()[0]) - int(walked[0].split()[0]) == GARRISON_WALK, walked
    for text in plan.orders:
        encode(text)
    # Effects read from `.who` rows.
    late = dict(who)
    late.pop(12)
    late[30] = ("AmericaInfantryRanger", 2, 5, 0, 1, 400.0, 120.0)
    late[5] = ("Shack", 1, 0, 1, 1, 400.0, 120.0)
    late[40] = ("AmericaSpyDrone", 2, 0, 0, 1, 900.0, 100.0)
    late[15] = ("AmericaVehicleDozer", 2, 0, 0, 1, 170.0, 100.0)
    for i in plan.facts["group"]:
        late[i] = (late[i][0], 2, 0, 0, 1, *plan.facts["group_target"])
    for i in plan.facts["attack_move"] + plan.facts["attack_object"]:
        late[i] = ("AmericaInfantryRanger", 2, 0, 0, 1, 1050.0, 100.0)
    late[20] = ("ChinaCommandCenter", 3, 0, 0, 1, 1100.0, 100.0)
    early = {**who, 20: ("ChinaCommandCenter", 3, 0, 0, 1, 1100.0, 100.0)}
    found = effects(plan.facts, SCRIPTS["combined"], plan.notes, 2,
                    {100: {k: v for k, v in early.items() if k not in (14, 30, 31, 32, 33, 34, 35)},
                     PHASE[3]: early, 9000: late})
    bad = {k: v for k, v in found.items() if not v.startswith("ok")}
    assert not bad, bad
    print("gen_orders self-test: ok")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest="command", required=True)
    for name in ("list", "record", "compare", "effects"):
        p = sub.add_parser(name)
        p.add_argument("--count", type=int, required=True)
        p.add_argument("--seed", type=int, required=True)
        p.add_argument("--only", default="")
        if name == "record":
            p.add_argument("scratch")
        if name == "compare":
            p.add_argument("--jobs", type=int, default=2)
            p.add_argument("--scratch", default=str(ROOT / "target/orders"))
            p.add_argument("--log")
    sub.add_parser("self-test")
    args = parser.parse_args()
    if args.command == "self-test":
        self_test()
        return 0
    if args.command == "list":
        for g in select(args):
            print(f"{g.name} {g.spec:13} {human_faction(g):24} {gg.sides(g)} {g.map}")
        return 0
    if args.command == "record":
        return record(args)
    if args.command == "effects":
        return show_effects(args)
    return compare(args)


if __name__ == "__main__":
    sys.exit(main())
