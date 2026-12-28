#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""One round of the trial windows against the GTK window, each in the same call.

Sway draws into memory with the GPU, Chromium is the guest. Run in the container after tests/net.sh:

    bash -c '. tests/net.sh && python3 tools/window-trial/trial.py ROUND [WINDOW...]'

Each round takes about 30 seconds per window and adds a line per window to
target/window-trial/results.jsonl; `trial.py --summary` prints mean and spread of all rounds.
"""

import collections
import functools
import http.server
import json
import os
import pathlib
import re
import statistics
import subprocess
import sys
import threading
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[2] / "tests"))
import call  # noqa: E402
import window  # noqa: E402
from playwright.sync_api import sync_playwright  # noqa: E402

OUT = call.ROOT / "target/window-trial"
RESULTS = OUT / "results.jsonl"
BUILT = pathlib.Path(os.environ.get("CARGO_TARGET_DIR", "target")) / "release"
WINDOWS = {
    "gtk": ("amsel", {}),
    "wayland": ("amsel-wayland", {}),
    "slint": ("amsel-slint", {}),
    "slint-layer": ("amsel-slint", {"AMSEL_TRIAL_OWN": "layer"}),
}
# Slint looks at the key itself, the others at the state of the modifiers.
CTRL, CTRL_UP = ("-M", "ctrl", "-P", "Control_L"), ("-p", "Control_L", "-m", "ctrl")
HIDDEN, SHOWN, FLIPS = 8, 6, 8

# Upright, with a moving band. The square at the bottom changes its colour at every half second of
# the clock, so that a look at the screen tells how old the picture is.
PICTURE = window.PICTURE.replace("draw.fillRect(40, (n++ * 8) % 680, 460, 40);", """
    draw.fillRect(40, (n++ * 8) % 400, 460, 40);
    draw.fillStyle = Math.floor(Date.now() / 500) % 2 ? '#ffffff' : '#000000';
    draw.fillRect(150, 470, 240, 120);""")
assert PICTURE != window.PICTURE


def by_thread(pid):
    """Time on a processor in nanoseconds, by the name of the thread."""
    times = collections.Counter()
    for task in pathlib.Path(f"/proc/{pid}/task").iterdir():
        try:
            name = "main" if task.name == str(pid) else (task / "comm").read_text().strip()
            times[name] += int((task / "schedstat").read_text().split()[0])
        except OSError:
            pass
    return times


def gpu(pid):
    """Time on the GPU by engine in nanoseconds and its memory in KiB, from the driver's own books."""
    clients = {}
    for file in pathlib.Path(f"/proc/{pid}/fdinfo").iterdir():
        try:
            text = file.read_text()
        except OSError:
            continue
        found = re.search(r"drm-client-id:\s*(\d+)", text)
        if found:
            clients[found[1]] = text
    total = collections.Counter()
    for text in clients.values():
        for name, value in re.findall(r"drm-engine-(\w+):\s*(\d+) ns", text):
            total[name] += int(value)
        for value in re.findall(r"drm-total-(?:vram|gtt):\s*(\d+) KiB", text):
            total["memory"] += int(value)
    return total


def pss_mib(pid):
    text = pathlib.Path(f"/proc/{pid}/smaps_rollup").read_text()
    return int(re.search(r"^Pss:\s*(\d+)", text, re.M)[1]) / 1024


def machine():
    """Busy and whole time of all processors so far, in ticks."""
    ticks = [int(t) for t in pathlib.Path("/proc/stat").read_text().split("\n")[0].split()[1:9]]
    return sum(ticks) - ticks[3] - ticks[4], sum(ticks)


def quiet(limit=15, seconds=300):
    """Waits until the machine has little else to do: other work changes clock and caches."""
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        busy, whole = machine()
        time.sleep(3)
        now = machine()
        if (now[0] - busy) * 100 < limit * (now[1] - whole):
            return
    print(f"the machine was not quiet within {seconds} s", flush=True)


