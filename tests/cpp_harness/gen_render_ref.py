#!/usr/bin/env python3
"""Reference frames of the stock renderer, and their difference from the port's (`env:local-full`).

`shot` plays a replay in the stock `GeneralsXZH` under lldb, **not headless**, with
`SDL_VIDEODRIVER=offscreen` and `SDL_AUDIODRIVER=dummy` and a scratch `HOME` (the one exception
to `AGENTS.md` section 3 rule 5; `docs/RENDER_COMPARE_FEASIBILITY_2026-12-05.md` option A). The
offscreen driver makes a headless Vulkan surface: no window, no Dock icon, no Cocoa at all. The
script still checks the list of foreground apps while the engine runs and kills its own lldb
session (and nothing else) if a new one appears.

At the first `W3DDisplay::draw` of logic frame >= N it pins the tactical camera
(`W3DView::set3DCameraLookAt`, when `--target` is given), prints the camera the frame is drawn
with (`ZHCAM`: the 3x4 transform rows, the view plane min/max, near and far), and takes the PNG
(`W3D_TakeCompressedScreenshot`) at the entry of `W3DInGameUI::draw`: the 3D view is drawn and
the UI is not, so the image is the world only. GeneralsX post-processing, anti-aliasing and the
replay camera are turned off in the scratch options. The PNG and the camera go to the scratch
directory: they show retail content and are never committed.

`compare` prints the difference of two same-size PNGs (mean absolute error, share of pixels
over a threshold, per-region numbers and mean colours) as JSON, and can write a difference image.

usage: gen_render_ref.py shot <scratch dir> <replay> <frame> [--target x,y,z] [--from x,y,z]
                              [--set Key=Value ...]   (scratch `Options.ini` lines)
                              [--probe <lldb command> ...]   (before `run`; output in shot.log)
                              [--objects]   (`ZHOBJ` lines: each object's logic position and its
                                             drawable's transform at the drawn frame)
       gen_render_ref.py compare <reference.png> <port.png> [--diff out.png] [--threshold T]
                                 [--grid CxR] [--crop WxH]
       gen_render_ref.py --self-test
"""

import json
import os
import pathlib
import shutil
import signal
import struct
import subprocess
import sys
import time
import zlib

ROOT = pathlib.Path(__file__).resolve().parents[2]
BINARY = ROOT / "vendor/GeneralsX/build/macos-vulkan/GeneralsMD/GeneralsXZH"
ASSETS = pathlib.Path.home() / "Games/generalszh"
REPLAYS = pathlib.Path.home() / "Library/Application Support/GeneralsX/GeneralsZH/Replays"
USER_DIR = "Library/Application Support/GeneralsX/GeneralsZH"
WIDTH, HEIGHT = 1024, 768  # the offscreen driver's only display mode

# Retail look: no GeneralsX post-processing or extras, no multisampling, no recorded camera.
OPTIONS = """AntiAliasing = 0
EnablePostProcessing = no
PostProcessBloom = no
PostProcessFXAA = no
PostProcessHDR = no
AdvancedLighting = no
AdvancedShadows = no
NaturalSunElevation = no
UseCameraInReplays = no
StaticGameLOD = High
IdealStaticGameLOD = High
"""


def engine_env(home: pathlib.Path) -> dict:
    """The approved environment: offscreen video, dummy audio, scratch `HOME`."""
    env = dict(os.environ)
    env.update(HOME=str(home), SDL_VIDEODRIVER="offscreen", SDL_AUDIODRIVER="dummy",
               SDL_MAC_BACKGROUND_APP="1", CNC_GENERALS_ZH_PATH=str(ASSETS))
    return env


def engine_args(replay: str) -> list:
    return ["-win", "-xres", str(WIDTH), "-yres", str(HEIGHT), "-noFPSLimit",
            "-assetPath", str(ASSETS), "-ignoreReplaySyncErrors", "-replay", replay]


def coord(name: str, v) -> str:
    return f"Coord3D {name}; {name}.x = {v[0]}f; {name}.y = {v[1]}f; {name}.z = {v[2]}f;"


CAMERA_PRINT = (
    "CameraClass *zc = ((W3DView *)TheTacticalView)->m_3DCamera; "
    "const Matrix3D &zm = zc->Transform; "
    "(void)printf(\"ZHCAM" + " %.9g" * 18 + "\\n\", "
    + ", ".join(f"(double)zm.Row[{r}].{c}" for r in range(3) for c in "XYZW")
    + ", (double)zc->ViewPlane.Min.X, (double)zc->ViewPlane.Min.Y"
    ", (double)zc->ViewPlane.Max.X, (double)zc->ViewPlane.Max.Y"
    ", (double)zc->ZNear, (double)zc->ZFar); (void)fflush(0)"
)


