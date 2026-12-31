#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Real calls between `amsel call` and a browser without a window.

Usage: tests/call.py [--runs N] [--plain] [--software] CASE...
CASE is chromium-540, chromium-720, firefox, webkit, interrupted (the network goes away), troubles,
devices and faults (devices, pictures and network fail one by one), unheard (no guest for two minutes), calm (30
minutes without a trouble), moved (a link to the old address of the guest page) or one of
narrow-1000, narrow-600, narrow-300, loss-5, loss-10, jitter (a bad network towards the browser) or
loss-10-up (towards the program). With --runs the call is repeated and
target/e2e/CASE.runs.json holds every run with mean and spread. With --plain the program runs
without --json and only its wake-ups and CPU time are measured (CASE.plain.json).

Run inside the container after `. tests/net.sh`: the network there leads nowhere and every packet
to the outside is recorded. Exit: 0 all passed, 1 a failure, 2 usage, 3 something was BLOCKED.
Links are secrets and are never printed or written.
"""

import base64
import collections
import contextlib
import faulthandler
import functools
import http.server
import ipaddress
import json
import os
import shutil
import pathlib
import re
import signal
import socket
import statistics
import subprocess
import sys
import tempfile
import threading
import time

from playwright.sync_api import Error, sync_playwright

ROOT = pathlib.Path(__file__).resolve().parent.parent
TARGET = pathlib.Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
PROGRAM = os.environ.get("AMSEL_BIN") or str(TARGET / "release/amsel")
OUT = ROOT / "target/e2e"
# The addresses of tests/net.sh.
ADDRESSES = ["192.0.2.1", "2001:db8::1"]
CONTROL = "198.51.100.1"
LOCAL_ONLY = [ipaddress.ip_network("224.0.0.0/24"), ipaddress.ip_network("ff02::/16")]

CHROMIUM = ["--use-fake-device-for-media-stream=fps=30", "--use-fake-ui-for-media-stream",
            "--autoplay-policy=no-user-gesture-required"]
# WebKit for Linux has encrypted frames, as Safari does, but switched off by default.
WEBKIT = ['--webkit-settings={"WebRTCEncodedTransformEnabled":true}']
FIREFOX = {"media.navigator.streams.fake": True, "media.navigator.permission.disabled": True,
           "media.peerconnection.ice.loopback": True,
           "media.peerconnection.ice.obfuscate_host_addresses": False}
# The page stays as it is; only the camera of this test is asked for a smaller picture.
SMALL = """const original = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
navigator.mediaDevices.getUserMedia = c => original(
  {...c, video: {...c.video, width: {ideal: 960}, height: {ideal: 540}}});"""

# Where the guest page was before, and where it is now (web/moved/, core/src/link.rs).
OLD_PAGE, NEW_PAGE = "https://weegee.github.io/amsel-guest/", "https://amsel-app.github.io/"
CASES = {
    "chromium-540": {"browser": "chromium", "size": 540, "seconds": 30, "pictures": 750, "extra": True},
    "chromium-720": {"browser": "chromium", "size": 720, "seconds": 30, "pictures": 750, "extra": False},
    "firefox": {"browser": "firefox", "size": 540, "seconds": 12, "pictures": 60, "extra": False},
    "webkit": {"browser": "webkit", "size": 540, "seconds": 12, "pictures": 60, "extra": False},
    "interrupted": {"browser": "chromium", "size": 540},
    "troubles": {"browser": "chromium", "size": 540},
    "devices": {"browser": "chromium", "size": 540},
    "faults": {"browser": "chromium", "size": 540},
    "unheard": {"browser": "chromium", "size": 540},
    "moved": {"browser": "chromium", "size": 540},
    "calm": {"browser": "chromium", "size": 720},
}
# What the network towards the browser does from the fourth second of the call on, and what has
# to hold then: seconds without a picture at most, pictures per second and replaced sound in the
# last ten seconds.
BAD_NETWORKS = {
    "narrow-1000": ("rate 1000kbit delay 30ms limit 40", {"freeze_s": 6, "fps_end": 24}),
    "narrow-600": ("rate 600kbit delay 30ms limit 40", {"freeze_s": 8, "fps_end": 24, "concealed_end_pct": 2}),
    "narrow-300": ("rate 300kbit delay 30ms limit 30", {"freeze_s": 10, "fps_end": 20, "concealed_end_pct": 2}),
    "loss-5": ("delay 30ms loss 5%", {"freeze_s": 1.5}),
    "loss-10": ("delay 30ms loss 10%", {}),
    "jitter": ("delay 60ms 20ms", {}),
    # Towards the program instead: what matters there is that the sound goes on.
    "loss-10-up": ("delay 30ms loss 10%", {"sound_pct": 97}),
}
CASES.update({name: {"browser": "chromium", "size": 720} for name in BAD_NETWORKS})
PORT = 40000
# Set by --software: the program encodes and decodes without the GPU.
SOFTWARE = False

verdicts = collections.Counter()
case_name = ""


def report(verdict, text):
    verdicts[verdict] += 1
    print(f"{verdict:<7}  {case_name}: {text}", flush=True)


def check(ok, text):
    report("PASS" if ok else "FAIL", text)
    return ok


def private(text):
    """Removes the fragment of any link from a message."""
    return re.sub(r"#\S+", "#…", str(text))


class Stop(Exception):
    """The case cannot go on; the reason is already reported."""


def wakeups(pid):
    """Voluntary context switches so far, by thread."""
    switches = {}
    for task in pathlib.Path(f"/proc/{pid}/task").glob("*"):
        try:
            text = (task / "status").read_text()
        except OSError:
            continue
        switches[task.name] = int(re.search(r"^voluntary_ctxt_switches:\s+(\d+)", text, re.M)[1])
    return switches


def per_second(before, after, seconds):
    return round(sum(after[t] - before[t] for t in before.keys() & after.keys()) / seconds, 1)


def peak_mib(pid):
    """The most memory the program has held, in MiB."""
    text = pathlib.Path(f"/proc/{pid}/status").read_text()
    return round(int(re.search(r"^VmHWM:\s+(\d+) kB", text, re.M)[1]) / 1024, 1)


def cpu_seconds(pid):
    fields = pathlib.Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    return (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")


class Amsel:
    """One run of `amsel call`, with --json unless `plain`."""

    def __init__(self, page, size, port=None, plain=False, window=False, extra=()):
        self.plain = plain
        # Without a page the program takes the one of the settings, which the window may then change.
        args = [PROGRAM, "call", *([f"--page={page}"] if page else []), f"--size={size}", *extra]
        # With a window the test picture stands for the camera and the window asks before the call.
        args += ["--camera=test"] if window else ["--no-window"]
        args += [] if plain else ["--json", "--stats"]
        args += [f"--address={a}" for a in ADDRESSES]
        args += [f"--port={port}"] if port else []
        args += ["--software"] if SOFTWARE else []
        self.lines = []
        self.errors = collections.deque(maxlen=200)
        self.changed = threading.Condition()
        self.over = False
        self.process = subprocess.Popen(args, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
                                        # A window speaks the language of its desktop, tests the plain one.
                                        env=os.environ if window else {**os.environ, "LC_ALL": "C.UTF-8"})
        threading.Thread(target=self.read, daemon=True).start()
        threading.Thread(target=lambda: self.errors.extend(self.process.stderr), daemon=True).start()

    def read(self):
        for line in self.process.stdout:
            with self.changed:
                if not self.plain:
                    self.lines.append(json.loads(line))
                elif not self.lines:
                    self.lines.append({"event": "link", "url": line.strip()})
                self.changed.notify_all()
        with self.changed:
            self.over = True
            self.changed.notify_all()

    def seen(self, name):
        return [line for line in self.lines if line["event"] == name]

    def event(self, name, timeout):
        """The first line of this kind, waiting for it up to `timeout` seconds."""
        with self.changed:
            self.changed.wait_for(lambda: self.seen(name) or self.over, timeout)
            return next(iter(self.seen(name)), None)

    def link(self):
        event = self.event("link", 30)
        if not event:
            check(False, f"the program prints a link; its last words: {private(' '.join(list(self.errors)[-5:])).strip() or 'none'}")
            raise Stop
        return event["url"]

    def exit(self, timeout=15):
        try:
            return self.process.wait(timeout)
        except subprocess.TimeoutExpired:
            return None

    def stop(self):
        if self.process.poll() is None:
            self.process.send_signal(signal.SIGINT)
            if self.exit(5) is None:
                self.process.kill()
                self.process.wait()


class Capture:
    """Everything that leaves through dummy0, with one packet of our own as a control."""

    def __init__(self):
        self.file = OUT / f"{case_name}.pcap"
        self.file.unlink(missing_ok=True)
        self.process = subprocess.Popen(
            ["tcpdump", "-i", "dummy0", "-nn", "-U", "--immediate-mode", "-Z", "root", "-w", str(self.file)],
            stderr=subprocess.PIPE, text=True)
        self.listening = any("listening on" in line for line in self.process.stderr)
        if self.listening:
            with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
                s.sendto(b"control", (CONTROL, 9))

    def judge(self):
        time.sleep(0.5)
        self.process.send_signal(signal.SIGINT)
        self.process.communicate(timeout=10)
        if not self.listening:
            return report("BLOCKED", "no contact to the outside: tcpdump does not run here")
        lines = subprocess.run(["tcpdump", "-nn", "-r", str(self.file)], capture_output=True, text=True,
                               check=True).stdout.splitlines()
        control, outside = False, collections.Counter()
        for line in lines:
            words = line.split()
            if len(words) < 5 or words[1] not in ("IP", "IP6"):
                outside[" ".join(words[1:5])] += 1
                continue
            target = words[4].rstrip(":")
            try:
                address = ipaddress.ip_address(target)
            except ValueError:
                address = ipaddress.ip_address(target.rsplit(".", 1)[0])
            if str(address) == CONTROL and target.endswith(".9"):
                control = True
            elif not any(address in network for network in LOCAL_ONLY):
                outside[target] += 1
        if outside:
            check(False, "no contact to the outside: " + ", ".join(f"{t} ({n})" for t, n in outside.items()))
        elif not control:
            report("BLOCKED", "no contact to the outside: the control packet was not recorded")
        else:
            check(True, "no contact to the outside")


def until(page, expression, timeout):
    """Polls the page. `wait_for_function` would need eval, which the page's policy forbids."""
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        value = page.evaluate(expression)
        if value:
            return value
        page.wait_for_timeout(100)
    return None


