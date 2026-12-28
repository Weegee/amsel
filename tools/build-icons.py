#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Draws the icons of the web app from data/amsel.svg, run after a change to it.

Needs Playwright with Chromium, see tests/Containerfile. Full squares without transparency:
the phone rounds the corners itself. Exit: 0 written, 1 an unexpected drawing.
"""

import pathlib
import sys

from playwright.sync_api import sync_playwright

ROOT = pathlib.Path(__file__).resolve().parent.parent
ICONS = {"apple-touch-icon.png": 180, "icon-192.png": 192, "icon-512.png": 512}


def main():
    drawing = (ROOT / "data/amsel.svg").read_text()
    if 'viewBox="18 18 72 72" width="48" height="48"' not in drawing or 'rx="16"' not in drawing:
        print("build-icons: error: data/amsel.svg does not look as expected", file=sys.stderr)
        return 1
    # Only the tile, with square corners.
    drawing = drawing.replace('rx="16"', 'rx="0"')
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch()
        for name, size in ICONS.items():
            page = browser.new_page(viewport={"width": size, "height": size})
            square = f'viewBox="21 21 66 66" width="{size}" height="{size}" style="display:block"'
            page.set_content('<body style="margin:0">'
                             + drawing.replace('viewBox="18 18 72 72" width="48" height="48"', square))
            page.screenshot(path=ROOT / "web" / name)
            page.close()
        browser.close()
    return 0


if __name__ == "__main__":
    sys.exit(main())
