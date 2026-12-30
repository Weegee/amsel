#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Writes the content security policy of the guest page, with the checksums of its own parts.

The page may run its one script and use its one style sheet, nothing else. That script may start
WebAssembly (ML-KEM, see build-mlkem.py), one worker out of its own text and the service worker
web/sw.js (both through the policy “amsel”). Manifest, icons and font come from beside the page.
Exit: 0 done or up to date, 1 the policy does not match, 2 wrong usage or an unexpected page.
"""

import argparse
import base64
import hashlib
import pathlib
import re
import sys

PAGE = pathlib.Path(__file__).resolve().parent.parent / "web/index.html"
META = re.compile(r'(<meta http-equiv="Content-Security-Policy"\s+content=")([^"]*)(">)')


def checksum(page, tag):
    parts = re.findall(rf"<{tag}>(.*?)</{tag}>", page, re.DOTALL)
    if len(parts) != 1:
        sys.exit(f"page-policy: error: the page needs exactly one <{tag}>, it has {len(parts)}")
    return "'sha256-" + base64.b64encode(hashlib.sha256(parts[0].encode()).digest()).decode() + "'"


def policy(page):
    return (f"default-src 'none'; script-src {checksum(page, 'script')} 'wasm-unsafe-eval'; "
            f"worker-src 'self' blob:; style-src {checksum(page, 'style')}; "
            "img-src 'self' data:; font-src 'self'; manifest-src 'self'; base-uri 'none'; form-action 'none'; require-trusted-types-for 'script'; "
            "trusted-types amsel")


def main():
    parser = argparse.ArgumentParser(prog="page-policy", description=__doc__.splitlines()[0])
    parser.add_argument("--check", action="store_true", help="write nothing, only say whether the policy matches")
    args = parser.parse_args()
    page = PAGE.read_bytes().decode()
    try:
        new, count = META.subn(lambda m: m[1] + policy(page) + m[3], page)
    except SystemExit as stop:
        print(stop, file=sys.stderr)
        return 2
    if count != 1:
        print("page-policy: error: the page has no policy to write into", file=sys.stderr)
        return 2
    if new == page:
        return 0
    if args.check:
        print("page-policy: error: the policy of web/index.html does not match its script and style.\n"
              "Run “make page” and commit the result.", file=sys.stderr)
        return 1
    PAGE.write_bytes(new.encode())
    print("web/index.html: policy written")
    return 0


if __name__ == "__main__":
    sys.exit(main())