# Every object at the drawn frame: id, logic position and angle, then the position its
# drawable is drawn at (`Drawable::getTransformMatrix`, the render object's transform source).
OBJECTS_PRINT = (
    # Members, not the inlined getters (lldb cannot call those).
    "for (Object *zo = TheGameLogic->m_objList; zo; zo = zo->m_next) { "
    "Drawable *zd = zo->m_drawable; "
    "(void)printf(\"ZHOBJ %u %.6g %.6g %.6g %.6g %.6g %.6g %.6g\\n\", (unsigned)zo->m_id, "
    "(double)zo->m_cachedPos.x, (double)zo->m_cachedPos.y, (double)zo->m_cachedPos.z, "
    "(double)zo->m_cachedAngle, zd ? (double)zd->m_transform.Row[0].W : 0.0, "
    "zd ? (double)zd->m_transform.Row[1].W : 0.0, zd ? (double)zd->m_transform.Row[2].W : 0.0); "
    "} (void)fflush(0)"
)


def lldb_commands(frame: int, target=None, source=None, probes=(), objects=False) -> list:
    # `--probe` commands go in before `run` (for example an auto-continuing breakpoint that
    # prints a value on every call); the first stop deletes every breakpoint.
    commands = [
        f"breakpoint set -n W3DDisplay::draw -c \"TheGameLogic->m_frame >= {frame}\"",
        *probes,
        "run",
        "breakpoint delete -f",
    ]
    if target is not None:
        # `Look_At_Dir` takes a unit direction.
        direction = [t - s for t, s in zip(target, source)]
        length = sum(d * d for d in direction) ** 0.5
        direction = [round(d / length, 7) for d in direction]
        commands.append("expression -- " + coord("zp", source) + " " + coord("zd", direction)
                        + " TheTacticalView->set3DCameraLookAt(zp, zd, 0.0f)")
    commands += [
        "expression -- (void)printf(\"ZHFRAME %u %d %d\\n\", TheGameLogic->m_frame, "
        "TheTacticalView->m_width, TheTacticalView->m_height); (void)fflush(0)",
        "expression -- " + CAMERA_PRINT,
        *(["expression -- " + OBJECTS_PRINT] if objects else []),
        "breakpoint set -n W3DInGameUI::draw",
        "continue",
        "breakpoint delete -f",
        # The cloud map's offset the terrain of this frame was drawn with (`updateCloud` runs
        # before the terrain draws); it follows the time drawn, not the logic frame.
        "expression -- (void)printf(\"ZHCLOUD %.9g %.9g\\n\", "
        "(double)terrainShader2Stage.m_xOffset, (double)terrainShader2Stage.m_yOffset); "
        "(void)fflush(0)",
        "expression -- (void)W3D_TakeCompressedScreenshot((ScreenshotFormat)1, 0)",
        # The PNG is written on a detached thread; stop where it reports the write.
        "breakpoint set -f W3DScreenshot.cpp -l 139",
        "continue",
        "kill",
        "quit",
    ]
    return commands


def visible_apps() -> set:
    """Names of the processes that are not background-only (apps with a Dock icon or window)."""
    done = subprocess.run(
        ["osascript", "-e", 'tell application "System Events" to get name of every process '
         'whose background only is false'], capture_output=True, text=True, timeout=30)
    return {n.strip() for n in done.stdout.split(",") if n.strip()}


def new_apps(before: set, now: set) -> set:
    return now - before


def options_text(extra=()) -> str:
    """The scratch options, with `Key = Value` lines from `--set Key=Value` appended (a later
    line wins)."""
    return OPTIONS + "".join(f"{k.strip()} = {v.strip()}\n" for k, v in
                             (e.split("=", 1) for e in extra))


def prepare_home(home: pathlib.Path, replay: str, extra=()) -> None:
    user = home / USER_DIR
    (user / "Replays").mkdir(parents=True, exist_ok=True)
    shutil.copy(REPLAYS / replay, user / "Replays" / replay)
    # Every instance number reads its own options file; give each the same.
    for name in ["Options.ini"] + [f"Options_Instance{i:02d}.ini" for i in range(2, 10)]:
        (user / name).write_text(options_text(extra))
    # A present file stops the engine writing its own GameData overrides.
    (user / "SagePatch.ini").write_text("; empty: vanilla GameData\n")


