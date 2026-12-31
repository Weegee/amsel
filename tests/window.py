#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""A whole call through the window, on a screen which does not exist.

Sway draws into memory, PipeWire has a virtual speaker and a virtual microphone, and Chromium is
the guest with a generated picture and the fake microphone. Run it in the container after
tests/net.sh:

    bash -c '. tests/net.sh && python3 tests/window.py [--software] [--servers] [--measure SECONDS]'

The pictures of all states go to target/e2e/window/.
"""

import array
import functools
import http.server
import json
import math
import shutil
import os
import pathlib
import socket
import struct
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
# The peak of the tone which feeds the microphone, and the mean square level a guest reads from it.
# The thresholds hang on this and not on what a run measured first, which may be far off.
TONE_PEAK = 12000
TONE = (TONE_PEAK / 32767) ** 2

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


# Behind the buttons of a call, the hardest case for their contrast.
WHITE = PICTURE.replace("#c62828", "#ffffff").replace("#1565c0", "#ffffff")

THEMES = ("light", "dark", "scheme", "pointer", "servers-light", "servers-dark", "contacts-light", "contacts-dark", "trouble", "firewall", "page")
# Colours of our own, as KDE writes them for GTK: background, text, accent, error.
SCHEMES = {"rose": ("#f6e6ee", "#3a1030", "#c2185b", "#b00020"),
           "forest": ("#10301a", "#e2f2e6", "#2e7d32", "#b00020")}
# From src/theme.rs: ground and round buttons of the window under these schemes, a button which is
# off, and the ring around what has the keyboard over a picture.
WORN = {"rose": ("#fdfbf8", "#ebe6e0"), "forest": ("#211f24", "#322f36")}
OFF, RING = "#f7d0cd", "#ffb0c5"


def rgb(colour):
    return tuple(int(colour[i:i + 2], 16) for i in (1, 3, 5))


def mix(first, second, share):
    """As `mix()` in GTK's CSS."""
    return tuple(round(a + (b - a) * share) for a, b in zip(rgb(first), rgb(second)))


