#!/usr/bin/env python3
"""Renders the guest page and its drafts and measures them.

Usage: tools/render-views.py [--check]
Without --check the pictures are written anew: the two drafts in docs/development/views/guest-page/,
the real page in docs/development/views/page/. Both ways measure every state: size of text and
buttons, contrast, nothing cut off or covered, also with text twice as large. Exit status 1 if
anything is too small, too faint or cut off.
"""
import concurrent.futures
import os
import pathlib
import sys

from playwright.sync_api import sync_playwright

VIEWS = pathlib.Path(__file__).resolve().parent.parent / "docs/development/views/guest-page"
STATES = ["ready", "connecting", "call", "interrupted", "blocked", "ended", "details"]
PHONE, DESKTOP = {"width": 390, "height": 844}, {"width": 1280, "height": 800}
SMALL = {"width": 320, "height": 568}
PAGE = VIEWS.parents[3] / "web/index.html"
BUILT_VIEWS = VIEWS.parent / "page"
# Pictures are not kept for every width: the phone in both colours, the narrow one and the computer in light.
# A made-up link with documentation addresses, as in tests/test_page.py.
LINK = "BAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4fEREREREREREREREREREREREREREREREREREREREREREEwAACAZxABiABDbgAAAAAAAAAAAAAAAGcQQ"
# How each state of the real page comes about, with drawn people for camera and other side.
SCENE = """
  const drawn = (width, height, person) => {
    const canvas = Object.assign(document.createElement('canvas'), { width, height });
    const c = canvas.getContext('2d');
    const shape = (colour, x, y, rx, ry) => {
      c.fillStyle = colour; c.beginPath(); c.ellipse(x, y, rx, ry, 0, 0, 7); c.fill();
    };
    const paint = () => {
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
    paint();
    setInterval(paint, 100);
    return canvas.captureStream(10);
  };
  const OTHER = { wall: '#c5b6a4', shirt: '#2e7f78', hair: '#3a2618' };
  window.drawn = drawn;
  window.other = (width, height) => drawn(width, height, OTHER);
  navigator.mediaDevices.getUserMedia = async wanted => {
    const tracks = wanted.video
      ? drawn(720, 960, { wall: '#687585', shirt: '#33415f', hair: '#5a4939' }).getVideoTracks() : [];
    if (wanted.audio) tracks.push(...new AudioContext().createMediaStreamDestination().stream.getAudioTracks());
    return new MediaStream(tracks);
  };
  navigator.mediaDevices.enumerateDevices = async () =>
    ['user', 'environment'].map(deviceId => ({ kind: 'videoinput', deviceId, label: deviceId }));
"""


def call(width, height):
    return f"""await preview();
      technical = async () => ({{ height_in: 720, fps_in: 30, kbit_in: 1430, rtt_ms: 24, loss_in: 0.004, path: 'internet-v4',
        kbit_out: 1500, height_out: 720, fps_out: 30, limited_by: 'none', lately: {{ loss: 0.004, gaps: 0.01 }} }});
      pc = {{ code: '123 456', stream: other({width}, {height}), close() {{}}, worker: {{ terminate() {{}} }}, confirmed: true,
        senders: [{{ replaceTrack() {{}} }}, {{ replaceTrack() {{}} }}] }};
      show(); established(); answered(); since = performance.now() - 761000; tick();"""


def waiting(width, height):
    """The same call before the other side has answered."""
    steps = call(width, height).split(" since = ")[0].replace(" answered();", "")
    return steps.replace("show();", "view('connecting'); show();")


QUIET = "await new Promise(done => setTimeout(done, 300)); document.body.classList.add('quiet');"
# A minute of the doctor in one moment.
JUDGED = "for (let s = 0; s < 60; s++) { const real = performance.now(); performance.now = () => real + 1000; examine(); }"
ADVANCED = """$('mode').value = 'advanced'; showMode();
  const longest = Object.keys(T.do).reduce((a, b) => T.do[b].length > T.do[a].length ? b : a);
  for (let n = 0; n < 2; n++) timeline.push({ at: performance.now(), trouble: 'loss', step: 'try', do: longest });
  showSteps($('liveSteps'), 2);
  for (const n of [900, 1400, 1350, 1420, 700, 760, 1200]) showValues({ ...await technical(), kbit_in: n, rtt_ms: n / 10 });"""