def shot(scratch: pathlib.Path, replay: str, frame: int, target=None, source=None,
         extra=(), probes=(), objects=False) -> dict:
    home = scratch / "home"
    if home.exists():
        shutil.rmtree(home)
    prepare_home(home, replay, extra)
    argv = ["lldb", "--batch"]
    for command in lldb_commands(frame, target, source, probes, objects):
        argv += ["-o", command]
    argv += ["-k", "bt 15", "-k", "kill", "-k", "quit", "--", str(BINARY), *engine_args(replay)]
    log = scratch / "shot.log"
    before = visible_apps()
    with open(log, "w") as out:
        proc = subprocess.Popen(argv, env=engine_env(home), cwd=BINARY.parent, stdout=out,
                                stderr=subprocess.STDOUT, start_new_session=True)
        started = time.time()
        while proc.poll() is None:
            appeared = new_apps(before, visible_apps())
            if appeared:
                os.killpg(proc.pid, signal.SIGKILL)
                proc.wait()
                raise SystemExit(f"new foreground app {sorted(appeared)}: run killed")
            if time.time() - started > 1200:
                os.killpg(proc.pid, signal.SIGKILL)
                proc.wait()
                raise SystemExit("timed out")
            time.sleep(2)
    text = log.read_text(errors="replace")
    found = sorted((home / USER_DIR).rglob("*sshot_*.png"))
    cam = [l for l in text.splitlines() if l.startswith("ZHCAM ")]
    drawn = [l for l in text.splitlines() if l.startswith("ZHFRAME ")]
    if not found or not cam:
        sys.stderr.write("\n".join(l for l in text.splitlines()[-40:]) + "\n")
        raise SystemExit("no screenshot or no camera")
    stem = f"ref_{pathlib.Path(replay).stem}_{frame}"
    png = scratch / f"{stem}.png"
    shutil.move(str(found[-1]), png)
    values = [float(v) for v in cam[-1].split()[1:]]
    frame_words = drawn[-1].split() if drawn else [None, None, None, None]
    camera = {"frame": int(frame_words[1]) if drawn else None,
              "view_size": [int(v) for v in frame_words[2:4]] if drawn else None,
              "transform": [values[0:4], values[4:8], values[8:12]],
              "view_min": values[12:14], "view_max": values[14:16],
              "near": values[16], "far": values[17], "width": WIDTH, "height": HEIGHT}
    (scratch / f"{stem}.cam").write_text(" ".join(cam[-1].split()[1:]) + "\n")
    cloud = [l for l in text.splitlines() if l.startswith("ZHCLOUD ")]
    if cloud:
        # `render_replay` takes it as `ZH_CLOUD_OFFSET=x,y`.
        camera["cloud_offset"] = [float(v) for v in cloud[-1].split()[1:3]]
        (scratch / f"{stem}.cloud").write_text(",".join(cloud[-1].split()[1:3]) + "\n")
    camera["png"] = str(png)
    return camera


# --- PNG (8-bit RGB / RGBA, no interlace) -------------------------------------------------


def read_png(path) -> tuple:
    data = pathlib.Path(path).read_bytes()
    assert data[:8] == b"\x89PNG\r\n\x1a\n", "not a PNG"
    pos, idat, width = 8, b"", 0
    while pos < len(data):
        length, kind = struct.unpack(">I4s", data[pos:pos + 8])
        body = data[pos + 8:pos + 8 + length]
        if kind == b"IHDR":
            width, height, depth, color, _, _, interlace = struct.unpack(">IIBBBBB", body)
            assert depth == 8 and color in (2, 6) and interlace == 0, "unsupported PNG"
            channels = 3 if color == 2 else 4
        elif kind == b"IDAT":
            idat += body
        pos += 12 + length
    raw = zlib.decompress(idat)
    stride = width * channels
    out = bytearray(height * width * 3)
    prev = bytearray(stride)
    for y in range(height):
        f = raw[y * (stride + 1)]
        line = bytearray(raw[y * (stride + 1) + 1:(y + 1) * (stride + 1)])
        for i in range(stride):
            a = line[i - channels] if i >= channels else 0
            b = prev[i]
            if f == 1:
                line[i] = (line[i] + a) & 255
            elif f == 2:
                line[i] = (line[i] + b) & 255
            elif f == 3:
                line[i] = (line[i] + ((a + b) >> 1)) & 255
            elif f == 4:
                c = prev[i - channels] if i >= channels else 0
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                line[i] = (line[i] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 255
        if channels == 3:
            out[y * width * 3:(y + 1) * width * 3] = line
        else:
            row = y * width * 3
            for x in range(width):
                out[row + 3 * x:row + 3 * x + 3] = line[4 * x:4 * x + 3]
        prev = line
    return width, height, bytes(out)


def write_png(path, width: int, height: int, rgb: bytes) -> None:
    def chunk(kind, body):
        return (struct.pack(">I", len(body)) + kind + body
                + struct.pack(">I", zlib.crc32(kind + body) & 0xFFFFFFFF))
    raw = b"".join(b"\0" + rgb[y * width * 3:(y + 1) * width * 3] for y in range(height))
    pathlib.Path(path).write_bytes(
        b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(raw, 6)) + chunk(b"IEND", b""))


