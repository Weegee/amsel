# SPDX-License-Identifier: GPL-3.0-or-later
"""The app updates itself: a case of tests/app_call.py with a stand-in for the releases on GitHub.

The debug build takes the address from a file. The APKs it is offered are made by tests/apk.sh.
"""

import hashlib
import http.server
import re
import socket
import threading
import time

from app_call import APP, PICTURES, adb, dialog, focused_on, fresh, kept
from call import Stop, check

APKS = PICTURES / "updates"


class Releases(http.server.ThreadingHTTPServer):
    """The latest release is `version`, with the APK `apk`, and one thing about it may be wrong."""

    def __init__(self):
        super().__init__(("127.0.0.1", 0), Answer)
        self.asked = []
        self.version, self.apk, self.wrong = "99.99.99", "newer", ""
        self.broken_off = threading.Event()


class Answer(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def forward(self, target):
        self.send_response(302)
        self.send_header("Location", target)
        self.send_header("Content-Length", "0")
        self.end_headers()

    def give(self, content, length=None):
        self.send_response(200)
        self.send_header("Content-Length", str(len(content) if length is None else length))
        self.end_headers()
        self.wfile.write(content)

    def do_GET(self):
        releases = self.server
        releases.asked.append((self.path, self.headers.get("User-Agent")))
        version, wrong = releases.version, releases.wrong
        name = f"amsel-{version}.apk"
        apk = (APKS / f"{releases.apk}.apk").read_bytes()
        files = f"/releases/download/v{version}/{name}"
        if self.path == "/releases/latest":
            self.forward(f"/releases/tag/v{version}")
        elif self.path == f"{files}.sha256" and wrong != "no-sum":
            self.forward("/kept/sum")
        elif self.path == "/kept/sum" and wrong == "trickle":
            # Each byte comes within the time limit of one read, the whole only after minutes.
            self.send_response(200)
            self.send_header("Content-Length", "200")
            self.end_headers()
            try:
                for _ in range(200):
                    self.wfile.write(b" ")
                    self.wfile.flush()
                    time.sleep(2)
            except OSError:
                pass
        elif self.path == "/kept/sum":
            told = "0" * 64 if wrong == "sum" else hashlib.sha256(apk).hexdigest()
            self.give(f"{told}  {name}\n".encode())
        elif self.path == files and wrong == "elsewhere":
            self.forward("http://example.org/amsel.apk")
        elif self.path == files and wrong == "cut":
            self.give(apk[: len(apk) // 2], len(apk))
            self.close_connection = True
        elif self.path == files and wrong == "slow":
            self.send_response(200)
            self.send_header("Content-Length", str(len(apk)))
            self.end_headers()
            try:
                for byte in apk:
                    self.wfile.write(bytes([byte]))
                    self.wfile.flush()
                    time.sleep(0.2)
            except OSError:
                releases.broken_off.set()
        elif self.path == files:
            self.give(apk)
        else:
            self.send_error(404)


def screen():
    adb("shell", "uiautomator", "dump", "/sdcard/view.xml")
    said = adb("shell", "cat", "/sdcard/view.xml")
    adb("shell", "rm", "/sdcard/view.xml")
    return said


def shows(words, what, timeout=30):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if words in screen():
            return check(True, what)
        time.sleep(1)
    (PICTURES / "update-missing.png").write_bytes(adb("exec-out", "screencap", "-p", raw=True))
    return check(False, what)


def taps(words, timeout=20, name=""):
    """Taps what carries these words, scrolling down to it if need be. The dump names the start page behind
    a sheet as well, so words which are on both need the `name` of the view."""
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        found = [node for node in re.findall(r"<node [^>]*>", screen())
                 if re.search(rf' (?:text|content-desc)="{words}"', node) and (not name or f':id/{name}"' in node)]
        if found:
            left, top, right, bottom = map(int, re.search(r'bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"', found[0]).groups())
            adb("shell", "input", "tap", str((left + right) // 2), str((top + bottom) // 2))
            return
        adb("shell", "input", "swipe", "200", "700", "200", "300", "300")
        time.sleep(1)
    check(False, f"the app shows “{words}”")
    raise Stop


def reach(pattern, what, top, bottom):
    """Scrolls within one part of the screen, given by its upper and lower edge, until this is in it."""
    for _ in range(12):
        for box in re.findall(rf'{pattern}[^>]*?bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"', screen()):
            left, upper, right, lower = map(int, box)
            if top <= (upper + lower) // 2 <= bottom and lower - upper >= 40:
                check(True, what)
                return (left + right) // 2, (upper + lower) // 2
        adb("shell", "input", "swipe", "20", str(bottom - 20), "20", str(top + 20), "600")
        time.sleep(1)
    picture("unreachable")
    check(False, what)
    raise Stop


def cramped():
    """A screen 320 dp wide, text at twice its size, and then the keyboard as well."""
    adb("shell", "wm", "size", "336x756")
    adb("shell", "settings", "put", "system", "font_scale", "2.0")
    # The emulator has a keyboard of its own, which would keep the one on the screen away.
    adb("shell", "settings", "put", "secure", "show_ime_with_hard_keyboard", "1")
    try:
        start()
        shows("Version 99.99.99 is there", "with little room the notice is there")
        picture("cramped")
        # The bar takes at most the lower half.
        bar = re.search(rf'resource-id="{APP}:id/update"[^>]*?bounds="\[\d+,(\d+)\]\[\d+,(\d+)\]"', screen())
        for words in ("Later", "Update"):
            reach(f'text="{words}"', f"“{words}” is in reach in the bar", *map(int, bar.groups()))
        # The main button stands below the page and does not scroll: anywhere above the bar will do.
        for words, low in (("Create link", int(bar[1])), ("Paste a link", 380)):
            place = reach(f'text="{words}"', f"“{words}” is in reach above the notice", 40, low)
        adb("shell", "input", "tap", *map(str, place))
        time.sleep(2)
        field = reach(f'resource-id="{APP}:id/link"', "the field for a link is in reach", 80, 700)
        adb("shell", "input", "tap", *map(str, field))
        time.sleep(3)
        check("mInputShown=true" in adb("shell", "dumpsys", "input_method"), "the keyboard is open")
        picture("cramped-keyboard")
        page = re.search(rf'resource-id="{APP}:id/sheet_scroll"[^>]*?bounds="\[\d+,(\d+)\]\[\d+,(\d+)\]"', screen())
        upper, lower = map(int, page.groups())
        check(lower < 600, f"the page ends above the keyboard (its lower edge at {lower} of 756)")
        reach('text="Open link"', "“Open link” is in reach above the keyboard", upper, lower)
    finally:
        adb("shell", "settings", "put", "system", "font_scale", "1.0")
        adb("shell", "settings", "delete", "secure", "show_ime_with_hard_keyboard")
        adb("shell", "wm", "size", "420x900")


def picture(name):
    (PICTURES / f"update-{name}.png").write_bytes(adb("exec-out", "screencap", "-p", raw=True))


def start():
    adb("shell", "am", "force-stop", APP)
    launch()


def launch():
    adb("shell", "am", "start", "-W", "-n", f"{APP}/.MainActivity",
        "-a", "android.intent.action.MAIN", "-c", "android.intent.category.LAUNCHER")


def version():
    return re.search(r"versionName=(\S+)", adb("shell", "dumpsys", "package", APP))[1]


def sessions():
    """Whether Android still holds something which was to be installed."""
    said = adb("shell", "dumpsys", "package", "installer")
    active = said.partition("Active install sessions:")[2].partition("Finalized install sessions:")[0]
    return f"appPackageName={APP}" in active


def installs(allowed):
    adb("shell", "appops", "set", APP, "REQUEST_INSTALL_PACKAGES", "allow" if allowed else "deny")


def nothing(releases, what, asked=True):
    releases.asked.clear()
    start()
    shows("Create link", f"{what}: the start page is there")
    time.sleep(3)
    check("Version " not in screen(), f"{what}: no notice")
    check(bool(releases.asked) == asked, f"{what}: {'it asked' if asked else 'nothing is asked'}")


def answered(words):
    """Confirms the question of Android, if one comes before the app says these words."""
    end = time.monotonic() + 30
    while time.monotonic() < end and words not in screen():
        if not focused_on(f"{APP}/"):
            picture("question")
            return dialog("button1", timeout=5)
    return False


def refused(releases, words, what, apk="newer", wrong=""):
    releases.apk, releases.wrong = apk, wrong
    before = version()
    start()
    shows("Version 99.99.99 is there", f"{what}: the notice comes")
    taps("Update")
    # For a downgrade Android asks first, and refuses afterwards.
    answered(words)
    shows(words, f"{what}: the app says so")
    check("release page" not in screen(), f"{what}: and sends nobody to get the file by hand")
    check(version() == before, f"{what}: the old version stays")
    check(not sessions(), f"{what}: nothing is left behind")
    shows("Create link", f"{what}: and it can still call")


def app_updates_itself():
    releases = Releases()
    threading.Thread(target=releases.serve_forever, daemon=True).start()
    port = releases.server_address[1]
    fresh("CAMERA", "RECORD_AUDIO", "POST_NOTIFICATIONS", "ACCESS_LOCAL_NETWORK")
    adb("reverse", f"tcp:{port}", f"tcp:{port}")
    adb("shell", f"run-as {APP} sh -c 'mkdir -p files; cat > files/update-source'", text=f"http://127.0.0.1:{port}")
    own = version()

    start()
    time.sleep(5)
    check(not releases.asked, "during the introduction nothing is asked")
    kept("introduced")

    releases.version = own
    nothing(releases, "the same version")
    releases.version = "0.0.9"
    nothing(releases, "an older version")
    releases.version, releases.wrong = "99.99.99", "no-sum"
    nothing(releases, "an APK which is not attached yet")
    releases.wrong = ""
    with socket.socket() as closed:
        closed.bind(("127.0.0.1", 0))
        adb("shell", f"run-as {APP} sh -c 'cat > files/update-source'",
            text=f"http://127.0.0.1:{closed.getsockname()[1]}")
        nothing(releases, "no answer", asked=False)
    adb("shell", f"run-as {APP} sh -c 'cat > files/update-source'", text=f"http://127.0.0.1:{port}")

    # 0.10.0 comes after the 0.9 and 0.6 versions, although its letters come before.
    releases.version = "0.10.0"
    start()
    shows("Version 0.10.0 is there", "0.10.0 is newer than the app")
    check(all(agent == "Amsel" for _, agent in releases.asked), "the requests name no phone")

    releases.version = "99.99.99"
    installs(True)
    start()
    shows("Version 99.99.99 is there", "a newer version is told at the start")
    picture("notice")
    taps("Later")
    time.sleep(1)
    check("Version 99" not in screen(), "“Later” takes the notice away")
    releases.asked.clear()
    adb("shell", "input", "keyevent", "HOME")
    time.sleep(2)
    adb("shell", "am", "start", "-W", "-n", f"{APP}/.MainActivity")
    time.sleep(3)
    check("Version 99" not in screen(), "and it stays away when the app comes back")
    check(not releases.asked, "and nothing is asked again")

    releases.asked.clear()
    adb("shell", "am", "force-stop", APP)
    adb("shell", "am", "start", "-W", "-n", f"{APP}/.MainActivity",
        "-a", "android.intent.action.VIEW", "-d", "https://amsel-app.github.io/")
    time.sleep(5)
    check(not releases.asked, "opened by a link: nothing is asked")
    start()
    shows("Version 99.99.99 is there", "opened from the launcher again: the notice is back")

    releases.asked.clear()
    adb("shell", "input", "keyevent", "HOME")
    time.sleep(3)
    adb("shell", "am", "kill", APP)
    check(not adb("shell", "pidof", APP).strip(), "Android has ended the app in the background")
    launch()
    shows("Version 99.99.99 is there", "brought back as it was, it looks again")
    check(bool(releases.asked), "and has asked anew for that")
    cramped()

    refused(releases, "damaged", "a wrong sum", wrong="sum")
    refused(releases, "could not be loaded", "a download cut off", wrong="cut")
    refused(releases, "could not be loaded", "forwarded away from where releases are", wrong="elsewhere")
    refused(releases, "not from Amsel", "signed with another key", apk="foreign")
    refused(releases, "Android refused", "an older APK", apk="older")

    releases.version, releases.apk, releases.wrong = "99.99.98", "newer", "sum"
    start()
    taps("Update")
    shows("damaged", "a release which will be replaced: its sum is wrong")
    releases.version, releases.wrong = "99.99.99", "cut"
    releases.asked.clear()
    taps("Try again")
    shows("could not be loaded", "“Try again” loads once more")
    check(any(path == "/releases/latest" for path, _ in releases.asked), "after asking for the release anew")
    shows("Version 99.99.99 is there", "with the version of now")
    releases.version = own
    taps("Try again")
    time.sleep(3)
    check("Version " not in screen(), "a release taken back is not tried again")
    releases.version = "99.99.99"

    releases.apk, releases.wrong = "newer", "slow"
    start()
    taps("Update")
    shows("Loading", "a download shows how far it is")
    picture("loading")
    taps("Cancel")
    shows("Amsel closes for a moment", "“Cancel” leads back to the offer")
    check(releases.broken_off.wait(20) and not sessions(), "and throws the download away")
    releases.broken_off.clear()
    taps("Update")
    shows("Loading", "it loads once more")
    taps("Create link")
    shows("Waiting for your guest", "a call can be made while it loads")
    check(releases.broken_off.wait(20) and not sessions(), "the call ends the download")
    taps("Cancel")
    shows("Amsel closes for a moment", "after the call it is offered again")

    releases.wrong = ""
    installs(False)
    start()
    taps("Update")
    shows("Allow Amsel to install apps", "without the permission it says what is needed")
    picture("allow")

    # “Later” at the question for the permission: granted afterwards, nothing goes on by itself.
    taps("Later")
    process = adb("shell", "pidof", APP)
    installs(True)
    adb("shell", "input", "keyevent", "HOME")
    time.sleep(2)
    adb("shell", "am", "start", "-W", "-n", f"{APP}/.MainActivity")
    time.sleep(5)
    check(adb("shell", "pidof", APP) == process, "the app still runs as before")
    check(version() == own and not sessions(), "after “Later” the permission alone installs nothing")
    # Android ends the app when the permission is taken away again.
    installs(False)

    # The switch, off: no request at all, and “Check now” still looks.
    start()
    taps("Settings")
    reach('text="Check at start"', "the settings have the switch", 100, 860)
    taps("Check at start")
    # Seen as off first: `start` ends the app, and Android writes a setting only a moment after the tap.
    end = time.monotonic() + 15
    while time.monotonic() < end and not (off := bool(
            re.search(r'text="Check at start"[^>]*? checked="false"', screen()))):
        time.sleep(0.5)
    check(off, "one tap turns the switch off")
    picture("settings")
    nothing(releases, "switched off", asked=False)
    releases.version = own
    taps("Settings")
    taps("Check now")
    shows(f"Amsel {own} is up to date", "“Check now” says that there is nothing newer")
    releases.version, releases.wrong = "99.99.99", "no-sum"
    taps("Check now")
    shows("A newer version is not ready yet", "“Check now” says so while the sum is missing")
    releases.wrong = "trickle"
    taps("Check now")
    shows("No answer from GitHub", "an answer which only trickles is given up", timeout=60)
    releases.wrong = ""
    releases.version = "99.99.99"
    taps("Check now")
    shows("Version 99.99.99 is there", "“Check now” finds the newer version")
    picture("settings-newer")

    # From the settings to the permission and on to the new version.
    taps("Update", name="updates_now")
    shows("Allow Amsel to install apps", "the notice goes on from there")
    taps("Open settings")
    end = time.monotonic() + 20
    while time.monotonic() < end and not focused_on("com.android.settings"):
        time.sleep(0.5)
    check(focused_on("com.android.settings"), "Android shows its page for the permission")
    installs(True)
    adb("shell", "input", "keyevent", "BACK")
    end = time.monotonic() + 60
    asked = False
    while time.monotonic() < end and version() == own:
        if not focused_on(f"{APP}/") and dialog("button1", timeout=1):
            asked = True
        time.sleep(1)
    check(version() == "99.99.99", "the app has installed the newer version")
    print(f"INFO     app: the question of Android {'came' if asked else 'did not come'}", flush=True)
    adb("reverse", "--remove", f"tcp:{port}")
    releases.shutdown()
