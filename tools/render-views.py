#!/usr/bin/env python3
"""Renders the guest page and its drafts and measures them.

Usage: tools/render-views.py [--check]
Without --check the pictures in docs/development/views/guest-page/ are written anew, those of the
real page as built-*. Both ways
measure every state: size of text and buttons, contrast, nothing wider than the screen, also with
text twice as large. Exit status 1 if anything is too small, too faint or cut off.
"""
import pathlib
import sys

from playwright.sync_api import sync_playwright

VIEWS = pathlib.Path(__file__).resolve().parent.parent / "docs/development/views/guest-page"
STATES = ["ready", "connecting", "call", "interrupted", "blocked", "ended", "details"]
PHONE, DESKTOP = {"width": 390, "height": 844}, {"width": 1280, "height": 800}
SMALL = {"width": 320, "height": 568}
PAGE = VIEWS.parents[3] / "web/index.html"
# A made-up link with documentation addresses, as in tests/test_page.py.
LINK = "AwABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4fERERERERERERERERERERERERERERERERERERERERERGcQATAAAIBBiABDbgAAAAAAAAAAAAAAAE"
# How each state of the real page comes about, with the test picture of Chromium and no other side.
CALL = """media = await capture(); pc = { code: '123 456', stream: media.clone(), close() {}, worker: { terminate() {} } };
  technical = async () => ({ height_in: 720, fps_in: 30, kbit_in: 1430, rtt_ms: 24, loss_in: 0.004, path: 'internet-v4' });
  $('self').srcObject = media; show(); established();"""
BUILT = {
    "start": "", "ready": "await preview();",
    "connecting": "await preview(); say(T.connecting); view('connecting');",
    "call": CALL, "muted": CALL + "toggleSound(); await toggleCamera();",
    "interrupted": CALL + "broken = true; status();", "details": CALL + "more(true); await readValues();",
    "blocked": "end(`${T.blocked} ${T.blockedApple}`, true);", "ended": "end(T.ended);",
    "outdated": "say(T.outdated); view('over');",
}

MEASURE = """() => {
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
  for (const e of document.querySelectorAll('p, dt, dd, button')) {
    if (!e.checkVisibility()) continue;
    const style = getComputedStyle(e), box = e.getBoundingClientRect(), name = e.textContent.slice(0, 30);
    if (parseFloat(style.fontSize) < 17) faults.push(`text under 17 px: ${name}`);
    if (e.tagName === 'BUTTON' && (box.width < 44 || box.height < 44)) faults.push(`target under 44 px: ${name}`);
    const [a, b] = [light(style.color), light(behind(e))].sort((x, y) => y - x);
    if ((a + 0.05) / (b + 0.05) < 4.5) faults.push(`contrast under 4.5: ${name}`);
    if (box.left < 0 || box.right > innerWidth + 0.5 || e.scrollWidth > e.clientWidth + 1) faults.push(`cut off: ${name}`);
  }
  if (document.documentElement.scrollWidth > innerWidth) faults.push('wider than the screen');
  return faults;
}"""


def built(browser, write):
    """The real page: every state in both languages and colours, small and large, also with large text."""
    faults = []
    for scheme in ["light", "dark"]:
        for size, scale in [(PHONE, 100), (SMALL, 100), (PHONE, 200), (DESKTOP, 100)]:
            for lang in ["de", "en"]:
                context = browser.new_context(viewport=size, color_scheme=scheme, locale=lang)
                for state, steps in BUILT.items():
                    page = context.new_page()
                    page.goto(f"{PAGE.as_uri()}#{LINK}")
                    page.evaluate(f"async () => {{ document.documentElement.style.fontSize = '{scale}%'; {steps} }}")
                    page.wait_for_timeout(60)
                    faults += [f"built {state} {lang} {scheme} {size['width']} {scale} %: {f}"
                               for f in page.evaluate(MEASURE)]
                    # All states on the phone in light colours; the call and its panel also otherwise.
                    usual = scheme == "light" and size is PHONE
                    other = state in ("call", "details") and (scheme == "light" or size is PHONE)
                    if write and lang == "de" and scale == 100 and (usual or other):
                        kind = {390: "phone", 320: "small", 1280: "desktop"}[size["width"]]
                        page.screenshot(path=VIEWS / f"built-{state}-{kind}-{scheme}.png", full_page=True)
                    page.close()
                context.close()
    return faults


def main(arguments):
    if arguments not in ([], ["--check"]):
        print(__doc__.split("\n\n")[1], file=sys.stderr)
        return 2
    faults = []
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(args=["--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream",
                                                   "--autoplay-policy=no-user-gesture-required"])
        faults += built(browser, not arguments)
        for scheme in ["light", "dark"]:
            for size in [PHONE, DESKTOP]:
                page = browser.new_page(viewport=size, color_scheme=scheme)
                for variant in ["a", "b"]:
                    for state in STATES + (["code"] if variant == "b" else []):
                        for lang, scale in [("de", 100), ("en", 100), ("de", 200)]:
                            page.goto(f"{(VIEWS / f'{variant}.html').as_uri()}?state={state}&lang={lang}")
                            page.add_style_tag(content=f"html {{ font-size: {scale}%; }}")
                            faults += [f"{variant} {state} {lang} {scheme} {size['width']} {scale} %: {f}"
                                       for f in page.evaluate(MEASURE)]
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