def mark(page, name):
    return f"performance.getEntriesByName('{name}')[0]?.startTime"


def stats(page):
    return page.evaluate("async () => [...(await pc.getStats()).values()]")


def frame_counts(page):
    """What the page's worker has encrypted, decrypted, refused and held back for want of a key."""
    return page.evaluate("""() => new Promise(resolve => {
      pc.worker.onmessage = event => resolve(event.data);
      pc.worker.postMessage('count');
    })""")


def only_resent(frames, entries):
    """The browser puts a picture together twice when the program sent its packets again and they arrived
    both times. So there are never more repeated pictures than packets sent again."""
    again = rtp(entries, "inbound-rtp", "video").get("retransmittedPacketsReceived", 0)
    check(frames["repeated"] <= again,
          f"pictures come twice only from packets sent again: {frames['repeated']} pictures, {again} packets")


def rtp(entries, direction, kind):
    # Chromium and WebKit list an empty audio entry with SSRC 0.
    found = [e for e in entries if e["type"] == direction and e.get("kind") == kind and e.get("ssrc") != 0]
    return found[0] if found else {}


def press(page, button):
    """The buttons of a running call go after a while; the pointer brings them back."""
    page.mouse.move(5, 5)
    page.mouse.move(9, 9)
    page.click(button)


def button_press(page, name):
    """Presses a button of the start. If it cannot, tells which one and what the page shows."""
    try:
        page.click(f"#{name}", timeout=10000)
    except Error as error:
        check(False, f"the button “{name}” cannot be pressed")
        # The last lines of Playwright's log say what it waited for; a link may be among them.
        for line in private(error).splitlines()[-6:]:
            print(f"         {line.strip()}", flush=True)
        # A page which hangs answers no script, so only questions with a time limit are asked.
        try:
            view = page.get_attribute("body", "data-view", timeout=3000)
            state = private(page.text_content("#state", timeout=3000))
            print(f"         the page is at “{view}” and says “{state}”", flush=True)
        except Error:
            print("         the page does not answer", flush=True)
        raise Stop from None


class Guests:
    def __init__(self, browser, case):
        self.browser = browser
        self.case = case

    def open(self, url, script=None):
        """A new person opens the link and joins as soon as the button allows it."""
        permissions = {"permissions": ["camera", "microphone"]} if self.case["browser"] == "webkit" else {}
        context = self.browser.new_context(locale="en-US", **permissions)
        # WebKit for Linux encodes nothing once its mock camera is asked for a size; see the report.
        if self.case["size"] == 540 and self.case["browser"] != "webkit":
            context.add_init_script(SMALL)
        if script:
            context.add_init_script(script)
        # The introduction of the first time is tested in tests/test_page.py.
        context.add_init_script("try { localStorage.setItem('amsel-tour', '1'); } catch {}")
        if url.startswith(OLD_PAGE):
            serve_addresses(context)
        page = context.new_page()
        page.goto(url)
        button_press(page, "preview")
        button_press(page, "join")
        return page


def serve_addresses(context):
    """Both addresses of the guest page, out of this folder: nothing here reaches a network."""
    def serve(address, folder):
        # One argument only: to a handler with more, Playwright hands the request as the second one.
        context.route(f"{address}**", lambda route: route.fulfill(
            path=folder / (route.request.url[len(address):].split("?")[0] or "index.html")))

    serve(OLD_PAGE, ROOT / "web/moved")
    serve(NEW_PAGE, ROOT / "web")


def moved(guests, _page_url):
    """A link to the old address of the guest page leads into a call on the new one."""
    amsel = Amsel(OLD_PAGE, 540)
    try:
        url = amsel.link()
        page = guests.open(url)
        check(page.url == NEW_PAGE + url[len(OLD_PAGE):], "an old link goes on to the new address, its part after “#” whole")
        check(amsel.event("connected", 30) is not None, "and leads into the call")
        page.context.close()
    finally:
        amsel.stop()


def wrong_secret(guests, url, amsel):
    page_url, fragment = url.split("#")
    changed = fragment[:5] + ("B" if fragment[5] == "A" else "A") + fragment[6:]
    page = guests.open(f"{page_url}#{changed}")
    refused = amsel.event("refused", 10)
    check(refused is not None and refused["reason"] == "wrong-secret", "a wrong secret is refused")
    check(amsel.event("connected", 3) is None and page.evaluate(mark(page, "connected")) is None,
          "a wrong secret never connects")
    page.context.close()


def second_guest(guests, url, amsel, first):
    before = rtp(stats(first), "inbound-rtp", "video").get("framesDecoded", 0)
    page = guests.open(url)
    end = time.monotonic() + 10
    while time.monotonic() < end and not any(e["reason"] == "busy" for e in amsel.seen("refused")):
        page.wait_for_timeout(100)
    check(any(e["reason"] == "busy" for e in amsel.seen("refused")), "a second guest is refused")
    page.wait_for_timeout(3000)
    check(page.evaluate(mark(page, "connected")) is None, "the second guest never connects")
    page.context.close()
    after = rtp(stats(first), "inbound-rtp", "video").get("framesDecoded", 0)
    check(after > before and not amsel.seen("ended"), "the first call goes on meanwhile")


def link_is_dead(guests, url, size):
    page = guests.open(url)
    page.wait_for_timeout(3000)
    check(page.evaluate(mark(page, "connected")) is None, "after the call the link does not connect")
    page.context.close()
    # The same port again, as a next call with a forwarded port would use it.
    page_url, fragment = url.split("#")
    data = base64.urlsafe_b64decode(fragment + "=" * (-len(fragment) % 4))
    # Behind the version, the secret, the fingerprint, and the kind and bytes of the IPv4 address.
    later = Amsel(page_url, size, port=int.from_bytes(data[70:72]))
    try:
        later.link()
        page = guests.open(url)
        refused = later.event("refused", 10)
        check(refused is not None and refused["reason"] == "wrong-secret" and not later.seen("connected"),
              "the next call on the same port refuses the old link")
        page.context.close()
        later.stop()
        check(later.exit() == 130, "Ctrl+C ends a waiting call with status 130")
    finally:
        later.stop()


