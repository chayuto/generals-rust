#!/usr/bin/env python3
"""Lists the W3D models of the retail archives that hold particle emitters.

A W3D file is a flat run of chunks; a top-level `W3D_CHUNK_EMITTER` (0x500) is a particle
emitter render object (`vendor/GeneralsX/Core/Libraries/Source/WWVegas/WW3D2/w3d_file.h`,
`part_ldr.cpp`). Each model that has one is printed with the emitter's name, texture, emission
rate, lifetime and burst size, so the models a client has to animate can be found without a
game window.

    python3 scripts/list_w3d_emitters.py [GAME_DIR]      # default ~/Games/generalszh
    python3 scripts/list_w3d_emitters.py --self-test

Only reads the archives (`W3D*.big`); writes nothing.
"""
import glob
import os
import struct
import sys

CHUNK_EMITTER = 0x500
CHUNK_EMITTER_HEADER = 0x501
CHUNK_EMITTER_INFO = 0x503
CHUNK_EMITTER_INFOV2 = 0x504


def big_entries(data):
    """(path, offset, size) of a BIGF archive."""
    if data[:4] not in (b"BIGF", b"BIG4"):
        raise ValueError("not a BIG archive")
    count = struct.unpack(">I", data[8:12])[0]
    pos = 16
    out = []
    for _ in range(count):
        offset, size = struct.unpack(">II", data[pos:pos + 8])
        end = data.index(b"\0", pos + 8)
        out.append((data[pos + 8:end].decode("latin-1"), offset, size))
        pos = end + 1
    return out


def chunks(data):
    """Top-level (id, payload) chunks; the high bit of the size marks sub-chunks."""
    pos = 0
    while pos + 8 <= len(data):
        cid, size = struct.unpack("<II", data[pos:pos + 8])
        size &= 0x7FFFFFFF
        yield cid, data[pos + 8:pos + 8 + size]
        pos += 8 + size


def emitter_summary(payload):
    """Name, texture and the headline numbers of one emitter chunk's payload."""
    info = {"name": "", "texture": "", "rate": 0.0, "life": 0.0, "burst": 1}
    for cid, body in chunks(payload):
        if cid == CHUNK_EMITTER_HEADER and len(body) >= 20:
            info["name"] = body[4:20].split(b"\0")[0].decode("latin-1")
        elif cid == CHUNK_EMITTER_INFO and len(body) >= 300:
            info["texture"] = body[:260].split(b"\0")[0].decode("latin-1")
            f = struct.unpack("<10f", body[260:300])
            info["life"], info["rate"] = f[2], f[3]
        elif cid == CHUNK_EMITTER_INFOV2 and len(body) >= 4:
            info["burst"] = struct.unpack("<I", body[:4])[0]
    return info


def scan(data):
    """(path, [summary]) for every W3D file of one archive that has an emitter."""
    found = []
    for path, offset, size in big_entries(data):
        if not path.lower().endswith(".w3d"):
            continue
        body = data[offset:offset + size]
        emitters = [emitter_summary(p) for cid, p in chunks(body) if cid == CHUNK_EMITTER]
        if emitters:
            found.append((path, emitters))
    return found


def self_test():
    def chunk(cid, payload):
        return struct.pack("<II", cid, len(payload)) + payload

    header = struct.pack("<I", 0x20000) + b"Spray".ljust(16, b"\0")
    info = (b"Drop.tga".ljust(260, b"\0")
            + struct.pack("<10f", 1, 2, 1.5, 30, 0, 0, 0, 0, 0, 0) + b"\0" * 32)
    emitter = chunk(CHUNK_EMITTER, chunk(0x501, header) + chunk(0x503, info)
                    + chunk(0x504, struct.pack("<I", 3) + b"\0" * 8))
    model = chunk(0x00, b"\0" * 8) + emitter
    plain = chunk(0x00, b"\0" * 8)
    files = [("art/w3d/a.w3d", model), ("art/w3d/b.w3d", plain), ("art/readme.txt", model)]
    table_size = sum(8 + len(p) + 1 for p, _ in files)
    offset = 16 + table_size
    table = b""
    blobs = b""
    for path, body in files:
        table += struct.pack(">II", offset + len(blobs), len(body)) + path.encode() + b"\0"
        blobs += body
    archive = b"BIGF" + struct.pack("<I", 0) + struct.pack(">II", len(files), 0) + table + blobs
    found = scan(archive)
    assert [p for p, _ in found] == ["art/w3d/a.w3d"], found
    e = found[0][1][0]
    assert e == {"name": "Spray", "texture": "Drop.tga", "rate": 30.0, "life": 1.5, "burst": 3}, e
    print("list_w3d_emitters self-test: ok")


def main(argv):
    if argv[1:] == ["--self-test"]:
        return self_test()
    game = argv[1] if len(argv) > 1 else os.path.expanduser("~/Games/generalszh")
    total = 0
    for archive in sorted(glob.glob(os.path.join(game, "W3D*.big"))):
        with open(archive, "rb") as f:
            data = f.read()
        for path, emitters in scan(data):
            total += 1
            for e in emitters:
                print(f"{os.path.basename(archive)}\t{path}\t{e['name']}\ttex={e['texture']}"
                      f"\trate={e['rate']:g}\tlife={e['life']:g}\tburst={e['burst']}")
    print(f"{total} models with emitters", file=sys.stderr)


if __name__ == "__main__":
    main(sys.argv)
