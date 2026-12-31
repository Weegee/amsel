#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""The window as a screen reader finds and works it, over the AT-SPI bus and with the library
Orca and Accerciser use. Run it in the container, in a session bus of its own:

    bash -c '. tests/net.sh && dbus-run-session -- python3 tests/test_a11y.py'
"""

import functools
import http.server
import sys
import threading
import time

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, Gio, GLib
from playwright.sync_api import sync_playwright

import call
import window

PLAIN = {"LANG": "C.UTF-8", "LC_ALL": "C.UTF-8", "LANGUAGE": "en"}


def listen(bus):
    """Says that a screen reader is at work, which is what wakes the other process."""
    for name in ("IsEnabled", "ScreenReaderEnabled"):
        value = GLib.Variant("(ssv)", ("org.a11y.Status", name, GLib.Variant("b", True)))
        bus.call_sync("org.a11y.Bus", "/org/a11y/bus", "org.freedesktop.DBus.Properties", "Set", value,
                      None, Gio.DBusCallFlags.NONE, 10000, None)


def below(thing):
    yield thing
    for n in range(thing.get_child_count()):
        child = thing.get_child_at_index(n)
        if child:
            yield from below(child)


def everything(title):
    """All in the window of this name, as it is now."""
    desktop = Atspi.get_desktop(0)
    desktop.clear_cache()
    try:
        for application in (desktop.get_child_at_index(n) for n in range(desktop.get_child_count())):
            for frame in (application.get_child_at_index(n) for n in range(application.get_child_count())):
                if frame and frame.get_name() == title:
                    return [(t.get_role_name(), t.get_name(), t) for t in below(frame)]
    except GLib.Error:
        # Something went while it was read.
        pass
    return []


def find(title, name, what=None):
    """The first thing with this name, once it is there."""
    def there():
        return next((t for role, n, t in everything(title) if n == name and (what is None or role == what)), None)
    try:
        return window.wait_for(f"“{name}” in the window “{title}”", there)
    except call.Stop:
        for role, n, _ in everything(title):
            print(f"  {role}: {n!r}")
        raise


def press(thing):
    # The name first: what opens a list is out of the tree at once, and then has none any more.
    name = thing.get_name()
    call.check(thing.get_action_iface().do_action(0), f"“{name}” takes a press")


def has(thing, state):
    thing.clear_cache_single()
    return thing.get_state_set().contains(state)


def value(thing):
    """What a list shows."""
    attributes = thing.get_attributes() or {}
    text = thing.get_text_iface()
    return attributes.get("valuetext") or (text and Atspi.Text.get_text(thing, 0, -1)) or ""


def on(thing):
    """A switch is a toggle button there, which is pressed or not."""
    return has(thing, Atspi.StateType.PRESSED) or has(thing, Atspi.StateType.CHECKED)


def servers(desktop):
    title = "Your own servers"
    program = window.start([call.PROGRAM, "relay", "window"], "relay-window.log", desktop.env)
    try:
        add = find(title, "Check and add", "button")
        call.check(has(add, Atspi.StateType.ENABLED), "the button to add a server can be used")
        words = [n for role, n, _ in everything(title) if role == "label"]
        call.check("You have not set up a server." in words, f"the words of the window are read: {words}")
        find(title, "Address, for example turn.example.org", "entry")
        key = find(title, "Key", "password text")
        call.check(not value(key), "what stands in the field for the key is not told")
        press(find(title, "Kind", "combo box"))
        press(find(title, "STUN server", "list item"))
        window.wait_for("another kind of server is chosen, which has no key",
                        lambda: not any(role == "password text" for role, _, _ in everything(title))
                        and any(n == "Check and add" for _, n, _ in everything(title)))
        only = find(title, "Use only your own servers")
        was = on(only)
        press(only)
        window.wait_for("the switch changes", lambda: any(
            n == "Use only your own servers" and on(t) != was
            for _, n, t in everything(title)))
    finally:
        program.terminate()
        program.wait(10)


def waiting(desktop, browser, page_url):
    """The window of a call, which has given up the session bus itself."""
    amsel = window.amsel_for(desktop, page_url)
    guests = call.Guests(browser, {"browser": "chromium", "size": 720})
    try:
        url = amsel.link()
        # The introduction of the first start lies in front.
        press(find("Amsel", "Skip", "button"))
        copy = find("Amsel", "Copy link", "button")
        told = []
        for _, name, thing in everything("Amsel"):
            told += [name, thing.get_description() or "", value(thing)]
        secret = url.split("#", 1)[1]
        call.check(not any(secret in words for words in told), "the secret part of the link is not told")
        # Wayland hands the clipboard only to whoever has had the keyboard, as with a screen reader.
        desktop.keys("-k", "Shift_L")
        press(copy)
        window.wait_for("pressing “Copy link” puts the link into the clipboard",
                        lambda: desktop.clipboard() == url)

        # Words which appear are read out without anybody looking for them.
        said = []
        listener = Atspi.EventListener.new(lambda event: said.append(str(event.any_data)))
        listener.register("object:announcement")
        page = guests.open(url)

        def heard():
            while GLib.MainContext.default().iteration(False):
                pass
            return "Accept the call?" in said

        window.wait_for("the question whether to take the guest is read out", heard)
        call.check(True, "the question whether to take the guest is read out")
        press(find("Amsel", "Accept", "button"))
        call.check(amsel.event("accepted", 10) is not None, "pressing “Accept” takes the guest")
        call.check(bool(call.state_says(page, "Connected.", 20)), "and the guest is connected")
        # Longer than the buttons stay on the screen.
        time.sleep(6)
        microphone = find("Amsel", "Microphone", "button")
        call.check(has(microphone, Atspi.StateType.ENABLED), "the buttons are there when out of sight")
        press(microphone)
        press(find("Amsel", "Muted", "button"))
        find("Amsel", "Microphone", "button")
        press(find("Amsel", "More", "button"))
        noise = find("Amsel", "Remove background noise")
        was = on(noise)
        press(noise)
        window.wait_for("the switch in the menu changes",
                        lambda: on(find("Amsel", "Remove background noise")) != was)
        call.check(not any(name == "Hang up" for _, name, _ in everything("Amsel")),
                   "an open menu is all there is to press")
        press(find("Amsel", "View", "combo box"))
        find("Amsel", "Advanced", "list item")
        desktop.keys("-k", "Escape", "-k", "Escape")
        press(find("Amsel", "Hang up", "button"))
        press(find("Amsel", "Close", "button"))
        window.wait_for("pressing “Close” ends the program", lambda: amsel.process.poll() is not None)
        call.check(amsel.process.returncode == 0, f"and it ends well: {amsel.process.returncode}")
    finally:
        if amsel.process.poll() is None:
            amsel.process.kill()


class Quiet(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *args):
        pass


def main():
    call.case_name = "a11y"
    desktop = window.Desktop("light")
    desktop.env.update(PLAIN)
    launcher = None
    try:
        launcher = window.start(["/usr/libexec/at-spi-bus-launcher", "--launch-immediately"], "at-spi.log",
                                desktop.env)
        bus = Gio.bus_get_sync(Gio.BusType.SESSION)
        window.wait_for("the accessibility bus starts", lambda: bus.call_sync(
            "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "NameHasOwner",
            GLib.Variant("(s)", ("org.a11y.Bus",)), None, Gio.DBusCallFlags.NONE, 10000, None).unpack()[0])
        listen(bus)
        servers(desktop)
        server = http.server.ThreadingHTTPServer(
            ("127.0.0.1", 0), functools.partial(Quiet, directory=str(call.ROOT / "web")))
        threading.Thread(target=server.serve_forever, daemon=True).start()
        with sync_playwright() as playwright:
            browser = playwright.chromium.launch(args=call.CHROMIUM)
            waiting(desktop, browser, f"http://localhost:{server.server_address[1]}/index.html")
            browser.close()
        server.shutdown()
    except call.Stop:
        pass
    finally:
        desktop.stop()
        if launcher:
            launcher.terminate()
    print(", ".join(f"{call.verdicts[v]} {v}" for v in ("PASS", "FAIL", "BLOCKED")))
    return 1 if call.verdicts["FAIL"] else 3 if call.verdicts["BLOCKED"] else 0


if __name__ == "__main__":
    sys.exit(main())