def contrast(first, second):
    """By WCAG 2, from 1 to 21."""
    def light(colour):
        linear = [c / 3294.6 if c <= 10 else ((c / 255 + 0.055) / 1.055) ** 2.4 for c in colour]
        return 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2]
    low, high = sorted((light(first), light(second)))
    return (high + 0.05) / (low + 0.05)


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
        # Beside the runtime folder, not in it: the window may read all of that one, unlike the
        # folder of a user's settings.
        config = RUN.with_name(f"{RUN.name}-config") / theme
        (config / "gtk-4.0").mkdir(parents=True, exist_ok=True)
        (config / "gtk-4.0/settings.ini").write_text(
            "[Settings]\ngtk-theme-name=Breeze\ngtk-font-name=Noto Sans 10\n"
            f"gtk-application-prefer-dark-theme={'true' if theme.endswith('dark') else 'false'}\n")
        self.config = config
        if theme == "scheme":
            (config / "gtk-4.0/gtk.css").write_text("@import 'colors.css';\n")
            self.scheme("rose")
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
        # The noise removal stays at DeepFilterNet, which the check of its switch relies on.
        self.env["AMSEL_NOISE_TEST"] = "1"
        self.processes = []
        sway = RUN / "sway.conf"
        sway.write_text(f"output HEADLESS-1 resolution {SIZE[0]}x{SIZE[1]}\n"
                        "output HEADLESS-1 background #5a6272 solid_color\n"
                        "default_border none\nxwayland disable\n"
                        'for_window [title="Eigene Vermittler"] floating enable\n'
                        'for_window [title="Kontakte"] floating enable\n')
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
            second = array.array("h", (int(TONE_PEAK * math.sin(2 * math.pi * 440 * n / 48000)) for n in range(48000)))
            file.writeframes(second.tobytes() * 600)
        self.processes.append(start(["pw-play", "--target", "mic-feed", str(tone)], "tone.log", self.env))

    def keys(self, *args):
        # The new keyboard of each call needs a moment, or its keys are read with the old layout. On a
        # busy machine the program may take long to ask for it, and a key before that is lost.
        run(["wtype", "-s", "600", *args], self.env, check=True)
        time.sleep(0.4)

    def clipboard(self):
        return run(["wl-paste", "--no-newline"], self.env).stdout.decode()

    def shot(self, name):
        SHOTS.mkdir(parents=True, exist_ok=True)
        run(["grim", str(SHOTS / f"{name}.png")], self.env, check=True)

    def scheme(self, name):
        names = ("theme_bg_color", "theme_fg_color", "theme_selected_bg_color", "error_color")
        (self.config / "gtk-4.0/colors.css").write_text(
            "".join(f"@define-color {n}_breeze {c};\n" for n, c in zip(names, SCHEMES[name])))

    def image(self):
        image = run(["grim", "-t", "ppm", "-"], self.env, check=True).stdout
        _, size, _, pixels = image.split(b"\n", 3)
        return int(size.split()[0]), pixels

    def pixel(self, x, y, image=None):
        width, pixels = image or self.image()
        at = (y * width + x) * 3
        return tuple(pixels[at:at + 3])

    def find(self, colour, image=None):
        """Where the screen shows this colour."""
        width, pixels = image or self.image()
        r, g, b = colour
        return [(at // 3 % width, at // 3 // width) for at in range(0, len(pixels), 3)
                if abs(pixels[at] - r) <= 3 and abs(pixels[at + 1] - g) <= 3 and abs(pixels[at + 2] - b) <= 3]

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


def loudness(page, seconds=1.5):
    """The mean square level of the next `seconds` of sound which are played out to the guest. By the
    sound, not by the clock: on a busy machine a wait of 1.5 s may take several times as long, and the
    energy of that time grows with it. None if no sound is played for 20 s."""
    def played():
        sound = call.rtp(call.stats(page), "inbound-rtp", "audio")
        return sound.get("totalAudioEnergy", 0), sound.get("totalSamplesDuration", 0)

    (energy, duration), end = played(), time.monotonic() + 20
    while time.monotonic() < end:
        page.wait_for_timeout(seconds * 1000)
        more, longer = played()
        # A little less than asked for counts, the sound comes in blocks and by another clock.
        if longer - duration >= 0.9 * seconds:
            return (more - energy) / (longer - duration)
    return None


def settled(page):
    """The loudness, once it no longer doubles or halves from one measurement to the next."""
    level = loudness(page)
    for _ in range(6):
        before, level = level, loudness(page)
        if before is None or level is None or max(before, level) <= max(2 * min(before, level), TONE / 100):
            break
    return level


def contacts(desktop, theme):
    """The window for contacts, with a keyring which does not exist outside: the list, a code which no
    phone scans, and a contact which is removed and brought back."""
    keys, tools = RUN / f"keys-{theme}", RUN / "bin"
    for folder in (keys, tools, desktop.config / "amsel"):
        shutil.rmtree(folder, ignore_errors=True)
        folder.mkdir()
    fails, slow = RUN / f"keyring-fails-{theme}", RUN / f"keyring-slow-{theme}"
    for flag in (fails, slow):
        flag.unlink(missing_ok=True)
    (tools / "secret-tool-kept").write_text(KEYRING.replace("KEYS", str(keys)))
    (tools / "secret-tool").write_text(
        f'#!/bin/sh\nif [ "$1" = store ]; then\n  [ -e {fails} ] && exit 1\n  [ -e {slow} ] && sleep 6\nfi\n[ "$1" = lookup ] && [ -e {slow} ] && sleep 6\n'
        f'exec {tools}/secret-tool-kept "$@"\n')
    for tool in ("secret-tool", "secret-tool-kept"):
        (tools / tool).chmod(0o755)
    env = desktop.env = {**desktop.env, "PATH": f"{tools}:{os.environ['PATH']}", "USER": "Kim",
                         "AMSEL_PAGE": "https://example.org/"}
    file = desktop.config / "amsel/contacts.conf"
    kept = lambda: sorted(path.read_text() for path in keys.iterdir())

    def window():
        process = start([call.PROGRAM, "contact", "window"], f"contacts-{theme}.log", env)
        desktop.processes.append(process)
        time.sleep(2)
        return process

    process = window()
    desktop.shot(f"{theme}-contacts-empty")
    # “Add contact” has the keyboard.
    desktop.keys("-k", "Return")
    desktop.keys("Anna")
    desktop.shot(f"{theme}-contacts-name")
    desktop.keys("-k", "Return")
    # Without a network the ways through the router take their full time.
    time.sleep(15)
    desktop.shot(f"{theme}-contacts-code")
    call.check(kept() == ["-"], "the keyring is opened before the code is shown")
    desktop.keys("-k", "Escape")
    wait_for("the wait ends", lambda: not kept())
    call.check(not file.exists() or "contact=" not in file.read_text(), "“Cancel” adds nobody")
    process.terminate()
    process.wait()

    close = ["-M", "ctrl", "-k", "w", "-m", "ctrl"]
    for when in ("while the keyring is asked", "while the code is being made"):
        if when == "while the keyring is asked":
            slow.touch()
        process = window()
        desktop.keys("-k", "Return")
        desktop.keys("Anna")
        desktop.keys("-k", "Return")
        if not slow.exists():
            wait_for("the keyring is opened", lambda: kept() == ["-"])
        desktop.keys(*close)
        wait_for("the closed window ends", lambda: process.poll() is not None, 40)
        call.check(not kept(), f"a window closed {when} leaves nothing in the keyring")
        slow.unlink(missing_ok=True)

    file.write_text("port=47000\ncontact=Anna\ncontact=Großmutter Margarethe\n")
    (keys / "Anna").write_text("north")
    (keys / "Großmutter Margarethe").write_text("south")
    process = window()
    desktop.shot(f"{theme}-contacts-list")
    # A second Return while the keyring is asked for the call stays on “Call”, not on “New link”.
    slow.touch()
    desktop.keys("-k", "Tab", "-k", "Tab", "-k", "Tab", "-k", "Tab")
    desktop.keys("-k", "Return")
    desktop.shot(f"{theme}-contacts-calling")
    desktop.keys("-k", "Return")
    time.sleep(1)
    call.check(process.poll() is None, "a second Return while the keyring is asked leaves the window")
    slow.unlink()
    # The keys are made up, so the call does not start and the window says why.
    time.sleep(7)
    desktop.shot(f"{theme}-contacts-unreadable")
    process.terminate()
    process.wait()
    window()
    # From “Add contact” the keyboard goes around: the sidebar, then the buttons of the first one.
    desktop.keys("-k", "Tab", "-k", "Tab", "-k", "Tab")
    desktop.keys("-k", "Return")
    wait_for("the contact goes", lambda: "contact=Anna\n" not in file.read_text())
    time.sleep(0.6)
    desktop.shot(f"{theme}-contacts-removed")
    call.check(kept() == ["south"], "a removed contact leaves the keyring")
    # “Undo” has the keyboard, and keeps it where the keyring refuses.
    fails.touch()
    desktop.keys("-k", "Return")
    time.sleep(1)
    desktop.shot(f"{theme}-contacts-undo-failed")
    call.check("contact=Anna\n" not in file.read_text(), "nothing is brought back without its keys")
    fails.unlink()
    desktop.keys("-k", "Return")
    wait_for("the contact is back", lambda: "contact=Anna\n" in file.read_text())
    call.check(kept() == ["north", "south"], "“Undo” brings the keys back")
    call.check(file.read_text().index("contact=Anna") < file.read_text().index("contact=Gro"),
               "it stands where it stood")

    # The entry in the sidebar of the start window leads here, and that window goes.
    for process in desktop.processes:
        if "contact" in process.args:
            process.terminate()
            process.wait()
    own = "http://localhost:8080/"
    log = RUN / f"contacts-start-{theme}.log"
    start_window = start([call.PROGRAM, "call", f"--page={own}", "--json", "--stats"], log.name, env)
    desktop.processes.append(start_window)

    def focused():
        lines = [line for line in log.read_text().splitlines() if '"event":"focus"' in line]
        return json.loads(lines[-1]).get("widget") if lines else None

    time.sleep(8)
    # Past the introduction; a key sent before the window reads its keyboard is lost, so it goes twice.
    desktop.keys("-k", "Escape")
    desktop.keys("-k", "Escape")
    # Not by a count of Tabs, which every new button would change.
    for _ in range(9):
        if focused() == "contacts":
            break
        desktop.keys("-k", "Tab")
    call.check(focused() == "contacts", "the sidebar of the start window leads to the contacts")
    desktop.shot(f"{theme}-contacts-sidebar")
    desktop.keys("-k", "Return")
    wait_for("the start window goes", lambda: start_window.poll() is not None)

    def runs(command):
        return subprocess.run(["pgrep", "-f", command], capture_output=True).returncode == 0

    wait_for("the window for contacts keeps the page", lambda: runs(f"amsel contact window --page={own}"))
    time.sleep(2)
    desktop.shot(f"{theme}-contacts-from-sidebar")
    # From “Add contact”, which has the keyboard, the next stop is “New link”.
    desktop.keys("-k", "Tab", "-k", "Return")
    wait_for("“New link” keeps the page", lambda: runs(f"amsel call --page={own}"))
    subprocess.run(["pkill", "-f", f"amsel (call|contact window) --page={own}"])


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
        # The help is left open: it has to make room for the question, or Ctrl+Enter below does nothing.
        desktop.keys("h")
        time.sleep(0.6)
        desktop.shot(f"{theme}-3a-help-waiting")

        page = guests.open(url, PICTURE)
        call.check(amsel.event("ringing", 20) is not None, "a guest makes the window ask")
        page.wait_for_timeout(2000)
        desktop.shot(f"{theme}-4-accept")
        call.check(inbound(page, "video", "framesDecoded") == 0 and inbound(page, "audio", "totalAudioEnergy") == 0,
                   "before the call is accepted the guest sees and hears nothing")
        call.check(desktop.heard() == 0, "before the call is accepted nothing of the guest is heard")
        call.check(bool(call.state_says(page, "Wait until the call is accepted", 5)) and waits(page),
                   "until then the guest is told to wait, without a clock")
        call.check(all(page.is_visible(button) for button in ("#mute", "#camera", "#more", "#leave")),
                   "the waiting guest has microphone, camera and “More” at hand")
        page.click("#mute")
        call.check(bool(call.state_says(page, "Your microphone is off. Wait until", 5)) and waits(page),
                   "a waiting guest can mute itself")
        page.click("#mute")
        page.screenshot(path=call.OUT / f"{theme}-guest-waiting.png")

        desktop.keys("-M", "ctrl", "-k", "Return", "-m", "ctrl")
        call.check(amsel.event("accepted", 5) is not None, "Ctrl+Enter accepts")
        call.check(bool(call.state_says(page, "Connected.", 10)) and not waits(page) and page.is_visible("#clock"),
                   "once accepted the guest is connected and the clock runs")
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
        # To the noise removal a steady tone is noise, so the tone shows both states of the setting. Only
        # DeepFilterNet takes it out, so AMSEL_NOISE_TEST keeps a slow machine from stepping down.
        removed = settled(page)
        def focus():
            return (amsel.seen("focus") or [{}])[-1]

        def menu_open():
            # The menu is grey; without it these two places show the red of the guest.
            return all(abs(p[0] - p[1]) < 25 for p in (desktop.pixel(SIZE[0] // 2 - 150, row) for row in (400, 600)))

        desktop.keys("-k", "F10")
        time.sleep(0.6)
        desktop.shot(f"{theme}-10-more")
        call.check(menu_open(), "F10 opens the menu")
        call.check(focus().get("menu") is True, "the menu opens with the keyboard on one of its entries")
        # Not by a count of Tabs, which every new button or entry would change.
        for _ in range(20):
            if focus().get("widget") == "noise":
                break
            desktop.keys("-k", "Tab")
        call.check(focus().get("widget") == "noise", "Tab reaches the noise removal in the menu")
        desktop.keys("-k", "space")
        call.check((RUN / f"state-{theme}/amsel/keep-noise").exists(), "space switches the noise removal off")
        desktop.keys("-k", "Escape")
        page.wait_for_timeout(1000)
        call.check(not menu_open(), "Escape closes the menu")
        loud = settled(page)
        def level_is(level, fits, what):
            call.check(level is not None and fits(level),
                       f"{what} (level {'unknown, no sound is played' if level is None else f'{level:.5f}'})")

        level_is(loud, lambda level: level > TONE / 3, "with the noise removal off the microphone tone arrives at the browser")
        level_is(removed, lambda level: level < TONE / 5, "before, the noise removal took the tone out")
        peak = desktop.heard()
        call.check(peak > 1000, f"the guest's sound arrives at the speaker (peak {peak})")
        tree = run(["swaymsg", "-t", "get_tree"], desktop.env).stdout
        call.check(b'"inhibit_idle": true' in tree or b'"application": "enabled"' in tree,
                   "the screen stays awake in the call")

        time.sleep(4.5)
        desktop.shot(f"{theme}-6-buttons-hidden")

        desktop.keys("m")
        page.wait_for_timeout(1500)
        level_is(loudness(page), lambda level: level < TONE / 100, "a muted microphone sends silence")
        call.check(page.is_visible("#theirMic") and page.is_hidden("#theirCam"),
                   "the guest page says that the other microphone is off")
        page.screenshot(path=str(call.ROOT / f"target/e2e/window/{theme}-7-guest-page.png"))
        desktop.shot(f"{theme}-7-muted")
        time.sleep(4.5)
        desktop.shot(f"{theme}-8-muted-buttons-hidden")
        desktop.keys("m")
        page.wait_for_timeout(1000)
        level_is(loudness(page), lambda level: level > TONE / 3, "the microphone comes back")
        call.check(page.is_hidden("#theirMic"), "and takes it back when it is on again")

        desktop.keys("c")
        page.wait_for_timeout(1500)
        desktop.shot(f"{theme}-9-camera-off")
        call.check(gain(page, "video", "framesDecoded", 2) <= 14, "a camera switched off sends only a black picture")
        call.check(page.is_visible("#theirCam"), "the guest page says that the other camera is off")
        # The other way: the guest switches off, the window says it over the picture.
        page.evaluate("document.getElementById('mute').click()")
        page.wait_for_timeout(1000)
        desktop.shot(f"{theme}-9-other-side-off")
        page.evaluate("document.getElementById('mute').click()")
        desktop.keys("c")
        page.wait_for_timeout(1500)
        call.check(gain(page, "video", "framesDecoded", 2) > 30, "the camera comes back")
        call.check(page.is_hidden("#theirCam"), "and the word of the camera is gone")

        def guest_is_large():
            # Two rows: a white bar wanders over the guest's picture and may hide one of them.
            def split(row):
                left, right = desktop.pixel(half - 120, row), desktop.pixel(half + 120, row)
                return left[0] > 120 and left[2] < 90 and right[2] > 110 and right[0] < 90
            return split(middle) or split(middle + 120)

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

        # A key wakes the buttons; the hint stands from four seconds to seven and a half after it.
        desktop.keys("-k", "Shift_L")
        # Watched, not looked at once: on a busy machine one look can miss these seconds.
        def hint_is(there, name, seconds):
            end = time.monotonic() + seconds
            while True:
                desktop.shot(f"{theme}-{name}")
                badge = desktop.pixel(half - 90, 15)
                if (badge[0] < 100 if there else badge[0] > 120) or time.monotonic() > end:
                    return badge
                time.sleep(0.3)

        time.sleep(3)
        badge = hint_is(True, "10a-hint", 6)
        call.check(badge[0] < 100, f"a hint says how to get the buttons back ({badge})")
        badge = hint_is(False, "10a-hint-gone", 8)
        call.check(badge[0] > 120, f"the hint goes again ({badge})")

        desktop.keys("h")
        time.sleep(0.8)
        desktop.shot(f"{theme}-10b-help")
        def covered():
            # The sheet is grey; without it one of the two rows shows the red of the guest.
            return all(abs(p[0] - p[1]) < 25 for p in (desktop.pixel(half - 200, row) for row in (300, 450)))
        call.check(covered(), "H opens the help over the call")
        desktop.keys("-k", "Escape")
        time.sleep(0.6)
        call.check(not covered(), "Escape closes the help")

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


def waits(page):
    """Whether the guest page is still before the call, without a clock."""
    return page.evaluate("document.body.dataset.view") == "connecting" and page.is_hidden("#clock")


def declined(desktop, browser, page_url, theme):
    amsel = amsel_for(desktop, page_url)
    guests = call.Guests(browser, {"browser": "chromium", "size": 720})
    try:
        page = guests.open(amsel.link(), PICTURE)
        call.check(amsel.event("ringing", 20) is not None, "a guest makes the window ask again")
        call.check(bool(call.state_says(page, "Wait until the call is accepted", 10)), "the guest waits")
        desktop.keys("-M", "ctrl", "w", "-m", "ctrl")
        call.check(bool(call.state_says(page, "The call was not accepted.", 10)) and page.is_hidden("#clock"),
                   "after “Decline” the guest reads that the call was not accepted")
        page.screenshot(path=call.OUT / f"{theme}-guest-declined.png")
        # A declined call tells no end, and until the window knows of it Ctrl+W only declines again.
        for _ in range(10):
            desktop.keys("-M", "ctrl", "w", "-m", "ctrl")
            time.sleep(0.5)
            if amsel.process.poll() is not None:
                break
        call.check(amsel.exit(10) == 0, "the window closes after declining")
        page.context.close()
    finally:
        amsel.stop()


def middle_of(points):
    xs, ys = [p[0] for p in points], [p[1] for p in points]
    return (min(xs) + max(xs)) // 2, (min(ys) + max(ys)) // 2


def own_colours(desktop, browser, page_url):
    """The window is light or dark as the desktop is, whatever its scheme, and changes while it runs."""
    amsel = amsel_for(desktop, page_url)
    guests = call.Guests(browser, {"browser": "chromium", "size": 720})
    try:
        url = amsel.link()
        time.sleep(1.5)
        desktop.keys("-k", "Escape")
        page = guests.open(url, WHITE)
        call.check(amsel.event("ringing", 20) is not None, "a guest makes the window ask")
        page.wait_for_timeout(2000)
        for number, name in enumerate(SCHEMES, 1):
            ground, circle = WORN[name]
            if number > 1:
                desktop.scheme(name)
            wait_for(f"the round buttons fit the scheme {name}",
                     lambda: len(desktop.find(rgb(circle))) > 4000, 10)
            desktop.shot(f"scheme-{number}-accept")
            call.check(desktop.pixel(30, 30) == rgb(ground), f"so does the ground ({name})")

        desktop.keys("-M", "ctrl", "-k", "Return", "-m", "ctrl")
        call.check(amsel.event("first-frame", 10) is not None, "a picture of the guest is decoded")
        page.wait_for_timeout(2500)
        desktop.keys("m")
        # The window has the focus, and shows it, only while there is a keyboard: this one stays.
        keyboard = subprocess.Popen(["wtype", "-s", "600", "-k", "Tab", "-s", "8000"], env=desktop.env)
        time.sleep(1.4)
        desktop.shot("scheme-3-call")
        image = desktop.image()
        keyboard.wait(20)
        off = desktop.find(rgb(OFF), image)
        call.check(len(off) > 1500, f"a switched off button is pale red ({len(off)} pixels)")
        ring = desktop.find(rgb(RING), image)
        call.check(len(ring) > 200, f"the keyboard focus is seen ({len(ring)} pixels)")
        if off and ring:
            # The ring between its edges, at the top, where it would be cut off first.
            x, top = middle_of(ring)[0], min(p[1] for p in ring)
            edges = [desktop.pixel(x, y, image) for y in range(top - 3, top + 7)]
            call.check(any(max(p) < 40 for p in edges[:4]) and any(min(p) > 220 for p in edges[4:]),
                       "a black and a white edge lie around the focus ring")
            microphone = middle_of(off)
            # The buttons are 84 wide and 18 apart.
            camera = (microphone[0] + 102, microphone[1])
            for what, (x, y), pick in (("camera", camera, max), ("microphone off", microphone, min)):
                disc = desktop.pixel(x, y - 22, image)
                icon = pick((desktop.pixel(x + i, y + j, image) for i in range(-8, 9) for j in range(-8, 9)),
                            key=sum)
                around = desktop.pixel(x - 40, y, image)
                call.check(contrast(icon, disc) >= 3,
                           f"MEASURED over a white picture, {what}: icon to button {contrast(icon, disc):.1f}:1, "
                           f"button to picture {contrast(disc, around):.1f}:1")
        desktop.keys("-M", "ctrl", "w", "-m", "ctrl")
        call.check(amsel.event("ended", 10) is not None, "Ctrl+W hangs up")
        desktop.keys("-M", "ctrl", "w", "-m", "ctrl")
        call.check(amsel.exit(10) == 0, f"the window closes with status 0 ({amsel.process.poll()})")
    finally:
        if amsel.process.poll() is None:
            desktop.shot("scheme-failure")
        amsel.stop()
        errors = [call.private(line.strip()) for line in amsel.errors]
        (call.OUT / "window-scheme.log").write_text("\n".join(errors) + "\n")


def virtual_pointer(desktop, width, height):
    """A mouse for sway: one function moves it, the other presses (1) and releases (0) its left button."""
    wire = socket.socket(socket.AF_UNIX)
    wire.connect(str(RUN / desktop.env["WAYLAND_DISPLAY"]))

    def ask(thing, request, *words):
        body = b"".join(words)
        wire.sendall(struct.pack("<IHH", thing, request, 8 + len(body)) + body)

    number = lambda value: struct.pack("<I", value)
    registry, asked, manager, mouse = 2, 3, 4, 5
    ask(1, 1, number(registry))
    ask(1, 0, number(asked))
    events = wire.makefile("rb")
    while True:
        thing, _, size = struct.unpack("<IHH", events.read(8))
        body = events.read(size - 8)
        if thing == asked:
            break
        length = struct.unpack("<I", body[4:8])[0]
        if thing == registry and body[8:7 + length] == b"zwlr_virtual_pointer_manager_v1":
            # Name of the global, then its interface with length and padding, version and new object.
            ask(registry, 0, body[:-4], number(1), number(manager))
            ask(manager, 0, number(0), number(mouse))

    def act(request, *numbers):
        now = number(int(time.monotonic() * 1000) & 0xFFFFFFFF)
        ask(mouse, request, now, *map(number, numbers))
        # The end of what belongs together.
        ask(mouse, 4)
        time.sleep(0.15)

    move = lambda x, y: act(1, round(x), round(y), width, height)
    return move, lambda down: act(2, 0x110, down)


def by_hand(desktop, browser, page_url):
    """Everything with the pointer, on a screen with half steps between units and pixels."""
    scale = 1.5
    run(["swaymsg", "output HEADLESS-1 resolution 1500x960 scale 1.5"], desktop.env, check=True)
    move, button = virtual_pointer(desktop, 1000, 640)

    def click(x, y):
        move(x, y)
        button(1)
        button(0)
        time.sleep(0.4)

    def on(colour):
        """The middle of what has this colour."""
        points = desktop.find(colour)
        if len(points) < 200:
            call.check(False, f"nothing on the screen has the colour {colour}")
            raise call.Stop
        # The logo is rose too and stands above: a button is the lowest block of the colour.
        rows = {y for _, y in points}
        top = max(rows)
        while top - 1 in rows:
            top -= 1
        return [side / scale for side in middle_of([p for p in points if p[1] >= top])]

    # The one button which matters is rose whatever the desktop.
    suggested, off = rgb("#ff91af"), rgb(OFF)
    buttons = {"microphone": 331, "camera": 433, "more": 535, "hang up": 669}
    low = 640 - 71
    amsel = amsel_for(desktop, page_url)
    guests = call.Guests(browser, {"browser": "chromium", "size": 720})
    try:
        url = amsel.link()
        time.sleep(1)
        desktop.keys("-k", "Escape")
        click(*on(suggested))
        desktop.shot("pointer-1-copied")
        call.check(desktop.clipboard() == url, "a click copies the whole link")
        guests.open(url, PICTURE)
        call.check(amsel.event("ringing", 20) is not None, "a guest makes the window ask")
        time.sleep(1)
        desktop.shot("pointer-2-accept")
        click(*on(suggested))
        call.check(amsel.event("accepted", 10) is not None, "a click on the button accepts")
        call.check(amsel.event("first-frame", 20) is not None, "a picture of the guest is decoded")
        click(buttons["microphone"], low)
        found = len(desktop.find(off))
        call.check(found > 3000, f"a click switches the microphone off ({found} pixels)")
        move(buttons["camera"], low)
        time.sleep(0.8)
        desktop.shot("pointer-3-tip")
        click(buttons["microphone"], low)
        call.check(len(desktop.find(off)) < 200, "another click switches it on")
        click(buttons["more"], low)
        desktop.shot("pointer-4-more")
        # The middle of the row of the speaker.
        focus = lambda: (amsel.seen("focus") or [{}])[-1].get("widget", "")
        click(560, low - 325)
        desktop.shot("pointer-5-list")
        call.check(focus().startswith("choice("), f"a click on a row opens its list ({focus()})")
        desktop.keys("-k", "Escape")
        call.check(focus() == "menuspeaker", f"it was the list of the speaker ({focus()})")
        click(20, 300)
        before = desktop.image()
        move(850, 500)
        button(1)
        move(200, 150)
        button(0)
        time.sleep(0.6)
        desktop.shot("pointer-6-corner")
        grey = lambda pixel: max(pixel) - min(pixel) < 25
        after = desktop.image()
        row = range(60, 480, 7)
        call.check(all(grey(desktop.pixel(x, 200, after)) for x in row)
                   and not all(grey(desktop.pixel(x, 200, before)) for x in row),
                   "the own picture can be dragged to another corner")
        click(150, 100)
        time.sleep(0.6)
        desktop.shot("pointer-7-swapped")
        # Two rows: a white bar wanders over the guest's picture and may hide one of them.
        call.check(grey(desktop.pixel(700, 330)) and not all(grey(desktop.pixel(150, y)) for y in (90, 180)),
                   "a click on the small picture exchanges the two")
        click(150, 100)
        click(buttons["hang up"], low)
        time.sleep(0.6)
        desktop.shot("pointer-8-ended")
        desktop.keys("-k", "Return")
        call.check(amsel.exit(10) == 0, "the window closes with status 0")
    finally:
        amsel.stop()


# Changes the last byte of the second message of the guest, by which the program confirms the keys.
FORGED = """{ const send = RTCDataChannel.prototype.send; let sent = 0;
RTCDataChannel.prototype.send = function (data) {
  if (++sent === 2) { data = Uint8Array.from(data); data[data.length - 1] ^= 1; }
  return send.call(this, data);
}; }"""


def in_trouble(desktop, browser, page_url):
    """The network goes away: the card, the values over the picture, what happened, and the report."""
    amsel = amsel_for(desktop, page_url, [f"--port={call.PORT}"])
    guests = call.Guests(browser, {"browser": "chromium", "size": 720})
    out = False

    def reach(widget):
        """Tab goes to this widget, if it is there."""
        for _ in range(25):
            if (amsel.seen("focus") or [{}])[-1].get("widget") == widget:
                return True
            desktop.keys("-k", "Tab")
            time.sleep(0.1)
        return False

    try:
        url = amsel.link()
        time.sleep(1)
        desktop.keys("-k", "Escape")
        # The agreement of the first guest is changed on the way.
        stranger = guests.open(url, FORGED)
        refused = amsel.event("trouble", 20)
        call.check(refused is not None and (refused["id"], refused["step"]) == ("keys-refused", "found"),
                   "a guest whose keys cannot be confirmed is refused")
        time.sleep(0.6)
        desktop.shot("trouble-0-refused")
        call.check(not amsel.seen("ringing"), "and the window does not ask for it")
        stranger.context.close()

        page = guests.open(url, PICTURE)
        call.check(amsel.event("ringing", 20) is not None, "a guest makes the window ask")
        time.sleep(1)
        desktop.keys("-M", "ctrl", "-k", "Return", "-m", "ctrl")
        call.check(amsel.event("first-frame", 20) is not None, "a picture of the guest is decoded")

        desktop.keys("-k", "F10")
        time.sleep(0.6)
        call.check(reach("menuview"), "Tab reaches the view in the menu")
        for key in ("space", "Down", "space", "Escape"):
            desktop.keys("-k", key)
            time.sleep(0.4)
        call.check((RUN / "state-trouble/amsel/advanced").exists(), "the list switches to the advanced view")
        time.sleep(6)
        desktop.shot("trouble-1-values")
        def told(rule):
            return [e for e in amsel.seen("trouble") if e["id"] == rule]
        call.check({e["id"] for e in amsel.seen("trouble")} == {"keys-refused"}
                   and told("keys-refused")[-1]["step"] == "over", "a call without trouble shows no card")

        call.network(f"net_out {call.PORT}")
        out = True
        end = time.monotonic() + 15
        while time.monotonic() < end and not told("interrupted"):
            time.sleep(0.1)
        call.check(bool(told("interrupted")), "the program notices that the network is gone")
        time.sleep(1)
        desktop.shot("trouble-2-card")
        call.check(reach("nothelped"), "the card shows the button for “That did not help”")
        desktop.keys("-k", "space")
        time.sleep(0.6)
        desktop.shot("trouble-3-state")
        call.network("net_back")
        out = False
        call.check(reach("report"), "the button leads to what happened, and to the report")
        desktop.keys("-k", "space")
        time.sleep(0.6)
        try:
            copied = json.loads(desktop.clipboard())
        except ValueError:
            copied = {}
        call.check(bool(copied.get("timeline")), "the report is in the clipboard")
        call.check(url.split("#")[-1] not in json.dumps(copied), "the report does not hold the link")
        desktop.keys("-k", "Escape")
        call.check(amsel.event("resumed", 20) is not None and call.pictures_go_on(page), "the call goes on")
        time.sleep(3)
        desktop.shot("trouble-4-over")
        desktop.keys("i")
        time.sleep(0.6)
        desktop.shot("trouble-5-key")
        call.check(reach("report"), "the key I opens the same")
        desktop.keys("-k", "Escape")
        desktop.keys("-M", "ctrl", "w", "-m", "ctrl")
        call.check(amsel.event("ended", 10) is not None, "Ctrl+W hangs up")
    finally:
        if out:
            call.network("net_back")
        amsel.stop()


PKEXEC = """#!/bin/sh
echo "$@" >>"RUN/asked"
exit $(cat "RUN/answer")
"""


def behind_a_firewall(desktop, page_url):
    """ufw is on, as far as its files say: the question, both answers, and that it is asked once.

    A stand-in for pkexec notes what it was to start and answers as the person would. What the helper
    does to a real ufw is up to tests/outside.py.
    """
    helper = pathlib.Path("/usr/lib/amsel/amsel-firewall")
    helper.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy(pathlib.Path(call.PROGRAM).parent / "amsel-firewall", helper)
    helper.chmod(0o755)
    pathlib.Path("/etc/ufw/ufw.conf").write_text("ENABLED=yes\n")
    programs = RUN / "bin"
    programs.mkdir(exist_ok=True)
    (programs / "pkexec").write_text(PKEXEC.replace("RUN", str(RUN)))
    (programs / "pkexec").chmod(0o755)
    desktop.env["PATH"] = f"{programs}:{desktop.env['PATH']}"
    asked, state = RUN / "asked", RUN / "state-firewall/amsel"
    asked.unlink(missing_ok=True)

    def questions():
        return asked.read_text().splitlines() if asked.exists() else []

    def press(amsel, widget):
        """Tab goes to this widget, if it is there, and Space presses it."""
        for _ in range(12):
            if (amsel.seen("focus") or [{}])[-1].get("widget") == widget:
                desktop.keys("-k", "space")
                return True
            desktop.keys("-k", "Tab")
        return False

    def opened(*extra):
        amsel = amsel_for(desktop, page_url, extra)
        amsel.link()
        time.sleep(1)
        return amsel

    amsel = opened()
    try:
        desktop.keys("-k", "Escape")
        desktop.shot("firewall-1-question")
        call.check(not questions(), "nobody is asked for a password before a button is pressed")
        (RUN / "answer").write_text("126")
        call.check(press(amsel, "allowfirewall"), "the window has the button to allow guests")
        wait_for("the system is asked", questions)
        time.sleep(1)
        desktop.shot("firewall-2-refused")
        call.check(questions() == [f"{helper} allow"], "the system is to start the helper with one word")
        call.check(not (state / "firewall-allowed").exists(), "a closed question for the password changes nothing")
        (RUN / "answer").write_text("0")
        call.check(press(amsel, "allowfirewall"), "the window lets the person try again")
        wait_for("the rule is noted", (state / "firewall-allowed").exists)
        time.sleep(1)
        desktop.shot("firewall-3-allowed")
        call.check(len(questions()) == 2, "each press asks once")
    finally:
        amsel.stop()
    (state / "firewall-allowed").unlink(missing_ok=True)
    amsel = opened()
    try:
        call.check(press(amsel, "notnow"), "the window has the button for “Not now”")
        wait_for("the answer is noted", (state / "firewall-later").exists)
        desktop.shot("firewall-4-later")
    finally:
        amsel.stop()
    amsel = opened()
    try:
        desktop.shot("firewall-5-next-call")
        call.check(not press(amsel, "allowfirewall"), "the next call does not ask again")
        call.check(len(questions()) == 2, "and nobody is asked for a password")
    finally:
        amsel.stop()
    (state / "firewall-later").unlink()
    amsel = opened("--port=40000")
    try:
        desktop.shot("firewall-6-other-port")
        call.check(not press(amsel, "allowfirewall"), "with another port the rule of Amsel is not offered")
    finally:
        amsel.stop()


def guest_page(desktop):
    """The guest page is changed in the waiting window: written under the sandbox and put into the link."""
    file = desktop.config / "amsel/amsel.conf"
    shutil.rmtree(file.parent, ignore_errors=True)
    desktop.env.pop("AMSEL_PAGE", None)
    amsel = amsel_for(desktop, None)
    at = lambda: (amsel.seen("focus") or [{}])[-1].get("widget")

    def reach(widget):
        for _ in range(12):
            if at() == widget:
                return True
            desktop.keys("-k", "Tab")
        return False

    def press(widget):
        found = reach(widget)
        if found:
            desktop.keys("-k", "space")
        return found

    try:
        url = amsel.link()
        time.sleep(1.5)
        desktop.keys("-k", "Escape")
        desktop.shot("page-1-waiting")
        call.check(press("settings") and reach("changepage"), "Tab goes through the settings")
        desktop.keys("-k", "Escape")
        call.check(at() in ("invite", "settings", "copy", "cancel") and reach("copy"),
                   f"Escape leads back to the link, and the keyboard goes on there ({at()})")
        call.check(press("settings") and press("changepage"), "the settings of the window have the guest page")
        wait_for("the keyboard goes to the address", lambda: at() == "pageaddress")
        desktop.keys("example.org", "-k", "Return")
        time.sleep(0.5)
        desktop.shot("page-2-wrong")
        call.check(file.read_text() == "" and at() == "pageaddress", "an address without https is not kept")
        own = "https://own.example.org/amsel/"
        # It stays behind to hand out what was copied, so nothing may wait for its output.
        subprocess.run(["wl-copy", own], env=desktop.env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                       check=True, timeout=20)
        desktop.keys("-M", "ctrl", "a", "v", "-m", "ctrl")
        time.sleep(0.5)
        desktop.keys("-k", "Return")
        wait_for("a pasted address is saved", lambda: file.read_text() == f"[call]\npage={own}\n")
        desktop.shot("page-3-saved")
        call.check(press("invite") and press("copy"), "the sidebar leads back to the link")
        time.sleep(0.5)
        call.check(desktop.clipboard() == f"{own}#{url.split('#')[1]}", "the copied link opens the new page")
        call.check(press("settings") and press("changepage") and press("pagedefault") and press("pagesave"), "the default can be restored")
        wait_for("the settings no longer name a page", lambda: "page=" not in file.read_text())
        press("invite") and press("copy")
        time.sleep(0.5)
        call.check(desktop.clipboard() == url, "and the link is the first one again")
    finally:
        amsel.stop()


def failure(desktop, page_url, theme):
    """A port which is taken shows the view for errors, which holds the same words each time: here
    also in the font amsel.conf names, which the window has to know before it is restricted."""
    taken = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    taken.bind(("0.0.0.0", 40001))
    settings = desktop.config / "amsel/amsel.conf"
    settings.parent.mkdir(exist_ok=True)
    seen = {}
    try:
        for font, shot in (("atkinson", f"{theme}-12-error"), ("system", f"{theme}-12-error-system-font")):
            settings.write_text(f"[window]\nfont={font}\n")
            amsel = amsel_for(desktop, page_url, ["--port=40001"])
            try:
                time.sleep(3)
                desktop.shot(shot)
                seen[font] = desktop.image()
                if font == "atkinson":
                    desktop.keys("-M", "ctrl", "c", "-m", "ctrl")
                    call.check("Port" in desktop.clipboard(), "Ctrl+C copies the message")
                desktop.keys("-M", "ctrl", "w", "-m", "ctrl")
                call.check(amsel.exit(10) == 1, f"an error leaves status 1 ({amsel.process.poll()})")
            finally:
                amsel.stop()
        call.check(seen["atkinson"] != seen["system"], "font=system in amsel.conf changes the letters of the window")
    finally:
        settings.unlink(missing_ok=True)
        taken.close()


TURN, SILENT = "203.0.113.2", "192.0.2.7"
KEYRING = """#!/bin/sh
for server; do :; done
case $1 in
store) cat >"KEYS/$server" ;;
lookup) cat "KEYS/$server" ;;
clear) rm -f "KEYS/$server" ;;
esac
"""


def own_servers(desktop, page_url, theme):
    """The window for the user's own servers, with a TURN server and a keyring which do not exist outside."""
    keys, tools = RUN / f"keys-{theme}", RUN / "bin"
    for folder in (keys, tools, desktop.config / "amsel"):
        shutil.rmtree(folder, ignore_errors=True)
        folder.mkdir()
    (tools / "secret-tool").write_text(KEYRING.replace("KEYS", str(keys)))
    (tools / "secret-tool").chmod(0o755)
    env = desktop.env = {**desktop.env, "PATH": f"{tools}:{os.environ['PATH']}"}
    file = desktop.config / "amsel/relays.conf"
    run(["ip", "address", "add", f"{TURN}/32", "dev", "lo"], env)
    turn = start(["turnserver", "-n", "--log-file=stdout", f"--listening-ip={TURN}", f"--relay-ip={TURN}",
                  "--realm=example.org", "--use-auth-secret", "--static-auth-secret=north", "--no-cli", "--no-tls",
                  "--no-dtls", f"--pidfile={RUN / 'turn.pid'}"], "turn.log", env)
    program = [str(call.PROGRAM), "relay", "window"]
    windows = lambda: run(["swaymsg", "-t", "get_tree"], env).stdout.decode()
    opened = start(program, "servers.log", env)
    amsel = None
    try:
        wait_for("the window for the servers opens", lambda: "Eigene Vermittler" in windows())
        time.sleep(1)
        desktop.shot(f"{theme}-13-servers-empty")
        desktop.keys(TURN, "-k", "Tab", "south", "-k", "Return")
        time.sleep(5)
        desktop.shot(f"{theme}-14-servers-wrong-key")
        call.check(not file.exists() and not list(keys.iterdir()), "a server which refuses the key is not kept")
        desktop.keys("-M", "ctrl", "a", "-m", "ctrl", "north", "-k", "Return")
        kept = lambda: file.exists() and f"turn={TURN}\n" in file.read_text()
        wait_for("a server which works is kept", kept)
        key = keys / TURN
        call.check(key.read_text() == "north" and "north" not in file.read_text(), "its key is only in the keyring")
        time.sleep(0.5)
        desktop.keys("-M", "ctrl", "w", "-m", "ctrl")
        call.check(opened.wait(5) == 0, "Ctrl+W closes the window for the servers")

        file.write_text(f"only=true\namsel={SILENT}\nturn={TURN}\n")
        opened = start(program, "servers.log", env)
        wait_for("it opens again", lambda: "Eigene Vermittler" in windows())
        time.sleep(5)
        desktop.shot(f"{theme}-15-servers")
        # From the address over the kind and “Check again” to the last server.
        back = ["-M", "shift", "-k", "Tab", "-m", "shift"]
        desktop.keys(*back, *back, *back, "-k", "space")
        wait_for("“Remove” takes the server away", lambda: not kept())
        wait_for("and its key", lambda: not key.exists())
        time.sleep(0.5)
        desktop.shot(f"{theme}-16-servers-removed")
        desktop.keys("-k", "space")
        wait_for("“Undo” brings it back", kept)
        call.check(file.read_text() == f"only=true\namsel={SILENT}\nturn={TURN}\n" and key.read_text() == "north",
                   "at its place and with its key")
        desktop.keys("-M", "ctrl", "w", "-m", "ctrl")
        opened.wait(5)

        amsel = amsel_for(desktop, page_url)
        amsel.link()
        time.sleep(1.5)
        desktop.keys("-k", "Escape")
        desktop.shot(f"{theme}-17-silent-server")
        # Not by a count of Tabs, which every new button would change.
        for _ in range(12):
            if (amsel.seen("focus") or [{}])[-1].get("widget") == "showservers":
                break
            desktop.keys("-k", "Tab")
        desktop.keys("-k", "space")
        wait_for("a call opens the window for the servers", lambda: "Eigene Vermittler" in windows())
        time.sleep(1)
        desktop.keys("-M", "ctrl", "w", "-m", "ctrl")
        wait_for("and it closes alone", lambda: "Eigene Vermittler" not in windows())
        call.check(amsel.process.poll() is None, "the call goes on")
        amsel.stop()

        key.unlink()
        amsel = amsel_for(desktop, page_url)
        amsel.link()
        time.sleep(1.5)
        desktop.keys("-k", "Escape")
        desktop.shot(f"{theme}-18-no-key")
    finally:
        if amsel:
            amsel.stop()
        for process in (opened, turn):
            process.terminate()
            process.wait(5)


def main(arguments):
    measure = 0
    # Naming some of them lets several runs share the work.
    themes = [t for t in THEMES if t in arguments] or THEMES
    if "--software" in arguments:
        call.SOFTWARE = True
    if "--servers" in arguments:
        themes = ["servers-light", "servers-dark"]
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
                if theme.startswith("servers"):
                    own_servers(desktop, page_url, theme)
                elif theme.startswith("contacts"):
                    contacts(desktop, theme)
                elif theme == "scheme":
                    own_colours(desktop, browser, page_url)
                elif theme == "pointer":
                    by_hand(desktop, browser, page_url)
                elif theme == "trouble":
                    in_trouble(desktop, browser, page_url)
                elif theme == "page":
                    guest_page(desktop)
                elif theme == "firewall":
                    behind_a_firewall(desktop, page_url)
                else:
                    whole_call(desktop, browser, page_url, theme, measure)
                    if not measure:
                        declined(desktop, browser, page_url, theme)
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
