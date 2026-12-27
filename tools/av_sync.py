# /// script
# requires-python = ">=3.10"
# dependencies = ["mss", "numpy", "dxcam", "opencv-python-headless"]
# ///
"""How far the picture lags the sound, measured on this machine.

A portable copy of target\\release\\metalamp.exe plays clicks (a 3 ms burst
every 0.4-0.6 s, uneven so that they do not keep step with the screen's
frames) with the oscilloscope shown and METALAMP_AV_LOG set, so it logs the
device's position against the system's clock (QPC) and each click's frame
(src/audio/avlog.rs); this script takes each new frame of the desktop as
it is composed (DXGI desktop duplication, `dxcam`), timed by the same
clock, finds where a click first shows, and gives the time from a click
heard (as the device's clock says) to it on the screen. Over Remote
Desktop the desktop is composed about 32 times a second and the sound goes
to the remote one: measure at the machine itself.

    uv run tools/av_sync.py shot              # start the copy, save a shot of its window
    uv run tools/av_sync.py measure X Y W H   # grab that rectangle (screen pixels) 20 s, close the copy, report
    uv run tools/av_sync.py clean             # remove the portable copy's files

The copy plays on the default device at `volume` 10. The monitor's own lag
and the device's after its clock are not seen: this is the program's part.
"""

import ctypes
import json
import math
import os
import struct
import subprocess
import sys
import time
import wave
from ctypes import wintypes
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EXE = ROOT / "target" / "release" / "metalamp.exe"
WORK = ROOT / "local" / "av-sync"
WAV = WORK / "clicks.wav"
LOG = WORK / "av.log"
STATE = WORK / "state.json"
RATE = 48000
SECONDS = 180

user32 = ctypes.windll.user32
kernel32 = ctypes.windll.kernel32


def qpc_100ns() -> int:
    count, freq = ctypes.c_int64(), ctypes.c_int64()
    kernel32.QueryPerformanceCounter(ctypes.byref(count))
    kernel32.QueryPerformanceFrequency(ctypes.byref(freq))
    return count.value * 10_000_000 // freq.value


def make_clicks() -> None:
    WORK.mkdir(parents=True, exist_ok=True)
    total = int(SECONDS * RATE)
    samples = [0] * total
    burst = int(RATE * 0.003)
    at, k = RATE, 0
    while at + burst < total:
        for i in range(burst):
            samples[at + i] = int(0.8 * 32767 * math.sin(2 * math.pi * 1000 * i / RATE))
        k += 1
        # 0.4-0.6 s apart, a step of 7.3 ms on, so no two gaps keep step
        # with a screen's frames.
        at += int(RATE * (0.4 + (k * 0.0073) % 0.2))
    frames = struct.pack(f"<{2 * total}h", *(v for s in samples for v in (s, s)))
    with wave.open(str(WAV), "wb") as w:
        w.setnchannels(2)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes(bytes(frames))


def portable_files() -> set[str]:
    return {p.name for p in EXE.parent.iterdir()}


def window_of(pid: int):
    found = []

    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def each(hwnd, _):
        # A bare int is passed as a C int, which some windows' handles do not fit: the error
        # stopped the search before the program's own window.
        hwnd = wintypes.HWND(hwnd)
        owner = wintypes.DWORD()
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(owner))
        if owner.value == pid and user32.IsWindowVisible(hwnd) and user32.GetWindowTextLengthW(hwnd) > 0:
            found.append(hwnd)
        return True

    user32.EnumWindows(each, 0)
    return found[0] if found else None


def shot() -> None:
    ctypes.windll.shcore.SetProcessDpiAwareness(2)
    make_clicks()
    # A shot after another (not cleaned) keeps the files there before the
    # first: those the copy made since are its own.
    before = set(json.loads(STATE.read_text())["before"]) if STATE.exists() else portable_files()
    settings = {
        "visualization": "scope",
        "volume": 10,
        "check_updates": False,
        "window": {"normal": [200, 150, 1500, 900], "maximized": False},
    }
    (EXE.parent / "metalamp.json").write_text(json.dumps(settings), encoding="utf-8")
    env = dict(os.environ, METALAMP_AV_LOG=str(LOG))
    proc = subprocess.Popen([str(EXE), str(WAV)], env=env)
    hwnd = None
    for _ in range(100):
        time.sleep(0.1)
        hwnd = window_of(proc.pid)
        if hwnd:
            break
    if not hwnd:
        sys.exit("no window")
    time.sleep(2.0)
    rect = wintypes.RECT()
    user32.GetWindowRect(hwnd, ctypes.byref(rect))
    import mss
    import mss.tools

    with mss.MSS() as sct:
        box = {"left": rect.left, "top": rect.top, "width": rect.right - rect.left, "height": rect.bottom - rect.top}
        img = sct.grab(box)
        mss.tools.to_png(img.rgb, img.size, output=str(WORK / "window.png"))
    STATE.write_text(json.dumps({"pid": proc.pid, "before": sorted(before), "window": [rect.left, rect.top]}))
    print(f"pid {proc.pid}, window at {rect.left},{rect.top} {rect.right - rect.left}x{rect.bottom - rect.top}: {WORK / 'window.png'}")


