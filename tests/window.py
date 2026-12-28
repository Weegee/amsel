#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""A whole call through the window, on a screen which does not exist.

Sway draws into memory, PipeWire has a virtual speaker and a virtual microphone, and Chromium is
the guest with a generated picture and the fake microphone. Run it in the container after
tests/net.sh:

    bash -c '. tests/net.sh && python3 tests/window.py [--software] [--measure SECONDS]'

The pictures of all states go to target/e2e/window/.
"""

import array
import functools
import http.server
import math
import shutil
import os
import pathlib
import socket
import subprocess
import sys
import threading
import time
import wave

import call
from playwright.sync_api import Error, sync_playwright

SHOTS = call.OUT / "window"
RUN = pathlib.Path("/tmp/amsel-window")
SIZE = (1280, 800)

# The guest's picture: upright, so that there are bars beside it, red left and blue right with a
# white band which moves. Its sound stays the browser's fake microphone.
PICTURE = """const original = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
navigator.mediaDevices.getUserMedia = async constraints => {
  const stream = await original(constraints);
  if (!constraints.video) return stream;
  const canvas = document.createElement('canvas');
  canvas.width = 540;
  canvas.height = 720;
  const draw = canvas.getContext('2d');
  let n = 0;
  setInterval(() => {
    draw.fillStyle = '#c62828';
    draw.fillRect(0, 0, 270, 720);
    draw.fillStyle = '#1565c0';
    draw.fillRect(270, 0, 270, 720);
    draw.fillStyle = '#ffffff';
    draw.fillRect(40, (n++ * 8) % 680, 460, 40);
  }, 33);
  stream.getVideoTracks().forEach(track => track.stop());
  return new MediaStream([...stream.getAudioTracks(), ...canvas.captureStream(30).getVideoTracks()]);
};"""


def start(args, log, env):
    return subprocess.Popen(args, stdout=(RUN / log).open("w"), stderr=subprocess.STDOUT, env=env)


def run(args, env, **options):
    return subprocess.run(args, env=env, capture_output=True, timeout=20, **options)


def wait_for(what, ready, seconds=20):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        value = ready()
        if value:
            return value
        time.sleep(0.1)
    call.check(False, f"{what} within {seconds} s")
    raise call.Stop


class Desktop:
    """A compositor and a sound server of our own."""

    def __init__(self, theme):
        RUN.mkdir(mode=0o700, parents=True, exist_ok=True)
        config = RUN / f"config-{theme}"
        (config / "gtk-4.0").mkdir(parents=True, exist_ok=True)
        (config / "gtk-4.0/settings.ini").write_text(
            "[Settings]\ngtk-theme-name=Breeze\ngtk-font-name=Noto Sans 10\n"
            f"gtk-application-prefer-dark-theme={'true' if theme == 'dark' else 'false'}\n")
        for old in [*RUN.glob("wayland-*"), *RUN.glob("pipewire-*")]:
            old.unlink()
        self.env = {**os.environ, "XDG_RUNTIME_DIR": str(RUN), "XDG_CONFIG_HOME": str(config),
                    "XDG_STATE_HOME": str(RUN / f"state-{theme}"), "XDG_DATA_HOME": str(RUN / "data"), "LANG": "de_DE.UTF-8", "LC_ALL": "de_DE.UTF-8", "LANGUAGE": "de"}
        self.env.pop("WAYLAND_DISPLAY", None)
        fonts = RUN / "data/fonts"
        fonts.mkdir(parents=True, exist_ok=True)
        for font in pathlib.Path("/opt/noto").glob("NotoSans-*.ttf"):
            shutil.copy(font, fonts)
        catalogue = RUN / "locale/de/LC_MESSAGES/amsel.mo"
        catalogue.parent.mkdir(parents=True, exist_ok=True)
        subprocess.run(["msgfmt", "-o", str(catalogue), str(call.ROOT / "po/de.po")], check=True)
        self.env["TEXTDOMAINDIR"] = str(RUN / "locale")
        self.processes = []
        sway = RUN / "sway.conf"
        sway.write_text(f"output HEADLESS-1 resolution {SIZE[0]}x{SIZE[1]}\n"
                        "output HEADLESS-1 background #5a6272 solid_color\n"
                        "default_border none\nxwayland disable\n")
        wlroots = {"WLR_BACKENDS": "headless", "WLR_LIBINPUT_NO_DEVICES": "1", "SWAYSOCK": str(RUN / "sway.sock")}
        self.env.update(wlroots)
        self.processes.append(start(["sway", "-c", str(sway)], "sway.log", self.env))
        socket_file = wait_for("sway starts", lambda: next(
            (p for p in RUN.glob("wayland-*") if not p.name.endswith(".lock")), None))
        self.env["WAYLAND_DISPLAY"] = socket_file.name
        self.processes.append(start(["pipewire"], "pipewire.log", self.env))
        wait_for("PipeWire starts", lambda: (RUN / "pipewire-0").exists())
        self.processes.append(start(["dbus-run-session", "wireplumber"], "wireplumber.log", self.env))
        time.sleep(1)
        # A speaker which plays into nothing, and a microphone fed through a second sink.
        self.processes.append(start(
            ["pw-loopback", "--capture-props", "media.class=Audio/Sink node.name=test-speaker audio.position=[MONO]",
             "--playback-props", "media.class=Audio/Source node.name=speaker-heard audio.position=[MONO]"],
            "speaker.log", self.env))
        self.processes.append(start(
            ["pw-loopback", "--capture-props", "media.class=Audio/Sink node.name=mic-feed audio.position=[MONO]",
             "--playback-props", "media.class=Audio/Source node.name=test-mic audio.position=[MONO]"],
            "mic.log", self.env))
        wait_for("the virtual devices", lambda: b"test-mic" in run(["pw-cli", "ls", "Node"], self.env).stdout)
        for kind, name in (("sink", "test-speaker"), ("source", "test-mic")):
            run(["pw-metadata", "0", f"default.configured.audio.{kind}", f'{{"name":"{name}"}}'], self.env)
        tone = RUN / "tone.wav"
        with wave.open(str(tone), "wb") as file:
            file.setnchannels(1)
            file.setsampwidth(2)
            file.setframerate(48000)
            second = array.array("h", (int(12000 * math.sin(2 * math.pi * 440 * n / 48000)) for n in range(48000)))
            file.writeframes(second.tobytes() * 600)
        self.processes.append(start(["pw-play", "--target", "mic-feed", str(tone)], "tone.log", self.env))

    def keys(self, *args):
        # The new keyboard of each call needs a moment, or its keys are read with the old layout.
        run(["wtype", "-s", "200", *args], self.env, check=True)
        time.sleep(0.4)

    def shot(self, name):
        SHOTS.mkdir(parents=True, exist_ok=True)
        run(["grim", str(SHOTS / f"{name}.png")], self.env, check=True)

    def pixel(self, x, y):
        image = run(["grim", "-t", "ppm", "-"], self.env, check=True).stdout
        _, size, _, pixels = image.split(b"\n", 3)
        width = int(size.split()[0])
        at = (y * width + x) * 3
        return tuple(pixels[at:at + 3])

    def heard(self, seconds=1.5):
        """The loudest sample which came out of the virtual speaker."""
        file = RUN / "heard.raw"
        file.unlink(missing_ok=True)
        recorder = subprocess.Popen(
            ["pw-record", "--target", "speaker-heard", "--rate", "48000", "--channels", "1", "--format", "s16",
             str(RUN / "heard.wav")], env=self.env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        time.sleep(seconds)
        recorder.send_signal(2)
        recorder.wait(5)
        with wave.open(str(RUN / "heard.wav"), "rb") as sound:
            samples = array.array("h", sound.readframes(sound.getnframes()))
        return max((abs(s) for s in samples), default=0)

    def stop(self):
        for process in reversed(self.processes):
            process.terminate()
        for process in self.processes:
            try:
                process.wait(5)
            except subprocess.TimeoutExpired:
                process.kill()


def inbound(page, kind, field):
    return call.rtp(call.stats(page), "inbound-rtp", kind).get(field, 0)


def gain(page, kind, field, seconds=1.5):
    before = inbound(page, kind, field)
    page.wait_for_timeout(seconds * 1000)
    return inbound(page, kind, field) - before


def amsel_for(desktop, page_url, extra=()):
    """Starts the program on this desktop, in its language."""
    old = os.environ.copy()
    os.environ.clear()
    os.environ.update(desktop.env)
    try:
        return call.Amsel(page_url, 720, window=True, extra=extra)
    finally:
        os.environ.clear()
        os.environ.update(old)


def whole_call(desktop, browser, page_url, theme, measure):
    amsel = amsel_for(desktop, page_url)
    guests = call.Guests(browser, {"browser": "chromium", "size": 720})
    try:
        url = amsel.link()
        call.check(amsel.seen("link")[0].get("sandbox") in ("full", "partial"), "the window runs with restricted rights")
        time.sleep(1.5)
        desktop.shot(f"{theme}-1-introduction")
        desktop.keys("-k", "Return")
        desktop.shot(f"{theme}-2-introduction")
        desktop.keys("-k", "Escape")
        desktop.shot(f"{theme}-3-waiting")

        page = guests.open(url, PICTURE)
        call.check(amsel.event("ringing", 20) is not None, "a guest makes the window ask")
        page.wait_for_timeout(2000)
        desktop.shot(f"{theme}-4-accept")
        call.check(inbound(page, "video", "framesDecoded") == 0 and inbound(page, "audio", "totalAudioEnergy") == 0,
                   "before the call is accepted the guest sees and hears nothing")
        call.check(desktop.heard() == 0, "before the call is accepted nothing of the guest is heard")

        desktop.keys("-M", "ctrl", "-k", "Return", "-m", "ctrl")
        call.check(amsel.event("accepted", 5) is not None, "Ctrl+Enter accepts")
        call.check(amsel.event("first-frame", 10) is not None, "a picture of the guest is decoded")
        page.wait_for_timeout(2500)
        desktop.keys("-k", "Shift_L")
        desktop.shot(f"{theme}-5-call")
        middle, half = SIZE[1] // 2 - 60, SIZE[0] // 2
        left, right = desktop.pixel(half - 120, middle), desktop.pixel(half + 120, middle)
        call.check(left[0] > 120 and left[2] < 90 and right[2] > 110 and right[0] < 90,
                   f"the guest's picture is in the window (left {left}, right {right})")
        bar = desktop.pixel(60, middle)
        call.check(0 < sum(bar) < 300, f"the bars beside it are filled with a dark picture ({bar})")
        frames = gain(page, "video", "framesDecoded", 2)
        call.check(frames > 30, f"the program's picture arrives at the guest ({frames} pictures in 2 s)")
        loud = gain(page, "audio", "totalAudioEnergy")
        call.check(loud > 0.01, f"the microphone tone arrives at the browser (energy {loud:.4f})")
        peak = desktop.heard()
        call.check(peak > 1000, f"the guest's sound arrives at the speaker (peak {peak})")
        tree = run(["swaymsg", "-t", "get_tree"], desktop.env).stdout
        call.check(b'"inhibit_idle": true' in tree or b'"application": "enabled"' in tree,
                   "the screen stays awake in the call")

        time.sleep(4.5)
        desktop.shot(f"{theme}-6-buttons-hidden")

        desktop.keys("m")
        page.wait_for_timeout(1500)
        quiet = gain(page, "audio", "totalAudioEnergy")
        call.check(quiet < loud / 100, f"a muted microphone sends silence (energy {quiet:.6f})")
        desktop.shot(f"{theme}-7-muted")
        time.sleep(4.5)
        desktop.shot(f"{theme}-8-muted-buttons-hidden")
        desktop.keys("m")
        page.wait_for_timeout(1000)
        call.check(gain(page, "audio", "totalAudioEnergy") > loud / 3, "the microphone comes back")

        desktop.keys("c")
        page.wait_for_timeout(1500)
        desktop.shot(f"{theme}-9-camera-off")
        call.check(gain(page, "video", "framesDecoded", 2) <= 14, "a camera switched off sends only a black picture")
        desktop.keys("c")
        page.wait_for_timeout(1500)
        call.check(gain(page, "video", "framesDecoded", 2) > 30, "the camera comes back")

        def guest_is_large():
            left, right = desktop.pixel(half - 120, middle), desktop.pixel(half + 120, middle)
            return left[0] > 120 and left[2] < 90 and right[2] > 110 and right[0] < 90

        desktop.keys("v")
        time.sleep(1)
        desktop.shot(f"{theme}-9a-swapped")
        call.check(not guest_is_large(), "V makes the own picture large")
        desktop.keys("v")
        time.sleep(1)
        call.check(guest_is_large(), "V exchanges the pictures back")
        desktop.keys("-k", "F2")
        time.sleep(0.6)
        desktop.shot(f"{theme}-9b-check-code")
        desktop.keys("-k", "Return")
        time.sleep(0.6)
        desktop.shot(f"{theme}-9c-checked")

        desktop.keys("-k", "F10")
        time.sleep(0.6)
        desktop.shot(f"{theme}-10-more")
        desktop.keys("-k", "Escape")

        if measure:
            time.sleep(5)
            before, at = call.cpu_seconds(amsel.process.pid), time.monotonic()
            time.sleep(measure)
            used = (call.cpu_seconds(amsel.process.pid) - before) / (time.monotonic() - at)
            stats = amsel.seen("stats")[-1]
            call.report("PASS", f"MEASURED cpu {used * 100:.1f} % of one core, sound held back "
                        f"{stats['audio_delay_ms']} ms (by interval: "
                        f"{[s['audio_delay_ms'] for s in amsel.seen('stats')]}), picture memory {stats['picture_memory']}, "
                        f"{stats['fps_in']} pictures/s in {stats['height_in']}p, {stats['fps_out']} out")

        desktop.keys("-M", "ctrl", "w", "-m", "ctrl")
        ended = amsel.event("ended", 10)
        call.check(ended is not None and ended["reason"] == "hangup", "Ctrl+W hangs up")
        if ended:
            print(f"         encoder {ended['encoder']}, decoder {ended['decoder']}, "
                  f"sound held back {ended['audio_delay_ms']} ms on average")
        call.check(call.until(page, call.mark(page, "ended"), 10) is not None
                   or "ended" in page.text_content("#state").lower(), "the guest's call ends with it")
        desktop.shot(f"{theme}-11-ended")
        desktop.keys("-M", "ctrl", "w", "-m", "ctrl")
        call.check(amsel.exit(10) == 0, f"the window closes with status 0 ({amsel.process.poll()})")
    finally:
        if amsel.process.poll() is None:
            desktop.shot(f"{theme}-failure")
        amsel.stop()
        errors = [call.private(line.strip()) for line in amsel.errors]
        (call.OUT / f"window-{theme}.log").write_text("\n".join(errors) + "\n")


def failure(desktop, page_url, theme):
    """A port which is taken shows the view for errors."""
    taken = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    taken.bind(("0.0.0.0", 40001))
    amsel = amsel_for(desktop, page_url, ["--port=40001"])
    try:
        time.sleep(3)
        desktop.shot(f"{theme}-12-error")
        desktop.keys("-M", "ctrl", "w", "-m", "ctrl")
        call.check(amsel.exit(10) == 1, f"an error leaves status 1 ({amsel.process.poll()})")
    finally:
        amsel.stop()
        taken.close()


def main(arguments):
    measure = 0
    themes = ["light", "dark"]
    if "--software" in arguments:
        call.SOFTWARE = True
    if "--measure" in arguments:
        measure = int(arguments[arguments.index("--measure") + 1])
        themes = ["light"]
    call.OUT.mkdir(parents=True, exist_ok=True)

    class Quiet(http.server.SimpleHTTPRequestHandler):
        def log_message(self, *args):
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0),
                                             functools.partial(Quiet, directory=str(call.ROOT / "web")))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    page_url = f"http://localhost:{server.server_address[1]}/index.html"
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(args=call.CHROMIUM)
        for theme in themes:
            call.case_name = f"window-{theme}"
            desktop = None
            try:
                desktop = Desktop(theme)
                whole_call(desktop, browser, page_url, theme, measure)
                if not measure:
                    failure(desktop, page_url, theme)
            except call.Stop:
                pass
            except (Error, subprocess.SubprocessError) as error:
                call.check(False, call.private(error).splitlines()[0])
            finally:
                if desktop:
                    desktop.stop()
        browser.close()
    server.shutdown()
    print(", ".join(f"{call.verdicts[v]} {v}" for v in ("PASS", "FAIL", "BLOCKED")))
    return 1 if call.verdicts["FAIL"] else 3 if call.verdicts["BLOCKED"] else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