BUILT = {
    "start": "", "ready": "await preview();", "tour": "await preview(); nextStep();",
    "connecting": "await preview(); say(T.connecting); view('connecting');",
    "waiting": waiting(720, 1280), "waiting-muted": waiting(720, 1280) + "toggleSound();",
    "waiting-card": waiting(720, 1280) + "sign({ microphone: 'stopped' }); " + JUDGED,
    "call": call(1280, 720), "muted": call(720, 1280) + "toggleSound();",
    "quiet": call(720, 1280) + QUIET, "quiet-muted": call(720, 1280) + "toggleSound();" + QUIET,
    "explain": call(720, 1280) + "describe($('mute'));", "camera-off": call(720, 1280) + "await toggleCamera();",
    "details": call(1280, 720) + "more(true); await readValues();",
    "help": call(720, 1280) + "more(true); showPage('help');", "check-code": call(720, 1280) + "more(true, 'code');",
    "settings": "history.pushState({ more: true }, ''); more(true);",
    "settings-end": "history.pushState({ more: true }, ''); more(true); $('panel').scrollTop = 9999;",
    "details-end": call(720, 1280) + "more(true); await readValues(); $('panel').scrollTop = 9999;",
    "over-link": "end(T.ended); $('link').hidden = $('open').hidden = false;",
    "parts": call(720, 1280) + "signs.limited_by = 'network'; sign({ camera: 'gone' }); " + "examine(); more(true); await readValues(); $('parts').parentElement.open = true; $('parts').scrollIntoView();",
    "card": call(720, 1280) + "sign({ microphone: 'stopped' }); " + JUDGED,
    "card-camera": call(1280, 720) + "sign({ camera: 'blocked' }); " + JUDGED,
    "advanced": call(720, 1280) + ADVANCED, "advanced-card": call(720, 1280) + ADVANCED + "sign({ camera: 'black' }); " + JUDGED,
    "report": call(720, 1280) + "sign({ camera: 'busy' }); " + JUDGED + "$('cardNot').click();",
    "interrupted": call(720, 1280) + "broken = true; status();",
    "blocked": "end(`${halted('devices', 'blocked')}\\n\\n${T.blockedApple}`, true);", "ended": "end(T.ended);",
    "outdated": "say(halted('page', 'outdated')); view('over');",
}

# Nothing may cover a button or lie outside the screen without a way to scroll there.
COVERED = """() => {
  const faults = [], seen = e => e.checkVisibility({ visibilityProperty: true, opacityProperty: true });
  if (document.querySelector('dialog[open]') || document.body.classList.contains('quiet')) return faults;
  const boxes = [...document.querySelectorAll('#tools button, .pill, #tip, #state:not(.sr), #top, #card:not([hidden]) :is(h2, p, button), #live:not([hidden]) :is(h2, li), #unsolved')].filter(seen)
    .map(e => {
      // The values scroll in their card, so only what shows of them can cover anything.
      const r = e.getBoundingClientRect(), live = e.closest('#live')?.getBoundingClientRect();
      return [e.id || e.textContent.slice(0, 30), !live ? r : { left: r.left, right: r.right,
        top: Math.max(r.top, live.top), bottom: Math.min(r.bottom, live.bottom) }];
    }).filter(([, r]) => r.bottom > r.top);
  const live = document.getElementById('live'), style = getComputedStyle(live);
  if (seen(live) && live.scrollHeight > live.clientHeight + 1 && (style.overflowY !== 'auto' || style.pointerEvents === 'none'))
    faults.push('the values cannot be scrolled');
  const pip = document.getElementById('pip');
  if (document.body.dataset.view === 'call' && seen(pip)) boxes.push(['pip', pip.getBoundingClientRect()]);
  // The card of values is not to reach the buttons either, between its lines as little as with them.
  if (seen(live)) {
    const a = live.getBoundingClientRect();
    for (const button of [...document.querySelectorAll('#tools button')].filter(seen)) {
      const b = button.getBoundingClientRect();
      if (a.left < b.right - 1 && b.left < a.right - 1 && a.top < b.bottom - 1 && b.top < a.bottom - 1)
        faults.push(`covers: the card of values and ${button.id}`);
    }
  }
  const explaining = !document.getElementById('explain').hidden;
  boxes.forEach(([name, a], i) => {
    if (a.top < 0 || a.left < 0 || a.right > innerWidth + .5) faults.push(`outside the screen: ${name}`);
    for (const [other, b] of boxes.slice(i + 1)) {
      if (a.left < b.right - 1 && b.left < a.right - 1 && a.top < b.bottom - 1 && b.top < a.bottom - 1) {
        faults.push(`covers: ${name} and ${other}`);
      }
    }
  });
  if (explaining && document.getElementById('explain').getBoundingClientRect().top < 0) faults.push('explanation cut off');
  return faults;
}"""