def measure(x: int, y: int, w: int, h: int, seconds: float = 20.0) -> None:
    ctypes.windll.shcore.SetProcessDpiAwareness(2)
    import numpy as np

    state = json.loads(STATE.read_text())
    import dxcam

    cam = dxcam.create(output_idx=0, output_color="BGRA")
    region = (x, y, x + w, y + h)

    def frame():
        """The next frame composed and when it came (polled, so within
        a few microseconds of DXGI handing it over)."""
        while True:
            f = cam.grab(region=region)
            if f is not None:
                return qpc_100ns(), f[:, :, :3].astype(np.int16).sum(axis=2)

    times, lit = [], []
    # The ground: each pixel's darker part over the first frames (the
    # clicks light it a fifth of the time at most).
    first = [frame()[1] for _ in range(60)]
    base = np.percentile(np.stack(first), 20, axis=0) + 120
    end = time.perf_counter() + seconds
    while time.perf_counter() < end:
        t, a = frame()
        times.append(t)
        lit.append(int((a > base).sum()))
    del cam
    subprocess.run(["taskkill", "/PID", str(state["pid"])], capture_output=True)
    times = np.array(times, dtype=np.int64)
    lit = np.array(lit)
    np.savez(WORK / "grabs.npz", times=times, lit=lit)
    gaps = np.diff(times) / 1e4
    print(f"{len(times)} frames, {np.median(gaps):.2f} ms apart (most {gaps.max():.1f})")
    # Onsets: lit over a third of a click's usual peak after 150 ms under
    # it (a click's afterglow fades well within its 0.4 s).
    peak = np.percentile(lit, 99)
    on = lit > max(10, peak / 3)
    onsets, quiet_since = [], times[0]
    for t, o in zip(times, on):
        if o and t - quiet_since > 1_500_000:
            onsets.append(t)
        if o:
            quiet_since = t
    # The clicks heard, by the device's clock.
    pos, clicks = [], []
    for line in LOG.read_text().split("\n"):
        f = line.split()
        if f and f[0] == "pos" and int(f[2]) > 0:
            pos.append((int(f[1]), int(f[2]), int(f[3])))
        elif f and f[0] == "click":
            clicks.append(int(f[1]))
    pos_frames = np.array([p[0] for p in pos])
    heard = []
    for c in clicks:
        i = int(np.argmin(np.abs(pos_frames - c)))
        frames, qpc, rate = pos[i]
        heard.append(qpc + (c - frames) * 10_000_000 // rate)
    heard = np.array(heard)
    lags = []
    for t in onsets:
        before = heard[heard <= t + 500_000]
        if len(before):
            lag = (t - before.max()) / 1e4
            if -50 < lag < 200:
                lags.append(lag)
    lags = np.array(lags)
    print(f"{len(clicks)} clicks logged, {len(onsets)} seen, {len(lags)} matched")
    if len(lags):
        p = np.percentile(lags, [10, 50, 90])
        print(f"lag from heard to the screen: median {p[1]:.1f} ms, 10% {p[0]:.1f}, 90% {p[2]:.1f}, mean {lags.mean():.1f}")
        np.savetxt(WORK / "lags.txt", lags, fmt="%.2f")


def clean() -> None:
    state = json.loads(STATE.read_text()) if STATE.exists() else {"before": []}
    before = set(state["before"])
    import shutil

    for p in EXE.parent.iterdir():
        if p.name not in before and before:
            if p.is_dir():
                shutil.rmtree(p)
            else:
                p.unlink()
            print("removed", p.name)
    (EXE.parent / "metalamp.json").unlink(missing_ok=True)
    STATE.unlink(missing_ok=True)


if __name__ == "__main__":
    cmd = sys.argv[1] if len(sys.argv) > 1 else ""
    if cmd == "shot":
        shot()
    elif cmd == "measure":
        measure(*map(int, sys.argv[2:6]), *(float(a) for a in sys.argv[6:7]))
    elif cmd == "clean":
        clean()
    else:
        sys.exit(__doc__)
