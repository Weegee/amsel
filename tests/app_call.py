#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Real calls of the Android app: as the guest of `amsel call`, and as the host of a browser.

Usage: tests/app_call.py, started by tests/app-call.sh in the network of the emulator.
The app sends a test tone, and as the guest its test picture, as the host what the cameras of the
emulator make up. Everything a person does is a tap on the screen.
Exit: 0 all passed, 1 a failure, 3 something was BLOCKED.
Links are secrets and are never printed or written outside the emulator.
"""

import functools
import http.server
import json
import os
import pathlib
import re
import select
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time

from playwright.sync_api import Error, sync_playwright

import call
import contacts
import outside
from call import Amsel, Guests, Stop, check, frame_counts, mark, only_resent, private, rtp, stats, until

APP = "de.wg.amsel"
ADB = str(call.ROOT / "target/android/adb")
PICTURES = call.ROOT / "target/android"
SECONDS = 15
# The emulator does all its video work on the processor, next to a browser.
FEWEST = SECONDS * 5

# A TURN server of the person, and the port of the program where the app is the guest.
TURN, GUARDED = "203.0.113.2", 41000

# How far the darkest and the lightest place of the picture are apart, from 0 to 255.
CONTRAST = """() => {
  const canvas = new OffscreenCanvas(32, 32).getContext('2d');
  canvas.drawImage(document.getElementById('remote'), 0, 0, 32, 32);
  const green = canvas.getImageData(0, 0, 32, 32).data.filter((_, i) => i % 4 === 1);
  return Math.max(...green) - Math.min(...green);
}"""


def adb(*words, text=None, raw=False):
    done = subprocess.run([ADB, *words], input=text, capture_output=True, text=not raw, timeout=60, check=False)
    return done.stdout


TOOLS = ("microphone", "camera", "more", "hang_up")


def middle(box):
    return (box[0] + box[2]) // 2, (box[1] + box[3]) // 2


def focused_on(window):
    """Whether the window which has the focus is this one."""
    return re.search(rf"mCurrentFocus=.*{window}", adb("shell", "dumpsys", "window", "displays")) is not None


def screen():
    """What a screen which stands still shows, as uiautomator tells it."""
    adb("shell", "uiautomator", "dump", "/sdcard/view.xml")
    said = adb("shell", "cat", "/sdcard/view.xml")
    adb("shell", "rm", "/sdcard/view.xml")
    return said


def written(words):
    """Whether a screen which stands still shows these words somewhere."""
    return words in screen()


def what_happened():
    """What Android did of late with the app's windows and process, for a failure nobody watched.
    The log of events names no extras, so no link is in it."""
    for line in [line for line in adb("logcat", "-b", "events", "-d").splitlines()
                 if re.search(r"wm_task_removed|(wm_(create|finish|destroy)\w*|am_(kill|proc_died|anr|crash)).*amsel",
                              line) and "http" not in line][-20:]:
        print("DIAG    ", line[:200], flush=True)


class App:
    """The app in the emulator. A new trial forgets the events of the call before."""

    def __init__(self, link=None, port=0, films=False):
        adb("shell", "am", "force-stop", APP)
        # A case which failed must not leave its large letters or its font to the next one.
        adb("shell", "settings", "put", "system", "font_scale", "1.0")
        adb("shell", f"run-as {APP} sed -i '/name=\"font\"/d' shared_prefs/MainActivity.xml")
        if link:
            adb("shell", f"run-as {APP} sh -c 'mkdir -p files; cat > files/link'",
                # Words with a "#" of their own, and a non-breaking space before the link.
                text=f"Call #2 about C#:\u00a0{link} until then")
        adb("shell", "am", "start", "-W", "-n", f"{APP}/.TrialActivity", "--ei", "port", str(port), "--ez", "films", str(films).lower())
        self.up()

    def up(self, timeout=90):
        """Waits for the app's own window: `am start -W` is done with the activity which only hands over,
        and on a busy machine the window comes long after it."""
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            if focused_on(rf"{APP}/{APP}\.MainActivity"):
                return
            time.sleep(0.5)
        what_happened()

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

    def look(self, name):
        """The edges of a view on the screen, and whether it can be seen ("V"), only keeps its place
        ("I") or takes no part in the layout ("G"). Works while the picture moves, unlike
        uiautomator, which waits for a screen that stands still. How far the sheet is scrolled is
        told by the app; `window` is the part of the screen its page can be seen in."""
        path, self.window, holder = [], None, None
        for line in adb("shell", "dumpsys", "activity", APP).splitlines():
            view = re.match(r"( *)[\w.$]+\{\w+ (\S)\S* \S+ (-?\d+),(-?\d+)-(-?\d+),(-?\d+)(?: #\w+ \S+?:id/(\w+))?", line)
            if not view:
                continue
            depth, (left, top, right, bottom) = len(view[1]), map(int, view.group(3, 4, 5, 6))
            while path and path[-1][0] >= depth:
                path.pop()
            x, y, seen = path[-1][1:] if path else (0, 0, "V")
            # "G" hides more than "I", and "I" more than "V": what holds a view counts as well.
            path.append((depth, x + left, y + top, min(seen, view[2], key="GIV".index)))
            if view[7] == "sheet_scroll":
                holder = depth
                self.window = (x + left, y + top, x + right, y + bottom)
                scrolled = [int(event[2]) for event in self.events("ui") if event[1] == "scroll"]
                path[-1] = (depth, x + left, y + top - (scrolled[-1] if scrolled else 0), path[-1][3])
            if view[7] == name:
                # Only what lies in the sheet is cut off by it.
                if not any(inner[0] == holder for inner in path[:-1]):
                    self.window = None
                return (x + left, y + top, x + right, y + bottom), path[-1][3]
        return None, "G"

    def box(self, name):
        """The edges of a view on the screen, if it can be seen."""
        box, state = self.look(name)
        return box if state == "V" else None

    def place(self, name):
        """The middle of a view on the screen, if it can be seen."""
        box = self.box(name)
        return box and middle(box)

    def reach(self, name):
        """Scrolls to a view as a finger would and gives its middle, if all of it can be seen then: `look`
        does not count scrolling. Only the debug build answers, see TrialActivity.kt."""
        said = adb("shell", "am", "broadcast", "-a", f"{APP}.SHOW", "-p", APP, "--es", "view", name)
        box = re.search(r'data="(\d+) (\d+) (\d+) (\d+)"', said)
        return box and middle(tuple(map(int, box.groups())))

    def tap(self, name, timeout=15):
        end, last = time.monotonic() + timeout, None
        while time.monotonic() < end:
            # Twice at the same place: a window which is still opening takes no taps.
            place = self.reach(name)
            if place and place == last:
                adb("shell", "input", "tap", *map(str, place))
                return
            last = place
            time.sleep(1)
        self.picture("missing")
        check(False, f"the app shows the button “{name}”")
        raise Stop

    def scrolls(self, place):
        """Moves the page of the sheet towards a place which it does not show now."""
        if not self.window:
            return False
        left, top, right, bottom = self.window
        if top + 10 <= place[1] <= bottom - 10:
            return False
        # At its edge, where nothing takes the finger for a tap, and slow, so that it stops with it.
        far = (bottom - top) // 2
        way = max(-far, min(far, (top + bottom) // 2 - place[1]))
        centre = (top + bottom) // 2
        self.swipe((left + 6, centre - way // 2), (left + 6, centre + way // 2), 700)
        time.sleep(0.5)
        return True

    def reveal(self, name):
        """The edges of a view of the sheet, once the page shows its lower edge."""
        for _ in range(8):
            box = self.box(name)
            if not box or not self.scrolls((box[0], box[3] - 20)):
                break
        return self.box(name)

    def told(self, *words):
        """How often the window has said this."""
        return sum(event[1:1 + len(words)] == list(words) for event in self.events("ui"))

    def ui(self, what, *words, before=0, timeout=10):
        """Waits until the window says this once more than `before` times."""
        end = time.monotonic() + timeout
        while time.monotonic() < end and self.told(*words) <= before:
            time.sleep(0.5)
        if self.told(*words) <= before:
            what_happened()
        return check(self.told(*words) > before, what)

    def does(self, what, action, *words):
        before = self.told(*words)
        action()
        return self.ui(what, *words, before=before)

    def back(self):
        adb("shell", "input", "keyevent", "BACK")

    def leave(self):
        adb("shell", "input", "keyevent", "HOME")

    def come_back(self):
        adb("shell", "am", "start", "-n", f"{APP}/.MainActivity")

    def filming(self):
        """Whether the system says that the app has a camera open now."""
        said = adb("shell", "dumpsys", "media.camera")
        return APP in said.partition("Active Camera Clients:")[2].partition("Allowed user IDs:")[0]

    def opened(self):
        """How often the system has opened a camera for the app, as far as its log reaches back."""
        said = adb("shell", "dumpsys", "media.camera")
        return sum(bool(re.search(r"(?<!DIS)CONNECT device", line)) and APP in line for line in said.splitlines())

    def serving(self):
        """Whether the service which keeps a call alive runs."""
        return "CallService" in adb("shell", "dumpsys", "activity", "services", APP)

    def swipe(self, start, end, milliseconds=400):
        adb("shell", "input", "swipe", *map(str, (*start, *end, milliseconds)))

    def popups(self):
        """What the system did with a notification of Amsel over the screen: “1” shown, “0” taken away."""
        log = adb("logcat", "-b", "events", "-d", "-s", "sysui_heads_up_status")
        return [line.rstrip(" ]").rpartition(",")[2] for line in log.splitlines() if APP in line]

    def channels(self):
        """The channels of the notifications Amsel has now."""
        dump = adb("shell", "dumpsys", "notification", "--noredact")
        return re.findall(rf"NotificationRecord\(.*pkg={APP} .*Notification\(channel=(\S+)", dump)

    def gone(self, name, timeout=12):
        end = time.monotonic() + timeout
        while time.monotonic() < end and self.place(name):
            time.sleep(0.5)
        return not self.place(name)

    def press(self, what, name, *words, at=None):
        """Taps a button of the talk until the window says so. The buttons go after four seconds, and
        on a busy computer a look at the screen is older than that when the tap arrives. So while they
        are hidden, wake_and_tap does both on the device. A button which takes no room while hidden
        needs its place from before, in "at"."""
        before = self.told(*words)
        for _ in range(3):
            box, state = self.look(name)
            # Asked after looking: a late answer to the last tap must not lead to a second one.
            if self.told(*words) > before:
                break
            spot = at if state == "G" else middle(box)
            if spot and state == "V":
                adb("shell", "input", "tap", *map(str, spot))
            elif spot and (picture := self.place("call")):
                self.wake_and_tap(picture, spot)
            # Longer than the buttons stay: after it, they are hidden or the tap has arrived.
            soon(lambda: self.told(*words) > before, 5)
        if self.told(*words) <= before:
            self.picture("missing")
        return check(self.told(*words) > before, what)

    def wake_and_tap(self, picture, button):
        """Taps the picture, waits on the device until the app says that the buttons are back, and
        taps the button at once: a second tap which is there before that still lands on the picture."""
        count = f"run-as {APP} grep -c buttons.back files/events"
        adb("shell", f"old=$({count}); input tap {picture[0]} {picture[1]}; n=0; "
                     f"while [ $({count}) -le $old ] && [ $n -lt 100 ]; do n=$((n+1)); sleep 0.05; done; "
                     f"input tap {button[0]} {button[1]}")

    def resize(self, width):
        """Sets the width of the screen and waits until the window has laid out its buttons for it."""
        adb("shell", "wm", "size", f"{width}x900")

        def laid_out():
            root, more = self.look("root")[0], [self.look(name)[0] for name in TOOLS]
            return root and root[2] - root[0] == width and all(box and 0 <= box[0] < box[2] <= width for box in more)

        check(soon(laid_out, 30), f"the window follows a screen {width} points wide")

    def focused(self):
        """The names of the views which have the keyboard."""
        lines = adb("shell", "dumpsys", "activity", APP).splitlines()
        found = (re.match(r" *[\w.$]+\{\w+ \S+ .F\S* .* #\w+ \S+?:id/(\w+)", line) for line in lines)
        return {view[1] for view in found if view}

    def keyboard(self, what, presses):
        """Tab never reaches what lies behind the sheet or the introduction."""
        reached = set()
        for _ in range(presses):
            adb("shell", "input", "keyevent", "TAB")
            reached |= self.focused()
        behind = {"accept", "microphone", "camera", "flip", "more", "hang_up", "check", "own", "other", "turn"}
        check(bool(reached) and not reached & behind, f"{what}: {sorted(reached)}")

    def need(self, name, timeout):
        event = self.event(name, timeout)
        if not event:
            self.picture("missing")
            last = self.events("failed") + self.events("ended")
            check(False, f"the app reports “{name}”, instead: {last or 'nothing'}")
            raise Stop
        return event

    def processor(self):
        """Seconds of processor time the process of the app has used. The hardware of a phone does
        the video, so this says how one build compares with another, not what a phone needs."""
        fields = adb("shell", f"cat /proc/$(pidof {APP})/stat").rpartition(")")[2].split()
        return (int(fields[11]) + int(fields[12])) / 100

    def talk(self):
        """Lets the call run and tells what it cost."""
        before, start = self.processor(), time.monotonic()
        time.sleep(SECONDS)
        used, wall = self.processor() - before, time.monotonic() - start
        memory = re.search(r"TOTAL PSS:\s*(\d+)", adb("shell", "dumpsys", "meminfo", APP))
        print(f"INFO     {call.case_name}: processor {100 * used / wall:.0f} % of one core, "
              f"memory {int(memory[1]) // 1024 if memory else '?'} MB (emulator)", flush=True)

    def picture(self, name):
        # The window has told what it shows a moment before it is on the screen.
        time.sleep(1)
        (PICTURES / f"call-{name}.png").write_bytes(adb("exec-out", "screencap", "-p", raw=True))

    def own_picture(self, name):
        """The person sees the own picture before anything is sent: above the buttons, the screen is
        neither black nor of one colour."""
        for _ in range(15):
            raw = adb("exec-out", "screencap", raw=True)
            width, height = struct.unpack("<II", raw[:8])
            above = raw[16 + 4 * width * (height // 10):16 + 4 * width * (height * 45 // 100)]
            # Four bytes for each point; the green of every sixteenth is enough.
            green = above[1::64]
            if green and max(green) - min(green) > 50:
                self.picture(name)
                return check(True, "the app shows the own picture before the call")
            time.sleep(1)
        self.picture(name)
        return check(False, "the app shows the own picture before the call")

    def judge(self, browser="chromium"):
        """What the app counted: its own pictures, and picture and sound of the other side."""
        ended = self.need("ended", 20)
        _, _, seconds, sent, decoded, width, height, audio_ms, peak = ended
        check(int(sent) >= FEWEST, f"the app sends {sent} pictures in {seconds} s, at least {FEWEST}")
        check(int(decoded) >= FEWEST, f"the app shows {decoded} pictures of {width}×{height}, at least {FEWEST}")
        check(int(audio_ms) > (SECONDS - 5) * 1000 and int(peak) > 1000,
              f"the app hears {audio_ms} ms of sound, peak {peak}")
        told = self.events("stats")
        check(bool(told) and int(told[-1][10]) > 0 and int(told[-1][11]) == 0,
              f"the app decrypts what arrives and refuses nothing: {told[-1][10:12] + told[-1][15:] if told else 'no report'}")
        # The encryption below the one from end to end has to be safe against a quantum computer
        # too, with the program and with Chromium. WebKit does not offer that yet.
        agreed = dict(zip(("version", "key_exchange", "cipher"), told[-1][12:])) if told and told[-1][12] else None
        call.transport(browser, [], agreed)


def app_has_contacts(playwright, page_url, address):
    """A browser with the guest page on its home screen becomes a contact of the app, calls it and
    is removed again. The push service is out of reach, which the app has to say."""
    adb("shell", "cmd", "locale", "set-app-locales", APP, "--locales", "en-US")
    app = App(port=call.PORT)
    app.tap("contacts_open")
    app.ui("the first visit of the contacts brings their step", "tour", "1")
    app.picture("contacts-step")
    app.does("“Done” closes it", lambda: app.tap("tour_next"), "tour", "closed")
    app.tap("contact_first")
    app.tap("contact_name")
    # The first Enter is “Next” and moves on, the second one shows the code.
    for name in ("Mia", "Ben"):
        adb("shell", "input", "text", name)
        adb("shell", "input", "keyevent", "66")
    shown = lambda: [line[2] for line in app.events("ui") if line[1] == "pair"]
    if not check(soon(shown), "the app shows the code of a link for the phone"):
        raise Stop
    time.sleep(1)
    app.picture("contact-code")
    check(not app.box("contacts_said"), "nothing else is said above the code, also after a key of a keyboard")
    subprocess.run(["ip", "addr", "replace", f"{address}/32", "dev", "lo"], check=True)
    if not any(thread.name == "relay" for thread in threading.enumerate()):
        threading.Thread(target=relay, args=(address, call.PORT), name="relay", daemon=True).start()
    browser = playwright.chromium.launch(args=call.CHROMIUM)
    try:
        context = browser.new_context()
        context.add_init_script(contacts.PHONE)
        phone = context.new_page()
        phone.goto(page_url)
        check(contacts.test_page.comes(phone, "document.body.dataset.view === 'home'", 10000), "the page starts as an app")
        added = phone.evaluate("text => book.add(text).then(() => 'added', error => error.message)", shown()[0])
        check(added == "added", f"the page takes the link of the app: {added}")
        app.ui("and the app says that it has the contact", "contact", "0")
        app.picture("contacts")
        stored = adb("shell", f"run-as {APP} sh -c 'cat no_backup/contacts | grep -a -c -e Mia -e card'")
        check(stored.strip() == "0", "the file of the contacts is sealed and outside the backup")
        app.tap("contact_call")
        app.need("link", 30)
        app.ui("the app says what became of the notification", "rung", timeout=40)
        app.picture("contact-ringing")
        kept = phone.evaluate("async () => book.link((await book.list())[0].id)")
        guest = Guests(browser, {"browser": "chromium", "size": 540})
        guest.open(f"{page_url}#{kept}")
        caller = app.event("ringing", 30)
        check(caller is not None and caller[1:] == ["Mia"], f"the contact calls while the app waits: {caller}")
        time.sleep(1)
        app.picture("contact-calls")
        app.tap("decline")
        app.need("ended", 20)
    finally:
        browser.close()
    app = App()
    app.tap("contacts_open")
    app.tap("contact_row")
    app.picture("contact")
    app.tap("contact_remove")
    check(dialog("button1"), "removing a contact asks first")
    app.ui("and then forgets it", "contact", "removed")
    app.back()
    adb("shell", "cmd", "locale", "set-app-locales", APP, "--locales", "de-DE")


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


def own_address():
    """The address of the emulator, once it has noticed that there is a network now."""
    for _ in range(90):
        if found := re.search(r"dev eth0 .*src (\S+)", adb("shell", "ip", "route", "get", call.CONTROL)):
            return found[1]
        time.sleep(1)
    return None


def introduction(app):
    """With every permission given, two steps about a call are left, with Back going one of them back."""
    app.ui("the first start brings the introduction, also from a link", "tour", "1")
    app.picture("tour")
    app.keyboard("the keyboard stays in the introduction", 5)
    app.does("“Next” goes to its second step", lambda: app.tap("tour_next"), "tour", "2")
    app.does("Back returns to the first", app.back, "tour", "1")
    app.does("and on", lambda: app.tap("tour_next"), "tour", "2")
    app.does("“Done” closes it", lambda: app.tap("tour_next"), "tour", "closed")


ALLOW = "permission_allow_foreground_only_button|permission_allow_button"
DENY = "permission_deny_button|permission_deny_and_dont_ask_again_button"


def dialog(ids, timeout=15):
    """Taps a button of a dialog, which belongs to another window than the app's own views."""
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        adb("shell", "uiautomator", "dump", "/sdcard/view.xml")
        found = re.search(rf'resource-id="[\w.]+:id/(?:{ids})"[^>]*?bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"',
                          adb("shell", "cat", "/sdcard/view.xml"))
        if found:
            left, top, right, bottom = map(int, found.groups())
            adb("shell", "input", "tap", str((left + right) // 2), str((top + bottom) // 2))
            time.sleep(2)
            adb("shell", "rm", "/sdcard/view.xml")
            return True
        time.sleep(1)
    return False


def answers(ids):
    """Answers every question of Android which is waiting, and says how many there were."""
    count = 0
    while count < 6 and dialog(ids, timeout=6):
        count += 1
    return count


def fresh(*granted):
    """As after the installation: no introduction seen, nothing allowed or refused."""
    # An earlier case may have left the settings open on top of the app's task.
    adb("shell", "am", "force-stop", "com.android.settings")
    adb("shell", "pm", "clear", APP)
    for name in ("CAMERA", "RECORD_AUDIO", "POST_NOTIFICATIONS", "ACCESS_LOCAL_NETWORK"):
        permission = f"android.permission.{name}"
        adb("shell", "pm", "revoke", APP, permission)
        adb("shell", "pm", "clear-permission-flags", APP, permission, "user-set", "user-fixed")
    for name in granted:
        adb("shell", "pm", "grant", APP, f"android.permission.{name}")


def app_allows(page_url):
    """Everything allowed in the introduction, which a link waits for."""
    amsel = Amsel(page_url, 540)
    try:
        fresh()
        app = App(link=amsel.link())
        app.ui("a link at the first start waits for the introduction", "tour", "1")
        app.picture("ask-camera")
        for step, questions, name in ((2, 2, "camera and microphone"), (3, 1, "notifications"),
                                      (4, 1, "the home network")):
            app.tap("tour_next")
            asked = answers(ALLOW)
            check(asked == questions, f"Android asks for {name} after its step: {asked}")
            app.ui(f"and step {step} follows", "tour", str(step))
            app.picture(f"ask-step-{step}")
        app.does("to the fifth step", lambda: app.tap("tour_next"), "tour", "5")
        app.does("“Done” closes it", lambda: app.tap("tour_next"), "tour", "closed")
        check(app.event("ready", 30) is not None, "the link which waited is joined")
    finally:
        amsel.stop()


def app_refuses():
    """Everything refused: the app goes on, explains again and then offers the settings."""
    fresh()
    app = App()
    app.ui("the introduction comes without a link too", "tour", "1")
    for step in (2, 3, 4):
        app.tap("tour_next")
        answers(DENY)
        app.ui(f"refused, step {step} follows all the same", "tour", str(step))
    app.does("to the fifth step", lambda: app.tap("tour_next"), "tour", "5")
    app.does("“Done” closes it", lambda: app.tap("tour_next"), "tour", "closed")
    app.tap("first")
    time.sleep(2)
    app.picture("ask-again")
    check(dialog("button1"), "a call explains what is missing before Android is asked again")
    check(answers(DENY) >= 2, "Android asks a second time")
    time.sleep(2)
    app.picture("blocked")
    check(app.place("second") is not None, "without the microphone the page offers the settings")
    app.tap("first")
    check(dialog("button1"), "asked no more, the dialog still explains")
    check(opens_settings(), "and its button opens the settings")


def opens_settings(timeout=30):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if focused_on(r"com\.android\.settings"):
            return True
        time.sleep(1)
    return False


def kept(*names):
    """Writes what the app has kept, each name as something which is true."""
    lines = "".join(f'<boolean name="{name}" value="true" />' for name in names)
    adb("shell", f"run-as {APP} sh -c 'mkdir -p shared_prefs; cat > shared_prefs/MainActivity.xml'",
        text=f'<?xml version="1.0" encoding="utf-8"?>\n<map>{lines}</map>\n')


def app_question_closed():
    """A question of Android closed without a choice is no refusal: it comes again."""
    fresh("POST_NOTIFICATIONS", "ACCESS_LOCAL_NETWORK")
    app = App()
    app.ui("the introduction is there", "tour", "1")
    app.tap("tour_next")
    end = time.monotonic() + 30
    while time.monotonic() < end and not focused_on("GrantPermissionsActivity"):
        time.sleep(0.5)
    check(focused_on("GrantPermissionsActivity"), "Android asks for camera and microphone")
    time.sleep(2)
    app.back()
    app.ui("closed without a choice, the introduction goes on", "tour", "2")
    app.does("“Skip” closes it", lambda: app.tap("tour_skip"), "tour", "closed")
    app.tap("first")
    check(dialog("button1"), "the call explains what it needs")
    check(answers(ALLOW) >= 1, "and Android asks again instead of only the settings being offered")


def app_without_notices():
    """Android asks no more for notifications: each call says what for and offers the settings."""
    fresh("CAMERA", "RECORD_AUDIO", "ACCESS_LOCAL_NETWORK")
    adb("shell", "pm", "set-permission-flags", APP, "android.permission.POST_NOTIFICATIONS", "user-set", "user-fixed")
    # As after an update from 0.6.0, which kept nothing about refusals.
    kept("introduced")
    app = App()
    app.ui("only the step for notifications comes", "tour", "1")
    app.does("Android answers by itself and the step is over", lambda: app.tap("tour_next"), "tour", "closed")
    app.tap("first")
    check(dialog("button2"), "the call explains the notifications")
    check(app.event("link", 30) is not None, "“Not now” goes on with the call")
    app = App()
    app.tap("first")
    check(dialog("button1"), "the next call explains them again")
    check(opens_settings(), "and its button opens the settings")




def app_skips(page_url):
    """The introduction skipped: the question comes at the call, and the link stays."""
    amsel = Amsel(page_url, 540)
    try:
        fresh()
        app = App(link=amsel.link())
        app.ui("the introduction is there", "tour", "1")
        app.does("“Skip” closes it", lambda: app.tap("tour_skip"), "tour", "closed")
        check(dialog("button1"), "the call explains what it needs")
        check(answers(ALLOW) >= 3, "and Android asks")
        check(app.event("ready", 30) is not None, "after skipping the link is joined")
    finally:
        amsel.stop()


def app_without_home_network(page_url):
    """Camera and microphone allowed, the home network not: the call goes on."""
    amsel = Amsel(page_url, 540)
    try:
        fresh("CAMERA", "RECORD_AUDIO", "POST_NOTIFICATIONS")
        app = App(link=amsel.link())
        app.ui("only what is missing is explained first", "tour", "1")
        app.tap("tour_next")
        check(answers(DENY) == 1, "Android asks for the home network alone")
        app.ui("the steps about a call follow", "tour", "2")
        app.does("“Skip” closes it", lambda: app.tap("tour_skip"), "tour", "closed")
        check(dialog("button1"), "the call explains the home network once more")
        answers(DENY)
        check(app.event("ready", 30) is not None, "refused, the call goes on")
        # The emulator lets the home network through all the same, so the program goes away: the
        # message of a call which finds no way is what is tested here.
        amsel.stop()
        app.tap("accept")
        end = time.monotonic() + 60
        while time.monotonic() < end and not app.place("second"):
            time.sleep(2)
        app.picture("no-home-network")
        check(app.place("second") is not None, "a call which finds no way offers the settings")
        check(written("Ask for a new link") and written("Nearby devices"),
              "and keeps the usual advice beside the missing permission")
    finally:
        amsel.stop()


def app_updates():
    """After 0.6.0, which kept only that the introduction was seen: the missing steps alone."""
    fresh("CAMERA", "RECORD_AUDIO")
    kept("introduced")
    app = App()
    app.ui("after an update the introduction comes once more", "tour", "1")
    app.tap("tour_next")
    check(answers(ALLOW) == 1, "it asks for notifications, which are missing")
    app.ui("then comes the home network", "tour", "2")
    app.does("and nothing about a call", lambda: (app.tap("tour_next"), answers(ALLOW)), "tour", "closed")
    app = App()
    time.sleep(5)
    check(not app.events("ui") or not app.told("tour"), "it does not come a second time")


def more_of_a_talk(app):
    """“More” with its pages, the check code, holding a button, the two pictures and hidden buttons."""
    app.press("“More” opens", "more", "more", "MAIN")
    app.picture("more")
    # The buttons stay from here on, so that the taps below find them.
    app.tap("always")
    devices = int([event[2] for event in app.events("ui") if event[1] == "speakers"][-1])
    if devices > 1:
        group = app.reveal("speakers")
        app.does("another loudspeaker can be chosen",
                 lambda: adb("shell", "input", "tap", str(group[0] + 30), str(group[3] - 20)), "speaker")
    else:
        # The default device of the emulator has no earpiece; choosing is left to a real phone.
        check(app.box("speakers") is None, f"“More” offers no choice between {devices} loudspeaker")
    app.does("“Help” opens", lambda: app.tap("help_open"), "more", "HELP")
    app.picture("help")
    app.does("Back returns to “More”", app.back, "more", "MAIN")
    app.does("“Settings” opens from “More”", lambda: app.tap("settings_open"), "more", "SETTINGS")
    app.does("and Back returns to “More”", app.back, "more", "MAIN")
    app.does("“Values” opens", lambda: app.tap("values_open"), "values")
    time.sleep(2)
    values = app.events("ui")
    last = [event[2:] for event in values if event[1] == "values"][-1]
    check(re.fullmatch(r"\d+p", last[0]) is not None and last[5] != "unknown",
          f"it shows the values of the running call: {last}")
    app.picture("values")
    app.does("Back closes “More”", app.back, "more", "closed")
    time.sleep(6)
    check(app.place("stack") is not None, "“Always show the buttons” keeps them")
    app.press("“More” opens for the keyboard", "more", "more", "MAIN")
    app.keyboard("the keyboard stays in “More”", 14)
    app.does("and it closes", app.back, "more", "closed")
    app.press("“Check” opens the check code alone", "check", "more", "CODE")
    app.picture("code")
    app.does("and Back closes it", app.back, "more", "closed")

    switched = app.told("microphone")
    spot = app.place("microphone")
    app.does("holding “Microphone” says what it does", lambda: app.swipe(spot, spot, 900), "held", "microphone")
    check(app.place("held") is not None and app.told("microphone") == switched, "and switches nothing")
    app.picture("held")

    small = app.place("own")
    app.does("a tap on the small picture exchanges the two", lambda: adb("shell", "input", "tap", *map(str, small)),
             "swapped", "true")
    time.sleep(2)
    app.picture("swapped")
    small = app.place("other")
    app.does("and back", lambda: adb("shell", "input", "tap", *map(str, small)), "swapped", "false")
    small, screen = app.place("own"), app.box("root")
    app.does("the small picture can be dragged to a corner",
             lambda: app.swipe(small, (screen[2] // 5, screen[3] // 4)), "corner", "tl")
    time.sleep(1)
    app.picture("corner")

    app.press("“More” opens again", "more", "more", "MAIN")
    app.tap("always")
    app.tap("peek_on")
    app.does("“More” closes", app.back, "more", "closed")
    hints = app.told("peek")
    app.press("the microphone goes off", "microphone", "microphone", "false")
    check(app.gone("stack"), "the buttons go after a while")
    went = [int(event[3]) for event in app.events("ui") if event[1:3] == ["buttons", "gone"]]
    check(bool(went) and went[-1] >= 4000,
          f"a touch gives the buttons their whole time again: they went {went[-1:]} ms after it")
    check(app.told("peek") == hints and app.place("muted_sign") is not None,
          "without the hint, which is switched off; the sign of the muted microphone stays")
    app.press("“More” opens from the hidden buttons", "more", "more", "MAIN")
    app.tap("peek_on")
    app.does("and closes", app.back, "more", "closed")
    check(app.gone("stack") and app.told("peek") > hints, "with the hint switched on, it says how they come back")
    app.picture("quiet")
    app.press("and the microphone goes on again", "microphone", "microphone", "true")


def in_german(app):
    """The new views in the other language, with the camera button on the own picture."""
    # The narrowest phone: 320 dp.
    app.resize(336)
    app.press("“Mehr” opens", "more", "more", "MAIN")
    app.picture("more-de")
    app.does("its help", lambda: app.tap("help_open"), "more", "HELP")
    app.picture("help-de")
    app.does("Back", app.back, "more", "MAIN")
    app.does("its settings", lambda: app.tap("settings_open"), "more", "SETTINGS")
    app.picture("settings-de")
    wide_letters(app)
    app.does("Back once more", app.back, "more", "MAIN")
    app.does("the introduction can be seen again", lambda: app.tap("tour_again"), "tour", "1")
    app.picture("tour-de")
    card = app.box("tour_card")
    check(card is not None and card[0] > 0 and card[2] < 336, f"the introduction fits a narrow screen: {card}")
    app.does("Back closes it", app.back, "tour", "closed")
    # Hidden buttons keep their places.
    looked = [app.look(name) for name in TOOLS]
    check(all(state != "G" and box[0] >= 0 and box[2] <= 336 for box, state in looked), f"and so do the buttons: {looked}")
    app.resize(420)


def choose(app, name):
    """Chooses a button with the keyboard, which scrolls the sheet to it: so the keyboard is tried as well."""
    for _ in range(30):
        adb("shell", "input", "keyevent", "TAB")
        if name in app.focused():
            adb("shell", "input", "keyevent", "ENTER")
            return
    app.picture("missing")
    check(False, f"the keyboard reaches the button “{name}”")
    raise Stop


def wide_letters(app):
    """OpenDyslexic, the widest font, large and in German: chosen in a talk, which goes on over the
    new start. The pictures are there to see that nothing is cut off. Starts and ends in the
    settings, with Atkinson again."""
    app.does("Back from them", app.back, "more", "MAIN")
    # The buttons of the call stay, so that the pictures show them.
    choose(app, "always")
    app.does("its settings again", lambda: choose(app, "settings_open"), "more", "SETTINGS")
    app.does("OpenDyslexic is chosen during the talk, the settings stay open",
             lambda: choose(app, "font_opendyslexic"), "more", "SETTINGS")
    app.does("Back from them", app.back, "more", "MAIN")
    app.does("and the sheet is closed", app.back, "more", "closed")
    adb("shell", "settings", "put", "system", "font_scale", "2.0")
    time.sleep(3)
    if not app.place("more"):
        app.tap("call")
    app.picture("talk-large-od")
    app.tap("camera")
    app.picture("camera-off-large-od")
    app.tap("camera")
    app.press("“Mehr” opens with large letters", "more", "more", "MAIN")
    app.picture("more-large-od")
    for _ in range(4):
        adb("shell", "input", "swipe", "168", "700", "168", "200")
    app.picture("more-large-od-end")
    app.does("its help", lambda: choose(app, "help_open"), "more", "HELP")
    app.picture("help-large-od")
    app.does("Back from the help", app.back, "more", "MAIN")
    app.does("its settings", lambda: choose(app, "settings_open"), "more", "SETTINGS")
    app.picture("settings-large-od")
    adb("shell", "input", "swipe", "168", "700", "168", "200")
    app.picture("settings-large-od-end")
    app.does("Back to “Mehr”", app.back, "more", "MAIN")
    app.does("closed", app.back, "more", "closed")
    adb("shell", "settings", "put", "system", "font_scale", "1.0")
    time.sleep(3)
    app.press("“Mehr” opens again", "more", "more", "MAIN")
    app.does("the settings once more", lambda: choose(app, "settings_open"), "more", "SETTINGS")
    app.does("Atkinson again", lambda: choose(app, "font_atkinson"), "more", "SETTINGS")
    app.does("Back to “Mehr” for good", app.back, "more", "MAIN")
    choose(app, "always")
    app.does("the settings as before", lambda: choose(app, "settings_open"), "more", "SETTINGS")


def camera_on_the_own_picture(app):
    """The button to turn the camera goes and comes with the other buttons."""
    # A card about the call keeps the buttons, and the emulator may well hear itself: it goes first.
    if app.place("trouble_hide"):
        app.tap("trouble_hide")
    # Its last place, also if the buttons are hidden again by now. A window which has just started anew
    # gives the button a place only once it is shown, until then both of its corners are 0, 0.
    box = None
    for _ in range(6):
        found, state = app.look("turn")
        if found and found[0] < found[2]:
            box = found
            if state == "V":
                break
        if app.place("stack") is None:
            app.tap("call")
    if not check(box is not None, "the camera button is on the own picture"):
        raise Stop
    spot = middle(box)
    # A card about the call holds the buttons. The sound of this test is one both sides send, so Amsel
    # may take it for an echo: the card is closed, as a person would do it.
    for _ in range(4):
        if app.gone("stack"):
            break
        if close := app.place("trouble_hide"):
            adb("shell", "input", "tap", *map(str, close))
    check(app.place("stack") is None and app.place("turn") is None,
          "the camera button on the own picture goes with the buttons")
    turned = app.told("flip")
    # They stay for four seconds. On a busy machine reading the screen can take longer, then once more.
    for _ in range(3):
        adb("shell", "input", "tap", *map(str, spot))
        if back := app.place("turn") is not None or not app.gone("turn"):
            break
    check(back and app.told("flip") == turned, f"the first tap there only brings them back: {spot}")
    app.press("the next one turns the camera", "turn", "flip", at=spot)


def soon(true, timeout=10):
    end = time.monotonic() + timeout
    while not true():
        if time.monotonic() > end:
            return False
        time.sleep(0.5)
    return True


def buffers(surfaces):
    """Width, height and KiB of each buffer behind the app's window and behind its picture."""
    found = {}
    for name, layer in (("window", r"VRI\[MainActivity\]"), ("picture", rf"SurfaceView\[{APP}/")):
        found[name] = sorted((int(w), int(h), float(size)) for size, w, h in
                             re.findall(rf"name:(?:\w+ )?{layer}.*?size:([\d.]+)KiB, w/h:(\d+)x(\d+)", surfaces))
    return found


def memory(moment):
    """What the app holds in memory on a screen of the size of a phone's, with the buffers behind
    its surfaces. The full answers of the system lie beside the pictures."""
    def read():
        return buffers(adb("shell", "dumpsys", "SurfaceFlinger"))

    def sizes(of):
        return {name: {(w, h) for w, h, _ in found} for name, found in of.items()}

    def followed():
        """Every buffer has a new size, and two reads in a row agree."""
        seen.append(read())
        now, then = sizes(seen[-1]), sizes(before)
        return seen[-2:-1] == seen[-1:] and all(now[name] and not now[name] & then[name] for name in now)

    soon(lambda: all(read().values()))
    before, seen = read(), []
    adb("shell", "wm", "size", "1008x2244")
    adb("shell", "wm", "density", "390")
    check(soon(followed, 30), "window and picture follow the larger screen")
    told = adb("shell", "dumpsys", "meminfo", APP)
    (PICTURES / f"memory-{moment}.txt").write_text(told)
    surfaces = adb("shell", "dumpsys", "SurfaceFlinger")
    (PICTURES / f"surfaces-{moment}.txt").write_text(surfaces)
    (PICTURES / f"call-{moment}-large.png").write_bytes(adb("exec-out", "screencap", "-p", raw=True))
    # The buffers of the app's window and of its picture: how many, how large.
    found = buffers(surfaces)
    for name in found:
        seen_sizes = ", ".join(sorted({f"{w}x{h}" for w, h, _ in found[name]}))
        print(f"INFO     {call.case_name}: {moment}, {name}: {len(found[name])} buffers of {seen_sizes or '?'}, "
              f"{sum(size for *_, size in found[name]) / 1024:.1f} MiB", flush=True)
    own = [(w, h) for w, h, _ in found["picture"]]
    check(bool(own) and all(max(pair) <= 1280 and min(pair) <= 720 for pair in own),
          f"the own picture has no more pixels than the camera delivers, also on a large screen: {sorted(set(own))}")
    for name in ("TOTAL PSS", "Graphics", "Java Heap"):
        line = re.search(rf"{name}:\s*(\d+)", told)
        print(f"INFO     {call.case_name}: {moment}, {name} {int(line[1]) // 1024 if line else '?'} MB",
              flush=True)
    adb("shell", "wm", "size", "420x900")
    adb("shell", "wm", "density", "168")
    soon(lambda: sizes(read())["window"] == sizes(before)["window"])


def app_looks_away(page_url):
    """Before the guest joins, another app in front stops the camera and the service."""
    amsel = Amsel(page_url, 540)
    try:
        app = App(link=amsel.link(), films=True)
        app.need("ready", 30)
        check(soon(lambda: app.filming() and app.serving()), "the preview before joining uses the camera")
        memory("preview")
        app.leave()
        check(soon(lambda: not app.filming() and not app.serving()),
              "on the home screen before joining, camera and service are off")
        app.come_back()
        check(soon(lambda: app.filming() and app.serving()), "back in the app both are on again")
    finally:
        amsel.stop()


def app_keeps_the_page():
    """“Settings” on the start page: the guest page of new links, kept over a restart."""
    default, own = "https://amsel-app.github.io/", "https://example.org/amsel/"

    def settings():
        app = App()
        app.does("“Settings” opens from the start page", lambda: app.tap("settings"), "more", "SETTINGS")
        app.picture("settings")
        app.does("and leads to the guest page", lambda: app.tap("page_open"), "more", "GUEST")
        return app

    def enter(app, address):
        """Replaces what the field holds; the Enter key saves."""
        app.tap("page_address")
        adb("shell", "input", "keycombination", "KEYCODE_CTRL_LEFT", "KEYCODE_A")
        adb("shell", "input", "text", address)
        adb("shell", "input", "keyevent", "ENTER")

    def link_names(before, page, what):
        # As a person leaves before the app is started again: only then has Android surely written
        # what it keeps; a forced stop right after a change could lose it.
        before.does("the app is left", before.leave, "hidden")
        time.sleep(1)
        app = App()
        app.tap("first")
        check(app.need("link", 30)[1].startswith(f"{page}#"), what)
        app.tap("third")

    app = settings()
    app.picture("guest-page")
    app.does("an address without https is refused", lambda: enter(app, "http://example.org/"), "page", "refused")
    app.picture("settings-refused")
    app.does("an own page is kept", lambda: enter(app, own), "page", "saved")
    # The keyboard goes a moment after the address is kept, and Back would still be its own.
    time.sleep(2)
    app.picture("settings-saved")
    app.does("Back leads to the settings", app.back, "more", "SETTINGS")
    app.does("and Back closes them", app.back, "more", "closed")
    link_names(app, own, "after a restart a new link names the own page")
    app = settings()
    app.does("“Restore default” is kept too", lambda: app.tap("page_default"), "page", "saved")
    link_names(app, default, "and a new link names the default page again")


def app_looks():
    """The start, the page for a link and the settings in each look; a chosen look is kept."""
    adb("shell", "cmd", "uimode", "night", "yes")
    app = App()
    app.picture("start-black")
    app.does("“Paste a link” opens", lambda: app.tap("paste_open"), "more", "PASTE")
    app.picture("paste-black")
    app.does("Back closes it", app.back, "more", "closed")
    app.does("“Settings” opens", lambda: app.tap("settings"), "more", "SETTINGS")
    app.reveal("black")
    app.picture("settings-black")
    app.does("without pure black the settings stay open", lambda: app.tap("black"), "more", "SETTINGS")
    app.reveal("black")
    app.picture("settings-dark")
    app.tap("mode_open")
    time.sleep(2)
    app.picture("mode")
    found = re.search(r'text="Light"[^>]*?bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"', screen())
    if not check(found is not None, "the mode can be chosen"):
        raise Stop
    adb("shell", "input", "tap", *map(str, middle(tuple(map(int, found.groups())))))
    app.ui("“Light” is taken", "mode", "LIGHT")
    app.reveal("black")
    app.picture("settings-light")
    before = app
    before.leave()
    time.sleep(1)
    app = App()
    app.picture("start-light")
    raw = adb("exec-out", "screencap", raw=True)
    width, height = struct.unpack("<II", raw[:8])
    spot = 16 + 4 * (width * (height // 4) + 8)
    check(raw[spot:spot + 3] == bytes.fromhex("f5f2ee"), f"and kept, also while Android is dark: {raw[spot:spot + 3].hex()}")
    app.does("the settings again", lambda: app.tap("settings"), "more", "SETTINGS")
    app.tap("black")
    adb("shell", "cmd", "uimode", "night", "no")


def app_cancels():
    """“Cancel” while waiting for the guest: no call took place, so the start page comes back at once."""
    app = App()
    app.tap("first")
    app.need("link", 30)
    app.does("“Cancel” while waiting gives the link up", lambda: app.tap("third"), "hang-up")
    app.need("ended", 20)
    # Only the start page has “Paste a link”; the page of an ended call does not.
    check(soon(lambda: app.box("start_rows") and not app.box("third") and not app.serving()),
          "after “Cancel” the start page is back, without the words of an ended call")
    app.picture("cancelled")


@call.runtime_folder()
def app_is_guest(page_url):
    """The Linux program makes the link, the app opens it."""
    amsel = Amsel(page_url, 540)
    try:
        link = amsel.link()
        app = App(link=link)
        introduction(app)
        app.need("ready", 30)
        app.own_picture("ready")
        app.tap("accept")
        code = app.need("connected", 30)[1]
        app.need("picture", 30)
        time.sleep(2)
        app.picture("guest")
        app.press("“More” opens for the report", "more", "more", "MAIN")
        app.does("“How the call is doing” opens", lambda: app.tap("health_open"), "more", "HEALTH")
        check(app.box("report_send") is not None, "as guest in a living call the app offers “Send to the other side”")
        app.does("the report goes to the other side", lambda: app.tap("report_send"), "report", "sent")
        check(amsel.event("report", 10) is not None, "the program says that the guest has sent its report")
        app.picture("health-report")
        asked = subprocess.run([call.PROGRAM, "report"], capture_output=True, text=True, timeout=20)
        check(asked.returncode == 0, "“amsel report” gives the report of the running call")
        if asked.returncode == 0:
            guest = json.loads(asked.stdout).get("guest") or {}
            holds_no_secret(json.dumps(guest),
                            [("the fragment of the link", link.partition("#")[2]), ("the check code", code)],
                            "the report the guest sent")
            check(guest.get("side") == "guest" and guest.get("report") == "amsel",
                  f"the program keeps it as the report of a guest: {sorted(guest)}")
            check(allowed_report(guest), "the report the guest sent holds only what the list allows")
        # The program answers only a report which came by itself, so this shows both directions.
        kept = shared(app, "records_share", "amsel-call-reports.json")
        check('"host": {' in kept, "as guest the app keeps the report of the program beside its own")
        own = re.search(r'^version = "([^"]+)"', (pathlib.Path(__file__).parent.parent / "Cargo.toml").read_text(), re.M)[1]
        check(len(re.findall(rf'"version": ?"{re.escape(own)}"', kept)) >= 2 and '"0.0.0"' not in kept,
              "both reports of the call name the version of app and program")
        holds_no_secret(kept, [("the fragment of the link", link.partition("#")[2]), ("the check code", code)],
                        "the reports the app keeps as guest")
        app.does("Back returns from it to “More”", app.back, "more", "MAIN")
        app.does("and “More” closes", app.back, "more", "closed")
        more_of_a_talk(app)
        app.talk()
        # The buttons are gone by now; the first tap brings them back.
        app.press("“Hang up” ends the call in the app", "hang_up", "hang-up")
        app.judge()
        check(soon(lambda: app.box("first") and not app.box("start_rows")), "after a talk the app still says how it ended")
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


def app_opens_links(page_url):
    """A tap on a link to the guest page, at its new address or the one from before: the app takes it
    into the call. The program makes the link; only what is behind “#” counts for the app."""
    def tap(address):
        return adb("shell", "am", "start", "-W", "-a", "android.intent.action.VIEW",
                   "-c", "android.intent.category.BROWSABLE", "-d", f"'{address}'", APP)

    # Given to the app alone, an address which no filter of it takes starts nothing.
    taken = lambda address: "Status: ok" in tap(address)
    check(not taken("https://weegee.github.io/other/"), "another page of the old server is not the app's")
    for what, page in (("old", "https://weegee.github.io/amsel-guest/"), ("new", "https://amsel-app.github.io/")):
        amsel = Amsel(page_url, 540)
        try:
            app = App()
            check(taken(f"{page}#{amsel.link().split('#', 1)[1]}"), f"the app takes a link with the {what} address")
            app.need("ready", 30)
            app.tap("accept")
            app.need("connected", 30)
            check(amsel.event("connected", 20) is not None, f"and the {what} address leads into the call")
        finally:
            amsel.stop()


def browser_fault(page):
    """What the browser itself has failed to do, by its own numbers, or None. WebKit for Linux has
    both faults now and then, more often on a busy computer: it decodes the pictures and shows none
    of them, or its encoder stops although the camera goes on, with any other side."""
    def numbers():
        entries = stats(page)
        source = next((e for e in entries if e["type"] == "media-source" and e.get("kind") == "video"), {})
        return rtp(entries, "outbound-rtp", "video").get("framesEncoded", 0), source.get("frames", 0)

    try:
        shown = page.evaluate("[remote.videoWidth, remote.paused, remote.srcObject === pc.stream]")
        if rtp(stats(page), "inbound-rtp", "video").get("framesDecoded", 0) >= 30 and shown == [0, False, True]:
            return "shows nothing of what it decodes"
        before = numbers()
        page.wait_for_timeout(3000)
        after = numbers()
    except Error:
        return None
    if after[0] == before[0] and after[1] - before[1] >= 30:
        return f"stopped encoding after {after[0]} pictures"
    return None


class Tries:
    """Makes a call with WebKit again if WebKit itself has failed, twice at most. Each fault of the
    browser excuses only what comes from it: any other failure counts at once, and in the last try
    these too."""

    EXCUSED = {"shows": re.compile(r"the page shows a first picture"),
               "stopped": re.compile(r"the app (reports “picture”|shows \d+ pictures)")}

    def __init__(self, most=3):
        self.most = most
        self.faults = []

    def look(self, page):
        if fault := browser_fault(page):
            self.faults.append(fault)

    def excuses(self, text):
        return any(self.EXCUSED[fault.split()[0]].match(text) for fault in self.faults)

    def run(self, case):
        report = call.report
        for left in reversed(range(self.most)):
            failed, self.faults = [], []
            call.report = lambda verdict, text: (failed.append(text) if verdict == "FAIL" else report(verdict, text))
            try:
                case(self)
            except Stop:
                pass
            except (Error, OSError, subprocess.SubprocessError) as error:
                failed.append(private(error).splitlines()[0])
            finally:
                call.report = report
            if not (left and failed and all(map(self.excuses, failed))):
                break
            print(f"INFO     {call.case_name}: the call is made again, WebKit itself {' and '.join(self.faults)}; "
                  f"until then: {'; '.join(failed)}", flush=True)
        for text in failed:
            report("FAIL", text)


def holds_no_secret(words, secrets, what):
    """No link, address or check code: the promise of the report and the log of the app."""
    found = [name for name, pattern in (("a link", r"https?:|://|#"), ("an address", r"\b\d+\.\d+\.\d+\.\d+\b|::|[0-9a-f]{1,4}(:[0-9a-f]{1,4}){3}"))
             if re.search(pattern, re.sub(r"\d{4}-\d\d-\d\dT[\d:.]+Z", "", words))]
    found += [name for name, secret in secrets if secret and secret in words]
    check(bool(words) and not found, f"{what} holds no link, address or check code: {found}")


def allowed_report(guest):
    """Whether a report the program kept from the guest holds only numbers, flags and allowed words."""
    rules = json.loads((call.ROOT / "core/troubles.json").read_text())
    values = set(rules["values"])
    words = set(rules["words"])
    for rule in rules["rules"]:
        words.add(rule["id"])
        words.update(condition[2] for condition in rule["when"] if isinstance(condition[2], str))
        words.update(attempt["do"] for attempt in rule["try"] if isinstance(attempt.get("do"), str))
    if set(guest) - {"version"} != {"report", "format", "side", "calls", "made", "timeline"}:
        return False
    # A browser names none; a program or app names three short numbers, as core/src/trouble.rs takes them.
    if "version" in guest and not re.fullmatch(r"\d{1,4}\.\d{1,4}\.\d{1,4}", str(guest["version"])):
        return False
    if guest["report"] != "amsel" or guest["format"] != 1 or guest["side"] != "guest":
        return False
    if not isinstance(guest["made"], int) or isinstance(guest["made"], bool):
        return False
    if not all(isinstance(name, str) and re.fullmatch(r"[0-9a-f]{16}", name) for name in guest["calls"]):
        return False
    for entry in guest["timeline"]:
        if not isinstance(entry, dict):
            return False
        for name, value in entry.items():
            if name == "at":
                if not isinstance(value, (int, float)) or isinstance(value, bool):
                    return False
            elif name not in values:
                return False
            elif isinstance(value, (bool, int, float)):
                pass
            elif not (isinstance(value, str) and value in words):
                return False
    return True


def shared(app, button, name):
    """Taps a button which opens “Share”, takes what would be sent and closes the chooser again."""
    app.does(f"“Share” offers {name}", lambda: app.tap(button), "shared", name)
    words = [event[3] for event in app.events("ui") if event[1:3] == ["shared", name]]
    time.sleep(2)
    app.back()
    check(soon(lambda: focused_on(APP)), "and Back returns to Amsel")
    return words[-1] if words else ""


def app_is_troubled(page_url):
    """The other side falls silent: the app shows the card, and after the call is lost the history
    and the report of it, and its log. Neither holds the link, an address or the check code."""
    amsel = Amsel(page_url, 540)
    try:
        link = amsel.link()
        app = App(link=link)
        app.need("ready", 30)
        app.tap("accept")
        code = app.need("connected", 30)[1]
        app.need("picture", 30)
        # The buttons are gone by then: the card has to bring them back.
        check(app.gone("stack"), "the buttons of the talk are hidden")
        amsel.process.send_signal(signal.SIGSTOP)
        # After the wait of the rule, and before the call counts as lost after 30 seconds.
        app.ui("a card says that the connection is interrupted", "card", "interrupted", timeout=28)
        check(app.place("trouble") is not None, "the card can be seen")
        app.picture("trouble")
        check(app.event("ended", 30) is not None, "the call is lost in the end")
        app.tap("first")
        app.tap("settings")
        app.does("“How the call is doing” opens from the settings", lambda: app.tap("settings_health"), "more", "HEALTH")
        check(app.box("report_send") is None, "without a living connection the app offers no “Send to the other side”")
        app.picture("health")
        secrets = [("the fragment of the link", link.partition("#")[2]), ("the check code", code)]
        report = shared(app, "report_share", "amsel-report.json")
        holds_no_secret(report, secrets, "the report of a guest")
        check('"side":"guest"' in report and '"trouble":"interrupted"' in report,
              "it is the report of a guest and tells of the trouble")
        log = shared(app, "log_share", "amsel-log.jsonl")
        holds_no_secret(log, secrets, "the log")
        check('"trouble":"interrupted"' in log and '"event":"stats"' in log, "the log tells of the trouble and the values")
        app.tap("log_delete")
        check(soon(lambda: written("Delete the log?")), "“Delete log” asks first")
        app.does("and then deletes", lambda: dialog("button1"), "log", "deleted")
        kept = adb("shell", f"run-as {APP} sh -c 'cat files/log/*.jsonl 2>/dev/null'")
        check('"trouble"' not in kept, "nothing of before is left in the log")
        copies = adb("shell", f"run-as {APP} ls cache/share")
        check("amsel-report.json" in copies and "amsel-log.jsonl" not in copies, "nor is the copy made to share the log")
    finally:
        amsel.process.send_signal(signal.SIGCONT)
        amsel.stop()


def app_report_without_answer(page_url):
    """As guest the other side is stopped when the report goes out: after 15 seconds it did not arrive."""
    amsel = Amsel(page_url, 540)
    try:
        app = App(link=amsel.link())
        app.need("ready", 30)
        app.tap("accept")
        app.need("connected", 30)
        app.need("picture", 30)
        app.press("“More” opens for the report", "more", "more", "MAIN")
        app.does("“How the call is doing” opens", lambda: app.tap("health_open"), "more", "HEALTH")
        check(app.box("report_send") is not None, "as guest in a living call the app offers “Send to the other side”")
        spot = app.reach("report_send")
        amsel.process.send_signal(signal.SIGSTOP)
        adb("shell", "input", "tap", *map(str, spot))
        app.ui("after 15 seconds without answer it says that the report did not arrive", "report", "unsent", timeout=20)
        check(app.gone("report_send"), "and without a living connection the button is gone")
    finally:
        amsel.process.send_signal(signal.SIGCONT)
        amsel.stop()


def app_is_host(playwright, page_url, address, kind="chromium", tries=None):
    """The app makes the link, a browser opens it on the guest page. WebKit for Linux stands in
    for Safari, which only a real iPhone can show."""
    adb("shell", "cmd", "locale", "set-app-locales", APP, "--locales", "de-DE")
    app = App(port=call.PORT, films=True)
    app.tap("first")
    url = app.need("link", 30)[1]
    app.picture("waiting")
    subprocess.run(["ip", "addr", "replace", f"{address}/32", "dev", "lo"], check=True)
    if not any(thread.name == "relay" for thread in threading.enumerate()):
        threading.Thread(target=relay, args=(address, call.PORT), name="relay", daemon=True).start()
    browser = getattr(playwright, kind).launch(args=call.WEBKIT if kind == "webkit" else call.CHROMIUM)
    try:
        # The host of the first browser is away, as while the link is sent with a messenger. The one of
        # the other keeps Amsel in view.
        away = kind == "chromium"
        if away:
            # Android tells the app a moment after the key that it is hidden.
            app.does("the app learns that it is hidden while it waits for the guest", app.leave, "hidden")
            check(not app.filming(), "waiting for the guest while away, no camera is open")
        opened = app.opened()
        adb("logcat", "-b", "events", "-c")
        page = Guests(browser, {"browser": kind, "size": 540}).open(f"{page_url}#{url.split('#', 1)[1]}")
        if not app.event("ringing", 30):
            check(False, f"the page reaches the app, instead it says “{private(page.text_content('#state'))}”")
            raise Stop
        time.sleep(2)
        if away:
            seen = (app.filming(), app.opened() - opened, app.serving())
            check(seen == (False, 0, True),
                  f"a guest who arrives while the app is away does not open the camera, and the call stays: {seen}")
            check(app.popups()[:1] == ["1"] and app.channels() == ["guest"],
                  f"a guest who arrives while the app is away is shown over the screen: {app.popups()}, {app.channels()}")
            app.come_back()
            check(soon(lambda: app.filming() and app.opened() > opened), "back in the app the camera is on")
            check(soon(lambda: app.popups()[-1:] == ["0"] and app.channels() == ["guest_open"]),
                  f"opening the app takes the pop-up back and keeps the notification: {app.popups()}, {app.channels()}")
        else:
            check(app.popups() == [] and app.channels() == ["guest_open"],
                  f"a guest who arrives while the app is in view is not shown over it: {app.popups()}, {app.channels()}")
        app.own_picture("ringing")
        app.tap("accept")
        # The connection is there before anybody accepts. A tap which gets lost would otherwise only
        # show as a missing picture on both sides.
        app.need("accepted", 10)
        code = app.need("connected", 10)[1]
        if not check(until(page, mark(page, "first-frame"), 30) is not None, "the page shows a first picture"):
            if tries and browser_fault(page):
                raise Stop
        app.need("picture", 30)
        check(page.evaluate(CONTRAST) > 50, "the page shows what the front camera sees")
        in_german(app)
        camera_on_the_own_picture(app)
        app.talk()
        app.picture("host")
        check(page.evaluate(CONTRAST) > 50 and not app.events("camera-failed"), "and what the back camera sees")
        entries, frames = stats(page), frame_counts(page)
        video, audio = rtp(entries, "inbound-rtp", "video"), rtp(entries, "inbound-rtp", "audio")
        check(video.get("framesDecoded", 0) >= FEWEST and video["frameHeight"] > video["frameWidth"],
              f"the page shows {video.get('framesDecoded')} upright pictures of {video.get('frameWidth')}×{video.get('frameHeight')}")
        check(audio.get("totalAudioEnergy", 0) > 0.01, f"the page hears the app: energy {audio.get('totalAudioEnergy')}")
        check(frames["opened"] > 0 and frames["sealed"] > 0 and frames["refused"] == 0,
              f"the page encrypts and decrypts all frames: {json.dumps(frames)}")
        only_resent(frames, entries)
        check(page.evaluate("pc.code") == code, "both sides show the same check code")
        if tries:
            tries.look(page)
        # What one side switches off, the other one is told.
        for button, sign, what in (("mute", "their_microphone", "microphone"), ("camera", "their_camera", "camera")):
            page.evaluate(f"document.getElementById('{button}').click()")
            check(soon(lambda: app.place(sign) is not None), f"the app says that the guest’s {what} is off")
            values, words = app.box("live"), app.box(sign)
            check(not values or not words or words[1] >= values[3], "and the values do not lie over it")
            app.picture(sign)
            page.evaluate(f"document.getElementById('{button}').click()")
            check(soon(lambda: app.place(sign) is None), "and takes it back")
        app.press("the app’s microphone goes off", "microphone", "microphone", "false")
        check(soon(lambda: page.is_visible("#theirMic")), "the page says so")
        app.press("and on again", "microphone", "microphone", "true")
        check(soon(lambda: page.is_hidden("#theirMic")), "and takes it back")
        if kind == "chromium":
            app.press("“More” opens for the report", "more", "more", "MAIN")
            app.does("“How the call is doing” opens", lambda: app.tap("health_open"), "more", "HEALTH")
            check(app.box("report_send") is None, "as host the app offers no “Send to the other side”")
            report = shared(app, "report_share", "amsel-report.json")
            holds_no_secret(report, [("the fragment of the link", url.partition("#")[2]), ("the check code", code)],
                            "the report of the host")
            check('"side":"host"' in report, "it is the report of the host")
            kept = shared(app, "records_share", "amsel-call-reports.json")
            check('"guest": {' in kept and '"report": "amsel"' in kept, "the app keeps both reports of the call")
            holds_no_secret(kept, [("the fragment of the link", url.partition("#")[2]), ("the check code", code)],
                            "the saved reports")
            app.tap("advanced")
            app.does("Back returns from it to “More”", app.back, "more", "MAIN")
            app.does("and “More” closes", app.back, "more", "closed")
            check(soon(lambda: app.place("live") is not None), "“Advanced” shows the values over the picture")
            app.picture("live")
        call.press(page, "#leave")
        app.judge(kind)
    except Stop:
        if tries:
            tries.look(page)
        raise
    finally:
        browser.close()


class Turn:
    """A TURN server beside the emulator, with every direct way between both sides shut."""

    def __init__(self):
        self.key = "north" + os.urandom(8).hex()
        self.folder = tempfile.TemporaryDirectory()
        subprocess.run(["ip", "addr", "replace", f"{TURN}/32", "dev", "lo"], check=True)
        # What passes the server comes from its address; nothing else gets to the port of a host.
        # The emulator uses the port of the app outside as well: the server and the router answer to it.
        subprocess.run(["nft", "-f", "-"], check=True, text=True, input=f"""table inet shut {{ chain out {{
            type filter hook output priority 0; policy accept;
            udp dport {call.PORT} udp sport != {{ 3478, 5351 }} drop
            ip saddr != {TURN} udp dport {GUARDED} drop
            ip daddr != {TURN} udp sport {GUARDED} drop
            ip6 nexthdr udp udp dport {GUARDED} drop
        }}
        }}""")
        with open(call.OUT / "app-turn.log", "w", encoding="utf-8") as log:
            self.process = subprocess.Popen(
                ["turnserver", "-n", "--log-file=stdout", f"--listening-ip={TURN}", f"--relay-ip={TURN}",
                 f"--realm={outside.REALM}", "--use-auth-secret", f"--static-auth-secret={self.key}", "--no-cli",
                 *outside.certificate(self.folder.name, outside.CERTIFICATES["turn"]),
                 f"--pidfile={self.folder.name}/turn.pid"], stdout=log, stderr=subprocess.STDOUT)
        check(soon(self.answers), "the TURN server answers")

    @staticmethod
    def answers():
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as asking:
            asking.settimeout(1)
            try:
                asking.sendto(struct.pack(">HHI", 1, 0, 0x2112A442) + os.urandom(12), (TURN, 3478))
                return bool(asking.recv(1500))
            except OSError:
                return False

    def end(self):
        self.process.terminate()
        self.process.wait()

    def stop(self):
        self.end()
        subprocess.run(["nft", "delete", "table", "inet", "shut"], check=False)
        subprocess.run(["ip", "addr", "del", f"{TURN}/32", "dev", "lo"], check=False)
        self.folder.cleanup()


def router(asked):
    """A router which opens every port it is asked for over PCP, as the emulator hands it over."""
    listener = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    listener.bind(("127.0.0.1", 5351))
    while True:
        question, source = listener.recvfrom(1500)
        if len(question) != 60 or question[:2] != b"\2\1":
            continue
        asked.append(struct.unpack(">H", question[40:42])[0])
        outer = b"\0" * 10 + b"\xff\xff" + socket.inet_aton("198.51.100.7")
        listener.sendto(b"\2\x81\0\0" + question[4:8] + b"\0" * 16 + question[24:42] + question[40:42] + outer,
                        source)


def own_relays(app, turn):
    """From the settings to a relay which works, by the keyboard once the page is open."""
    app.does("“Settings” opens", lambda: app.tap("settings"), "more", "SETTINGS")
    app.picture("settings-outside")
    app.does("the settings lead to the own relays", lambda: app.tap("relays_open"), "more", "RELAYS")
    app.picture("relays-empty")

    def enter(key):
        adb("shell", "input", "text", key)
        adb("shell", "input", "keyevent", "ENTER")

    app.tap("relay_name")
    enter(TURN)
    app.does("a relay which refuses the key is not kept", lambda: enter("south"), "relays", "refused")
    app.picture("relays-refused")
    kept = lambda: adb("shell", f"run-as {APP} cat shared_prefs/relays.xml")
    check(TURN not in kept(), "and nothing of it stays")

    def again():
        adb("shell", "input", "keycombination", "KEYCODE_CTRL_LEFT", "KEYCODE_A")
        enter(turn.key)

    app.does("one which works is kept, spoken to over DTLS", again, "relays", "added", "works")
    app.picture("relays-added")
    check(soon(lambda: TURN in kept()) and turn.key not in kept(), "its key is only kept encrypted")
    app.does("“Remove” takes it away", lambda: app.tap("relay_remove"), "relays", "removed")
    app.picture("relays-removed")
    check(TURN not in kept(), "with its key")
    app.does("and “Undo” brings it back", lambda: app.tap("relay_undo"), "relays", "back")
    check(TURN in kept(), "as it was")
    app.does("only own relays may be asked", lambda: app.tap("relay_only"), "relays", "only", "true")
    app.picture("relays-only")
    app.does("Back leads to the settings", app.back, "more", "SETTINGS")
    app.does("and out of them", app.back, "more", "closed")


def app_hosts_over_a_relay(playwright, page_url):
    """The app makes the link. No direct way is open, so the call comes about only over the relay."""
    turn = Turn()
    asked = []
    threading.Thread(target=router, args=(asked,), daemon=True).start()
    browser = playwright.chromium.launch(args=call.CHROMIUM)
    try:
        app = App(port=call.PORT)
        own_relays(app, turn)
        # As a person leaves before the app is started again: what it keeps is written by then.
        app.does("the app is left", app.leave, "hidden")
        time.sleep(1)
        app = App(port=call.PORT)
        app.tap("first")
        link = app.need("link", 30)
        check(call.PORT in asked and link[3] == "pcp", f"the app asks its router for the port of the call: {link[2:]}")
        check(link[2] == "" and link[4:] == ["own", "dtls", ""],
              f"after a restart the relay helps, over DTLS, and no public server is asked: {link[2:]}")
        page = Guests(browser, {"browser": "chromium", "size": 540}).open(f"{page_url}#{link[1].split('#', 1)[1]}")
        app.need("ringing", 40)
        app.tap("accept")
        app.need("connected", 10)
        check(until(page, mark(page, "first-frame"), 30) is not None, "the page shows a picture")
        app.need("picture", 30)
        app.press("“More” opens", "more", "more", "MAIN")
        app.does("“Values” opens", lambda: app.tap("values_open"), "values")
        time.sleep(1)
        app.picture("relay-values")
        app.does("Back closes it", app.back, "more", "closed")
        app.talk()
        check(app.events("stats")[-1][9] == "relay", f"the call runs over the relay: {app.events('stats')[-1][9]}")
        call.press(page, "#leave")
        app.judge()

        turn.end()
        app = App(port=call.PORT)
        app.tap("first")
        link = app.need("link", 30)
        check(link[2] == "silent", f"the app notices that its relay does not answer: {link[2:]}")
        app.picture("relay-silent")
        app.does("and leads to the own relays", lambda: app.tap("set_up"), "more", "RELAYS")
        app.ui("where the check says the same", "relays", "asked", "silent", timeout=15)
        app.picture("relays-silent")
        app.does("Back", app.back, "more", "SETTINGS")
        app.does("and back to the link", app.back, "more", "closed")
        app.tap("third")
    finally:
        browser.close()
        turn.stop()
        # The cases which follow have no relay.
        adb("shell", "am", "force-stop", APP)
        adb("shell", f"run-as {APP} rm -f shared_prefs/relays.xml")


def app_is_guest_over_a_relay(page_url):
    """The program makes the link and has the relay, which the app takes from the link."""
    turn = Turn()
    home, before = tempfile.TemporaryDirectory(), dict(os.environ)
    outside.own_servers(home.name, f"turn={TURN}", turn.key)
    os.environ.update(XDG_CONFIG_HOME=home.name, PATH=f"{home.name}:{before['PATH']}")
    amsel = None
    try:
        amsel = Amsel(page_url, 540, port=GUARDED)
        app = App(link=amsel.link())
        app.need("ready", 30)
        app.tap("accept")
        app.need("connected", 40)
        app.need("picture", 30)
        app.press("“More” opens", "more", "more", "MAIN")
        app.does("“Values” opens", lambda: app.tap("values_open"), "values")
        time.sleep(1)
        app.picture("relay-guest")
        app.does("Back closes it", app.back, "more", "closed")
        app.talk()
        check(app.events("stats")[-1][9] == "relay", f"the call runs over the relay: {app.events('stats')[-1][9]}")
        app.press("“Hang up” ends the call", "hang_up", "hang-up")
        app.judge()
        ended = amsel.event("ended", 20)
        check(ended is not None and ended["path"] == "relay" and ended["decoded"] >= FEWEST,
              f"the program says the same: {ended and [ended[k] for k in ('path', 'decoded')]}")
    finally:
        os.environ.clear()
        os.environ.update(before)
        if amsel:
            amsel.stop()
        turn.stop()
        home.cleanup()


def main():
    import app_update  # it takes its helpers from this file

    only, seen = set(sys.argv[1:]), set()

    call.OUT.mkdir(parents=True, exist_ok=True)

    class Quiet(http.server.SimpleHTTPRequestHandler):
        def log_message(self, *args):
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0),
                                             functools.partial(Quiet, directory=str(call.ROOT / "web")))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    page_url = f"http://localhost:{server.server_address[1]}/index.html"
    if not (address := own_address()):
        print("BLOCKED  app: the emulator has no network", flush=True)
        os._exit(3)
    # A screen like that of a small phone, 400 × 857 dp; the default of the emulator is narrower.
    adb("shell", "wm", "size", "420x900")
    adb("shell", "wm", "density", "168")
    # Soon after its start Android holds pop-ups back; the checks of a waiting guest need them.
    adb("shell", "settings", "put", "system", "notification_cooldown_enabled", "0")
    with sync_playwright() as playwright:
        for call.case_name, case in (("app-guest", lambda: app_is_guest(page_url)),
                                     # After the case which walks through the introduction of the first start.
                                     ("app-settings", app_keeps_the_page),
                                     ("app-looks", app_looks),
                                     ("app-cancel", app_cancels),
                                     ("app-relay-host", lambda: app_hosts_over_a_relay(playwright, page_url)),
                                     ("app-relay-guest", lambda: app_is_guest_over_a_relay(page_url)),
                                     ("app-links", lambda: app_opens_links(page_url)),
                                     ("app-away", lambda: app_looks_away(page_url)),
                                     ("app-trouble", lambda: app_is_troubled(page_url)),
                                     ("app-report-unsent", lambda: app_report_without_answer(page_url)),
                                     ("app-host", lambda: app_is_host(playwright, page_url, address)),
                                     ("app-host-webkit",
                                      lambda: Tries().run(lambda tries: app_is_host(
                                          playwright, page_url, address, "webkit", tries))),
                                     ("app-contacts", lambda: app_has_contacts(playwright, page_url, address)),
                                     # Last: they forget what the app has kept.
                                     ("app-allows", lambda: app_allows(page_url)),
                                     ("app-refuses", app_refuses),
                                     ("app-skips", lambda: app_skips(page_url)),
                                     ("app-no-home-network", lambda: app_without_home_network(page_url)),
                                     ("app-updates", app_updates),
                                     ("app-question-closed", app_question_closed),
                                     ("app-without-notices", app_without_notices),
                                     # Very last: it replaces the app.
                                     ("app-self-update", app_update.app_updates_itself)):
            # Named ones only, if any are: `make check-apk APP_CASES="app-host app-updates"`. The first
            # case always runs, since it walks through the introduction.
            if only and call.case_name not in only | {"app-guest"}:
                continue
            seen.add(call.case_name)
            try:
                case()
            except Stop:
                pass
            except (Error, OSError, subprocess.SubprocessError) as error:
                check(False, private(error).splitlines()[0])
    call.case_name = "app"
    if only - seen:
        check(False, f"there is no case {', '.join(sorted(only - seen))}")
    print(", ".join(f"{call.verdicts[v]} {v}" for v in ("PASS", "FAIL", "BLOCKED")))
    sys.stdout.flush()
    os._exit(1 if call.verdicts["FAIL"] else 3 if call.verdicts["BLOCKED"] else 0)


if __name__ == "__main__":
    main()