class Busy(Exception):
    """Somebody else worked during the measurement, so it says nothing."""


def power_file():
    for name in pathlib.Path("/sys/class/hwmon").glob("*/name"):
        if name.read_text().strip() == "amdgpu":
            # A chip reports the one or the other, a card of its own the average.
            files = (name.parent / f for f in ("power1_input", "power1_average"))
            return next((f for f in files if f.exists()), None)
    return None


def stretch(desktop, amsel, sway, seconds, prefix, keep=None):
    """What both processes used in this time."""
    before = {p: (by_thread(p), gpu(p), call.wakeups(p)) for p in (amsel, sway)}
    began, watts, power = time.monotonic(), [], power_file()
    busy, whole = machine()
    while (left := began + seconds - time.monotonic()) > 0:
        if keep:
            keep()
        if power:
            watts.append(int(power.read_text()) / 1e6)
        time.sleep(min(1, left))
    passed = time.monotonic() - began
    now = machine()
    # Of all processors together. Chromium, Sway and Amsel alone need about 20 %.
    used = (now[0] - busy) * 100 / (now[1] - whole)
    if used > 32:
        raise Busy(f"{used:.0f} % of the machine in use")
    result = {f"{prefix}_machine": used}
    for who, pid in (("amsel", amsel), ("sway", sway)):
        times, books, wakes = before[pid]
        used = by_thread(pid) - times
        after = gpu(pid)
        result[f"{prefix}_{who}_cpu"] = used.total() / passed / 1e7
        result[f"{prefix}_{who}_threads"] = {n: round(t / passed / 1e7, 1) for n, t in used.most_common(9)}
        result[f"{prefix}_{who}_gfx"] = (after["gfx"] - books["gfx"]) / passed / 1e7
        woken, main = call.wakeups(pid), str(pid)
        result[f"{prefix}_{who}_wakeups"] = call.per_second(wakes, woken, passed)
        result[f"{prefix}_{who}_main_wakeups"] = (woken[main] - wakes[main]) / passed
        result[f"{prefix}_{who}_pss"] = pss_mib(pid)
        result[f"{prefix}_{who}_vram"] = after["memory"] / 1024
    if watts:
        result[f"{prefix}_watts"] = statistics.mean(watts)
    return result


def undisturbed(measure):
    """Repeats a measurement in the same call until nobody else worked meanwhile."""
    for _ in range(15):
        try:
            return measure()
        except Busy as error:
            print(f"once more, {error}", flush=True)
            quiet(limit=32)
    return measure()


def age(desktop):
    """Milliseconds from a change on the guest's page to the screen, over a few changes."""
    x, y = window.SIZE[0] // 2, window.SIZE[1] * 530 // 720
    ages, last, end = [], None, time.monotonic() + FLIPS / 2 + 1
    while time.monotonic() < end:
        dot = subprocess.run(["grim", "-g", f"{x},{y} 1x1", "-t", "ppm", "-"], env=desktop.env,
                             capture_output=True, check=True).stdout[-3:]
        now, bright = time.time(), dot[1] > 128
        if last is not None and bright != last:
            ages.append(now * 1000 % 500)
        last = bright
    return statistics.mean(ages[:FLIPS]) if ages else None


