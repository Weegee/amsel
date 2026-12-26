#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Checks that the guest page and src/link.rs agree byte for byte.

Needs Playwright with Chromium, see tests/Containerfile. Exit: 0 all passed, 1 a failure,
3 nothing failed but the browser could not run.
"""

import functools
import http.server
import pathlib
import sys
import threading

from playwright.sync_api import Error, sync_playwright

ROOT = pathlib.Path(__file__).resolve().parent.parent
# The same three values are in the tests of src/link.rs.
FRAGMENT = "AgABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4fERERERERERERERERERERERERERERERERERERERERERGcQATAAAIBBiABDbgAAAAAAAAAAAAAAAE"
PASSWORD = "zLbhkkLjCaiOCKm3M3xH38di"
UFRAG = "lalia2IiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiJvbG1DAAAD6QAAA+oAAAPrUPelnmyzvez1tn1Nabcdefghijklmnopqrstuvwx"
INCOMPLETE = "This link is incomplete. Copy it again in full."
FRAMED = "Open this link in its own tab to join."
# From before the secret had 256 bits.
OLD_FRAGMENT = "AQ" + 73 * "A"
OLD = "This link comes from an older version of Lalia. Ask for a new link."

PACK = """async ([fragment]) => {
  const keys = await deriveKeys(readLink(fragment));
  return packOffer({fingerprint: Array(32).fill(0x22), opus: 111, h264: 108, rtx: 109, mid: 4, twcc: 3,
    ssrcs: [1001, 1002, 1003], ufrag: 'abcd', password: 'abcdefghijklmnopqrstuvwx'}, keys.guest);
}"""

failed = []


def check(ok, text):
    print(f"{'PASS' if ok else 'FAIL'}  {text}", flush=True)
    if not ok:
        failed.append(text)


class Quiet(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *args):
        pass


# A camera and microphone which fail as named, or give sound only for NoCamera.
BROKEN = """(() => {
  navigator.mediaDevices.getUserMedia = async wanted => {
    const name = '%s';
    if (name !== 'NoCamera') throw new DOMException('text of the browser', name);
    if (wanted.video) throw new DOMException('text of the browser', 'NotFoundError');
    const audio = new AudioContext(), sound = audio.createMediaStreamDestination();
    return sound.stream;
  };
})()"""

ERRORS = {
    "NotAllowedError": "Camera and microphone are blocked. Tap “Try again” and allow them.",
    "NotFoundError": "No microphone was found. Connect one and try again.",
    "OverconstrainedError": "No microphone was found. Connect one and try again.",
    "NotReadableError": "Another app is using the camera or microphone. Close it and try again.",
    "AbortError": "Another app is using the camera or microphone. Close it and try again.",
    "SecurityError": "Something went wrong. Try again.",
}


def says(page, text):
    """Whether the status line comes to read `text`."""
    try:
        page.locator("#state", has_text=text).wait_for(timeout=5000)
        return True
    except Error:
        return False


def messages(context, url):
    """A new link in an open tab, a damaged link, every error text and a guest without a camera."""
    page = context.new_page()
    page.goto(url)
    page.evaluate("f => { location.hash = f; }", FRAGMENT)
    try:
        page.locator("#join:enabled").wait_for(timeout=5000)
        ok = True
    except Error:
        ok = False
    check(ok, "a link pasted into the open tab is read")
    for tail in (".", ",)", "%20", ">…"):
        page = context.new_page()
        page.goto(f"{url}#{FRAGMENT}{tail}")
        check(page.is_enabled("#join"), f"a link with “{tail}” behind it is read")
    page = context.new_page()
    page.goto(f"{url}#{FRAGMENT[:30]}.{FRAGMENT[30:]}")
    check(page.is_disabled("#join"), "a link damaged in the middle stays refused")
    page = context.new_page()
    page.goto(f"{url}#{FRAGMENT}")
    page.evaluate("window.before = true")
    page.evaluate("window.dispatchEvent(new PageTransitionEvent('pageshow', {persisted: true}))")
    page.wait_for_timeout(1000)
    check(page.evaluate("window.before") is None, "back from the browser's cache the page loads anew")
    for name, text in ERRORS.items():
        page = context.new_page()
        page.add_init_script(BROKEN % name)
        page.goto(f"{url}#{FRAGMENT}")
        page.click("#join")
        ok = says(page, text) and page.text_content("#join") == "Try again" and page.is_enabled("#join")
        check(ok, f"{name}: the page names the cause and offers another try")
    page = context.new_page()
    page.add_init_script(BROKEN % "NoCamera")
    page.goto(f"{url}#{FRAGMENT}")
    page.click("#join")
    page.wait_for_timeout(1000)
    offer = page.evaluate("readOffer(pc.localDescription.sdp).ssrcs.map(n => n > 0)")
    check(offer[:2] == [True, True], "without a camera the offer still has a video channel")
    page = context.new_page()
    page.add_init_script("Object.defineProperty(Navigator.prototype, 'mediaDevices', {get: () => undefined})")
    page.goto(f"{url}#{FRAGMENT}")
    check(page.is_disabled("#join") and says(page, "Open the link in Safari or Chrome."),
          "a browser without camera access is named")
    texts = page.evaluate("TEXTS")
    same = texts["en"].keys() == texts["de"].keys()
    check(same and not any("Error" in t for t in [*texts["en"].values(), *texts["de"].values()]),
          "both languages have the same texts, none names an error class")


def main():
    handler = functools.partial(Quiet, directory=str(ROOT / "web"))
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    url = f"http://localhost:{server.server_address[1]}/index.html"
    with sync_playwright() as playwright:
        try:
            browser = playwright.chromium.launch()
        except Error as error:
            print(f"BLOCKED  Chromium does not start: {str(error).splitlines()[0]}")
            return 3
        context = browser.new_context(locale="en-US")
        page = context.new_page()
        violations, requests = [], []
        page.on("console", lambda m: violations.append(m.text) if "Content Security Policy" in m.text else None)
        page.on("request", lambda r: requests.append(r.url.split("#")[0]))
        page.goto(f"{url}#{FRAGMENT}")
        link = page.evaluate("([f]) => readLink(f)", [FRAGMENT])
        check(link["port"] == 40000, "the page reads the port from the link")
        check(link["addresses"] == ["192.0.2.1", "2001:db8:0:0:0:0:0:1"], "the page reads the addresses")
        password = page.evaluate("async ([f]) => (await deriveKeys(readLink(f))).password", [FRAGMENT])
        check(password == PASSWORD, "page and program derive the same ICE password")
        check(page.evaluate(PACK, [FRAGMENT]) == UFRAG, "page and program pack the same ICE username")
        check(page.is_enabled("#join"), "a complete link enables the button")
        for name, part, says_so in (("no fragment", "", INCOMPLETE), ("a cut fragment", "#" + FRAGMENT[:40], INCOMPLETE),
                                    ("a link of version 1", "#" + OLD_FRAGMENT, OLD)):
            other = context.new_page()
            other.goto(url + part)
            ok = other.is_disabled("#join") and other.text_content("#state") == says_so
            check(ok, f"{name}: the button stays disabled and the page says why")
        check(not violations, "loading the page breaks no rule of its policy")
        check(set(requests) <= {url, "data:,"}, "the page loads nothing but itself")
        ran = page.evaluate("""() => {
          try {
            const script = document.createElement('script');
            script.textContent = 'window.injected = true';
            document.body.append(script);
          } catch {}
          return window.injected === true;
        }""")
        check(not ran, "a script added later does not run")
        outer = context.new_page()
        outer.goto(url.replace("index.html", "elsewhere"))
        outer.evaluate("u => document.body.append(Object.assign(document.createElement('iframe'), {src: u}))",
                       f"{url}#{FRAGMENT}")
        frame = outer.frame_locator("iframe")
        frame.locator("#state:not(:empty)").wait_for()
        check(frame.locator("#join").is_disabled() and frame.locator("#state").text_content() == FRAMED,
              "inside another page the button stays disabled")
        messages(context, url)
        browser.close()
    server.shutdown()
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
