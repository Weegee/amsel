#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Three ways to tell of an update in the Android app, each with its place in the settings.

Usage: python3 docs/development/views/update/render.py (needs Chromium, renders off screen).
Writes variant-a.png to variant-c.png and compare.png next to this file.
"""

import shutil
import subprocess
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
STYLE = """
body{margin:0;background:#888;font:17px sans-serif;color:#1a1b20;display:flex;gap:24px;padding:12px}
.phone{width:400px;height:800px;background:#faf8ff;box-sizing:border-box;padding:20px;display:flex;
 flex-direction:column;align-items:center;position:relative;overflow:hidden;text-align:center}
.logo{width:96px;height:96px;border-radius:48px;background:#ff91af;margin-top:8px}
h1{font-size:28px;margin:6px 0 8px}h2{font-size:17px;margin:20px 0 4px;align-self:flex-start}
.b{width:100%;box-sizing:border-box;border-radius:26px;padding:15px;font-weight:bold;margin-top:12px}
.main{background:#ff91af;border:1.5px solid #1c1b1f}.soft{background:#dfe2f9}
.field{width:100%;box-sizing:border-box;border:1px solid #757780;border-radius:12px;padding:15px;
 margin-top:12px;text-align:left}
.card{width:100%;box-sizing:border-box;background:#dfe2f9;border-radius:20px;padding:16px;text-align:left}
.card small,.left{display:block;font-size:15px;align-self:flex-start;text-align:left}
.bar{position:absolute;left:0;right:0;bottom:0;background:#dfe2f9;padding:16px 20px;text-align:left}
.row{display:flex;gap:8px}.link{text-decoration:underline;margin-top:24px}
"""
START = """<div class=logo></div><h1>Amsel</h1><div>Erzeuge einen Link und schick ihn einer Person.</div>
<div class="b main">Link erzeugen</div><div style="margin-top:28px">Oder füge einen Link ein, den du bekommen hast.</div>
<div class=field>Link</div><div class="b soft">Link öffnen</div><div class="b soft">Einstellungen</div>"""
SETTINGS = """<h2 style="margin-top:0">Gastseite</h2><div class=field>https://amsel-app.github.io/</div>
<div class="b main">Speichern</div><div class="b soft">Standard wiederherstellen</div>"""
FOOT = """<div class=row style="width:100%"><div class="b soft">Hilfe</div>
<div class="b soft">Wie läuft der Anruf</div></div>"""
TITLE, CLOSES = "Version 0.7.0 ist da", "Amsel schließt sich zum Aktualisieren kurz."
VARIANTS = {
    # A: a card above everything; the settings in a part of their own.
    "a": (f"""<div class=card><b>{TITLE}</b><small>{CLOSES}</small><div class="b main" style="text-align:center">
Aktualisieren</div><div class=b style="text-align:center">Später</div></div>{START}""",
          f"""{SETTINGS}<h2>Updates</h2><span class=left>☑ Beim Start nach Updates suchen</span>
<span class=left style="margin-top:12px">Amsel 0.6.0</span><div class="b soft">Jetzt suchen</div>{FOOT}"""),
    # B: a bar at the bottom, in reach of the thumb; the settings on top.
    "b": (f"""{START}<div class=bar><b>{TITLE}</b><br><small>{CLOSES}</small><div class=row>
<div class="b soft" style="text-align:center">Später</div><div class="b main" style="text-align:center">
Aktualisieren</div></div></div>""",
          f"""<h2 style="margin-top:0">Amsel 0.6.0</h2><span class=left>☑ Beim Start nach Updates suchen</span>
<div class="b soft">Jetzt suchen</div><div style="height:24px"></div>{SETTINGS}{FOOT}"""),
    # C: one line under the buttons; the settings at the very end.
    "c": (f"""{START}<div class=link>{TITLE} – <b>Aktualisieren</b></div>""",
          f"""{SETTINGS}{FOOT}<div style="height:24px"></div><span class=left>☑ Beim Start nach Updates suchen</span>
<div class=link style="margin-top:12px">Amsel 0.6.0 · Jetzt suchen</div>"""),
}


def shoot(name, body, width):
    with tempfile.TemporaryDirectory() as folder:
        page = Path(folder) / "page.html"
        page.write_text(f"<!doctype html><meta charset=utf-8><style>{STYLE}</style>{body}", encoding="utf-8")
        subprocess.run([shutil.which("chromium"), "--headless", "--hide-scrollbars", f"--user-data-dir={folder}/profile",
                        f"--window-size={width},824", f"--screenshot={HERE / name}.png", page.as_uri()],
                       check=True, capture_output=True, timeout=60)


def phones(pair):
    return "".join(f"<div class=phone>{inner}</div>" for inner in pair)


for letter, pair in VARIANTS.items():
    shoot(f"variant-{letter}", phones(pair), 848)
shoot("compare", "".join(f"<div class=phone>{start}</div>" for start, _ in VARIANTS.values()), 1272)
