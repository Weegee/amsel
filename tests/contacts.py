#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Contacts from end to end: `amsel contact add` and the app on the home screen of a phone, which here is
Chromium, become contacts by the code in the terminal, and then both call each other. The keyring and the push
service are stand-ins. Usage, inside the container: tests/contacts.py
"""

import collections
import json
import os
import pathlib
import pty
import re
import subprocess
import sys
import tempfile
import termios
import threading
import time

from playwright.sync_api import sync_playwright

import test_page

ROOT = pathlib.Path(__file__).resolve().parent.parent
PROGRAM = str(ROOT / "target/release/amsel")
if os.environ.get("CARGO_TARGET_DIR"):
    PROGRAM = os.path.join(os.environ["CARGO_TARGET_DIR"], "release/amsel")
ADDRESS = "--address=192.0.2.1"
check = test_page.check

KEYRING = """#!/usr/bin/env python3
import os, pathlib, sys, time
if pathlib.Path(os.environ["KEYS"] + "-locked").exists():
    sys.exit(1)
action, *rest = [a for a in sys.argv[1:] if not a.startswith("--label")]
file = pathlib.Path(os.environ["KEYS"], "-".join(rest).replace("/", "_"))
slow = pathlib.Path(os.environ["KEYS"] + "-slow")
if action == "store" and slow.exists():
    seconds = float(slow.read_text())
    slow.unlink()
    time.sleep(seconds)
if action == "store":
    file.write_text(sys.stdin.read())
elif action == "lookup" and file.exists():
    sys.stdout.write(file.read_text())
elif action == "clear" and file.exists():
    file.unlink()
else:
    sys.exit(1)
