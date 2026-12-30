#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Renders the two variants of the note at the old address of the guest page (web/moved/).

Run: tests/box.sh offline python3 docs/development/views/moved/render.py
"""

import pathlib

from playwright.sync_api import sync_playwright

HERE = pathlib.Path(__file__).resolve().parent
STYLE = """<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<style>
body { margin: 0; min-height: 100vh; box-sizing: border-box; padding: 32px 20px 24px; background: #111318; color: #f1f2f4;
  font: 17px/1.45 -apple-system, Inter, "Noto Sans", sans-serif; display: flex; flex-direction: column; gap: 20px; }
h1 { font-size: 26px; margin: 0; }
p, ol { margin: 0; }
ol { padding-left: 1.3em; }
li + li { margin-top: 12px; }
.card { background: #23262e; border-radius: 16px; padding: 16px; }
.dim { color: #b4b9c4; }
.end { margin-top: auto; }
a.main { display: block; text-align: center; background: #a9ccff; color: #06213f; font-weight: 600;
  border-radius: 999px; padding: 16px; text-decoration: none; }
summary { padding: 14px 16px; background: #23262e; border-radius: 16px; }
details > ol { margin-top: 16px; }
</style>
"""
TITLE = "<h1>Amsel ist umgezogen</h1><p>Neue Adresse: <b>amsel-app.github.io</b></p>"
STEPS = """<ol><li>Öffne die neue Seite in Safari.</li><li>Leg sie auf den Home-Bildschirm.</li>
<li>Füg Anna und Ben dort neu als Kontakte hinzu.</li><li>Lösche dann das alte Symbol.</li></ol>"""
BUTTON = '<a class="main" href="#">Weiter zur neuen Adresse</a>'
VARIANTS = {
    # Everything on one page, in the order it is done.
    "a": f"""{TITLE}<div class="card"><p>Das kommt nicht mit:</p>
<p class="dim">Kontakte Anna und Ben, deine Einstellungen. Anrufe über diese Kontakte kommen nicht mehr an.</p></div>
{STEPS}<div class="end">{BUTTON}</div>""",
    # The call first: one sentence, one button, the steps folded away.
    "b": f"""{TITLE}<p class="dim">Kontakte (Anna, Ben) und Einstellungen kommen nicht mit.</p>
{BUTTON}<details class="end"><summary>So richtest du Amsel neu ein</summary>{STEPS}</details>""",
}


def main():
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch()
        page = browser.new_page(viewport={"width": 390, "height": 720}, color_scheme="dark")
        for name, body in VARIANTS.items():
            page.set_content(STYLE + body)
            page.screenshot(path=HERE / f"variant-{name}.png")
        pictures = "".join(f'<figure><figcaption>{n.upper()}</figcaption><img src="data:image/png;base64,'
                           f'{__import__("base64").b64encode((HERE / f"variant-{n}.png").read_bytes()).decode()}">'
                           "</figure>" for n in VARIANTS)
        page.set_viewport_size({"width": 840, "height": 790})
        page.set_content("<style>body{display:flex;gap:20px;margin:20px;font:20px sans-serif}"
                         f"figure{{margin:0}}img{{width:390px}}</style>{pictures}")
        page.screenshot(path=HERE / "compare.png")
        browser.close()


if __name__ == "__main__":
    main()
