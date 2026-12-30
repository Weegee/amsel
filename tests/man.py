#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Every command and option which the help of the program names is in both man pages."""

import os
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
PROGRAM = pathlib.Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")) / "release/amsel"
PAGES = ("data/amsel.1", "data/amsel.de.1")
HELPS = ((), ("contact",), ("relay",), ("firewall",), ("log",))


def ask(words):
    run = subprocess.run([PROGRAM, *words, "--help"], capture_output=True, text=True, timeout=30, check=True,
                         env={"HOME": "/nonexistent", "LC_ALL": "C.UTF-8"})
    return run.stdout


def named(text):
    """The commands and options of one help text."""
    found = set(re.findall(r"(?<![\w-])(--[a-z][a-z-]*|-[a-zA-Z](?![\w-]))", text))
    # “amsel log [show|open|delete]”, in the usage lines.
    for command, choices in re.findall(r"amsel (\w+) \[([a-z|]+)\]", text):
        found.update([f"amsel {command}"] + [f"amsel {command} {choice}" for choice in choices.split("|")])
    # “amsel relay add turn ADDRESS”, in the lists and examples: the words before the placeholder.
    found.update(re.findall(r"^ +(amsel(?: [a-z]+)+)", text, re.MULTILINE))
    return found


def plain(source):
    """A man page as the words a reader sees, without its comments and fonts."""
    lines = []
    for line in source.splitlines():
        if line.startswith('.\\"'):
            continue
        macro = re.match(r"\.([A-Z]+) ?(.*)", line)
        if macro:
            words = [quoted or word for quoted, word in re.findall(r'"([^"]*)"|(\S+)', macro[2])]
            # .BR, .BI and the like set their arguments without a space between them.
            line = ("" if macro[1] in ("BR", "RB", "BI", "IB", "IR", "RI") else " ").join(words)
        lines.append(re.sub(r"\\f.", "", line).replace("\\-", "-"))
    return "\n".join(lines)


def of_log(source):
    """The options of “amsel log” belong into its own section. Its help does not name them, so they are read
    where the program takes them."""
    code = (ROOT / "src/logcmd.rs").read_text(encoding="utf-8")
    taken = re.findall(r"(?:Short\('(\w)'\) \| )?Long\(\"([a-z-]+)\"\)", code)
    options = [o for short, long in taken if long != "help" for o in ([f"-{short}"] if short else []) + [f"--{long}"]]
    if len(options) < 3:
        sys.exit("man: error: no options found in src/logcmd.rs, is it read right?")
    section = re.search(r"^\.SS (?:For|Für) amsel log\n(.*?)^\.S[SH] ", source, re.MULTILINE | re.DOTALL)
    text = plain(section[1]) if section else ""
    return [f"{o} of amsel log" for o in options if not has(text, o)]


def has(text, word):
    return re.search(rf"(?<![\w-]){re.escape(word)}(?![\w-])", text)


def main():
    wanted = set().union(*(named(ask(words)) for words in HELPS))
    if len(wanted) < 30:
        sys.exit(f"man: error: the help names only {len(wanted)} commands and options, is it read right?")
    failed = False
    for page in PAGES:
        source = (ROOT / page).read_text(encoding="utf-8")
        text = plain(source)
        missing = sorted(w for w in wanted if not has(text, w)) + of_log(source)
        if missing:
            failed = True
            print(f"man: error: {page} does not name: {', '.join(missing)}", file=sys.stderr)
    if failed:
        sys.exit(1)
    print(f"man: {len(wanted)} commands and options are in {' and '.join(PAGES)}")


if __name__ == "__main__":
    main()
