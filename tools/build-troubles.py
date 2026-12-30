#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Writes the rules of core/troubles.json into the guest page and the Android app, in English and German.

The German words come from po/de.po, like those of the program. “make page” runs this and then
tools/page-policy.py. Exit: 0 done or up to date, 1 a written file does not match, 2 wrong usage or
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
KOTLIN = ROOT / "android/app/src/main/kotlin/de/wg/amsel/Rules.kt"
STRINGS = ROOT / "android/app/src/main/res"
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


def app_words(rule):
    """Title, text and technical text for the Android app, which may name other ways to help."""
    own = rule.get("app", {})
    return [own.get(key, rule[key]) for key in ("title", "text", "technical")]


def app_files():
    """The rules of the program for the Android app: a table in Kotlin, and its words as resources."""
    translated = german()
    host = [r for r in rules()["rules"] if "host" in r.get("sides", ["host"])]
    missing = [w for r in host for w in app_words(r) if w and not translated.get(w)]
    if missing:
        raise SystemExit(f"build-troubles: error: po/de.po has no German for “{missing[0]}”")
    made = "Written by tools/build-troubles.py from core/troubles.json; “make page” after a change."

    def resource(word):
        for old, new in (("&", "&amp;"), ("<", "&lt;"), ("\\", "\\\\"), ("'", "\\'"), ('"', '\\"')):
            word = word.replace(old, new)
        return word

    files = {}
    # Without the check for typos: it takes the German “seit dem <noun>” for one.
    for folder, say in (("values", lambda w: w), ("values-de", lambda w: translated[w] if w else "")):
        lines = [f'    <string name="trouble_{r["id"].replace("-", "_")}_{part}">{resource(say(word))}</string>'
                 for r in host for part, word in zip(("title", "text", "technical"), app_words(r))]
        files[STRINGS / folder / "troubles.xml"] = "\n".join(
            ['<?xml version="1.0" encoding="utf-8"?>', "<!-- SPDX-License-Identifier: GPL-3.0-or-later -->",
             f"<!-- {made} -->",
             '<resources xmlns:tools="http://schemas.android.com/tools" tools:ignore="Typos">', *lines, "</resources>", ""])
    rows = []
    for rank, rule in enumerate(host):
        name = rule["id"].replace("-", "_")
        rows.append(f'    Rule("{rule["id"]}", {rank}, Level.{rule["level"].upper()},\n'
                    f"        R.string.trouble_{name}_title, R.string.trouble_{name}_text, "
                    f"R.string.trouble_{name}_technical),")
    files[KOTLIN] = "\n".join(
        ["// SPDX-License-Identifier: GPL-3.0-or-later", f"// {made}", "package de.wg.amsel", "",
         "enum class Level { STOP, CARD, HINT }", "",
         "/** One trouble of core/troubles.json: the lower its rank, the more it weighs. */",
         "class Rule(val id: String, val rank: Int, val level: Level, val title: Int, val text: Int, val technical: Int)",
         "", "val RULES = listOf(", *rows, ").associateBy { it.id }", ""])
    return files


def main():
    parser = argparse.ArgumentParser(prog="build-troubles", description=__doc__.splitlines()[0])
    parser.add_argument("--check", action="store_true", help="write nothing, only compare with the page")
    parser.add_argument("--strings", action="store_true", help="print the words of all rules for xgettext")
    args = parser.parse_args()
    if args.strings:
        everything = rules()["rules"]
        said = [w for rule in everything for w in words(rule)]
        said += [w for rule in everything for w in rule.get("app", {}).values()]
        for text in dict.fromkeys(filter(None, said)):
            print(f"gettext({json.dumps(text, ensure_ascii=False)});")
        return 0
    page = PAGE.read_text(encoding="utf-8")
    try:
        new, count = BLOCK.subn(lambda m: m[1] + block(), page)
        files = app_files()
    except SystemExit as stop:
        print(stop, file=sys.stderr)
        return 2
    if count != 1:
        print("build-troubles: error: web/index.html has no place for the rules", file=sys.stderr)
        return 2
    files[PAGE] = new
    stale = {path: text for path, text in files.items()
             if not path.exists() or path.read_text(encoding="utf-8") != text}
    if stale and args.check:
        names = ", ".join(str(path.relative_to(ROOT)) for path in stale)
        print(f"build-troubles: error: {names}: not the rules of core/troubles.json and po/de.po.\n"
              "Run “make page” and commit the result.", file=sys.stderr)
        return 1
    for path, text in stale.items():
        path.write_text(text, encoding="utf-8")
        print(f"{path.relative_to(ROOT)}: rules written")
    return 0


if __name__ == "__main__":
    sys.exit(main())
