#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Real calls of the Android app: as the guest of `amsel call`, and as the host of a browser.

Usage: tests/app_call.py, started by tests/app-call.sh in the network of the emulator.
The app sends its test picture and test tone; everything a person does is a tap on the screen.
Exit: 0 all passed, 1 a failure, 3 something was BLOCKED.
Links are secrets and are never printed or written outside the emulator.
"""

import functools
import http.server
import json
import os
import re
import select
import socket
import subprocess
import sys
import threading
import time

from playwright.sync_api import Error, sync_playwright

import call
from call import Amsel, Guests, Stop, check, frame_counts, mark, private, rtp, stats, until

APP = "de.wg.amsel"
ADB = str(call.ROOT / "target/android/adb")
PICTURES = call.ROOT / "target/android"
SECONDS = 15
# The emulator does all its video work on the processor, next to a browser.
FEWEST = SECONDS * 5


def adb(*words, text=None, raw=False):
    done = subprocess.run([ADB, *words], input=text, capture_output=True, text=not raw, timeout=60, check=False)
    return done.stdout


class App:
    """The app in the emulator. A new trial forgets the events of the call before."""

    def __init__(self, link=None, port=0):
        adb("shell", "am", "force-stop", APP)
        if link:
            adb("shell", f"run-as {APP} sh -c 'mkdir -p files; cat > files/link'", text=link)
        adb("shell", "am", "start", "-W", "-n", f"{APP}/.TrialActivity", "--ei", "port", str(port))

    def events(self, name):
        lines = adb("shell", f"run-as {APP} cat files/events").splitlines()
        return [line.split("\t") for line in lines if line.split("\t")[0] == name]

    def event(self, name, timeout):
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            if found := self.events(name):
                return found[0]
            time.sleep(0.5)
        return None

    def place(self, name):
        """The middle of a view on the screen, if it can be seen. Works while the picture moves,
        unlike uiautomator, which waits for a screen that stands still."""
        path = []
        for line in adb("shell", "dumpsys", "activity", APP).splitlines():
            view = re.match(r"( *)[\w.$]+\{\w+ (\S)\S* \S+ (-?\d+),(-?\d+)-(-?\d+),(-?\d+)(?: #\w+ \S+?:id/(\w+))?", line)
            if not view:
                continue
            depth, (left, top, right, bottom) = len(view[1]), map(int, view.group(3, 4, 5, 6))
            while path and path[-1][0] >= depth:
                path.pop()
            x, y, seen = path[-1][1:] if path else (0, 0, True)
            path.append((depth, x + left, y + top, seen and view[2] == "V"))
            if view[7] == name:
                return (x + (left + right) // 2, y + (top + bottom) // 2) if path[-1][3] else None
        return None

    def tap(self, name, timeout=15):
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            if place := self.place(name):
                adb("shell", "input", "tap", *map(str, place))
                return
            time.sleep(0.5)
        self.picture("missing")
        check(False, f"the app shows the button “{name}”")
        raise Stop

    def need(self, name, timeout):
        event = self.event(name, timeout)
        if not event:
            self.picture("missing")
            last = self.events("failed") + self.events("ended")
            check(False, f"the app reports “{name}”, instead: {last or 'nothing'}")
            raise Stop
        return event

    def picture(self, name):
        (PICTURES / f"call-{name}.png").write_bytes(adb("exec-out", "screencap", "-p", raw=True))

    def judge(self):
        """What the app counted: its own pictures, and picture and sound of the other side."""
        ended = self.need("ended", 20)
        _, _, seconds, sent, decoded, width, height, audio_ms, peak = ended
        check(int(sent) >= FEWEST and int(decoded) >= FEWEST,
              f"the app sends {sent} and shows {decoded} pictures of {width}×{height} in {seconds} s, at least {FEWEST}")
        check(int(audio_ms) > (SECONDS - 5) * 1000 and int(peak) > 1000,
              f"the app hears {audio_ms} ms of sound, peak {peak}")
        told = self.events("stats")
        check(bool(told) and int(told[-1][10]) > 0 and int(told[-1][11]) == 0,
              f"the app decrypts what arrives and refuses nothing: {told[-1][10:] if told else 'no report'}")


def relay(address, port):
    """From the address in the link to the port the emulator forwards, which only listens on
    127.0.0.1. Every guest keeps a socket of its own, so that answers find the way back."""
    outer = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    outer.bind((address, port))
    inner = {}
    while True:
        for ready in select.select([outer, *inner.values()], [], [])[0]:
            if ready is outer:
                data, guest = outer.recvfrom(65536)
                if guest not in inner:
                    inner[guest] = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
                    inner[guest].connect(("127.0.0.1", port))
                inner[guest].send(data)
            else:
                guest = next(g for g, s in inner.items() if s is ready)
                try:
                    outer.sendto(ready.recv(65536), guest)
                except ConnectionRefusedError:
                    pass


def app_is_guest(page_url):
    """The Linux program makes the link, the app opens it."""
    amsel = Amsel(page_url, 540)
    try:
        app = App(link=amsel.link())
        app.need("ready", 30)
        app.picture("ready")
        app.tap("accept")
        code = app.need("connected", 30)[1]
        app.need("picture", 30)
        time.sleep(2)
        app.picture("guest")
        time.sleep(SECONDS)
        # The buttons are gone by now; the first tap brings them back.
        if not app.place("hang_up"):
            app.tap("call")
        app.tap("hang_up")
        app.judge()
        ended = amsel.event("ended", 20)
        check(ended is not None and ended["reason"] == "guest", "hanging up in the app ends the call of the program")
        check(ended is not None and ended["decoded"] >= FEWEST and ended["height"] > ended["width"],
              f"the program shows the upright picture of the app: {ended and [ended[k] for k in ('decoded', 'width', 'height')]}")
        check(ended is not None and ended["audio_ms"] > (SECONDS - 5) * 1000 and ended["audio_peak"] > 1000,
              f"the program hears the app: {ended and [ended[k] for k in ('audio_ms', 'audio_peak')]}")
        told = amsel.seen("code")
        check(bool(told) and told[0]["code"] == code, "both sides show the same check code")
    finally:
        amsel.stop()


def app_is_host(playwright, page_url):
    """The app makes the link, a browser opens it on the guest page."""
    app = App(port=call.PORT)
    app.tap("first")
    url = app.need("link", 30)[1]
    app.picture("waiting")
    address = re.search(r"src (\S+)", adb("shell", "ip", "route", "get", call.CONTROL))[1]
    subprocess.run(["ip", "addr", "replace", f"{address}/32", "dev", "lo"], check=True)
    threading.Thread(target=relay, args=(address, call.PORT), daemon=True).start()
    browser = playwright.chromium.launch(args=call.CHROMIUM)
    try:
        page = Guests(browser, {"browser": "chromium", "size": 540}).open(f"{page_url}#{url.split('#', 1)[1]}")
        app.need("ringing", 30)
        app.picture("ringing")
        app.tap("accept")
        code = app.need("connected", 10)[1]
        check(until(page, mark(page, "first-frame"), 30) is not None, "the page shows a first picture")
        app.need("picture", 30)
        time.sleep(SECONDS)
        app.picture("host")
        entries, frames = stats(page), frame_counts(page)
        video, audio = rtp(entries, "inbound-rtp", "video"), rtp(entries, "inbound-rtp", "audio")
        check(video.get("framesDecoded", 0) >= FEWEST and video["frameHeight"] > video["frameWidth"],
              f"the page shows {video.get('framesDecoded')} upright pictures of {video.get('frameWidth')}×{video.get('frameHeight')}")
        check(audio.get("totalAudioEnergy", 0) > 0.01, f"the page hears the app: energy {audio.get('totalAudioEnergy')}")
        check(frames["opened"] > 0 and frames["sealed"] > 0 and frames["refused"] == 0,
              f"the page encrypts and decrypts all frames: {json.dumps(frames)}")
        check(page.evaluate("pc.code") == code, "both sides show the same check code")
        call.press(page, "#leave")
        app.judge()
    finally:
        browser.close()


def main():
    call.OUT.mkdir(parents=True, exist_ok=True)

    class Quiet(http.server.SimpleHTTPRequestHandler):
        def log_message(self, *args):
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0),
                                             functools.partial(Quiet, directory=str(call.ROOT / "web")))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    page_url = f"http://localhost:{server.server_address[1]}/index.html"
    with sync_playwright() as playwright:
        for call.case_name, case in (("app-guest", lambda: app_is_guest(page_url)),
                                     ("app-host", lambda: app_is_host(playwright, page_url))):
            try:
                case()
            except Stop:
                pass
            except (Error, OSError, subprocess.SubprocessError) as error:
                check(False, private(error).splitlines()[0])
    print(", ".join(f"{call.verdicts[v]} {v}" for v in ("PASS", "FAIL", "BLOCKED")))
    sys.stdout.flush()
    os._exit(1 if call.verdicts["FAIL"] else 3 if call.verdicts["BLOCKED"] else 0)


if __name__ == "__main__":
    main()