def without_encryption(playwright, page_url):
    """A real browser which cannot encrypt frames: WebKit for Linux as it comes."""
    browser = playwright.webkit.launch()
    amsel = Amsel(page_url, 540)
    try:
        page = browser.new_page(locale="en-US")
        page.goto(amsel.link())
        said = state_says(page, "This browser cannot encrypt the call from end to end.", 5)
        check(bool(said) and page.is_hidden("#preview") and not amsel.seen("connected"),
              "a browser which cannot encrypt frames gets no call")
    finally:
        amsel.stop()
        browser.close()


def devices_are_told(page, amsel):
    """The program says when the guest switches its microphone or camera off, and on again. The other
    direction is in tests/window.py, where the program has its buttons."""
    def last():
        said = amsel.seen("other-side")
        return (said[-1]["microphone"], said[-1]["camera"]) if said else None

    for button, wanted, what in (("mute", (False, True), "microphone off"), ("camera", (False, False), "camera off"),
                                 ("mute", (True, False), "microphone on again"), ("camera", (True, True), "camera on again")):
        page.evaluate(f"document.getElementById('{button}').click()")
        end = time.monotonic() + 8
        while last() != wanted and time.monotonic() < end:
            page.wait_for_timeout(100)
        check(last() == wanted, f"the program is told: {what}")


def caller_hangs_up(guests, url_page, size):
    """The program ends the call; the guest page has to notice at once and free camera and microphone."""
    amsel = Amsel(url_page, size)
    try:
        page = guests.open(amsel.link())
        if not until(page, mark(page, "connected"), 15) or not amsel.event("connected", 5):
            check(False, "connected for the hang-up of the program")
            raise Stop
        check(page.evaluate("sendReport(JSON.stringify(makeReport(), null, 1))") is True and bool(amsel.event("report", 5)), "this browser can send its report to the program")
        devices_are_told(page, amsel)
        amsel.process.send_signal(signal.SIGINT)
        over = until(page, "document.querySelector('#leave').hidden"
                     " && [...media.getTracks()].every(t => t.readyState === 'ended')", 5)
        check(bool(over), "the page ends the call within 5 s after the program hangs up")
        page.context.close()
    finally:
        amsel.stop()


def kept_reports(guests, page_url, size):
    """Both reports lie with the host, also after a hard end; whoever says no sends and gets none."""
    before = os.environ.get("XDG_STATE_HOME")
    off = "try { localStorage.setItem('amsel-reports', 'off'); } catch {}"
    try:
        for who, script, extra in (("", None, ()), ("the guest", off, ()), ("the host", None, ("--no-reports",))):
            state = pathlib.Path(tempfile.mkdtemp())
            os.environ["XDG_STATE_HOME"] = str(state)
            amsel = Amsel(page_url, size, extra=extra)
            try:
                page = guests.open(amsel.link(), script)
                if not until(page, mark(page, "connected"), 15) or not amsel.event("connected", 5):
                    check(False, "connected for the reports which are kept")
                    raise Stop
                page.wait_for_timeout(9000)
                # A hard end: nothing is left to be written afterwards.
                amsel.process.kill()
                amsel.process.wait()
                files = list((state / "amsel" / "reports").glob("*.json"))
                text = files[0].read_text() if len(files) == 1 else "{}"
                kept, told = json.loads(text), page.evaluate("hostReport?.side === 'host'")
                if who == "the host":
                    check(not files and not told, "with --no-reports nothing is kept and the guest gets none")
                    check(not page.evaluate("Boolean(pc?.collects)"), "and the guest is not asked for one")
                    continue
                check(kept.get("side") == "host" and bool(kept.get("timeline")), f"the host keeps one record{who and ', also if the guest says no'}")
                check(not PRIVATE.search(text) and not any(a in text for a in ADDRESSES), "the record holds nothing private")
                if who:
                    check("guest" not in kept and not told, "a guest who says no sends no report and gets none")
                else:
                    check(bool(kept.get("guest", {}).get("timeline")), "the record holds the report of the guest, after a hard end as well")
                    check(told, "the guest has the report of the host")
                    check("host" in page.evaluate("makeReport()"), "and “Report a problem” holds both")
            finally:
                amsel.stop()
                page.context.close()
                shutil.rmtree(state, ignore_errors=True)
    finally:
        if before is None:
            os.environ.pop("XDG_STATE_HOME", None)
        else:
            os.environ["XDG_STATE_HOME"] = before


def late_worker(guests, page_url, size):
    """The worker of the page starts seconds after the connection. Not one frame may leave without it."""
    amsel = Amsel(page_url, size)
    try:
        page = guests.open(amsel.link(), LATE)
        check(until(page, mark(page, "connected"), 20) is not None and page.evaluate("window.late"),
              "with a worker which starts late the call begins")
        check(until(page, mark(page, "first-frame"), 10) is not None, "and shows a picture")
        amsel.event("stats", 15)
        told = amsel.seen("stats")
        check(bool(told) and told[-1]["opened"] > 0 and told[-1]["refused"] == 0,
              "and nothing has left the page before it was encrypted: "
              + (f"{told[-1]['opened']} decrypted, {told[-1]['refused']} refused {told[-1]['refused_why'] or ''}" if told else "no report"))
        page.context.close()
    finally:
        amsel.stop()


def network(command):
    """net_out or net_back of tests/net.sh, which exports them to this process."""
    subprocess.run(["bash", "-c", command], check=True)


def state_says(page, text, timeout):
    return until(page, f"document.querySelector('#state').textContent.includes('{text}')", timeout)


def pictures_go_on(page, timeout=10):
    decoded = lambda: rtp(stats(page), "inbound-rtp", "video").get("framesDecoded", 0)
    start = None
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        now = decoded()
        start = now if start is None or now < start else start
        if now > start + 30:
            return True
        page.wait_for_timeout(200)
    return False


# Keeps every connection the page makes.
PEERS = """window.peers = [];
window.RTCPeerConnection = class extends RTCPeerConnection {
  constructor(...args) { super(...args); window.peers.push(this); }
};"""


def interrupted(guests, page_url):
    """The network goes away for a while, for longer, and for too long."""
    amsel = Amsel(page_url, 540, port=PORT)
    try:
        page = guests.open(amsel.link(), PEERS)
        if not check(bool(until(page, mark(page, "connected"), 15) and amsel.event("connected", 5)), "connected"):
            raise Stop
        page.wait_for_timeout(3000)

        network(f"net_out {PORT}")
        page.wait_for_timeout(12000)
        network("net_back")
        check(bool(state_says(page, "Connected.", 15)) and pictures_go_on(page) and not amsel.seen("ended"),
              "after 12 s without network the call goes on")

        page.wait_for_timeout(3000)
        before = len(amsel.seen("interrupted")), len(amsel.seen("resumed"))
        page.evaluate("() => { window.first = pc; }")
        start = time.monotonic()
        network(f"net_out {PORT}")
        said = state_says(page, "interrupted", 15)
        # Two attempts at once, as after the page has slept.
        page.evaluate("() => { reconnect(); reconnect(); }")
        page.wait_for_timeout(max(0, 20 - (time.monotonic() - start)) * 1000)
        network("net_back")
        check(bool(said), "the page says that the connection is interrupted")
        check(bool(state_says(page, "Connected.", 15)) and pictures_go_on(page),
              "after a longer break the call goes on")
        check(page.evaluate("() => pc !== window.first"), "a new connection has taken over")
        check(page.evaluate("() => peers.filter(p => p.connectionState !== 'closed').length") == 1,
              "no other connection stays open")
        end = time.monotonic() + 10
        while time.monotonic() < end and len(amsel.seen("resumed")) <= before[1]:
            page.wait_for_timeout(100)
        check(len(amsel.seen("interrupted")) > before[0] and len(amsel.seen("resumed")) > before[1],
              "the program reports the break and the return")

        network(f"net_out {PORT}")
        lost = state_says(page, "The connection was lost.", 50)
        ended = amsel.event("ended", 20)
        network("net_back")
        check(bool(lost), "after 30 s without network the page gives up")
        check(page.is_hidden("#retry"), "the page offers no new attempt for a used link")
        check(ended is not None and ended["reason"] == "lost" and amsel.exit() == 0,
              "after 30 s without network the program ends the call as lost")
        check(not any("new link" in line for line in amsel.errors),
              "the terminal does not tell the host to ask for a new link")
        page.context.close()
    finally:
        amsel.stop()


