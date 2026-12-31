#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Compares the colours of the Android app with docs/development/design.md and measures their contrast.

Usage: tools/app-colours.py --check
       tools/app-colours.py --table    prints the table of contrasts for design.md
Text needs 4.5 : 1 against what lies behind it, outlines and symbols 3 : 1 (WCAG 2.2).
Exit: 0 all well, 1 a colour or a contrast is wrong, 2 usage.
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
RES = ROOT / "android/app/src/main/res"
DESIGN = ROOT / "docs/development/design.md"
NAMES = ("page", "card", "line", "chip", "ink", "soft", "action", "red", "good", "warn", "bad")

# What stands on what, and how far it has to differ.
TEXTS = [(text, ground, 4.5) for text in ("ink", "soft", "action", "red") for ground in ("page", "card")]
TEXTS += [("ink", "chip", 4.5)] + [(text, "card", 4.5) for text in ("good", "warn", "bad")]
# The edge of a field and of a switch which is off, the knob on both kinds of switch.
SHAPES = [("soft", "chip", 3), ("card", "action", 3)]
# These two are the same in every mode; a letter on its circle is white.
FIXED = [("text of the pink button", "#1c1b1f", "#ff91af", 4.5)]


def colours(path, tag="color"):
    text = re.sub(r"<!--.*?-->", "", path.read_text(encoding="utf-8"), flags=re.S)
    return dict(re.findall(rf'<{tag} name="(\w+)">(#[0-9a-f]{{6}})</{tag}>', text))


def light(colour):
    parts = [int(colour[i:i + 2], 16) / 255 for i in (1, 3, 5)]
    parts = [p / 12.92 if p <= 0.04045 else ((p + 0.055) / 1.055) ** 2.4 for p in parts]
    return 0.2126 * parts[0] + 0.7152 * parts[1] + 0.0722 * parts[2] + 0.05


def contrast(one, other):
    one, other = light(one), light(other)
    return max(one, other) / min(one, other)


def modes():
    """The colours of each mode, by name, as the app lays them over each other."""
    day, black = colours(RES / "values/colors.xml"), colours(RES / "values-night/colors.xml")
    grey = colours(RES / "values/styles.xml", "item")
    return {"Light": day, "Pure black": black, "Dark": black | grey}, day


def main():
    if sys.argv[1:] not in (["--check"], ["--table"]):
        print(__doc__, file=sys.stderr)
        return 2
    found, day = modes()
    wrong, rows = [], []
    for text, ground, least in TEXTS + SHAPES:
        ratios = [contrast(mode[text], mode[ground]) for mode in found.values()]
        rows.append(f"| {text} on {ground} | " + " | ".join(f"{r:.2f}" for r in ratios) + f" | {least} |")
        wrong += [f"{mode}: {text} on {ground} has only {ratio:.2f} : 1, needs {least}"
                  for mode, ratio in zip(found, ratios) if ratio < least]
    for name, text, ground, least in FIXED + [(k, "#ffffff", v, 4.5) for k, v in day.items() if k.startswith("avatar")]:
        ratio = contrast(text, ground)
        rows.append(f"| {name} | " + " | ".join([f"{ratio:.2f}"] * 3) + f" | {least} |")
        if ratio < least:
            wrong.append(f"{name} has only {ratio:.2f} : 1, needs {least}")
    if sys.argv[1] == "--table":
        print("| Pair | Light | Pure black | Dark | At least |\n|---|---|---|---|---|")
        print("\n".join(rows))
        return 0
    written = DESIGN.read_text(encoding="utf-8")
    for name in NAMES:
        row = f"| `{name}` | " + " | ".join(f"`{mode[name]}`" for mode in found.values()) + " |"
        if row not in written:
            wrong.append(f"docs/development/design.md lacks this row: {row}")
    wrong += [f"docs/development/design.md lacks this row: {row}" for row in rows if row not in written]
    for line in wrong:
        print(f"FAIL     app-colours: {line}", file=sys.stderr)
    if not wrong:
        print(f"PASS     app-colours: {len(rows)} pairs in 3 modes, all as in design.md")
    return bool(wrong)


if __name__ == "__main__":
    sys.exit(main())