def one(desktop, browser, page_url, name):
    program, extra = WINDOWS[name]
    call.PROGRAM = str(BUILT / program)
    desktop.env.update({"AMSEL_TRIAL_OWN": "", **extra})
    began = time.monotonic()
    amsel = window.amsel_for(desktop, page_url)
    guests = call.Guests(browser, {"browser": "chromium", "size": 720})
    sway = desktop.processes[0].pid
    try:
        url = amsel.link()
        result = {"window": name, "link_ms": (time.monotonic() - began) * 1000}
        time.sleep(1)
        # The introduction of the GTK window is closed first; the others do not know the key.
        desktop.keys("-k", "Escape")
        page = guests.open(url, PICTURE)
        if amsel.event("ringing", 20) is None:
            raise RuntimeError("no guest")
        time.sleep(0.5)
        desktop.keys(*CTRL, "-k", "Return", *CTRL_UP)
        if amsel.event("first-frame", 15) is None:
            raise RuntimeError("no picture")
        # The guest starts small; only the full size is the same work for every window.
        end = time.monotonic() + 40
        while not any(s["height_in"] == 720 and s["fps_in"] >= 28 for s in amsel.seen("stats")[-1:]):
            if amsel.process.poll() is not None or time.monotonic() > end:
                raise RuntimeError("no full picture")
            time.sleep(0.2)
        window.SHOTS = OUT
        desktop.keys("-k", "Shift_L")
        desktop.shot(f"{name}-shown")
        result.update(undisturbed(lambda: stretch(desktop, amsel.process.pid, sway, SHOWN, "shown",
                                                  lambda: desktop.keys("-k", "Shift_L"))))
        time.sleep(4.8)
        desktop.shot(f"{name}-hidden")
        result.update(undisturbed(lambda: stretch(desktop, amsel.process.pid, sway, HIDDEN, "hidden")))
        result["age_ms"] = age(desktop)
        stats = amsel.seen("stats")[-1]
        result.update({k: stats[k] for k in ("picture_memory", "fps_in", "height_in", "fps_out")})
        page.close()
        desktop.keys(*CTRL, "w", *CTRL_UP)
        result["exit"] = amsel.exit(10)
        return result
    finally:
        amsel.stop()
        (OUT / f"{name}.log").write_text("\n".join(call.private(e.strip()) for e in amsel.errors) + "\n")


def summary():
    rows = collections.defaultdict(list)
    for line in RESULTS.read_text().splitlines():
        row = json.loads(line)
        rows[row["window"]].append(row)
    names = [n for n in WINDOWS if n in rows]
    print(f"{'':24}" + "".join(f"{n + ' (' + str(len(rows[n])) + ')':>18}" for n in names))
    for key in rows[names[0]][0]:
        cells = []
        for name in names:
            values = [r[key] for r in rows[name] if isinstance(r.get(key), (int, float))]
            spread = statistics.stdev(values) if len(values) > 1 else 0
            cells.append(f"{statistics.mean(values):10.1f} ± {spread:4.1f}" if values else str(rows[name][0].get(key)))
        print(f"{key:24}" + "".join(f"{c:>18}" for c in cells))


def main(arguments):
    if arguments == ["--summary"]:
        return summary()
    number, names = int(arguments[0]), arguments[1:] or list(WINDOWS)
    # Another order in every round, so that nobody always has the warm machine.
    names = names[number % len(names):] + names[:number % len(names)]
    OUT.mkdir(parents=True, exist_ok=True)

    class Quiet(http.server.SimpleHTTPRequestHandler):
        def log_message(self, *args):
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0),
                                             functools.partial(Quiet, directory=str(call.ROOT / "web")))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    page_url = f"http://localhost:{server.server_address[1]}/index.html"
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(args=call.CHROMIUM)
        desktop = window.Desktop("light")
        try:
            for name in names:
                result = None
                for _ in range(3):
                    quiet()
                    try:
                        result = one(desktop, browser, page_url, name)
                        break
                    except Busy as error:
                        print(f"{name}: once more, {error}", flush=True)
                    except (RuntimeError, call.Stop) as error:
                        print(f"{name}: FAILED {error}, see target/window-trial/{name}.log", flush=True)
                        break
                if result:
                    result |= {"round": number, "load": os.getloadavg()[0]}
                    with RESULTS.open("a") as file:
                        file.write(json.dumps(result) + "\n")
                    print(f"{name}: done", flush=True)
        finally:
            desktop.stop()
        browser.close()
    server.shutdown()


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