def crop(rgb: bytes, width: int, w: int, h: int) -> bytes:
    """The top-left `w` x `h` of an RGB image `width` wide (the tactical view's rectangle)."""
    return b"".join(rgb[y * width * 3:(y * width + w) * 3] for y in range(h))


# --- Difference -----------------------------------------------------------------------------


def compare(ref, port, width: int, height: int, threshold: int = 24, cols: int = 4,
            rows: int = 3) -> tuple:
    """Per-pixel mean absolute channel difference: overall, share over `threshold`, and per
    region of a `cols` x `rows` grid with the mean colour of each side. Returns the numbers and
    the difference image (grey level = error, scaled by 4)."""
    assert len(ref) == len(port) == width * height * 3
    regions = [[0, 0, [0, 0, 0], [0, 0, 0], 0] for _ in range(cols * rows)]
    total = over = 0
    diff = bytearray(width * height * 3)
    for y in range(height):
        ry = y * rows // height
        for x in range(width):
            i = 3 * (y * width + x)
            r0, g0, b0 = ref[i], ref[i + 1], ref[i + 2]
            r1, g1, b1 = port[i], port[i + 1], port[i + 2]
            e = (abs(r0 - r1) + abs(g0 - g1) + abs(b0 - b1)) // 3
            total += e
            region = regions[ry * cols + x * cols // width]
            region[0] += e
            region[4] += 1
            if e > threshold:
                over += 1
                region[1] += 1
            region[2][0] += r0; region[2][1] += g0; region[2][2] += b0
            region[3][0] += r1; region[3][1] += g1; region[3][2] += b1
            v = min(255, e * 4)
            diff[i] = diff[i + 1] = diff[i + 2] = v
    n = width * height
    numbers = {
        "width": width, "height": height, "threshold": threshold,
        "mean_abs_error": round(total / n, 3),
        "over_threshold_pct": round(100.0 * over / n, 3),
        "regions": [{
            "col": k % cols, "row": k // cols,
            "mean_abs_error": round(r[0] / r[4], 3),
            "over_threshold_pct": round(100.0 * r[1] / r[4], 3),
            "ref_mean_rgb": [round(c / r[4], 1) for c in r[2]],
            "port_mean_rgb": [round(c / r[4], 1) for c in r[3]],
        } for k, r in enumerate(regions)],
    }
    return numbers, bytes(diff)


# --- Self-test ------------------------------------------------------------------------------


def self_test() -> int:
    import tempfile
    with tempfile.TemporaryDirectory() as tmp:
        tmp = pathlib.Path(tmp)
        w, h = 7, 5
        a = bytes((x * 37 + y * 11 + c * 5) & 255 for y in range(h) for x in range(w)
                  for c in range(3))
        write_png(tmp / "a.png", w, h, a)
        assert read_png(tmp / "a.png") == (w, h, a), "PNG round trip"
        # Filters 1-4 and RGBA, by hand: every filter decodes to the same pixels.
        for f in range(5):
            lines, prev = [], bytes(w * 4)
            for y in range(h):
                cur = bytes(v for x in range(w) for v in a[3 * (y * w + x):3 * (y * w + x) + 3] + b"\xff")
                enc = bytearray(len(cur))
                for i in range(len(cur)):
                    l = cur[i - 4] if i >= 4 else 0
                    u = prev[i]
                    ul = prev[i - 4] if i >= 4 else 0
                    p = l + u - ul
                    pred = [0, l, u, (l + u) >> 1,
                            l if abs(p - l) <= abs(p - u) and abs(p - l) <= abs(p - ul)
                            else u if abs(p - u) <= abs(p - ul) else ul][f]
                    enc[i] = (cur[i] - pred) & 255
                lines.append(bytes([f]) + bytes(enc))
                prev = cur
            ihdr = struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)
            body = zlib.compress(b"".join(lines))
            def chunk(kind, data):
                return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
            (tmp / "f.png").write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr)
                                        + chunk(b"IDAT", body) + chunk(b"IEND", b""))
            assert read_png(tmp / "f.png") == (w, h, a), f"filter {f}"
        # Difference numbers.
        zero, _ = compare(a, a, w, h)
        assert zero["mean_abs_error"] == 0 and zero["over_threshold_pct"] == 0
        b = bytearray(a)
        b[0:3] = bytes((v + 90) & 255 if v < 166 else v - 90 for v in a[0:3])
        one, diff = compare(a, bytes(b), w, h, threshold=24, cols=2, rows=1)
        assert one["mean_abs_error"] == round(90 / (w * h), 3), one
        assert one["over_threshold_pct"] == round(100 / (w * h), 3)
        assert one["regions"][0]["over_threshold_pct"] > 0 and one["regions"][1]["over_threshold_pct"] == 0
        assert diff[0] == 255 and diff[3] == 0
        assert crop(a, w, 2, 2) == a[0:6] + a[3 * w:3 * w + 6]
    # The run is never headless here, never `dummy` video, always offscreen, scratch HOME.
    env = engine_env(pathlib.Path("/scratch/home"))
    assert env["SDL_VIDEODRIVER"] == "offscreen" and env["SDL_AUDIODRIVER"] == "dummy"
    assert env["HOME"] == "/scratch/home"
    args = engine_args("x.rep")
    assert "-headless" not in args and "-win" in args
    commands = lldb_commands(150, (1.0, 2.0, 3.0), (1.0, -2.0, 9.0))
    pin = [c for c in commands if "set3DCameraLookAt" in c][0]
    assert "zd.y = 0.5547002f" in pin and "zd.z = -0.8320503f" in pin and "zp.z = 9.0f" in pin
    assert commands.index(pin) < commands.index("breakpoint set -n W3DInGameUI::draw")
    assert not any("set3DCameraLookAt" in c for c in lldb_commands(150))
    assert options_text(["UseCloudMap=no"]).endswith("UseCloudMap = no\n")
    assert CAMERA_PRINT.count("%.9g") == 18
    assert new_apps({"Finder"}, {"Finder", "GeneralsXZH"}) == {"GeneralsXZH"}
    assert new_apps({"Finder", "Terminal"}, {"Finder"}) == set()
    print("gen_render_ref.py self-test: ok")
    return 0


