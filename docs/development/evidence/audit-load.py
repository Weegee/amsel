# SPDX-License-Identifier: GPL-3.0-or-later
"""One 720p call of a given tree: what the program and the guest's browser use.

Usage, from the root of the repository; run nothing else beside it:
  tests/box.sh online cargo fetch --locked
  tests/box.sh offline cargo build --release --locked --offline
  tests/box.sh offline bash -c '. tests/net.sh && python3 docs/development/evidence/audit-load.py'
The state to compare with, v0.5.0, has no copy of this file, so it gets one:
  mkdir -p target/v050 && git archive v0.5.0 | tar -x -C target/v050
  cp docs/development/evidence/audit-load.py target/v050/
  env -C target/v050 tests/box.sh online cargo fetch --locked
  env -C target/v050 tests/box.sh offline cargo build --release --locked --offline
  env -C target/v050 tests/box.sh offline bash -c '. tests/net.sh && python3 audit-load.py'
Prints one JSON line. CPU in percent of one core, memory in MiB, wake-ups per second.
"""
import functools
import http.server
import json
import os
import pathlib
import sys
import threading
import time

ROOT = pathlib.Path.cwd()
sys.path.insert(0, str(ROOT / "tests"))
import call  # noqa: E402

WARM, SECONDS = 8, 30


def family(root):
    parents = {}
    for stat in pathlib.Path("/proc").glob("[0-9]*/stat"):
        try:
            parents[int(stat.parent.name)] = int(stat.read_text().rsplit(")", 1)[1].split()[1])
        except OSError:
            pass
    found = {root}
    while True:
        more = {pid for pid, parent in parents.items() if parent in found} - found
        if not more:
            return found
        found |= more


def sample(pids):
    cpu, memory, switches = {}, 0.0, {}
    for pid in pids:
        try:
            cpu[pid] = call.cpu_seconds(pid)
            for task, count in call.wakeups(pid).items():
                switches[pid, task] = count
            rollup = pathlib.Path(f"/proc/{pid}/smaps_rollup").read_text()
            memory += int(rollup.split("Pss:", 1)[1].split()[0]) / 1024
        except (OSError, IndexError, TypeError):
            pass
    return cpu, memory, switches


class Quiet(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *args):
        pass


server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Quiet, directory=str(ROOT / "web")))
threading.Thread(target=server.serve_forever, daemon=True).start()
case = call.CASES["chromium-720"]
with call.sync_playwright() as playwright:
    browser = playwright.chromium.launch(args=call.CHROMIUM)
    amsel = call.Amsel(f"http://localhost:{server.server_address[1]}/index.html", 720, plain=True)
    try:
        page = call.Guests(browser, case).open(amsel.link())
        assert call.until(page, call.mark(page, "connected"), 15), "not connected"
        page.wait_for_timeout(WARM * 1000)
        program = family(amsel.process.pid)
        guest = family(os.getpid()) - program - {os.getpid()}
        groups = {"program": program, "guest": guest}
        first, at = {name: sample(pids) for name, pids in groups.items()}, time.monotonic()
        page.wait_for_timeout(SECONDS * 1000)
        seconds = time.monotonic() - at
        found = {}
        for name, pids in groups.items():
            cpu, _, switches = first[name]
            now_cpu, memory, now_switches = sample(pids)
            found[f"{name}_cpu"] = round(sum(now_cpu[p] - cpu[p] for p in cpu.keys() & now_cpu.keys()) / seconds * 100, 2)
            found[f"{name}_mib"] = round(memory, 1)
            found[f"{name}_wakeups"] = call.per_second(switches, now_switches, seconds)
        frames = page.evaluate("async () => [...(await pc.getStats()).values()].filter(x => x.kind === 'video')")
        for entry in frames:
            if entry["type"] == "inbound-rtp":
                found["fps_to_guest"] = round(entry.get("framesPerSecond", 0))
                found["height_to_guest"] = entry.get("frameHeight")
        call.press(page, "#leave")
        found["exit"] = amsel.exit()
        print("RESULT " + json.dumps(found))
    finally:
        amsel.stop()
server.shutdown()