# Devices which fail when the test says so: `failing.video` is the name of an error or a kind of picture.
FAILING = """window.failing = {};
const real = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
navigator.mediaDevices.getUserMedia = async wanted => {
  const { video, audio } = window.failing;
  if (wanted.video && /Error$/.test(video ?? '')) throw new DOMException('test', video);
  if (wanted.video && video) {
    const canvas = Object.assign(document.createElement('canvas'), { width: 640, height: 360 });
    const c = canvas.getContext('2d');
    if (video === 'small') [canvas.width, canvas.height] = [320, 180];
    c.fillStyle = { black: '#000', dark: '#151515' }[video] ?? '#888';
    if (video !== 'still') setInterval(() => c.fillRect(0, 0, 640, 360), 50);
    else c.fillRect(0, 0, 640, 360);
    return canvas.captureStream(video === 'still' ? 0 : 30);
  }
  if (wanted.audio && audio === 'silent') return new AudioContext().createMediaStreamDestination().stream;
  return real(wanted);
};
const start = HTMLMediaElement.prototype.play;
HTMLMediaElement.prototype.play = function () {
  return window.failing.play ? Promise.reject(new DOMException('test', 'NotAllowedError')) : start.call(this);
};"""
# Values and keys which the test can spoil: `failing.limit` is what the browser says it is limited by
# (nothing in the container makes a real one say so),
# and `spoil()` gives the worker a wrong key, so that pictures (3) or sound (2) arrive and cannot be used.
SPOILED = FAILING + """
const values = RTCPeerConnection.prototype.getStats;
RTCPeerConnection.prototype.getStats = async function (...args) {
  const found = await values.apply(this, args);
  if (!window.failing.limit) return found;
  // The test sound of the program is mostly silence, a person who speaks is not.
  const spoiled = { 'outbound-rtp': { qualityLimitationReason: window.failing.limit }, 'inbound-rtp': { silentConcealedSamples: 0 } };
  return new Map([...found].map(([id, v]) => [id, { ...v, ...spoiled[v.type] }]));
};
const post = Worker.prototype.postMessage;
Worker.prototype.postMessage = function (message, ...more) {
  if (Array.isArray(message) && message.length > 1) this.lanes = message;
  return post.call(this, message, ...more);
};
// Pictures of 16384 by 16384 points, encrypted as they should be, which no decoder takes.
const JUNK = Uint8Array.from('000000016742c03eda0010000080190000000168ce3c80000000016588841112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e'.match(/../g), x => parseInt(x, 16));
window.Blob = class extends Blob {
  constructor(parts, options) {
    super(parts.map(p => typeof p !== 'string' ? p : p.replace('await seal(lane, clear, data)', 'await seal(lane, clear, self.junk ?? data)')
      .replace("if (data === 'count')", "if (data.junk) return self.junk = data.junk;\\n    if (data === 'count')")), options);
  }
};
window.junk = () => pc.worker.postMessage({ junk: JUNK });
window.spoil = (worker, kid) => worker.postMessage([{ ...worker.lanes[kid], key: worker.lanes[kid ^ 1].key }]);"""
# A worker which starts late, as on a busy phone, and is held up once more at its first stream.
LATE = """window.Blob = class extends Blob {
  constructor(parts, options) {
    const wait = ms => `for (const t = Date.now(); Date.now() - t < ${ms};);`;
    super(parts.map(p => typeof p !== 'string' ? p : p.replace('self.onrtctransform =', `${wait(2000)} let late = true;\\n$&`)
      .replace("self.postMessage('begun');", `$& if (late) { late = false; ${wait(1000)} }`)), options);
    window.late = parts.some(p => typeof p === 'string' && p.includes("self.postMessage('begun');"));
  }
};"""
STOP = """kind => {
  const track = media.getTracks().find(t => t.kind === kind);
  Object.defineProperty(track, 'muted', { value: true });
  track.dispatchEvent(new Event('mute'));
}"""
UNPLUG = """kind => {
  const track = media.getTracks().find(t => t.kind === kind);
  track.stop();
  track.dispatchEvent(new Event('ended'));
}"""
PRIVATE = re.compile(r"\d+\.\d+\.\d+\.\d+|[0-9a-f]{0,4}::|(?:[0-9a-f]{1,4}:){3}|https?:|\d{3} \d{3}|Mozilla|/home|/dev")


def card(page, title, timeout):
    """Whether this trouble is told on the card in time."""
    return until(page, f"!document.getElementById('card').hidden && document.getElementById('cardTitle').textContent === '{title}'", timeout)


def steps(page):
    return page.evaluate("timeline.filter(e => e.trouble).map(e => [e.trouble, e.step, e.do ?? e.helped ?? ''].join(' ').trim())")


@contextlib.contextmanager
def runtime_folder():
    """The folder for sockets, which a desktop gives every program and the container does not have."""
    with tempfile.TemporaryDirectory() as folder:
        os.environ["XDG_RUNTIME_DIR"] = folder
        try:
            yield
        finally:
            del os.environ["XDG_RUNTIME_DIR"]


def reports(page, amsel, url):
    """Both reports belong together and hold nothing private."""
    asked = subprocess.run([PROGRAM, "report"], capture_output=True, text=True, timeout=20)
    if not check(asked.returncode == 0, "“amsel report” gives the report of the running call"):
        return None
    ours, theirs = json.loads(asked.stdout), page.evaluate("makeReport()")
    check(len(set(ours["calls"]) & set(theirs["calls"])) > 0, "both reports carry the same name of the call")
    # Both write down their values every five seconds. The beginning itself is gone after ten minutes.
    ends = [r["timeline"][-1]["at"] for r in (ours, theirs)]
    check(abs(ends[0] - ends[1]) < 8, f"both reports count from the same moment, their last entries are at {ends} s")
    secrets = [url.split("#")[1][:20], amsel.seen("code")[-1]["code"], *ADDRESSES,
               *page.evaluate("media.getTracks().map(t => t.label).filter(Boolean)")]
    for side, text in (("program", json.dumps(ours)), ("page", json.dumps(theirs))):
        held = PRIVATE.search(text)
        check(not held and not any(s in text for s in secrets), f"the report of the {side} holds nothing private")
    (OUT / f"{case_name}.reports.json").write_text(json.dumps([ours, theirs], indent=1) + "\n")
    return ours


@runtime_folder()
def calm(guests, page_url, minutes=30):
    """A call without a trouble, in which nothing may be reported."""
    amsel = Amsel(page_url, 720)
    try:
        url = amsel.link()
        page = guests.open(url)
        if not check(bool(until(page, mark(page, "connected"), 15)), "connected"):
            raise Stop
        for _ in range(minutes):
            page.wait_for_timeout(60000)
        check(not amsel.seen("trouble"), f"{minutes} minutes: the program reports no trouble {amsel.seen('trouble')[:4]}")
        check(not steps(page) and not amsel.seen("ended"), f"{minutes} minutes: the page reports no trouble {steps(page)[:4]}")
        reports(page, amsel, url)
    finally:
        amsel.stop()


