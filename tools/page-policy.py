#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Writes the content security policy of the guest page, with the checksums of its own parts.

The page may run its one script and use its one style sheet, nothing else. That script may start
WebAssembly (ML-KEM, see build-mlkem.py), one worker out of its own text and the service worker
web/sw.js (both through the policy “amsel”). It may connect to the relays of the meeting place
(core/src/meet.rs) and to nothing else. Manifest, icons and font come from beside the page.
web/moved/index.html, which stays at the old address of the page, may run its one script and use its one style sheet.
Exit: 0 done or up to date, 1 the policy does not match, 2 wrong usage or an unexpected page.
"""

import argparse
import base64
import hashlib
import pathlib
import re
import sys

PAGE = pathlib.Path(__file__).resolve().parent.parent / "web/index.html"
MOVED = PAGE.parent / "moved/index.html"
RELAYS = PAGE.parent.parent / "core/src/meet.rs"
META = re.compile(r'(<meta http-equiv="Content-Security-Policy"\s+content=")([^"]*)(">)')


def checksum(page, tag):
    parts = re.findall(rf"<{tag}>(.*?)</{tag}>", page, re.DOTALL)
    if len(parts) != 1:
        sys.exit(f"page-policy: error: the page needs exactly one <{tag}>, it has {len(parts)}")
    return "'sha256-" + base64.b64encode(hashlib.sha256(parts[0].encode()).digest()).decode() + "'"


def relays():
    """The meeting places, as the program has them. The page keeps the same list."""
    names = re.findall(r'"([a-z0-9.-]+)"', re.search(r"RELAYS: &\[&str\] = &\[(.*?)\];", RELAYS.read_text(), re.DOTALL)[1])
    if f"const RELAYS = [{', '.join(repr(name) for name in names)}];" not in PAGE.read_text():
        sys.exit("page-policy: error: the page has other relays than core/src/meet.rs")
    return " ".join(f"wss://{name}" for name in names)


def policy(page):
    return (f"default-src 'none'; script-src {checksum(page, 'script')} 'wasm-unsafe-eval'; "
            f"worker-src 'self' blob:; style-src {checksum(page, 'style')}; "
            f"connect-src {relays()}; "
            "img-src 'self' data:; font-src 'self'; manifest-src 'self'; base-uri 'none'; form-action 'none'; require-trusted-types-for 'script'; "
            "trusted-types amsel")


def moved_policy(page):
    return (f"default-src 'none'; script-src {checksum(page, 'script')}; style-src {checksum(page, 'style')}; "
            "base-uri 'none'; form-action 'none'")


def main():
    parser = argparse.ArgumentParser(prog="page-policy", description=__doc__.splitlines()[0])
    parser.add_argument("--check", action="store_true", help="write nothing, only say whether the policy matches")
    args = parser.parse_args()
    stale = False
    for path, wanted in ((PAGE, policy), (MOVED, moved_policy)):
        name = path.relative_to(PAGE.parent.parent)
        page = path.read_bytes().decode()
        try:
            new, count = META.subn(lambda m: m[1] + wanted(page) + m[3], page)
        except SystemExit as stop:
            print(stop, file=sys.stderr)
            return 2
        if count != 1:
            print(f"page-policy: error: {name} has no policy to write into", file=sys.stderr)
            return 2
        if new == page:
            continue
        if args.check:
            print(f"page-policy: error: the policy of {name} does not match its script and style.\n"
                  "Run “make page” and commit the result.", file=sys.stderr)
            stale = True
            continue
        path.write_bytes(new.encode())
        print(f"{name}: policy written")
    return 1 if stale else 0


if __name__ == "__main__":
    sys.exit(main())