MEASURE = """([smallest, least, whole]) => {
  const faults = [];
  const light = c => {
    const [r, g, b] = c.match(/[\\d.]+/g).slice(0, 3).map(v => v / 255)
      .map(v => v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  };
  const behind = e => {
    for (; e; e = e.parentElement) {
      const c = getComputedStyle(e).backgroundColor;
      if (c !== 'rgba(0, 0, 0, 0)') return c;
    }
    return matchMedia('(prefers-color-scheme: dark)').matches ? 'rgb(0, 0, 0)' : 'rgb(255, 255, 255)';
  };
  // A control which carries its state in its shape: three to one against what is around it.
  for (const e of document.querySelectorAll('.switch, .field')) {
    if (!e.checkVisibility({ visibilityProperty: true })) continue;
    const [a, b] = [light(getComputedStyle(e).borderColor), light(behind(e.parentElement))].sort((x, y) => y - x);
    if ((a + 0.05) / (b + 0.05) < 3) faults.push(`outline under 3: ${e.id}`);
  }
  // At most one rose button, and no colour of text but those of the style sheet.
  const rose = [...document.querySelectorAll('dialog[open]')].at(-1) ?? document;
  const main = [...rose.querySelectorAll('button')].filter(e => e.checkVisibility({ visibilityProperty: true, opacityProperty: true })
    && getComputedStyle(e).backgroundColor === 'rgb(255, 145, 175)');
  if (main.length > 1) faults.push(`${main.length} rose buttons: ${main.map(e => e.id)}`);
  for (const e of document.querySelectorAll('p, dt, dd, button, h1, h2, h3, label, summary, select, small, #tools span, #contactList .name')) {
    if (!e.checkVisibility({ visibilityProperty: true, opacityProperty: true }) || e.matches('.sr')) continue;
    const style = getComputedStyle(e), box = e.getBoundingClientRect(), name = e.textContent.slice(0, 30);
    if (parseFloat(style.fontSize) < smallest) faults.push(`text under ${smallest} px: ${name}`);
    if (/^(BUTTON|SUMMARY|SELECT)$/.test(e.tagName) && (box.width < least || box.height < least)) faults.push(`target under ${least} px: ${name}`);
    const [a, b] = [light(style.color), light(behind(e))].sort((x, y) => y - x);
    if ((a + 0.05) / (b + 0.05) < 4.5) faults.push(`contrast under 4.5: ${name}`);
    if (box.left < 0 || box.right > innerWidth + 0.5 || e.scrollWidth > e.clientWidth + 1) faults.push(`cut off: ${name}`);
    // A word on a control stays in one piece, however large the text is.
    const texts = e.closest('#reportShown') ? [] : [...e.childNodes].filter(node => node.nodeType === 3);
    if (whole && e.matches('#tools span, button, h1, h2, h3, label, summary, small, dt, .name, .row *'))
      for (const text of [...texts, ...[...e.querySelectorAll(':scope > span')].map(span => span.firstChild).filter(node => node?.nodeType === 3)])
        for (const word of text.data.matchAll(/\\S+/g)) {
          const range = document.createRange();
          range.setStart(text, word.index);
          range.setEnd(text, word.index + word[0].length);
          if (range.getClientRects().length > 1) faults.push(`word broken: ${word[0]}`);
        }
  }
  if (document.documentElement.scrollWidth > innerWidth) faults.push('wider than the screen');
  return faults;
}"""