@runtime_folder()
def troubles(guests, page_url):
    """Devices and network fail one by one: found, repaired, or told with the right advice."""
    lost = subprocess.run([PROGRAM, "report"], capture_output=True, text=True, timeout=20, env={"LC_ALL": "C.UTF-8"})
    check(lost.returncode == 1 and "XDG_RUNTIME_DIR is not set" in lost.stderr, "a report which cannot be looked for says why")
    none = subprocess.run([PROGRAM, "report"], capture_output=True, text=True, timeout=20)
    check(none.returncode == 1 and not none.stdout and "No call is running." in none.stderr, "without a call there is no report")
    amsel = Amsel(page_url, 540, port=PORT)
    try:
        url = amsel.link()
        page = guests.open(url, FAILING)
        if not check(bool(until(page, mark(page, "connected"), 15) and amsel.event("connected", 5)), "connected"):
            raise Stop
        page.wait_for_timeout(12000)
        check(not steps(page) and not amsel.seen("trouble"), f"a good call has no trouble {steps(page)} {amsel.seen('trouble')}")

        for kind, tracks in (("camera", "Video"), ("microphone", "Audio")):
            page.evaluate(UNPLUG, tracks.lower())
            back = until(page, f"media.get{tracks}Tracks()[0]?.readyState === 'live' && signs.{kind} === 'on'", 6)
            check(bool(back) and page.is_hidden("#card"), f"a {kind} which goes and comes back needs nobody")
            page.wait_for_timeout(8000)
            check(f"{kind}-gone over reopen-{kind}" in steps(page), f"what helped the {kind} is remembered")

        page.evaluate("() => { failing.video = 'NotAllowedError'; }")
        page.evaluate(UNPLUG, "video")
        check(bool(card(page, "The camera is blocked.", 8)), "a blocked camera is told on the card")
        page.evaluate("() => { failing.video = null; }")
        press(page, "#cardDo")
        check(bool(until(page, "document.getElementById('card').hidden && signs.camera === 'on'", 8)), "its button brings the camera back")

        page.evaluate("() => { failing.play = true; play(); }")
        check(bool(card(page, "You cannot hear the other side yet.", 8)), "sound which waits for a tap is told")
        page.evaluate("() => { failing.play = false; }")
        press(page, "#cardDo")
        check(bool(until(page, "document.getElementById('card').hidden", 5)), "its button starts the sound")

        # Three at once: the first of the list is told, the timeline knows them all.
        page.evaluate("() => { failing.video = 'black'; failing.audio = 'silent'; }")
        page.evaluate("() => { ATTEMPTS['reopen-microphone'](); ATTEMPTS['reopen-camera'](); }")
        # A stuck picture opens a new connection, under load at any moment, and its counters begin anew.
        check(bool(until(page, "signs.microphone === 'silent'", 20)), "the microphone is found to be silent")
        page.evaluate("() => { window.before = pc; window.anew = performance.now(); ATTEMPTS['restart-picture'](); }")
        check(bool(until(page, "pc !== before && !broken", 15)), "a new connection is opened for the picture")
        network(f"net_limit {PORT} down delay 20ms loss 25%")
        check(bool(card(page, "The other side cannot hear you.", 45)), f"a silent microphone is told {steps(page)[-6:]}")
        check(not page.evaluate("timeline.some(e => e.at > anew && e.microphone === 'on')"), "the new connection does not take it for a working one")
        until(page, "['camera-black', 'loss'].every(id => timeline.some(e => e.trouble === id && e.step === 'advise'))", 20)
        said = steps(page)
        check("camera-black try reopen-camera" in said and "camera-black advise" in said, "a black picture: the camera is tried once, then it is told")
        check("loss advise" in said, "lost packets are told")
        check(any(e["id"] == "loss-out" and e["step"] == "advise" for e in amsel.seen("trouble")), "the program tells the loss as well")
        network("net_back")
        page.evaluate("() => { failing = {}; ATTEMPTS['reopen-microphone'](); }")
        page.evaluate("() => { failing.video = 'still'; ATTEMPTS['reopen-camera'](); }")
        check(bool(until(page, "timeline.some(e => e.trouble === 'camera-frozen' && e.step === 'advise')", 45)), f"a picture which stands still is told {steps(page)[-4:]}")
        page.evaluate("() => { failing.video = null; ATTEMPTS['reopen-camera'](); }")
        check(bool(until(page, "document.getElementById('card').hidden && doctor.told().every(r => r.level === 'hint')", 30)), f"all is well again {page.evaluate('doctor.told().map(r => r.id)')}")

        press(page, "#more")
        page.select_option("#mode", "advanced")
        page.click("#close")
        check(bool(until(page, "document.querySelectorAll('#liveValues li').length === 7", 5)), "“Advanced” shows the values over the picture")
        press(page, "#more")
        page.evaluate("$('report').open = true")
        # The call goes on while the person reads: what was shown is sent, not what came after it.
        shown = json.loads(page.text_content("#reportShown"))
        check(bool(until(page, f"timeline.length > {len(shown['timeline'])}", 15)), "the timeline goes on behind the preview")
        page.click("#send")
        check(bool(until(page, "$('sent').textContent.includes('has your report now')", 15)) and len(amsel.seen("report")) == 1,
              f"“Send to the other side” brings the report to the program: {page.text_content('#sent')}")
        check(page.locator("#parts li").count() == 6 and "trouble" not in page.text_content("#parts"),
              f"“All parts of the call”: {page.locator('#parts').inner_text()!r}" if page.is_visible("#parts") else "“All parts of the call” names six parts")
        page.click("#close")
        both = reports(page, amsel, url)
        check(both and both["guest"]["calls"] == both["calls"] and len(both["guest"]["timeline"]) > 20,
              "“amsel report” holds the report of the guest as well")
        check(both and both["guest"]["timeline"] == shown["timeline"] and both["guest"]["made"] == shown["made"],
              "the report which was sent is the one the preview showed")
        page.context.close()
    finally:
        network("net_back 2>/dev/null || true")
        amsel.stop()


def unheard(_guests, page_url):
    """Nobody comes: after two minutes the program names the firewall."""
    amsel = Amsel(page_url, 540)
    try:
        amsel.link()
        time.sleep(110)
        early = amsel.seen("trouble")
        time.sleep(20)
        said = [e["id"] for e in amsel.seen("trouble") if e["step"] == "advise"]
        check(not early and said == ["nobody-heard"], "after two minutes without a packet the program names the firewall, not before")
        check(any("firewall" in line for line in amsel.errors), "the words are on the terminal")
    finally:
        amsel.stop()


def devices(guests, page_url):
    """The devices and values which `troubles` leaves out."""
    advised = lambda rule: until(page, f"timeline.some(e => e.trouble === '{rule}' && e.step === 'advise')", 40)
    amsel = Amsel(page_url, 540, port=PORT)
    try:
        page = guests.open(amsel.link(), FAILING + """
          navigator.getBattery = async () => Object.assign(new EventTarget(), { level: .05, charging: false });""")
        if not check(bool(until(page, mark(page, "connected"), 15) and amsel.event("connected", 5)), "connected"):
            raise Stop
        check(bool(advised("battery-low")), "an almost empty battery is told")
        for error, title in (("NotFoundError", "No camera was found."), ("NotReadableError", "Another app is using the camera.")):
            page.evaluate("name => { failing.video = name; return ATTEMPTS['reopen-camera'](); }", error)
            check(bool(card(page, title, 12)), f"{error}: “{title}”")
        page.evaluate("() => { failing.video = 'dark'; return ATTEMPTS['reopen-camera'](); }")
        network(f"net_limit {PORT} down delay 700ms limit 2000")

        page.evaluate(STOP, "audio")
        check(bool(until(page, "timeline.some(e => e.trouble === 'microphone-stopped' && e.helped === 'reopen-microphone')", 25)),
              "a microphone the system has switched off is opened anew")
        page.evaluate("() => { Object.defineProperty($('remote'), 'sinkId', { value: 'unplugged', configurable: true }); }")
        page.evaluate("""() => {
          navigator.mediaDevices.enumerateDevices = async () => [{ kind: 'audiooutput', deviceId: 'default', label: 'Test' }];
          return devices();
        }""")
        check(bool(card(page, "You cannot hear the other side.", 15)), "a speaker which is gone is told")
        page.evaluate("() => { delete $('remote').sinkId; return devices(); }")
        check(bool(until(page, "document.getElementById('card').hidden", 10)), "the card goes with the trouble")
        for rule in ("camera-dark", "delay"):
            check(bool(advised(rule)), f"{rule} is told")
        page.context.close()
    finally:
        network("net_back 2>/dev/null || true")
        amsel.stop()