"""

# The app on the home screen, with a browser which allows notifications and a push service which takes them.
PHONE = """(() => {
  Object.defineProperty(Navigator.prototype, 'standalone', { get: () => true });
  Object.defineProperty(Navigator.prototype, 'onLine', { get: () => true });
  window.allowed = 'granted';
  Object.defineProperty(Notification, 'permission', { get: () => window.allowed });
  Notification.requestPermission = async () => window.allowed;
  let subscription = null;
  const bytes = n => crypto.getRandomValues(new Uint8Array(n));
  const url = b => btoa(String.fromCharCode(...b)).replace(/[+]/g, '-').replace(/[/]/g, '_').replace(/=+$/, '');
  PushManager.prototype.getSubscription = async () => subscription;
  PushManager.prototype.subscribe = async ({ applicationServerKey, userVisibleOnly }) => {
    if (applicationServerKey.length !== 65 || !userVisibleOnly) throw new Error('refused');
    const pair = await crypto.subtle.generateKey({ name: 'ECDH', namedCurve: 'P-256' }, true, ['deriveBits']);
    const key = new Uint8Array(await crypto.subtle.exportKey('raw', pair.publicKey)), auth = bytes(16);
    return subscription = { unsubscribe: async () => { subscription = null; return true; },
      toJSON: () => ({ endpoint: 'https://web.push.apple.com/' + url(bytes(24)), keys: { p256dh: url(key), auth: url(auth) } }) };
  };
  localStorage.setItem('amsel-tour', '1');
  localStorage.setItem('amsel-tour-contacts', '1'); // The step would cover the list.
})()"""

# Draws the modules as a camera may see them: turned a little, grey, with some noise.
SCAN = """rows => {
  const unit = 5, canvas = document.createElement('canvas'), pen = canvas.getContext('2d');
  canvas.width = canvas.height = rows.length * unit * 1.3;
  pen.fillStyle = '#ccc'; pen.fillRect(0, 0, canvas.width, canvas.height);
  pen.translate(canvas.width / 2, canvas.height / 2); pen.rotate(.12);
  pen.translate(-rows.length * unit / 2, -rows.length * unit / 2);
  pen.fillStyle = '#333';
  rows.forEach((row, y) => [...row].forEach((dark, x) => { if (dark === '1') pen.fillRect(x * unit, y * unit, unit + .3, unit + .3); }));
  const picture = pen.getImageData(0, 0, canvas.width, canvas.height);
  for (let i = 0; i < picture.data.length; i++) if (i % 4 < 3) picture.data[i] += (i * 7919 % 23) - 11;
  return readCode(picture);
}"""


class Program:
    """One run of the program; with `screen` its stdout is a terminal."""

    def __init__(self, env, *args, screen=False):
        self.lines, self.errors = [], collections.deque(maxlen=50)
        out, inside = None, subprocess.PIPE
        if screen:
            out, inside = pty.openpty()
            termios.tcsetwinsize(out, (100, 200))
        self.process = subprocess.Popen([PROGRAM, *args], env=env, stdin=subprocess.DEVNULL, stdout=inside,
                                        stderr=subprocess.PIPE, text=True)
        if screen:
            os.close(inside)
        lines = open(out, encoding="utf-8", errors="replace") if screen else self.process.stdout
        threading.Thread(target=self.read, args=(lines,), daemon=True).start()
        threading.Thread(target=lambda: self.errors.extend(self.process.stderr), daemon=True).start()

    def read(self, lines):
        try:
            for line in lines:
                self.lines.append(line.rstrip("\r\n"))
        except OSError:
            pass  # The way a terminal says that its other side is closed.

    def line(self, pattern, seconds=20):
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            for line in list(self.lines):
                if re.search(pattern, line):
                    return line
            time.sleep(.05)
        return None

    def end(self, seconds=15):
        try:
            return self.process.wait(seconds)
        except subprocess.TimeoutExpired:
            self.process.terminate()
            return None


def modules(lines):
    """The code out of half blocks, dark as 1. Which of both the blocks stand for shows at the quiet margin."""
    drawn = [re.sub(r"\x1b\[[0-9;]*m", "", line) for line in lines]
    drawn = [line for line in drawn if line and set(line) <= set(" █▀▄")]
    width = max(map(len, drawn))
    rows = []
    for line in (line.ljust(width) for line in drawn):
        rows += ["".join("01"[c in "█▀"] for c in line), "".join("01"[c in "█▄"] for c in line)]
    if rows[0][0] == "1":
        rows = [row.translate(str.maketrans("01", "10")) for row in rows]
    return rows


def hidden(line):
    """Without the link, which stays private even here."""
    return re.sub("#[A-Za-z0-9_=-]+", "#...", line)


def main():
    url, stop = test_page.serve()
    with tempfile.TemporaryDirectory() as folder, sync_playwright() as playwright:
        home = pathlib.Path(folder)
        for name in ("bin", "keys", "config"):
            (home / name).mkdir()
        tool = home / "bin/secret-tool"
        tool.write_text(KEYRING)
        tool.chmod(0o755)
        env = {**os.environ, "PATH": f"{home / 'bin'}:{os.environ['PATH']}", "KEYS": str(home / "keys"),
               "XDG_CONFIG_HOME": str(home / "config"), "LC_ALL": "C.UTF-8", "TERM": "xterm-256color"}
        browser = playwright.chromium.launch(args=["--use-fake-ui-for-media-stream", "--use-fake-device-for-media-stream"])
        context = browser.new_context(locale="en-US", viewport={"width": 390, "height": 844})
        context.add_init_script(PHONE)
        page = context.new_page()
        page.on("console", lambda message: print(f"      page: {message.text[:150]}", flush=True))
        page.goto(url)
        test_page.comes(page, "document.body.dataset.view === 'home' && !!navigator.serviceWorker.controller", 15000)
        check(page.evaluate("book.list()") == [], "the app on the home screen starts without contacts")
        add = """text => book.add(text).then(() => 'added', error => error.message)"""

        # Without the keyring there is no code, so no phone keeps a contact which nobody can store.
        locked, slow = home / "keys-locked", home / "keys-slow"
        locked.touch()
        closed = Program(env, "contact", "add", "Mia", f"--page={url}", ADDRESS)
        check(closed.end() == 1 and not closed.lines and any("keyring" in e for e in closed.errors),
              "a locked keyring is named before any code is shown")
        locked.unlink()

        # The code in the terminal is read by the page's own reader.
        first = Program(env, "contact", "add", "Mia", "--as", "Jo Desk", f"--page={url}", ADDRESS, screen=True)
        link = first.line("#pair=")
        check(bool(link), "“amsel contact add” shows a link")
        if not link:
            print(*first.errors, sep="\n")
            return 1
        rows = modules(first.lines[:first.lines.index(link)])
        check(page.evaluate(SCAN, rows) == link, "the page reads the code of the terminal")

        page.evaluate("window.allowed = 'denied'")
        check(page.evaluate(add, link) == "muted", "without notifications nothing is added")
        page.evaluate("window.allowed = 'granted'")
        check(page.evaluate(add, link.replace("#pair=", "#")) == "link", "the link of a call adds nobody")
        page.click("#contactsOpen")
        page.evaluate("openAdd()")
        # Longer than the phone waits for the last word of the program.
        slow.write_text("12")
        page.evaluate("link => { pair(link); }", link)
        if not test_page.comes(page, "document.body.dataset.view === 'contacts'", 25000):
            print("      ", page.evaluate("$('addWrong').textContent"))
        code = first.end()
        check(code == 0 and first.line("Added Mia", 1), f"both sides add each other, also if the keyring takes 12 seconds ({code})")
        people = page.evaluate("book.list()")
        check([(p["name"], p["last"]) for p in people] == [("Jo Desk", None)], "the phone lists the computer by its name")
        check(page.evaluate(add, link) in ("silent", "broken"), "the link works once")
        check([p["name"] for p in page.evaluate("book.list()")] == ["Jo Desk"], "a try without an answer leaves no contact")

        # A phone which leaves while the keys are stored.
        second = Program(env, "contact", "add", "Eva", f"--page={url}", ADDRESS)
        again = second.line("#pair=")
        leaving = context.new_page()
        leaving.goto(url)
        test_page.comes(leaving, "document.body.dataset.view === 'home'", 10000)
        slow.write_text("3")
        leaving.evaluate("link => { book.add(link).catch(() => {}); }", again)
        while slow.exists() and second.process.poll() is None:
            time.sleep(.05)
        leaving.close()
        code = second.end(60)
        check(code == 1 and not any("Eva" in key.name for key in (home / "keys").iterdir()),
              f"a phone which leaves too early leaves no keys behind ({code})")

        listed = subprocess.run([PROGRAM, "contact"], env=env, capture_output=True, text=True, check=False)
        check(listed.returncode == 0 and "Mia" in listed.stdout and "Eva" not in listed.stdout, "“amsel contact” lists the phone")
        conf = (home / "config/amsel/contacts.conf").read_text()
        stored = "".join(file.read_text() for file in (home / "keys").iterdir())
        check(len(stored) > 300 and not any(len(word) > 40 and word in stored for word in re.split(r"[\s=]+", conf)),
              "keys are in the keyring only")

        # The computer calls: the notification cannot leave this container, the call waits all the same.
        call = Program(env, "call", "Mia", "--json", "--no-window", "--size=540", ADDRESS)
        waits = call.line('"event": *"link"')
        told = call.line('"event": *"notified"', 40)
        check(bool(waits and told), f"“amsel call Mia” rings and says how it went ({told})")
        if not told:
            print(*[hidden(line) for line in [*call.lines, *call.errors]], sep="\n")
        # A call beside it cannot have the port of the contacts, and one may name another: neither is kept.
        kept = page.evaluate("async () => book.link((await book.list())[0].id)")
        moved = "([kept, call]) => moved(kept, call)"
        worker = context.service_workers[0]
        same = json.loads(waits)["url"].split("#")[1]
        check(worker.evaluate(moved, [kept, same]) == kept, "a call on the port of the contacts keeps their link right")
        beside = Program(env, "call", "Mia", "--json", "--no-window", "--size=540", ADDRESS)
        other = beside.line('"event": *"link"')
        check(bool(other) and worker.evaluate(moved, [kept, json.loads(other)["url"].split("#")[1]]) == kept,
              "a second call beside it does not change where the phone calls back")
        beside.process.terminate()
        beside.end()
        # Meanwhile the contact calls back with what it has stored.
        page.click("text=Jo Desk")
        page.click("#callVideo")
        test_page.comes(page, "document.body.dataset.view !== 'contacts'", 10000)
        if test_page.comes(page, "document.body.dataset.view === 'ready' && !$('join').hidden", 3000):
            page.click("#join")
        connected = call.line('"event": *"connected"', 30)
        check(bool(connected), "the phone reaches the computer by its contact")
        if not connected:
            print(*[hidden(line) for line in [*call.lines, *call.errors]], sep="\n")
            print("page:", page.evaluate("[document.body.dataset.view, $('state').textContent, $('sheetWrong').textContent].join()"))
        check((page.evaluate("book.list()")[0]["last"] or {}).get("incoming") is False, "the list shows the last call")
        call.process.terminate()
        call.end()

        gone = subprocess.run([PROGRAM, "contact", "remove", "Mia"], env=env, capture_output=True, text=True,
                              stdin=subprocess.DEVNULL, check=False)
        check(gone.returncode == 2 and any((home / "keys").iterdir()), "without a terminal nothing is removed unasked")
        gone = subprocess.run([PROGRAM, "contact", "remove", "Mia", "--yes"], env=env, capture_output=True, text=True,
                              check=False)
        check(gone.returncode == 0 and not any((home / "keys").iterdir()), "“--yes” removes the contact and its keys")
        page.goto("about:blank")
        page.goto(url)
        test_page.comes(page, "document.body.dataset.view === 'home'", 10000)
        left = page.evaluate("""async () => {
          await book.remove((await book.list())[0].id);
          return new Promise(resolve => { indexedDB.open('amsel', 1).onsuccess = ({ target }) => {
            target.result.transaction('contacts').objectStore('contacts').count().onsuccess = e => resolve(e.target.result);
          }; });
        }""")
        check(left == 0, "the last contact takes the key for notifications along")
        browser.close()
    stop()
    return 1 if test_page.failed else 0


if __name__ == "__main__":
    sys.exit(main())