SQUEEZED = """() => {
  const live = document.getElementById('live');
  return live.checkVisibility({ visibilityProperty: true }) && live.clientHeight < Math.min(48, live.scrollHeight)
    ? ['the card of values is a cut strip'] : [];
}"""


# A phone widens its page for what does not fit, so nothing seems to stick out; a dialog higher than the
# screen allows begins above it, out of reach.
FITS = """width => [...(innerWidth > width ? ['wider than the screen'] : []),
  ...[...document.querySelectorAll('dialog[open]')].filter(d => d.getBoundingClientRect().top < -0.5)
    .map(d => `begins above the screen: ${d.id}`)]"""


# Sample contacts in place of the object which pairing will bring, see docs/development/planned.md.
BOOK = """window.amselContacts = {
  list: async () => [
    { id: 'a', name: 'Anna', last: { time: new Date().setHours(14, 2) / 1000, incoming: true } },
    { id: 'b', name: 'Ben', last: null }, { id: 'c', name: 'Carla', last: null }],
  scan: () => new Promise(() => {}),
};"""
# The way from the start of the app to the list, once its rows are there.
LIST = "$('contactsOpen').click(); await new Promise(done => setTimeout(done, 100)); "
# The views of the contacts, opened without a link.
CONTACTS = {
    "home": "", "contacts": LIST, "contact": LIST + "$('contactList').querySelector('button').click();",
    "contact-edit": LIST + "$('contactList').querySelector('button').click(); $('edit').click();",
    "contact-remove": LIST + "$('contactList').querySelector('button').click(); $('remove').click();",
    "contacts-none": "book.list = async () => []; " + LIST, "app-link": "$('linkOpen').click();",
    "add": LIST + "openAdd();", "incoming": "showIncoming({ name: 'Anna', words: '', text: T.isCalling });",
    # The one step of the introduction which the list has, and the steps of the backup.
    "contacts-step": LIST,
    "backup-other": LIST + "showBackup('other'); $('backupWrong').textContent = T.backupForeign;",
    "backup-save": LIST + "showBackup('save');  $('backupWrong').textContent = T.passwordShort;",
    "backup-ready": LIST + "showBackup('ready'); ",
    "backup-open": LIST + "showBackup('open'); $('fileName').textContent = 'amsel-contacts-2026-12-30.txt'; ",
    "backup-replace": LIST + "showBackup('replace'); $('replaceText').textContent = T.replaceAsk.replace('{names}', 'Anna, Ben');",
}


def built(write):
    """The real page: every state in both languages and colours, small and large, also with large text."""
    if write:
        BUILT_VIEWS.mkdir(exist_ok=True)
        for old in BUILT_VIEWS.glob("*.png"):
            old.unlink()
    views = [(scheme, size, scale, lang)
             for scheme in ["light", "dark"]
             for size, scale in [(PHONE, 100), (SMALL, 100), (PHONE, 200), (SMALL, 200), (DESKTOP, 100)]
             for lang in ["de", "en"]]
    # Most of the time goes into waiting for the page, so the views wait side by side, each in a browser of
    # its own, JOBS of them at once.
    with concurrent.futures.ProcessPoolExecutor(int(os.environ.get("JOBS", 4))) as pool:
        return [fault for faults in pool.map(one_view, *zip(*views), [write] * len(views)) for fault in faults]


def launch(playwright):
    return playwright.chromium.launch(args=["--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream",
                                            "--autoplay-policy=no-user-gesture-required",
                                            # The page takes its font from the file beside it.
                                            "--allow-file-access-from-files"])