def faults(guests, page_url):
    """Pictures, sound and network which go wrong in ways neither `troubles` nor `devices` has."""
    step = lambda rule, how: f"timeline.some(e => e.trouble === '{rule}' && {how})"
    advised = lambda rule, time=45: until(page, step(rule, "e.step === 'advise'"), time)
    told = lambda rule: any(e["id"] == rule and e["step"] == "advise" for e in amsel.seen("trouble"))
    amsel = Amsel(page_url, 540, port=PORT)
    try:
        page = guests.open(amsel.link(), SPOILED)
        if not check(bool(until(page, mark(page, "connected"), 15) and amsel.event("connected", 5)), "connected"):
            raise Stop
        page.wait_for_timeout(6000)
        page.evaluate(STOP, "video")
        check(bool(until(page, step("camera-stopped", "e.helped === 'reopen-camera'"), 25)),
              "a camera the system has switched off is opened anew")

        page.evaluate("spoil(pc.worker, 3)")
        healed = until(page, step("picture-stuck", "e.step === 'over'"), 60)
        check(bool(healed) and pictures_go_on(page), f"a picture which stands still comes back {steps(page)[-6:]}")
        check(page.is_hidden("#card") and not amsel.seen("ended"), "nobody has to do anything for it")

        page.evaluate("() => { failing.limit = 'cpu'; failing.video = 'small'; ATTEMPTS['reopen-camera'](); spoil(pc.worker, 2); }")
        check(bool(card(page, "The sound breaks up.", 40)),
              f"sound which breaks up is told {page.evaluate('timeline.map(e => e.gaps).filter(n => n > 0.05)')}")
        check(bool(advised("device-busy")), "a device which is too busy is told")
        end = time.monotonic() + 45
        while time.monotonic() < end and not told("picture-small"):
            page.wait_for_timeout(200)
        check(told("picture-small"), "the program tells that the picture of the guest is small")
        page.evaluate("() => { failing = {}; ATTEMPTS['reopen-camera'](); pc.worker.postMessage([pc.worker.lanes[2]]); }")
        check(bool(until(page, "document.getElementById('card').hidden && !doctor.told().length", 40)), "all of that goes again")

        page.context.set_offline(True)
        network(f"net_out {PORT}")
        check(bool(card(page, "You are not connected to the internet.", 15)), "a device without a network says so")
        network("net_back")
        page.context.set_offline(False)
        check(bool(until(page, "!broken && document.getElementById('card').hidden", 30)) and pictures_go_on(page),
              f"with the network the call comes back by itself {page.evaluate('doctor.told().map(r => r.id)')}")

        page.evaluate("junk()")
        status = amsel.exit(60)
        check(status == 1 and told("decoder-failed") and any("cannot be decoded" in line for line in amsel.errors),
              f"pictures nobody can decode end the call after five new starts {[(e['id'], e['step']) for e in amsel.seen('trouble')[-3:]]}")
        page.context.close()
    finally:
        network("net_back 2>/dev/null || true")
        amsel.stop()


def bad_network(guests, name, page_url):
    """25 seconds over a bad network. Returns what the guest saw of it."""
    netem, gates = BAD_NETWORKS[name]
    amsel = Amsel(page_url, 720, port=PORT)
    try:
        page = guests.open(amsel.link())
        if not until(page, mark(page, "connected"), 15) or not amsel.event("connected", 5):
            check(False, "connected")
            raise Stop
        page.wait_for_timeout(3000)

        def sample():
            entries = stats(page)
            video, audio = rtp(entries, "inbound-rtp", "video"), rtp(entries, "inbound-rtp", "audio")
            return {"at": time.monotonic(), "frames": video.get("framesDecoded", 0),
                    "height": video.get("frameHeight", 0),
                    "concealed": audio.get("concealedSamples", 0), "total": audio.get("totalSamplesReceived", 0)}

        network(f"net_limit {PORT} {'up' if name.endswith('-up') else 'down'} {netem}")
        samples = [sample()]
        while samples[-1]["at"] - samples[0]["at"] < 25:
            page.wait_for_timeout(250)
            samples.append(sample())
        network("net_back")
        entries, frames = stats(page), frame_counts(page)
        check(frames["opened"] > 0 and frames["refused"] == 0,
              f"the browser decrypts what arrives: {frames['opened']} frames, {frames['refused']} refused {frames.get('why', '')}")
        only_resent(frames, entries)
        press(page, "#leave")
        ended = amsel.event("ended", 20)
        check(amsel.exit() == 0, "the program exits with status 0")
        page.context.close()

        # A stretch of more than half a second without a new picture counts as standing still.
        frozen, moved = 0.0, samples[0]
        for before, now in zip(samples, samples[1:]):
            if now["frames"] != moved["frames"] or now is samples[-1]:
                gap = now["at"] - moved["at"]
                frozen += gap if gap > 0.5 else 0
                moved = now
        end = samples[-1]
        ten = next(s for s in samples if end["at"] - s["at"] <= 10)
        total = end["total"] - ten["total"]
        found = {
            "freeze_s": round(frozen, 2),
            "fps_end": round((end["frames"] - ten["frames"]) / (end["at"] - ten["at"]), 1),
            "concealed_end_pct": round((end["concealed"] - ten["concealed"]) / total * 100, 1) if total else 100,
            "height_end": end["height"],
        }
        if ended:
            found["sound_pct"] = round(ended["audio_ms"] / 10 / ended["seconds"], 1)
        for key, limit in gates.items():
            least = key in ("fps_end", "sound_pct")
            check(found[key] >= limit if least else found[key] <= limit,
                  f"{key} {found[key]}, {'at least' if least else 'at most'} {limit}")
        report("PASS", "seen: " + ", ".join(f"{k} {v}" for k, v in found.items()))
        return found
    finally:
        network("tc qdisc del dev lo root 2>/dev/null || true")
        amsel.stop()


def controls(page, amsel):
    """Microphone off, camera off and on again, and the panel “More”, in a running call."""
    loud = "async () => [...(await pc.getStats()).values()].find(x => x.type === 'media-source' && x.kind === 'audio')"
    sent = lambda: rtp(stats(page), "outbound-rtp", "video").get("framesEncoded", 0)
    press(page, "#mute")
    until(page, f"({loud})().then(x => x.audioLevel === 0)", 5)
    before = page.evaluate(loud)["totalAudioEnergy"]
    page.wait_for_timeout(1000)
    check(page.evaluate(loud)["totalAudioEnergy"] == before and page.text_content("#mute") == "Muted"
          and "Your microphone is off." in page.text_content("#state"), "a muted microphone sends silence")
    press(page, "#mute")
    page.wait_for_timeout(1500)
    check(page.evaluate(loud)["totalAudioEnergy"] > before, "the microphone comes back")

    press(page, "#camera")
    page.wait_for_timeout(500)
    off = sent()
    page.wait_for_timeout(1000)
    check(sent() == off and page.evaluate("media.getVideoTracks().length") == 0
          and "Your camera is off." in page.text_content("#state"), "a camera switched off stops and sends nothing")
    press(page, "#camera")
    page.wait_for_timeout(2000)
    check(sent() > off + 15 and page.text_content("#state") == "Connected.", "the camera comes back in the same call")

    press(page, "#more")
    page.wait_for_timeout(2500)
    values = page.eval_on_selector_all("#panel dd", "all => all.map(x => x.textContent)")
    check(page.text_content("#code") == amsel.seen("code")[-1]["code"] and page.is_visible("#panel"),
          "“More” shows the check code of the program")
    check(len(values) == 6 and all(v and v != "unknown" for v in values), f"“More” shows all values: {', '.join(values)}")
    page.click("#close")
    check(page.is_visible("#mute") and page.is_hidden("#panel"), "“Close” brings the buttons back")
    press(page, "#more")
    page.go_back()
    page.wait_for_selector("#panel", state="hidden", timeout=5000)
    check(page.is_visible("#mute"), "Back closes “More” and the call goes on")
    page.go_back()
    page.wait_for_timeout(1000)
    check(bool(state_says(page, "The call goes on.", 5)) and not amsel.seen("ended"),
          "Back during the call does not hang up")
    page.mouse.click(5, 5)


