#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Builds ML-KEM-768 for the guest page and writes it into web/index.html.

The source is mlkem-native, fixed by its checksum in tests/Containerfile, and web/mlkem/. Run it
in the container with “make mlkem”. Exit: 0 done, up to date or skipped, 1 the page holds
something else, 2 wrong usage or no way to build.
"""

import argparse
import base64
import pathlib
import re
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
PAGE = ROOT / "web/index.html"
SOURCE = pathlib.Path("/opt/mlkem-native/mlkem")
LINE = re.compile(r"// Built with (.*)\.\nconst MLKEM = '([A-Za-z0-9+/=]*)';")
FLAGS = ["--target=wasm32", "-Oz", "-ffreestanding", "-nostdlib", "-mbulk-memory", "-std=c99", "-Wall", "-Wextra",
         "-Werror", "-Wno-unused-function", "-Wl,--no-entry", "-Wl,--strip-all", "-Wl,-z,stack-size=65536",
         "-Wl,--stack-first"]


def stop(text):
    print(f"build-mlkem: error: {text}", file=sys.stderr)
    return 2


def build():
    """The compiler's version and the module."""
    version = subprocess.run(["clang", "--version"], check=True, capture_output=True, text=True).stdout.splitlines()[0]
    with tempfile.TemporaryDirectory() as folder:
        module = pathlib.Path(folder) / "mlkem.wasm"
        subprocess.run(["clang", *FLAGS, f"-I{ROOT / 'web/mlkem'}", f"-I{SOURCE}", "-o", str(module),
                        str(ROOT / "web/mlkem/mlkem.c")], check=True)
        return version, module.read_bytes()


def main():
    parser = argparse.ArgumentParser(prog="build-mlkem", description=__doc__.splitlines()[0])
    parser.add_argument("--check", action="store_true", help="write nothing, only compare with the page")
    args = parser.parse_args()
    page = PAGE.read_bytes().decode()
    there = LINE.search(page)
    if not there:
        return stop("web/index.html has no place for the module")
    if not SOURCE.is_dir():
        return stop(f"{SOURCE} is missing; run “make mlkem”, which uses the container")
    try:
        version, module = build()
    except (OSError, subprocess.CalledProcessError) as error:
        return stop(f"the compiler failed: {error}")
    text = base64.b64encode(module).decode()
    if args.check and version != there[1]:
        print(f"SKIP  the module of the page was built with {there[1]}, here is {version}")
        return 0
    if there[1] == version and there[2] == text:
        print(f"PASS  the page holds the module built from source, {len(module)} bytes")
        return 0
    if args.check:
        print("build-mlkem: error: the module in web/index.html is not the one built from source.\n"
              "Run “make mlkem” and “make page” and commit the result.", file=sys.stderr)
        return 1
    PAGE.write_bytes(page.replace(there[0], f"// Built with {version}.\nconst MLKEM = '{text}';").encode())
    print(f"web/index.html: module written, {len(module)} bytes. Now run “make page”.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