def triple(text: str):
    v = [float(t) for t in text.split(",")]
    assert len(v) == 3, text
    return tuple(v)


def main() -> int:
    args = sys.argv[1:]
    if args == ["--self-test"]:
        return self_test()
    opts, extra, probes = {}, [], []
    objects = "--objects" in args
    if objects:
        args.remove("--objects")
    while "--set" in args:
        at = args.index("--set")
        extra.append(args[at + 1])
        del args[at:at + 2]
    while "--probe" in args:
        at = args.index("--probe")
        probes.append(args[at + 1])
        del args[at:at + 2]
    for key in ("--target", "--from", "--diff", "--threshold", "--grid", "--crop"):
        if key in args:
            at = args.index(key)
            opts[key] = args[at + 1]
            del args[at:at + 2]
    if len(args) == 4 and args[0] == "shot":
        scratch = pathlib.Path(args[1]).resolve()
        scratch.mkdir(parents=True, exist_ok=True)
        target = triple(opts["--target"]) if "--target" in opts else None
        source = triple(opts["--from"]) if "--from" in opts else None
        if (target is None) != (source is None):
            raise SystemExit("--target and --from go together")
        print(json.dumps(shot(scratch, args[2], int(args[3]), target, source, extra, probes,
                              objects)))
        return 0
    if len(args) == 3 and args[0] == "compare":
        w0, h0, ref = read_png(args[1])
        w1, h1, port = read_png(args[2])
        if "--crop" in opts:
            w, h = (int(v) for v in opts["--crop"].split("x"))
            assert w <= min(w0, w1) and h <= min(h0, h1), "crop larger than an image"
            ref, port = crop(ref, w0, w, h), crop(port, w1, w, h)
            w0, h0, w1, h1 = w, h, w, h
        if (w0, h0) != (w1, h1):
            raise SystemExit(f"sizes differ: {w0}x{h0} and {w1}x{h1}")
        cols, rows = (int(v) for v in opts.get("--grid", "4x3").split("x"))
        numbers, diff = compare(ref, port, w0, h0, int(opts.get("--threshold", 24)), cols, rows)
        if "--diff" in opts:
            write_png(opts["--diff"], w0, h0, diff)
        print(json.dumps(numbers, indent=1))
        return 0
    print(__doc__)
    return 2


if __name__ == "__main__":
    sys.exit(main())
