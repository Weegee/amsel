#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Writes the rules of core/troubles.json into the guest page, in English and German.

The German words come from po/de.po, like those of the program. “make page” runs this and then
tools/page-policy.py. Exit: 0 done or up to date, 1 the page does not match, 2 wrong usage or
something is missing.
"""

import argparse
import ast
import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
PAGE = ROOT / "web/index.html"
BLOCK = re.compile(r"(// The rules of core/troubles\.json[^\n]*\n)const RULES = .*?\n\};\n", re.DOTALL)


def rules():
    return json.loads((ROOT / "core/troubles.json").read_text(encoding="utf-8"))


def words(rule):
    """Title, text, technical text and the label of the button."""
    return [rule["title"], rule["text"], rule["technical"], (rule["button"] or {}).get("label", "")]


def german():
    """msgid to msgstr of po/de.po."""
    found = {}
    for entry in (ROOT / "po/de.po").read_text(encoding="utf-8").split("\n\n"):
        parts = {"msgid": "", "msgstr": ""}
        key = None
        for line in entry.splitlines():
            name, _, rest = line.partition(" ")
            if name in parts:
                key, line = name, rest
            if key and line.startswith('"'):
                parts[key] += ast.literal_eval(line)
        found[parts["msgid"]] = parts["msgstr"]
    return found


def block():
    """The rules of the guest as JavaScript, one line each."""
    everything, translated = rules(), german()
    is_guest = lambda entry: "guest" in entry.get("sides", ["guest"])
    lines = []
    for rule in filter(is_guest, everything["rules"]):
        missing = [w for w in words(rule) if w and not translated.get(w)]
        if missing:
            raise SystemExit(f"build-troubles: error: po/de.po has no German for “{missing[0]}”")
        lines.append(json.dumps({
            "id": rule["id"], "level": rule["level"], "when": rule["when"], "hold": rule["hold"], "clear": rule["clear"],
            "fresh": rule.get("fresh", False),
            "try": [{k: a[k] for k in ("do", "wait", "most")} for a in rule["try"] if is_guest(a)],
            "button": (rule["button"] or {}).get("do"),
            "en": words(rule), "de": [translated[w] if w else "" for w in words(rule)],
        }, ensure_ascii=False))
    # Every word a report may hold; whatever the rules name belongs to them.
    allowed = set(everything["words"])
    for rule in everything["rules"]:
        allowed |= {rule["id"], *(c[2] for c in rule["when"] if isinstance(c[2], str)), *(a["do"] for a in rule["try"])}
    return ("const RULES = {\n"
            f"memory: {everything['memory']}, quiet: {everything['quiet']},\n"
            f"values: {json.dumps(everything['values'])},\n"
            f"words: {json.dumps(sorted(allowed))},\n"
            "rules: [\n" + ",\n".join(lines) + "],\n};\n")


def main():
    parser = argparse.ArgumentParser(prog="build-troubles", description=__doc__.splitlines()[0])
    parser.add_argument("--check", action="store_true", help="write nothing, only compare with the page")
    parser.add_argument("--strings", action="store_true", help="print the words of all rules for xgettext")
    args = parser.parse_args()
    if args.strings:
        for text in dict.fromkeys(w for rule in rules()["rules"] for w in words(rule) if w):
            print(f"gettext({json.dumps(text, ensure_ascii=False)});")
        return 0
    page = PAGE.read_text(encoding="utf-8")
    try:
        new, count = BLOCK.subn(lambda m: m[1] + block(), page)
    except SystemExit as stop:
        print(stop, file=sys.stderr)
        return 2
    if count != 1:
        print("build-troubles: error: web/index.html has no place for the rules", file=sys.stderr)
        return 2
    if new == page:
        return 0
    if args.check:
        print("build-troubles: error: the rules in web/index.html do not match core/troubles.json and po/de.po.\n"
              "Run “make page” and commit the result.", file=sys.stderr)
        return 1
    PAGE.write_text(new, encoding="utf-8")
    print("web/index.html: rules written")
    return 0


if __name__ == "__main__":
    sys.exit(main())