def one_view(scheme, size, scale, lang, write):
    faults = []
    with sync_playwright() as playwright:
        browser = launch(playwright)
        context = browser.new_context(viewport=size, color_scheme=scheme, locale=lang,
                                      has_touch=size != DESKTOP, is_mobile=size != DESKTOP)
        context.add_init_script(SCENE)
        # "link": the page opened without a link and without contacts.
        for state, steps in {**BUILT, "link": "", **CONTACTS}.items():
            page = context.new_page()
            if state in CONTACTS:
                page.add_init_script(BOOK)
                page.add_init_script("localStorage.setItem('amsel-tour-contacts', '1');" if state != "contacts-step"
                                     else "localStorage.removeItem('amsel-tour-contacts');")
            page.goto(PAGE.as_uri() + ("" if state == "link" or state in CONTACTS else f"#{LINK}"))
            page.evaluate("seen => seen ? localStorage.setItem('amsel-tour', '1') : localStorage.clear()",
                          state != "tour")
            page.evaluate(f"async () => {{ document.documentElement.style.fontSize = '{scale}%'; {steps} }}")
            page.wait_for_timeout(1300 if state in ("call", "details") else 400)
            # Without its font the page would be measured with other widths than a guest sees.
            if not page.evaluate("async () => { await document.fonts.ready; "
                                 "return [...document.fonts].some(font => font.status === 'loaded'); }"):
                faults.append(f"built {state} {lang} {scheme} {size['width']} {scale} %: the font did not load")
            # A state which shows another screen would be measured in vain.
            if state.startswith("waiting") and not page.evaluate(
                    "card => document.body.dataset.view === 'connecting' && !document.getElementById('card').hidden === card",
                    state == "waiting-card"):
                faults.append(f"built {state} {lang} {scheme} {size['width']} {scale} %: not the waiting screen")
            faults += [f"built {state} {lang} {scheme} {size['width']} {scale} %: {f}"
                       for f in page.evaluate(MEASURE, [12, 48, True]) + page.evaluate(COVERED) + page.evaluate(FITS, size["width"])]
            # German at the usual text size: everything in light colours, three states also in dark.
            wanted = scheme == "light" or size == PHONE and state in ("start", "ready", "details", "settings", *CONTACTS)
            if write and lang == "de" and scale == 100 and wanted:
                name = f"{state}-{size['width']}{'' if scheme == 'light' else '-dark'}.png"
                page.screenshot(path=BUILT_VIEWS / name)
            # Turned on its side, a small phone may leave the values no room: then they are gone, not cut.
            if state == "advanced" and size == SMALL:
                page.set_viewport_size({"width": size["height"], "height": size["width"]})
                page.wait_for_timeout(400)
                faults += [f"built {state} {lang} {scheme} landscape {scale} %: {f}" for f in page.evaluate(SQUEEZED)]
                page.set_viewport_size(size)
            if state == "details":
                # The pictures show the list closed; its values are only measured when it is open.
                page.evaluate("document.querySelector('#panel details').open = true")
                faults += [f"built values {lang} {scheme} {size['width']} {scale} %: {f}"
                           for f in page.evaluate(MEASURE, [12, 48, True])]
            page.close()
        context.close()
        browser.close()
    return faults


def main(arguments):
    if arguments not in ([], ["--check"]):
        print(__doc__.split("\n\n")[1], file=sys.stderr)
        return 2
    faults = []
    # Before the browser of the drafts starts: the pool forks this process.
    faults += built(not arguments)
    with sync_playwright() as playwright:
        browser = launch(playwright)
        for scheme in ["light", "dark"]:
            for size in [PHONE, DESKTOP]:
                page = browser.new_page(viewport=size, color_scheme=scheme)
                for variant in ["a", "b"]:
                    for state in STATES + (["code"] if variant == "b" else []):
                        for lang, scale in [("de", 100), ("en", 100), ("de", 200)]:
                            page.goto(f"{(VIEWS / f'{variant}.html').as_uri()}?state={state}&lang={lang}")
                            page.add_style_tag(content=f"html {{ font-size: {scale}%; }}")
                            faults += [f"{variant} {state} {lang} {scheme} {size['width']} {scale} %: {f}"
                                       for f in page.evaluate(MEASURE, [17, 44, False])]
                        # All states on the phone in light colours; the two main ones also otherwise.
                        usual = scheme == "light" and size is PHONE
                        other = state in ("ready", "call") and (scheme == "light" or size is PHONE)
                        if not arguments and (usual or other):
                            page.goto(f"{(VIEWS / f'{variant}.html').as_uri()}?state={state}")
                            kind = "desktop" if size is DESKTOP else f"phone-{scheme}"
                            page.screenshot(path=VIEWS / f"{variant}-{state}-{kind}.png")
                page.close()
        browser.close()
    for fault in faults:
        print(fault)
    print(f"{'FAIL' if faults else 'PASS'}: {len(faults)} faults")
    return 1 if faults else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