def transport(browser, entries, agreed):
    """What protects the packets below the encryption from end to end, as both sides tell it."""
    if not check(agreed is not None, "the program tells what protects the transport"):
        return
    told = f"{agreed['version']}, {agreed['key_exchange']}, {agreed['cipher']}"
    check(agreed["cipher"] == "SRTP_AEAD_AES_256_GCM", f"the packets are encrypted with AES-256-GCM: {told}")
    safe = agreed["version"] == "DTLS 1.3" and agreed["key_exchange"] == "X25519MLKEM768"
    if browser == "webkit" and not safe:
        report("WARN", f"the transport is not safe against a quantum computer, WebKit does not offer it: {told}")
    else:
        check(safe, f"the transport is safe against a quantum computer: {told}")
    # Not every version of a browser tells it as well.
    seen = next((e for e in entries if e["type"] == "transport"), {})
    if "srtpCipher" in seen:
        check(seen["srtpCipher"] == agreed["cipher"], f"the browser names the same cipher: {seen['srtpCipher']}")
    if "tlsVersion" in seen:
        version = {"FEFC": "DTLS 1.3", "FEFD": "DTLS 1.2"}.get(seen["tlsVersion"].upper())
        check(version == agreed["version"], f"the browser names the same version: {seen['tlsVersion']}")


