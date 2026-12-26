#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Compares two measurements of tests/call.py --runs.

A difference counts only if it is larger than both standard deviations together.
Exit: 0 compared, 2 wrong usage or a file that cannot be read.
"""

import argparse
import json
import sys

# Every other number is better when it is lower.
HIGHER_IS_BETTER = {"fps_end", "height_end", "sound_pct"}


def load(path):
    try:
        with open(path, encoding="utf-8") as file:
            return json.load(file)["summary"]
    except (OSError, ValueError, KeyError) as error:
        print(f"compare: error: cannot read {path}: {error}", file=sys.stderr)
        sys.exit(2)


def main():
    parser = argparse.ArgumentParser(prog="compare", description=__doc__.splitlines()[0])
    parser.add_argument("old", metavar="OLD.json", help="the measurement before")
    parser.add_argument("new", metavar="NEW.json", help="the measurement after")
    args = parser.parse_args()
    old, new = load(args.old), load(args.new)
    print(f"{'measure':<26} {'old':>18} {'new':>18} {'change':>8}  verdict")
    for name in [n for n in old if n in new]:
        a, b = old[name], new[name]
        difference = b["mean"] - a["mean"]
        verdict = "same"
        if abs(difference) > a["sd"] + b["sd"]:
            verdict = "better" if (difference > 0) == (name in HIGHER_IS_BETTER) else "worse"
        change = f"{difference / a['mean'] * 100:+.1f} %" if a["mean"] else "-"
        cells = [f"{v['mean']:.1f} ±{v['sd']:.1f}" for v in (a, b)]
        print(f"{name:<26} {cells[0]:>18} {cells[1]:>18} {change:>8}  {verdict}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
