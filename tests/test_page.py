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
FRAGMENT = "AQABAgMEBQYHCAkKCwwNDg8REREREREREREREREREREREREREREREREREREREREREZxABMAAAgEGIAENuAAAAAAAAAAAAAAAAQ"
PASSWORD = "wrzJdyechtgeLeu+823SitFo"
UFRAG = "lalia1IiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiJvbG1DAAAD6QAAA+oAAAPrpi+Qk2hyb4Ars6Weabcdefghijklmnopqrstuvwx"
INCOMPLETE = "This link is incomplete. Copy it again in full."
FRAMED = "Open this link in its own tab to join."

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
        for name, part in (("no fragment", ""), ("a cut fragment", "#" + FRAGMENT[:40])):
            other = context.new_page()
            other.goto(url + part)
            ok = other.is_disabled("#join") and other.text_content("#state") == INCOMPLETE
            check(ok, f"{name}: the button stays disabled and the page says the link is incomplete")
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
        browser.close()
    server.shutdown()
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