def conversation(guests, case, url, amsel):
    """One whole call. Returns the measured values."""
    started = time.monotonic()
    page = guests.open(url)
    if not until(page, mark(page, "connected"), 15):
        state = page.text_content("#state")
        if guests.case["browser"] == "firefox" and "H.264" in state:
            report("BLOCKED", "this Firefox offers no H.264 video")
            raise Stop
        check(False, f"connected: the page says “{private(state)}”")
        raise Stop
    check(amsel.event("connected", 5) is not None, "connected")
    shown = page.evaluate("pc.code")
    first_frame = until(page, mark(page, "first-frame"), 10)
    check(first_frame is not None, "the page shows a first picture")
    if case["extra"]:
        page.wait_for_timeout(5000)
        second_guest(guests, url, amsel, page)
        controls(page, amsel)
    # The call lasts as long as the case says, counted from the page's side.
    elapsed = "performance.now() - performance.getEntriesByName('connected')[0].startTime"

    def wait_until(ms_before_the_end):
        page.wait_for_timeout(max(0, case["seconds"] * 1000 - ms_before_the_end - page.evaluate(elapsed)))

    wait_until(11000)
    first, first_at = wakeups(amsel.process.pid), time.monotonic()
    wait_until(3000)
    earlier = rtp(stats(page), "outbound-rtp", "video").get("framesEncoded", 0)
    wait_until(1000)
    rate = per_second(first, wakeups(amsel.process.pid), time.monotonic() - first_at)
    memory = peak_mib(amsel.process.pid)
    wait_until(0)
    entries = stats(page)
    frames = frame_counts(page)
    seconds = page.evaluate(elapsed) / 1000
    if case["extra"]:
        page.evaluate("technical()")
        page.wait_for_timeout(1000)
        seen = page.evaluate("technical()")
        check(seen is not None and len(seen) == 13 and seen["kbit_in"] > 0 and seen["path"] is not None
              and not any(a in json.dumps(seen) for a in ADDRESSES), "the page can tell its values, without an address")
    picture = rtp(entries, "inbound-rtp", "video")
    requests = {"pli": picture.get("pliCount", 0), "keyframes": picture.get("keyFramesDecoded", 0)}
    if case["extra"]:
        report("PASS", f"seen: {requests['pli']} requests for a full picture, {requests['keyframes']} full pictures")
    servers = page.evaluate("pc.getConfiguration().iceServers.length")
    press(page, "#leave")
    ended = amsel.event("ended", 20)
    check(ended is not None and ended["reason"] == "guest", "hanging up ends the call")
    # Each picture and each packet of sound was one encrypted frame. The counts are read a moment
    # after the values, so there may be more of them, never fewer.
    sent = (rtp(entries, "outbound-rtp", "video").get("framesSent", 0)
            + rtp(entries, "outbound-rtp", "audio").get("packetsSent", 0))
    check(sent > 0 and frames["sealed"] >= sent and frames["refused"] == 0,
          f"the browser sends nothing unencrypted: {sent} sent, {frames['sealed']} encrypted, "
          f"{frames['refused']} refused {frames.get('why', '')}")
    check(frames["opened"] > 0, f"the browser decrypts what arrives: {frames['opened']} frames, none refused")
    only_resent(frames, entries)
    found = steps(page)
    check(not found and not amsel.seen("trouble"), f"a good call reports no trouble {found[:4]} {amsel.seen('trouble')[:4]} "
          + str(page.evaluate("found => found ? timeline.filter(e => e.limited_by === 'network').map(e => [e.at, e.kbit_out, e.estimate_kbit, e.height_out]).slice(-6) : ''", bool(found))))
    told = amsel.seen("stats")
    check(bool(told) and told[-1]["opened"] > 0 and told[-1]["refused"] == 0,
          f"the program accepts only encrypted frames: {told[-1]['opened'] if told else 0} decrypted, "
          f"{told[-1]['refused'] if told else 0} refused {told[-1]['refused_why'] or '' if told else ''}")
    code = amsel.seen("code")
    check(len(code) == 1 and re.fullmatch(r"\d{3} \d{3}", code[0]["code"]) and code[0]["code"] == shown,
          "page and program show the same check code")
    transport(guests.case["browser"], entries, told[-1]["transport"] if told else None)
    if case["extra"]:
        fields = {"height_out", "fps_out", "height_in", "fps_in", "kbit_out", "kbit_in", "rtt_ms", "loss_out",
                  "loss_in", "estimate_kbit", "path", "limited_by", "sealed", "opened", "refused", "transport"}
        check(len(told) >= 4 and all(fields <= set(line) for line in told),
              f"{len(told)} reports of values, each with all fields")
        # Guest and program share one machine here, so the way between them is a local one.
        check(bool(told) and told[-1].get("path") == "local", "the report names the way to the guest")
        spoken = json.dumps([line for line in amsel.lines if line["event"] != "link"]) + "".join(amsel.errors)
        check(not any(a in spoken for a in ADDRESSES), "nothing but the link names an address")
    check(amsel.exit() == 0, "the program exits with status 0")
    if not ended:
        raise Stop
    page.context.close()

    video_in, video_out = rtp(entries, "inbound-rtp", "video"), rtp(entries, "outbound-rtp", "video")
    audio_in = rtp(entries, "inbound-rtp", "audio")
    wanted = case["pictures"]
    check(video_in.get("framesDecoded", 0) >= wanted,
          f"pictures reach the browser: {video_in.get('framesDecoded', 0)} decoded, {wanted} wanted")
    encoded = video_out.get("framesEncoded", 0)
    stalled = encoded <= earlier
    # WebKit for Linux stops encoding after it changes the picture size; the program lost nothing then.
    if guests.case["browser"] == "webkit" and stalled and 1 <= encoded <= ended["decoded"] + 5:
        report("WARN", f"WebKit stopped encoding after {encoded} pictures, {ended['decoded']} arrived")
    else:
        check(ended["decoded"] >= wanted,
              f"pictures reach the program: {ended['decoded']} decoded, {wanted} wanted")
    check(ended["audio_ms"] > (case["seconds"] - 5) * 1000 and ended["audio_peak"] > 1000,
          f"sound reaches the program: {ended['audio_ms']} ms, peak {ended['audio_peak']} of 32768")
    energy = audio_in.get("totalAudioEnergy")
    check(audio_in.get("bytesReceived", 0) > 0 and (energy is None or energy > 0.1),
          f"sound reaches the browser: {audio_in.get('bytesReceived', 0)} bytes, energy {energy}")
    if energy is None:
        report("SKIP", "loudness in the browser: this browser does not report it")
    if guests.case["browser"] == "chromium":
        check((video_in.get("frameWidth"), video_in.get("frameHeight")) == (case["size"] * 16 // 9, case["size"]),
              f"the browser gets {case['size']}p: {video_in.get('frameWidth')}x{video_in.get('frameHeight')}")
    remote = {ipaddress.ip_address(e.get("address") or e.get("ip"))
              for e in entries if e["type"] == "remote-candidate" and (e.get("address") or e.get("ip"))}
    check(remote <= {ipaddress.ip_address(a) for a in ADDRESSES} and servers == 0,
          "the browser only knows the addresses of the link and no ICE server")

    if guests.case["browser"] == "chromium":
        most = {540: 860, 720: 1630}[case["size"]]
        sent = sum(e.get("bytesReceived", 0) for e in entries if e["type"] == "inbound-rtp") * 8 / 1000 / seconds
        check(sent <= most, f"rate to the browser with sound: {sent:.0f} kbit/s, at most {most}")

    def kbit(direction, field):
        total = sum(e.get(field, 0) for e in entries if e["type"] == direction)
        return round(total * 8 / 1000 / seconds, 1)

    native_first = amsel.seen("first-frame")
    return {
        "first_frame_ms": round(first_frame) if first_frame else None,
        "page_open_to_end_s": round(time.monotonic() - started, 1),
        "native_first_frame_ms": native_first[0]["ms"] if native_first else None,
        "connected_ms": amsel.seen("connected")[0]["ms"],
        "wakeups_per_s": rate,
        "memory_mib": memory,
        "requests": requests,
        "native": ended,
        "page": {
            "kbit_in": kbit("inbound-rtp", "bytesReceived"),
            "kbit_out": kbit("outbound-rtp", "bytesSent"),
            "frames_decoded": video_in.get("framesDecoded"),
            "frames_encoded": video_out.get("framesEncoded"),
            "width": video_in.get("frameWidth"),
            "height": video_in.get("frameHeight"),
            "encoder": video_out.get("encoderImplementation"),
            "decoder": video_in.get("decoderImplementation"),
        },
    }


def metrics(values):
    """The numbers of one run which are compared between versions."""
    native, page = values["native"], values["page"]
    found = {
        "first_frame_page_ms": values["first_frame_ms"],
        "first_frame_program_ms": values["native_first_frame_ms"],
        "connected_program_ms": values["connected_ms"],
        "kbit_to_browser": page["kbit_in"],
        "kbit_from_browser": page["kbit_out"],
        "cpu_percent": native.get("cpu_percent"),
        "cpu_ms_per_picture": native.get("cpu_ms_per_picture"),
        "memory_mib": values["memory_mib"],
        "wakeups_per_s": values["wakeups_per_s"],
    }
    found.update({f"gpu_{engine}_percent": value for engine, value in native.get("gpu_percent", {}).items()})
    return {name: value for name, value in found.items() if value is not None}


def summarize(file, runs):
    """Writes every run and per number its mean, range and standard deviation."""
    summary = {}
    for name in runs[0]:
        values = [run[name] for run in runs if name in run]
        summary[name] = {"mean": round(statistics.mean(values), 3), "min": min(values), "max": max(values),
                         "sd": round(statistics.stdev(values), 3) if len(values) > 1 else 0}
    file.write_text(json.dumps({"runs": runs, "summary": summary}, indent=2) + "\n")


TROUBLES = {"troubles": troubles, "devices": devices, "faults": faults, "unheard": unheard, "calm": calm}


def plain_call(guests, case, page_url):
    """A call without --json, measured from outside."""
    amsel = Amsel(page_url, case["size"], plain=True)
    try:
        page = guests.open(amsel.link())
        if not check(bool(until(page, mark(page, "connected"), 15)), "connected without --json"):
            raise Stop
        page.wait_for_timeout(8000)
        pid = amsel.process.pid
        first, busy, at = wakeups(pid), cpu_seconds(pid), time.monotonic()
        page.wait_for_timeout(10000)
        seconds = time.monotonic() - at
        found = {"wakeups_per_s": per_second(first, wakeups(pid), seconds),
                 "cpu_percent": round((cpu_seconds(pid) - busy) / seconds * 100, 2)}
        press(page, "#leave")
        check(amsel.exit() == 0, "the program exits with status 0")
        page.context.close()
        return found
    finally:
        amsel.stop()


def run(playwright, name, page_url, runs=1, plain=False):
    case = CASES[name]
    kind = case["browser"]
    options = {"chromium": {"args": CHROMIUM}, "firefox": {"firefox_user_prefs": FIREFOX}, "webkit": {"args": WEBKIT}}
    try:
        browser = getattr(playwright, kind).launch(**options[kind])
    except Error as error:
        return report("BLOCKED", f"{kind} does not start: {str(error).splitlines()[0]}")
    capture = Capture()
    amsel = None
    try:
        guests = Guests(browser, case)
        if name == "moved":
            moved(guests, page_url)
            return
        if name == "interrupted":
            interrupted(guests, page_url)
            return
        if name in TROUBLES:
            TROUBLES[name](guests, page_url)
            return
        if name in BAD_NETWORKS:
            summarize(OUT / f"{name}.runs.json", [bad_network(guests, name, page_url) for _ in range(runs)])
            return
        if plain:
            found = [plain_call(guests, case, page_url) for _ in range(runs)]
            summarize(OUT / f"{name}.plain.json", found)
            return
        amsel = Amsel(page_url, case["size"])
        url = amsel.link()
        if case["extra"]:
            level = amsel.seen("link")[0].get("sandbox")
            if level == "full":
                check(True, "the program runs with restricted rights")
            else:
                report("BLOCKED", f"restricted rights: this kernel enforces them only as “{level}”")
            wrong_secret(guests, url, amsel)
        values = conversation(guests, case, url, amsel)
        values["browser"] = {"name": kind, "version": browser.version}
        found = [metrics(values)]
        if case["extra"] and runs == 1:
            link_is_dead(guests, url, case["size"])
        for _ in range(runs - 1):
            amsel.stop()
            amsel = Amsel(page_url, case["size"])
            values = conversation(guests, {**case, "extra": False}, amsel.link(), amsel)
            values["browser"] = {"name": kind, "version": browser.version}
            found.append(metrics(values))
        (OUT / f"{name}.json").write_text(json.dumps(values, indent=2) + "\n")
        if runs > 1:
            summarize(OUT / f"{name}.runs.json", found)
        else:
            caller_hangs_up(guests, page_url, case["size"])
            if case["extra"]:
                kept_reports(guests, page_url, case["size"])
            if kind == "webkit":
                late_worker(guests, page_url, case["size"])
                without_encryption(playwright, page_url)
    except Stop:
        pass
    except Error as error:
        check(False, private(error).splitlines()[0])
    finally:
        if amsel:
            amsel.stop()
        browser.close()
        capture.judge()


# Seconds one case may take before it counts as hung; the others get a quarter of an hour.
CASE_LIMITS = {"calm": 2700}


def main(arguments):
    global case_name
    global SOFTWARE
    names, runs, plain = list(arguments), 1, False
    if "--software" in names:
        names.remove("--software")
        SOFTWARE = True
    if "--plain" in names:
        names.remove("--plain")
        plain = True
    if "--runs" in names[:-1]:
        at = names.index("--runs")
        runs = int(names[at + 1]) if names[at + 1].isdigit() else 0
        del names[at:at + 2]
    if not names or runs < 1 or any(n not in CASES for n in names):
        print(f"Usage: tests/call.py [--runs N] [--plain] CASE...\nCASE is one of: {', '.join(CASES)}", file=sys.stderr)
        return 2
    OUT.mkdir(parents=True, exist_ok=True)

    class Quiet(http.server.SimpleHTTPRequestHandler):
        def log_message(self, *args):
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0),
                                             functools.partial(Quiet, directory=str(ROOT / "web")))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    page_url = f"http://localhost:{server.server_address[1]}/index.html"
    with sync_playwright() as playwright:
        for case_name in names:
            for kind in (["plain.json"] if plain else ["json", "runs.json"]):
                (OUT / f"{case_name}.{kind}").unlink(missing_ok=True)
            # A browser which no longer answers would block for ever: page.evaluate has no limit of
            # its own. Then the program prints where it waits and fails.
            faulthandler.dump_traceback_later(CASE_LIMITS.get(case_name, 900) * runs, exit=True)
            run(playwright, case_name, page_url, runs, plain)
            faulthandler.cancel_dump_traceback_later()
    server.shutdown()
    print(", ".join(f"{verdicts[v]} {v}" for v in ("PASS", "FAIL", "WARN", "SKIP", "BLOCKED")))
    return 1 if verdicts["FAIL"] else 3 if verdicts["BLOCKED"] else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
