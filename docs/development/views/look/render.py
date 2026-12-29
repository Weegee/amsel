#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Renders the variants of one common look and measures their contrast.

Usage: docs/development/views/look/render.py FONTS
FONTS holds AtkinsonHyperlegible-Regular.ttf and -Bold.ttf (SIL OFL 1.1, not in the repository).
Needs chromium (headless), ImageMagick, cwebp and Pillow. Design only: nothing here is built into
an app. Texts are those of the guest page, the Android app and the desktop program, in German.
Exit status 1 if a text is below 4.5:1 or a control below 3:1.
"""
import base64
import json
import pathlib
import re
import subprocess
import sys
import tempfile

from PIL import Image

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[3]
BOARD = (1576, 1612)

PINK, INK, RED = "#ff91af", "#1c1b1f", "#d92d20"

# The colours of each source, light and dark.
NEUTRAL = {  # the guest page's own greys
    "light": dict(bg="#ffffff", fg="#16181d", dim="#565b65", second="#eef0f3", on_second="#16181d",
                  line="#767b85", field="#ffffff", bar="#eef0f3"),
    "dark": dict(bg="#111318", fg="#f1f2f4", dim="#b4b9c4", second="#23262e", on_second="#f1f2f4",
                 line="#8b909b", field="#111318", bar="#23262e")}
BREEZE = {  # Plasma, as in src/theme.rs; outlines darker so that they reach 3:1
    "light": dict(bg="#eff0f1", fg="#232629", dim="#4d5257", second="#fcfcfc", on_second="#232629",
                  line="#74787c", field="#ffffff", bar="#dee0e2", primary="#3daee9",
                  on_primary="#15181a", primary_line="#1d6a94"),
    "dark": dict(bg="#202326", fg="#fcfcfc", dim="#bdc3c7", second="#292c30", on_second="#fcfcfc",
                 line="#7f8487", field="#141618", bar="#31363b", primary="#3daee9",
                 on_primary="#15181a", primary_line="#3daee9")}
MATERIAL = {  # Material You, as a green wallpaper would give it (an example, not Amsel's colour)
    "light": dict(bg="#f6fbf3", fg="#181d19", dim="#404942", second="#cfe9d6", on_second="#0a1f13",
                  line="#707971", field="#f6fbf3", bar="#f6fbf3", primary="#2b6a46",
                  on_primary="#ffffff", primary_line="#2b6a46"),
    "dark": dict(bg="#101511", fg="#dfe4dd", dim="#c0c9bf", second="#354b3e", on_second="#d0e8d6",
                 line="#8a938b", field="#101511", bar="#101511", primary="#93d5a9",
                 on_primary="#00391f", primary_line="#93d5a9")}
ROSE = {  # surfaces tinted after the logo
    "light": dict(bg="#fff5f7", fg=INK, dim="#5c4a50", second="#ffe0e8", on_second=INK,
                  line="#8a6b74", field="#ffffff", bar="#ffe0e8"),
    "dark": dict(bg="#1a1418", fg="#f5edf0", dim="#cdb9bf", second="#3a2830", on_second="#f5edf0",
                 line="#a98c94", field="#1a1418", bar="#2a1f25")}
# Pink as a fill only, with ink on it. On a light page it needs an ink outline to reach 3:1.
PINK_BUTTON = {"light": dict(primary=PINK, on_primary=INK, primary_line=INK),
               "dark": dict(primary=PINK, on_primary=INK, primary_line=PINK)}
OVER_PICTURE = dict(tool="#1b1d22d9", on_tool="#ffffff", chip="#1b1d22d9", on_chip="#ffffff",
                    frame="#ffffffb0")
PINK_CHIP = dict(chip=PINK, on_chip=INK)

TITLES = {"a": "A · Rosa überall", "b": "B · Rosa für den einen Knopf", "c": "C · Farben des Geräts"}


def colours(variant, theme, platform):
    system = {"guest": NEUTRAL, "android": MATERIAL, "pc": BREEZE}[platform][theme]
    values = dict(system, **OVER_PICTURE)
    if variant == "a":
        values.update(ROSE[theme], **PINK_BUTTON[theme], **PINK_CHIP, tool=PINK, on_tool=INK, frame=PINK)
    elif variant == "b":
        values.update(PINK_BUTTON[theme], **PINK_CHIP)
    elif platform == "guest":  # c: a browser has no system colour to take, so ink or white
        values.update(primary=system["fg"], on_primary=system["bg"], primary_line=system["fg"])
    else:  # c: the one button of the call takes the system colour too
        values.update(chip=system["primary"], on_chip=system["on_primary"])
    return values


def style_of(values):
    return ";".join(f"--{key.replace('_', '-')}:{value}" for key, value in values.items())


def icon(name):
    return f'<svg class="i"><use href="#i-{name}"/></svg>'


def button(text, kind="primary", width=""):
    return f'<div class="btn {kind}" style="{width}">{text}</div>'


def embedded(path, kind):
    """A file as a data: address: chromium does not load it from another folder."""
    return f"data:{kind};base64," + base64.b64encode(path.read_bytes()).decode()


def brand():
    logo = embedded(ROOT / "data/amsel.svg", "image/svg+xml")
    return f'<div class="brand"><img src="{logo}" alt=""><b>Amsel</b></div>'


def system_bar():
    return '<div class="status" data-skip><span>12:00</span><span>● ▲ ▮</span></div>'


def start(platform):
    if platform == "guest":
        return ('<div class="address" data-skip>example.org</div><div class="page">' + brand()
                + "<p>Du bist zu einem Videoanruf eingeladen.</p>"
                + '<p class="dim">Der Browser fragt gleich nach Kamera und Mikrofon. Die andere Seite '
                + "sieht und hört dich erst, wenn du beitrittst.</p>"
                + button("Vorschau starten") + "</div>")
    if platform == "android":
        return (system_bar() + '<div class="page">' + brand()
                + "<p>Erzeuge einen Link und schick ihn an eine Person.</p>"
                + button("Link erzeugen")
                + '<p class="dim gap">Oder füge einen Link ein, den du bekommen hast.</p>'
                + '<div class="field">Link</div>' + button("Link öffnen", "second")
                + '</div><div class="nav"></div>')
    return ('<div class="page">' + brand() + "<h2>Warte auf deinen Gast</h2>"
            + "<p>Schick diesen Link an eine Person. Er gilt 60 Minuten und für einen Anruf.</p>"
            + '<p class="dim">https://example.org/#…</p><div class="row">'
            + button("Link kopieren") + button("Abbrechen", "second") + "</div></div>")


def call(platform):
    tools = "".join(
        f'<div class="tool {extra}"><i>{icon(name)}</i><span>{text}</span></div>'
        for name, text, extra in [("mic", "Mikrofon", ""), ("camera", "Kamera", ""),
                                  ("more", "Mehr", ""), ("end", "Auflegen", "end")])
    top = f'<div class="top"><div class="chip">{icon("lock")}Prüfen</div><span>00:42</span></div>'
    bar = system_bar() if platform == "android" else ""
    nav = '<div class="nav over"></div>' if platform == "android" else ""
    return (f'<canvas class="other"></canvas><div class="shade up"></div><div class="shade"></div>{bar}{top}'
            f'<canvas class="self"></canvas><div class="tools">{tools}</div>{nav}')


def frame(variant, theme, platform, state):
    values = style_of(colours(variant, theme, platform))
    body = start(platform) if state == "start" else call(platform)
    if platform == "pc":
        bar = '<div class="title" data-skip><span>Amsel</span><span>–&emsp;□&emsp;×</span></div>'
        return f'<div class="app pc {state}" style="{values}">{bar}<div class="content">{body}</div></div>'
    return f'<div class="app phone {platform} {state}" style="{values}">{body}</div>'


CSS = """
* { box-sizing: border-box; margin: 0; padding: 0; }
body { width: %(w)dpx; height: %(h)dpx; overflow: hidden; font: 17px/1.35 AH, sans-serif; }
body.light { background: #c9ccd2; color: #16181d; }
body.dark { background: #3a3d44; color: #f1f2f4; }
body > svg { position: absolute; width: 0; height: 0; }
.board { display: grid; grid-template-columns: 360px 360px 760px; gap: 16px 24px; padding: 20px 24px; }
.board h1 { grid-column: 1 / -1; font-size: 34px; line-height: 44px; }
.board h3 { font-size: 24px; line-height: 30px; }
.app { position: relative; height: 720px; overflow: hidden; background: var(--bg); color: var(--fg); }
.phone { border-radius: 30px; }
.pc { height: 560px; align-self: center; border-radius: 8px; display: flex; flex-direction: column; }
.title { display: flex; justify-content: space-between; padding: 6px 14px; background: var(--bar); font-size: 15px; }
.content { position: relative; flex: 1; overflow: hidden; }
.status, .nav { position: absolute; left: 0; right: 0; z-index: 3; }
.status { top: 0; display: flex; justify-content: space-between; padding: 8px 24px; font-size: 14px; }
.call .status { color: #fff; }
.nav { bottom: 8px; margin: auto; width: 130px; height: 5px; border-radius: 3px; background: var(--fg); }
.nav.over { background: #fff; }
.address { margin: 14px 16px 0; padding: 8px 16px; border-radius: 999px; background: var(--bar); font-size: 15px;
  text-align: center; }
.page { position: absolute; inset: 0; display: flex; flex-direction: column; align-items: center;
  justify-content: center; gap: 14px; padding: 0 22px; text-align: center; }
.brand { display: flex; flex-direction: column; align-items: center; gap: 6px; margin-bottom: 12px; }
.brand img { width: 88px; height: 88px; }
.brand b { font-size: 28px; }
.pc .brand { flex-direction: row; gap: 12px; }
.pc .brand img { width: 56px; height: 56px; }
.pc .page p { max-width: 440px; }
h2 { font-size: 22px; }
.dim { color: var(--dim); font-size: 16px; }
.gap { margin-top: 26px; }
.row { display: flex; gap: 14px; margin-top: 8px; }
.btn, .field { min-height: 52px; display: flex; align-items: center; justify-content: center; padding: 8px 26px;
  border-radius: 999px; }
.page > .btn, .field { width: 100%%; }
.btn { font-weight: 700; font-size: 18px; border: 2px solid; }
.primary { background: var(--primary); color: var(--on-primary); border-color: var(--primary-line); }
.second { background: var(--second); color: var(--on-second); border-color: var(--line); }
.field { justify-content: flex-start; border: 1.5px solid var(--line); background: var(--field); color: var(--dim);
  border-radius: 14px; }
.pc .btn { min-height: 44px; font-size: 17px; }
.other, .self { position: absolute; }
.other { inset: 0; width: 100%%; height: 100%%; }
.shade { position: absolute; left: 0; right: 0; bottom: 0; height: 250px;
  background: linear-gradient(#0000, #0009 35%%, #000c); }
.shade.up { top: 0; bottom: auto; height: 150px; transform: scaleY(-1); }
.top { position: absolute; top: 44px; left: 16px; display: flex; align-items: center; gap: 12px; color: #fff;
  font-weight: 700; text-shadow: 0 0 4px #000, 0 0 2px #000; }
.pc .top { top: 16px; }
.chip { display: flex; align-items: center; gap: 7px; min-height: 48px; padding: 0 18px; border-radius: 999px;
  background: var(--chip); color: var(--on-chip); text-shadow: none; }
.i { width: 27px; height: 27px; fill: currentColor; }
.chip .i { width: 19px; height: 19px; }
.self { right: 16px; bottom: 134px; width: 100px; height: 134px; border-radius: 16px; border: 3px solid var(--frame); }
.pc .self { bottom: 20px; width: 170px; height: 112px; }
.tools { position: absolute; left: 0; right: 0; bottom: 30px; display: flex; justify-content: center; gap: 10px; }
.pc .tools { bottom: 20px; right: 70px; gap: 26px; }
.tool { display: flex; flex-direction: column; align-items: center; gap: 6px; width: 72px; color: #fff;
  font-weight: 700; font-size: 14px; text-shadow: 0 0 4px #000, 0 0 2px #000; }
.tool i { display: grid; place-items: center; width: 62px; height: 62px; border-radius: 50%%; background: var(--tool);
  color: var(--on-tool); text-shadow: none; }
.tool.end { margin-left: 12px; }
.tool.end i { background: %(red)s; color: #fff; }
.shapes { grid-template-columns: 760px 760px; }
.shapes .pc { height: 440px; }
.square .btn { border-radius: 5px; }
/* Second pass: only the backgrounds remain, to read what lies behind each text and sign. */
.bare .app, .bare .app * { color: transparent !important; text-shadow: none !important; }
.bare .app .i { visibility: hidden; }
"""

# Draws the two invented people, then lists every text and control with its place and colour.
SCRIPT = """
const drawn = (canvas, person) => {
  const box = canvas.getBoundingClientRect(), width = canvas.width = box.width, height = canvas.height = box.height;
  const c = canvas.getContext('2d');
  const shape = (colour, x, y, rx, ry) => { c.fillStyle = colour; c.beginPath(); c.ellipse(x, y, rx, ry, 0, 0, 7); c.fill(); };
  const u = Math.min(width, height * .75) / 100, x = width / 2, y = height * (width > height ? .42 : .44);
  c.fillStyle = person.wall; c.fillRect(0, 0, width, height);
  c.fillStyle = '#f4f8fd'; c.fillRect(width * .05, height * .08, width * .2, height * .42);
  c.fillStyle = '#6e4f36'; c.fillRect(width * .72, height * .16, width * .24, height * .02);
  shape(person.shirt, x, y + 76 * u, 46 * u, 40 * u);
  c.fillStyle = '#dca17d'; c.fillRect(x - 9 * u, y + 20 * u, 18 * u, 24 * u);
  shape(person.hair, x, y - 6 * u, 30 * u, 33 * u);
  shape('#eabb98', x, y + 4 * u, 23 * u, 29 * u);
  shape(person.hair, x, y - 21 * u, 24 * u, 10 * u);
  shape('#2a2220', x - 9 * u, y, 2.4 * u, 2 * u);
  shape('#2a2220', x + 9 * u, y, 2.4 * u, 2 * u);
  c.strokeStyle = '#a2473f'; c.lineWidth = 1.6 * u; c.beginPath();
  c.moveTo(x - 9 * u, y + 17 * u); c.quadraticCurveTo(x, y + 23 * u, x + 9 * u, y + 17 * u); c.stroke();
};
document.fonts.load('17px AH').then(() => document.fonts.load('bold 17px AH')).then(() => {
  document.querySelectorAll('.other').forEach(c => drawn(c, { wall: '#c5b6a4', shirt: '#2e7f78', hair: '#3a2618' }));
  document.querySelectorAll('.self').forEach(c => drawn(c, { wall: '#687585', shirt: '#33415f', hair: '#5a4939' }));
  const rect = r => [r.left, r.top, r.right, r.bottom].map(Math.round);
  const texts = [], controls = [], cut = [];
  document.querySelectorAll('.app').forEach(app => {
    const outer = app.getBoundingClientRect();
    const walk = document.createTreeWalker(app, NodeFilter.SHOW_TEXT);
    for (let node; (node = walk.nextNode());) {
      if (!node.data.trim() || node.parentElement.closest('[data-skip]')) continue;
      const range = document.createRange(); range.selectNodeContents(node);
      for (const r of range.getClientRects()) {
        texts.push({ rect: rect(r), colour: getComputedStyle(node.parentElement).color, text: node.data });
        if (r.left < outer.left || r.right > outer.right || r.top < outer.top || r.bottom > outer.bottom) cut.push(node.data);
      }
    }
    app.querySelectorAll('.i').forEach(sign => texts.push({ rect: rect(sign.getBoundingClientRect()),
      colour: getComputedStyle(sign).color, text: 'sign', sign: true }));
    app.querySelectorAll('.btn, .field').forEach(e => {
      const s = getComputedStyle(e);
      controls.push({ rect: rect(e.getBoundingClientRect()), fill: s.backgroundColor, line: s.borderTopColor,
        text: e.textContent });
      if (e.scrollWidth > e.clientWidth || e.scrollHeight > e.clientHeight) cut.push(e.textContent);
    });
  });
  const out = document.createElement('pre'); out.id = 'measured'; out.hidden = true;
  out.textContent = JSON.stringify({ texts, controls, cut, font: document.fonts.check('17px AH') });
  document.body.append(out);
});
"""


def page(fonts, theme, board, bare=False):
    symbols = "".join(re.findall(r'<symbol id="i-.*?</symbol>', (ROOT / "web/index.html").read_text()))
    faces = "".join(
        f"@font-face {{ font-family: AH; font-weight: {weight}; "
        f"src: url({embedded(fonts / f'AtkinsonHyperlegible-{name}.ttf', 'font/ttf')}); }}"
        for name, weight in [("Regular", 400), ("Bold", 700)])
    css = CSS % {"w": BOARD[0], "h": BOARD[1], "red": RED}
    return (f'<!doctype html><html lang="de"><meta charset="utf-8"><style>{faces}{css}</style>'
            f'<body class="{theme}{" bare" if bare else ""}"><svg hidden>{symbols}</svg>{board}'
            f"<script>{SCRIPT}</script></body></html>")


def variant_board(variant, theme):
    cells = "".join(
        frame(variant, theme, platform, state)
        for state in ("start", "call") for platform in ("guest", "android", "pc"))
    word = "hell" if theme == "light" else "dunkel"
    return (f'<div class="board"><h1>{TITLES[variant]} · {word}</h1>'
            f"<h3>Gastseite (Handy)</h3><h3>Android-App</h3><h3>PC-Fenster</h3>{cells}</div>")


def shapes_board(theme):
    round_ = frame("b", theme, "pc", "start")
    square = frame("b", theme, "pc", "start").replace('class="app pc', 'class="app square pc')
    word = "hell" if theme == "light" else "dunkel"
    return (f'<div class="board shapes"><h1>PC-Fenster: Form der Knöpfe · {word}</h1>'
            f"<h3>Rund wie auf dem Handy</h3><h3>Eckig wie in Plasma</h3>{round_}{square}</div>")


def chromium(work, html, size, *what):
    source = work / "page.html"
    source.write_text(html)
    # The window is taller than the page: headless chromium keeps a part of it for itself.
    return subprocess.run(
        ["nice", "-n", "15", "chromium", "--headless=new", "--disable-gpu", "--hide-scrollbars",
         f"--user-data-dir={work / 'profile'}", "--virtual-time-budget=4000",
         f"--window-size={size[0]},{size[1] + 200}", "--force-device-scale-factor=1", *what, source.as_uri()],
        check=True, capture_output=True, text=True, timeout=90).stdout


def parsed(colour):
    values = [float(v) for v in re.findall(r"[\d.]+", colour)]
    return values[:3], values[3] if len(values) > 3 else 1.0


def luminance(rgb):
    linear = [(c / 255) / 12.92 if c / 255 <= 0.04045 else ((c / 255 + 0.055) / 1.055) ** 2.4 for c in rgb]
    return 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2]


def ratio(one, two):
    high, low = sorted((luminance(one), luminance(two)), reverse=True)
    return (high + 0.05) / (low + 0.05)


def over(colour, behind):
    rgb, alpha = parsed(colour)
    return [a * alpha + b * (1 - alpha) for a, b in zip(rgb, behind)]


def measure(data, bare):
    """Lowest contrast of texts and signs, and of controls, against the pixels really behind them."""
    lowest = {"text": (99.0, ""), "control": (99.0, "")}
    for item in data["texts"]:
        left, top, right, bottom = item["rect"]
        if item.get("sign"):  # the middle of the sign, clear of the round edge of its button
            left, top, right, bottom = left + 4, top + 4, right - 4, bottom - 4
        behind = [colour for _, colour in bare.crop((left, top, right, bottom)).getcolors(100000)]
        worst = min(ratio(over(item["colour"], pixel), pixel) for pixel in behind)
        # A sign is a part of a control, so 3:1 holds for it.
        kind = "control" if item.get("sign") else "text"
        lowest[kind] = min(lowest[kind], (worst, item["text"]))
    for item in data["controls"]:
        left, top, right, bottom = item["rect"]
        x, y = (left + right) // 2, (top + bottom) // 2
        worst = min(
            max(ratio(over(item[edge], outside), outside) for edge in ("fill", "line"))
            for outside in (bare.getpixel(p) for p in [(x, top - 3), (x, bottom + 2), (left - 3, y), (right + 2, y)]))
        lowest["control"] = min(lowest["control"], (worst, item["text"]))
    return lowest


def render(fonts, work, name, theme, board, size):
    dom = chromium(work, page(fonts, theme, board), size, "--dump-dom")
    found = re.search(r'<pre id="measured"[^>]*>(.*?)</pre>', dom, re.S)
    data = json.loads(found[1].replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&"))
    if not data["font"] or data["cut"]:
        sys.exit(f"render.py: error: {name}: font missing or cut off: {data['cut']}")
    shots = {}
    for kind in ("shown", "bare"):
        png = work / f"{kind}.png"
        chromium(work, page(fonts, theme, board, kind == "bare"), size, f"--screenshot={png}")
        shots[kind] = Image.open(png).convert("RGB").crop((0, 0, *size))
    cropped = work / f"{name}.png"
    shots["shown"].save(cropped)
    subprocess.run(["nice", "-n", "15", "cwebp", "-quiet", "-lossless", "-z", "9", str(cropped),
                    "-o", str(HERE / f"{name}.webp")], check=True)
    return measure(data, shots["bare"])


def main():
    if len(sys.argv) != 2:
        print(__doc__, file=sys.stderr)
        sys.exit(2)
    fonts = pathlib.Path(sys.argv[1]).resolve()
    failed = False
    with tempfile.TemporaryDirectory() as folder:
        work = pathlib.Path(folder)
        jobs = [(f"variant-{v}-{theme}", theme, variant_board(v, theme), BOARD)
                for v in TITLES for theme in ("light", "dark")]
        jobs += [(f"pc-buttons-{theme}", theme, shapes_board(theme), (1592, 592)) for theme in ("light", "dark")]
        for name, theme, board, size in jobs:
            lowest = render(fonts, work, name, theme, board, size)
            (text, where_text), (control, where_control) = lowest["text"], lowest["control"]
            print(f"{name}: text {text:.2f}:1 ({where_text}), controls {control:.2f}:1 ({where_control})")
            failed |= text < 4.5 or control < 3
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
