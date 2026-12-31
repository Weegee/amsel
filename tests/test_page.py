#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Checks that the guest page and core/src/link.rs agree byte for byte.

Needs Playwright with Chromium, see tests/Containerfile. Exit: 0 all passed, 1 a failure,
3 nothing failed but the browser could not run.
"""

import base64
import functools
import http.server
import json
import pathlib
import sys
import threading

from playwright.sync_api import Error, sync_playwright

import nostr

ROOT = pathlib.Path(__file__).resolve().parent.parent
# The same values are in the tests of core/src/link.rs.
FRAGMENT = "BAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4fEREREREREREREREREREREREREREREREREREREREREREEwAACAZxABiABDbgAAAAAAAAAAAAAAAGcQQ"
WITH_TURN = "BAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4fEREREREREREREREREREREREREREREREREREREREREREEwAACAZxABiABDbgAAAAAAAAAAAAAAAGcQQcVdHVybi5leGFtcGxlLm9yZzozNDc4CjE3MDAwODY0MDAFc2hvcnQEwAACAsNQ"
# Made up by the test link; in two parts, since it only looks like a key.
ICE_PWD = "bu4PdA0J2Pk9" + "jFpdigLbpFaJ"
UFRAG = "amsel4rjL7VNHVpkp3j6XzbbDC3F47syw4GZiPJrTSKOj/4VfHKb+CBKW0gYIrLFSVJCO8kjMjtP6Qyzz0MI73OxBOZEw6wjoKb7UOfNnducJM85iXG3GA"
TOPIC = "b0ea8590bba88e0911499f513eecc673"
MET = "5ZmHg8EFn7WyaNFt7zYqBEhT_HnFafShKs2U87Mfp_Gw9QNFzt5p-XomYPXZsKKfte5Lkw2dO2bN7z54HsB-hfsE"
# The link with the marker of the meeting place, whose kind is 8.
WITH_PLACE = base64.urlsafe_b64encode(base64.urlsafe_b64decode(FRAGMENT + "==") + b"\x08").decode().rstrip("=")
INCOMPLETE = "This link is incomplete. Copy it again in full."
FRAMED = "Open this link in its own tab to join."
# From before the secret had 256 bits, and from before the labels of the keys changed.
OLD_FRAGMENT = "AQ" + 73 * "A"
SECOND_FRAGMENT = "Ag" + 73 * "A"
THIRD_FRAGMENT = "Aw" + 100 * "A"
OLD = "This link comes from an older version of Amsel. Ask for a new link."
OUTDATED = "This browser cannot encrypt the call from end to end."
PASTE = "Paste the link you were sent."
# What the page may load from beside itself, for the home screen and a start without network.
BESIDE = ("", "sw.js", "manifest.webmanifest", "apple-touch-icon.png", "icon-192.png", "icon-512.png",
          "atkinson-400.woff", "atkinson-700.woff")

PACK = """async ([fragment]) => {
  const keys = await deriveKeys(readLink(fragment));
  return packOffer({fingerprint: Array(32).fill(0x22), opus: 111, h264: 108, rtx: 109, mid: 4, twcc: 3,
    ssrcs: [1001, 1002, 1003], ufrag: 'abcd', password: 'abcdefghijklmnopqrstuvwx',
    local: {ip: '192.0.2.7', port: 50000}}, keys);
}"""

VECTORS = """async ([vectors, agreement]) => {
  const hex = text => Uint8Array.from(text.match(/../g) ?? [], x => parseInt(x, 16));
  const text = bytes => Array.from(bytes, b => b.toString(16).padStart(2, '0')).join('');
  const found = { generate: 0, decapsulate: 0, browser: null };
  for (const t of vectors.generate) {
    const kem = await bundledKem(hex(t.d + t.z));
    found.generate += text(kem.key) === t.ek && text(kem.secret()) === t.dk;
  }
  for (const t of vectors.decapsulate) {
    const kem = await bundledKem(new Uint8Array(64));
    kem.secret().set(hex(t.dk));
    found.decapsulate += text(await kem.open(hex(t.c))) === t.k;
  }
  try {
    found.browser = 0;
    for (const t of vectors.generate) {
      const key = await crypto.subtle.importKey('raw-seed', hex(t.d + t.z), 'ML-KEM-768', true, ['decapsulateBits']);
      const jwk = await crypto.subtle.exportKey('jwk', key);
      found.browser += text(Uint8Array.from(atob(jwk.pub.replace(/-/g, '+').replace(/_/g, '/')), c => c.charCodeAt(0))) === t.ek;
    }
  } catch (error) { found.browser = error.name; }
  // RFC 8448, section 4: the resumed handshake with SHA-256.
  const rfc = await schedule('SHA-256', 32).secrets(
    hex('4ecd0eb6ec3b4d87f5d6028f922ca4c5851a277fd41311c9e62d2c9492e1c4f3'),
    hex('f44194756ff9ec9d25180635d66ea6824c6ab3bf179977be37f723570e7ccb2e'));
  found.schedule = [text(rfc.handshake), text(rfc.master)];

  // The agreement the program has worked out from the same numbers.
  const given = Object.fromEntries(Object.entries(agreement.given).map(([k, v]) => [k, hex(v)]));
  const kem = await bundledKem(hex(vectors.generate[0].d + vectors.generate[0].z));
  // A private X25519 key as PKCS #8 (RFC 8410, section 7).
  const privateKey = await crypto.subtle.importKey('pkcs8',
    concat(hex('302e020100300506032b656e04220420'), given.guest_x25519), { name: 'X25519' }, true, ['deriveBits']);
  const { x } = await crypto.subtle.exportKey('jwk', privateKey);
  const publicKey = await crypto.subtle.importKey('jwk', { kty: 'OKP', crv: 'X25519', x }, { name: 'X25519' }, true, []);
  const hello = await makeHello(kem, { privateKey, publicKey }, given.guest_nonce);
  const sha384 = async data => text(new Uint8Array(await crypto.subtle.digest('SHA-384', data)));
  const host = await crypto.subtle.importKey('pkcs8',
    concat(hex('302e020100300506032b656e04220420'), given.host_x25519), { name: 'X25519' }, true, ['deriveBits']);
  const hostKey = (await crypto.subtle.exportKey('jwk', host)).x;
  const answer = concat([2, VERSION], given.ciphertext, Uint8Array.from(atob(hostKey.replace(/-/g, '+').replace(/_/g, '/')),
    c => c.charCodeAt(0)), given.host_nonce, hex(agreement.expected.answer_finished));
  const prints = [given.host_print, given.guest_print];
  const wrong = async (data, psk, told) => {
    const again = { ...hello, kem: { open: async () => given.kem_shared } };
    return finishHello(again, data, psk, told).then(() => 'accepted', error => error.message);
  };
  found.refused = [];
  for (const at of [0, 1, 2, 1089, 1090, 1121, 1122, 1153, 1154, 1201]) {
    const changed = answer.slice();
    changed[at] ^= 1;
    // A changed ciphertext gives another secret, which this stand-in for ML-KEM cannot show; the transcript does.
    found.refused.push(await wrong(changed, given.psk, prints));
  }
  found.refused.push(await wrong(answer, new Uint8Array(32), prints), await wrong(answer, given.psk, [prints[1], prints[0]]),
    await wrong(hello.message, given.psk, prints), await wrong(answer.slice(1), given.psk, prints));

  const agreed = await finishHello(hello, answer, given.psk, prints);
  globalThis.testing = {};
  frames();
  const { seal, open, sealPicture, openPicture, pass, lanes, count } = testing;
  const lane = kid => ({ ...agreed.lanes[kid], next: 0, seen: new Set() });
  const contact = async ({ exported }, card) => {
    const [guest, host, root] = await Promise.all(['guest contact', 'host contact', 'contact root'].map(exported));
    const key = await crypto.subtle.importKey('raw', guest, 'AES-GCM', false, ['encrypt']);
    const sealed = await crypto.subtle.encrypt({ name: 'AES-GCM', iv: new Uint8Array(12) }, key, card);
    return { guest_contact: text(guest), host_contact: text(host), contact_root: text(root),
      sealed_card: text(new Uint8Array(sealed)) };
  };
  found.agreement = {
    hello_sha384: await sha384(hello.message), answer_sha384: await sha384(answer), done: text(agreed.done),
    code: agreed.code, sealed_sound: text(await seal(lane(0), [], given.sound)),
    sealed_picture: text(await sealPicture(lane(3), given.picture)), sealed_part: text(await seal(lane(4), [], given.sound)),
    guest_state: text(await agreed.exported('guest state')), host_state: text(await agreed.exported('host state')),
    ...await contact(agreed, given.sound),
  };

  // Frames: every one comes back, and nothing changed, repeated or mirrored is accepted.
  const fails = work => work.then(() => false, () => true);
  const out = lane(1), back = lane(1);
  found.back = 0;
  for (let n = 0; n < 300; n++) {
    const picture = concat(given.picture, Uint8Array.from({ length: n }, (_, i) => i * 7 % 5));
    found.back += text(await openPicture(back, await sealPicture(out, picture))) === text(picture);
  }
  const sealed = await sealPicture(lane(1), given.picture);
  const slice = sealed.length - (await seal(lane(1), [], given.picture)).length;
  found.changed = 0;
  let tried = 0;
  for (let at = slice; at < sealed.length; at++, tried++) {
    const changed = sealed.slice();
    changed[at] ^= 0x40;
    found.changed += await fails(openPicture(lane(1), changed));
  }
  found.changed = found.changed === tried && tried > 50;
  const sound = lane(0), heard = lane(0), packets = [];
  for (let n = 0; n < 400; n++) packets.push(await seal(sound, [], Uint8Array.of(n >> 8, n & 255)));
  await open(heard, [], packets[2]);
  await open(heard, [], packets[0]);
  found.repeated = await fails(open(heard, [], packets[2])) && await fails(open(heard, [], packets[0]));
  await open(heard, [], packets[200]);
  found.repeated &&= await fails(open(heard, [], packets[72])) && !await fails(open(heard, [], packets[73]));
  found.mirrored = await fails(open(lane(2), [], packets[5]))
    && await fails(open({ ...lane(2), kid: 0 }, [], packets[5]));
  // The browser puts a picture together twice when its packets were sent again: dropped, and counted apart
  // from a forged picture, an old one and repeated sound.
  [lanes[0], lanes[1]] = [lane(0), lane(1)];
  const into = async (data, video) => {
    const passed = await pass({ data: data.slice().buffer }, { kid: video ? 1 : 0, video, out: false });
    return [passed !== null, count.opened, count.repeated, count.refused].join(' ');
  };
  const pictures = [], sender = lane(1);
  for (let n = 0; n < 130; n++) pictures.push(await sealPicture(sender, given.picture));
  const forged = pictures[0].slice();
  forged[forged.length - 2] ^= 0x40;
  found.counted = [await into(pictures[0], true), await into(pictures[0], true), await into(forged, true),
    await into(pictures[129], true), await into(pictures[0], true),
    await into(packets[0], false), await into(packets[0], false)];
  // The page itself keeps no way to look into its worker.
  delete globalThis.testing;
  return found;
}"""

failed = []


def check(ok, text):
    print(f"{'PASS' if ok else 'FAIL'}  {text}", flush=True)
    if not ok:
        failed.append(text)


class Quiet(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *args):
        pass


# A camera and microphone which fail as named, or give sound only for NoCamera.
BROKEN = """(() => {
  navigator.mediaDevices.getUserMedia = async wanted => {
    const name = '%s';
    if (name !== 'NoCamera') throw new DOMException('text of the browser', name);
    if (wanted.video) throw new DOMException('text of the browser', 'NotFoundError');
    const audio = new AudioContext(), sound = audio.createMediaStreamDestination();
    return sound.stream;
  };
})()"""

ERRORS = {
    "NotAllowedError": "Camera and microphone are blocked. Tap “Try again” and allow them.",
    "NotFoundError": "No microphone was found. Connect one and try again.",
    "OverconstrainedError": "No microphone was found. Connect one and try again.",
    "NotReadableError": "Another app is using the camera or microphone. Close it and try again.",
    "AbortError": "Another app is using the camera or microphone. Close it and try again.",
    "SecurityError": "Something went wrong. Try again.",
}


def says(page, text):
    """Whether the status line comes to read `text`."""
    try:
        page.locator("#state", has_text=text).wait_for(timeout=5000)
        return True
    except Error:
        return False


def messages(context, url):
    """A new link in an open tab, a damaged link, every error text and a guest without a camera."""
    page = context.new_page()
    page.goto(url)
    page.evaluate("f => { location.hash = f; }", FRAGMENT)
    try:
        page.locator("#preview:visible").wait_for(timeout=5000)
        ok = True
    except Error:
        ok = False
    check(ok, "a link pasted into the open tab is read")
    for tail in (".", ",)", "%20", ">…"):
        page = context.new_page()
        page.goto(f"{url}#{FRAGMENT}{tail}")
        check(page.is_visible("#preview"), f"a link with “{tail}” behind it is read")
    page = context.new_page()
    page.goto(f"{url}#{FRAGMENT[:30]}.{FRAGMENT[30:]}")
    check(page.is_hidden("#preview"), "a link damaged in the middle stays refused")
    page = context.new_page()
    page.add_init_script("""navigator.mediaDevices.getUserMedia = wanted => { window.asked = wanted; return new Promise(() => {}); };""")
    page.goto(f"{url}#{FRAGMENT}")
    page.wait_for_timeout(500)
    before = page.evaluate("window.asked")
    page.click("#preview")
    check(before is None and page.evaluate("!!window.asked"), "the camera is asked for only after a tap")
    check(page.evaluate("Object.values(window.asked.audio).join()") == "true,true,true",
          "the browser's echo and noise removal and level control are asked for")
    page = context.new_page()
    page.goto(f"{url}#{FRAGMENT}")
    page.evaluate("window.before = true")
    page.evaluate("window.dispatchEvent(new PageTransitionEvent('pageshow', {persisted: true}))")
    page.wait_for_timeout(1000)
    check(page.evaluate("window.before") is None, "back from the browser's cache the page loads anew")
    for name, text in ERRORS.items():
        page = context.new_page()
        page.add_init_script(BROKEN % name)
        page.goto(f"{url}#{FRAGMENT}")
        page.click("#preview")
        ok = says(page, text) and page.is_visible("#retry") and page.is_hidden("#preview")
        check(ok, f"{name}: the page names the cause and offers another try")
    page = context.new_page()
    page.add_init_script(BROKEN % "NoCamera")
    page.goto(f"{url}#{FRAGMENT}")
    page.click("#preview")
    check(says(page, "No camera was found.") and page.is_visible("#join"), "without a camera the page offers sound only")
    page.click("#join")
    page.wait_for_timeout(1000)
    offer = page.evaluate("readOffer(pc.localDescription.sdp).ssrcs.map(n => n > 0)")
    check(offer[:2] == [True, True], "without a camera the offer still has a video channel")
    page = context.new_page()
    page.add_init_script("delete window.RTCRtpScriptTransform")
    page.goto(f"{url}#{FRAGMENT}")
    check(says(page, OUTDATED) and page.is_hidden("#preview"), "a browser which cannot encrypt frames is refused")
    page = context.new_page()
    page.add_init_script("""const make = crypto.subtle.generateKey.bind(crypto.subtle);
      crypto.subtle.generateKey = (wanted, ...rest) => wanted.name === 'X25519'
        ? Promise.reject(new DOMException('text of the browser', 'NotSupportedError')) : make(wanted, ...rest);
      navigator.mediaDevices.getUserMedia = async () => { window.asked = true; };""")
    page.goto(f"{url}#{FRAGMENT}")
    page.click("#preview")
    check(says(page, OUTDATED) and page.is_hidden("#retry") and not page.evaluate("window.asked"),
          "a browser without X25519 is refused before it asks for the camera")
    page = context.new_page()
    page.add_init_script("Object.defineProperty(Navigator.prototype, 'mediaDevices', {get: () => undefined})")
    page.goto(f"{url}#{FRAGMENT}")
    check(says(page, "Open the link in Safari or Chrome.") and page.is_hidden("#preview"),
          "a browser without camera access is named")
    texts = page.evaluate("TEXTS")
    same = texts["en"].keys() == texts["de"].keys()
    check(same and not any("Error" in t for t in [*texts["en"].values(), *texts["de"].values()]),
          "both languages have the same texts, none names an error class")


# The page is never connected here: a drawn picture stands for the other side, the buttons are real.
FAKE_CALL = """() => {
  const canvas = Object.assign(document.createElement('canvas'), { width: 640, height: 360 });
  const paint = () => canvas.getContext('2d').fillRect(0, 0, 640, 360);
  paint();
  setInterval(paint, 100);
  technical = async () => null;
  join = async () => {
    say(T.connecting);
    view('connecting');
    pc = { code: '123 456', stream: canvas.captureStream(10), close() {}, worker: { terminate() {} } };
    show();
    established();
    answered();
  };
}"""
SEEN_TOUR = "try { localStorage.setItem('amsel-tour', '1'); localStorage.setItem('amsel-tour-contacts', '1'); } catch {}"
QUIET = "document.body.classList.contains('quiet')"
SOUND = "media.getAudioTracks()[0].enabled"
VIEW = "document.body.dataset.view"


def comes(page, expression, timeout=2000):
    """Polls the page; its policy forbids the eval which `wait_for_function` needs."""
    for _ in range(timeout // 100):
        if page.evaluate(expression):
            return True
        page.wait_for_timeout(100)
    return bool(page.evaluate(expression))


def centre(page, selector):
    box = page.locator(selector).bounding_box()
    return box["x"] + box["width"] / 2, box["y"] + box["height"] / 2


def hold(page, selector):
    page.mouse.move(*centre(page, selector))
    page.mouse.down()
    page.wait_for_timeout(800)
    page.mouse.up()


def away(page):
    """The pointer leaves the buttons and nothing keeps the focus, as when nobody touches anything."""
    page.mouse.move(5, 300)
    page.evaluate("document.activeElement.blur()")


def in_call(context, url):
    page = context.new_page()
    page.goto(f"{url}#{FRAGMENT}")
    page.click("#preview")
    page.locator("#join:visible").wait_for()
    page.evaluate(FAKE_CALL)
    page.click("#join")
    comes(page, "document.body.dataset.picture === 'live'", 5000)
    return page


def call_view(browser, url):
    """Buttons which go and come back, holding, mute, keyboard, “More” and Back in a running call."""
    context = browser.new_context(locale="en-US", viewport={"width": 390, "height": 844}, has_touch=True)
    context.add_init_script(SEEN_TOUR)
    page = in_call(context, url)
    away(page)
    page.wait_for_timeout(3000)
    early = page.evaluate(QUIET)
    check(not early and comes(page, QUIET, 2500), "after four seconds without a touch the buttons go")
    page.wait_for_timeout(300)
    check(page.evaluate("getComputedStyle(document.getElementById('stack')).opacity") == "0",
          "nothing of the buttons is left to see")
    where = centre(page, "#mute")
    page.touchscreen.tap(*where)
    check(not page.evaluate(QUIET) and page.evaluate(SOUND),
          "a tap where a button was only brings the buttons back")
    page.touchscreen.tap(*where)
    check(not page.evaluate(SOUND), "the next tap switches the microphone off")
    check(page.text_content("#mute") == "Muted" and "Your microphone is off." in page.text_content("#state"),
          "button and line say that the microphone is off")
    away(page)
    comes(page, QUIET, 6000)
    check(page.is_visible("#mutedSign"), "with the buttons gone a small sign says that the microphone is off")
    page.mouse.move(10, 300)
    check(not page.evaluate(QUIET) and page.is_hidden("#mutedSign"), "the pointer brings the buttons back")
    page.click("#mute")

    hold(page, "#mute")
    check(page.is_visible("#explain") and "Turns your sound off" in page.text_content("#explain")
          and page.evaluate(SOUND), "holding a symbol explains it and switches nothing")
    page.wait_for_timeout(4500)
    check(not page.evaluate(QUIET), "the buttons stay while an explanation is open")
    page.mouse.click(10, 300)
    check(page.is_hidden("#explain"), "a tap elsewhere closes the explanation")
    hold(page, "#leave")
    check(page.evaluate(VIEW) == "call" and "Ends the call." in page.text_content("#explain"),
          "holding “Hang up” explains it and does not hang up")
    page.keyboard.press("Escape")
    check(page.is_hidden("#explain"), "Escape closes the explanation")
    check(page.get_attribute("#camera", "title") == "Turns your picture off and on again.",
          "a computer shows the explanation under the pointer")

    away(page)
    comes(page, QUIET, 6000)
    page.keyboard.press("Tab")
    check(not page.evaluate(QUIET), "a key brings the buttons back")
    for _ in range(8):
        if page.evaluate("document.activeElement.id") == "mute":
            break
        page.keyboard.press("Tab")
    page.mouse.move(5, 300)
    page.wait_for_timeout(5000)
    check(page.evaluate("document.activeElement.id") == "mute" and not page.evaluate(QUIET),
          "the buttons stay while one has the keyboard")
    page.keyboard.press("Space")
    check(not page.evaluate(SOUND), "Space switches the focused button")
    page.keyboard.press("Enter")
    check(page.evaluate(SOUND), "Enter switches it back")
    page.focus("#pip")
    page.keyboard.press("ArrowUp")
    page.keyboard.press("ArrowLeft")
    check(page.get_attribute("#pip", "data-corner") == "tl", "the arrow keys move the own picture")
    start, end = centre(page, "#pip"), (370, 500)
    page.mouse.move(*start)
    page.mouse.down()
    page.mouse.move(*end, steps=5)
    page.mouse.up()
    check(page.get_attribute("#pip", "data-corner") == "br", "dragging moves the own picture into a corner")

    check(page.is_visible("#backdrop"), "bars around the other picture are filled with it")
    check(page.evaluate("getComputedStyle(document.getElementById('remote')).objectFit") == "contain",
          "a picture of another shape stays whole")
    page.set_viewport_size({"width": 640, "height": 360})
    check(comes(page, "document.getElementById('backdrop').hidden"), "without bars nothing is filled in")
    page.set_viewport_size({"width": 640, "height": 400})
    check(comes(page, "document.getElementById('backdrop').hidden"
                      " && getComputedStyle(document.getElementById('remote')).objectFit === 'cover'"),
          "a picture that nearly fits fills the window")
    page.set_viewport_size({"width": 390, "height": 844})

    page.mouse.move(10, 300)
    hint_and_check(page)
    swap_pictures(page)
    page.click("#more")
    page.wait_for_timeout(4500)
    check(page.is_visible("#panel") and not page.evaluate(QUIET), "“More” opens and stays")
    check(page.is_hidden("#switch") == (page.evaluate("document.body.classList.contains('onecamera')")),
          "the camera can be changed only where there are two")
    page.keyboard.press("Escape")
    check(comes(page, "!history.state?.more") and page.is_hidden("#panel"), "Escape closes “More”")
    page.click("#more")
    page.click("#always")
    page.click("#close")
    away(page)
    page.wait_for_timeout(5000)
    check(not page.evaluate(QUIET), "“Always show the buttons” keeps them")
    page.click("#more")
    page.click("#always")
    page.go_back()
    check(comes(page, "!document.getElementById('panel').open") and page.evaluate(VIEW) == "call",
          "Back closes “More” and the call goes on")

    page.go_back()
    check(comes(page, "document.getElementById('state').textContent.includes('The call goes on.')")
          and page.evaluate(VIEW) == "call", "Back during the call asks to use “Hang up” and keeps the call")
    page.keyboard.press("Shift")
    check(comes(page, "history.state?.call === true") and page.text_content("#state") == "Connected.",
          "after a key the call goes on as before")
    page.go_back()
    check(comes(page, "document.getElementById('state').textContent.includes('The call goes on.')")
          and page.evaluate(VIEW) == "call", "Back is caught again after that")
    page.mouse.click(10, 300)

    page.click("#more")
    page.click("#again")
    check(page.is_visible("#tour") and page.is_hidden("#panel") and page.text_content("#tourStep") == "1 of 3",
          "“More” shows the introduction again")
    page.click("#tourNext")
    page.click("#tourNext")
    page.click("#tourNext")
    check(comes(page, "history.state?.call === true") and page.is_hidden("#tour") and page.evaluate(VIEW) == "call",
          "after it the call is as before")

    page.evaluate("document.getElementById('remote').srcObject = null")
    comes(page, "document.body.dataset.picture === ''")
    away(page)
    page.wait_for_timeout(5000)
    check(not page.evaluate(QUIET), "without a picture of the other side the buttons stay")
    page.mouse.move(10, 300)
    page.click("#leave")
    check(page.evaluate(VIEW) == "over" and page.evaluate("media.getTracks().every(t => t.readyState === 'ended')"),
          "“Hang up” ends the call and frees camera and microphone")
    context.close()


def hint_and_check(page):
    """The word next to the lock, the check code behind it, the help, and the hint as the buttons go."""
    shown = "getComputedStyle(document.getElementById('peek')).visibility"
    check(page.text_content("#check") == "Check" and page.is_visible("#check"), "“Check” stands next to the lock")
    page.click("#lock")
    check(page.is_visible("#code") and page.text_content("#code") == "123 456" and page.is_hidden("#always")
          and page.text_content("#panelTitle") == "Check code", "a tap on the lock shows the check code alone")
    page.click("#checked")
    check(comes(page, "!history.state?.more") and page.is_hidden("#panel") and page.is_hidden("#check"),
          "after “Checked” the word is gone")
    page.click("#more")
    page.click("#helpOpen")
    check(page.is_visible("#help") and page.is_hidden("#always") and page.locator("#help h3").count() == 11
          and page.evaluate(VIEW) == "call", "“Help” opens during the call")
    page.click("#pageBack")
    check(page.is_visible("#always") and page.is_hidden("#help") and page.is_hidden("#pageBack"), "“Back” leads to “More” again")
    page.click("#codeOpen")
    check(page.is_visible("#checked") and page.is_visible("#pageBack") and page.is_hidden("#always"), "the row of the check code opens it")
    page.click("#pageBack")
    page.click("#close")
    comes(page, "!history.state?.more")
    for wanted in (True, False):
        if not wanted:
            page.mouse.move(10, 300)
            page.click("#more")
            page.click("#peekOn")
            page.click("#close")
        away(page)
        comes(page, QUIET, 6000)
        page.wait_for_timeout(600)
        check(page.evaluate(shown) == ("visible" if wanted else "hidden"),
              "a hint says how to get the buttons back" if wanted else "the hint can be switched off")
        if wanted:
            check(comes(page, f"{shown} === 'hidden'", 5000), "the hint goes again")
        page.mouse.move(10, 300)


def swap_pictures(page):
    """A tap on the small picture exchanges the two; the camera sign stays within reach."""
    width = "document.getElementById('{}').getBoundingClientRect().width"
    # The test has one camera only, so the sign is shown by hand and counts instead of changing it.
    page.evaluate("""() => {
      document.body.classList.remove('onecamera');
      const turn = document.getElementById('turn');
      window.turned = 0;
      window.turnCamera = turn.onclick;
      turn.onclick = () => window.turned++;
    }""")

    def turns():
        before = page.evaluate("window.turned")
        page.mouse.move(14, 300)
        page.mouse.click(*centre(page, "#turn"))
        return page.evaluate("window.turned") == before + 1

    check(turns(), "the camera sign on the small picture can be tapped")
    page.mouse.move(12, 300)
    page.mouse.click(*centre(page, "#pip"))
    check(page.evaluate(width.format("pip")) == 390 and page.evaluate(width.format("remote")) < 200,
          "a tap on the own picture makes it large")
    check(turns() and page.evaluate(width.format("pip")) == 390, "the camera sign can be tapped on the large one too")
    # Where the small picture stands in the corner of the sign, the sign takes the other side.
    page.focus("#remote")
    page.keyboard.press("ArrowUp")
    check(turns(), "and with the small picture in the upper corner")
    page.keyboard.press("ArrowDown")
    page.mouse.click(*centre(page, "#remote"))
    check(page.evaluate(width.format("remote")) == 390 and page.evaluate(width.format("pip")) < 200,
          "a tap on the small picture exchanges them back")
    page.evaluate("""() => {
      document.body.classList.add('onecamera');
      document.getElementById('turn').onclick = window.turnCamera;
    }""")


def preview_view(browser, url):
    """The introduction at the first time, and camera and microphone switched before joining."""
    context = browser.new_context(locale="en-US", viewport={"width": 320, "height": 568})
    page = context.new_page()
    page.goto(f"{url}#{FRAGMENT}")
    page.click("#preview")
    page.locator("#tour:visible").wait_for()
    check(page.text_content("#tourStep") == "1 of 3", "the first preview starts with the introduction")
    page.click("#tourNext")
    check(page.text_content("#tourStep") == "2 of 3", "“Next” goes on")
    page.go_back()
    check(comes(page, "document.getElementById('tourStep').textContent === '1 of 3'"),
          "Back goes one step back in it")
    page.click("#tourNext")
    page.click("#tourNext")
    check(page.text_content("#tourNext") == "Done", "it has three steps")
    page.click("#tourNext")
    check(page.is_hidden("#tour") and comes(page, "history.state === null"), "“Done” closes it")
    page.reload()
    page.click("#preview")
    page.locator("#join:visible").wait_for()
    page.wait_for_timeout(300)
    check(page.is_hidden("#tour"), "the introduction comes only once")
    check(page.text_content("#state") == "This is how the other side sees you." and page.is_visible("#tip"),
          "the preview says what it shows and how to get explanations")
    hold(page, "#camera")
    check(page.is_visible("#explain") and page.evaluate("media.getVideoTracks().length") == 1,
          "holding a symbol of the preview switches nothing")
    page.click("#camera")
    check(comes(page, "media.getVideoTracks().length === 0") and page.text_content("#camera") == "Camera off"
          and "Your camera is off." in page.text_content("#state"), "the camera can be switched off before joining")
    page.click("#mute")
    page.evaluate(FAKE_CALL)
    page.click("#join")
    check(comes(page, f"{VIEW} === 'call'") and not page.evaluate(SOUND)
          and page.evaluate("media.getVideoTracks().length") == 0 and page.text_content("#mute") == "Muted",
          "who joins with camera and microphone off stays so")
    page.go_back()
    check(page.evaluate(VIEW) == "call", "Back does not hang up")
    context.close()


def encryption(page):
    """The page's own ML-KEM, key schedule and frames against published and shared vectors."""
    folder = ROOT / "tests/vectors"
    vectors = json.loads((folder / "ml-kem-768.json").read_text())
    agreement = json.loads((folder / "agreement.json").read_text())
    found = page.evaluate(VECTORS, [vectors, agreement])
    check(found["generate"] == len(vectors["generate"]) and found["decapsulate"] == len(vectors["decapsulate"]),
          "the bundled ML-KEM-768 fits the vectors of NIST")
    if isinstance(found["browser"], str):
        print(f"SKIP  ML-KEM-768 of the browser: it has none ({found['browser']})", flush=True)
    else:
        check(found["browser"] == len(vectors["generate"]), "the ML-KEM-768 of the browser fits the vectors of NIST")
    check(found["schedule"] == ["005cb112fd8eb4ccc623bb88a07c64b3ede1605363fc7d0df8c7ce4ff0fb4ae6",
                                "e2d32d4ed66dd37897a0e80c84107503ce58bf8aad4cb55a5002d77ecb890ece"],
          "the key schedule fits RFC 8448")
    expected = {k: agreement["expected"][k] for k in found["agreement"]}
    check(found["agreement"] == expected, "page and program agree on the same keys, check code and frames")
    check(len(found["refused"]) == 14 and "accepted" not in found["refused"],
          "a changed answer, another secret, another certificate and a mirrored message are refused")
    check(found["back"] == 300, "every encrypted picture comes back byte for byte")
    check(found["changed"], "a changed frame is refused")
    check(found["repeated"], "a repeated or very old frame is refused")
    check(found["counted"] == ["true 1 0 0", "false 1 1 0", "false 1 1 1", "true 2 1 1", "false 2 1 2",
                               "true 3 1 2", "false 3 1 3"],
          "only a genuine picture which comes twice counts as repeated, and it is dropped")
    check(found["mirrored"], "a frame of the other direction is refused")


def serve():
    """The files of the page on a port of their own; the second value stops the server."""
    handler = functools.partial(Quiet, directory=str(ROOT / "web"))
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()

    def stop():
        server.shutdown()
        server.server_close()
    return f"http://localhost:{server.server_address[1]}/index.html", stop


def png(name):
    """Width, height and colour type of a PNG beside the page; type 2 has no transparency."""
    head = (ROOT / "web" / name).read_bytes()[:26]
    return int.from_bytes(head[16:20]), int.from_bytes(head[20:24]), head[25]


def installable(browser):
    """Manifest and icons, a start without network and the field for a new link."""
    manifest = json.loads((ROOT / "web/manifest.webmanifest").read_text())
    check(manifest["display"] == "standalone" and manifest["start_url"] == "./",
          "the manifest opens the page without the browser around it and without a link")
    # An "id" is resolved against the root of the server, not the folder of the page.
    check("id" not in manifest, "the folder of the page tells the app apart from others on the same server")
    check(all(png(i["src"])[:2] == tuple(map(int, i["sizes"].split("x"))) for i in manifest["icons"])
          and png("apple-touch-icon.png") == (180, 180, 2), "the icons have the sizes named, the one for iPhone is opaque")

    url, stop = serve()
    context = browser.new_context(locale="en-US")
    page = context.new_page()
    violations = []
    page.on("console", lambda m: violations.append(m.text) if "Content Security Policy" in m.text else None)
    # Notes how far the page was when it registered its service worker.
    page.add_init_script("""{ const real = navigator.serviceWorker?.register;
      if (real) navigator.serviceWorker.register = function (...given) {
        window.registeredAt = document.readyState;
        return real.apply(this, given);
      }; }""")
    page.goto(url)
    check(says(page, PASTE) and page.is_visible("#link") and page.is_visible("#open") and page.is_hidden("#preview"),
          "without a link the page asks to paste one")
    check(comes(page, "!!navigator.serviceWorker.controller", 10000), "the page keeps itself for a start without network")
    # Earlier, its fetches are suspected to freeze the tab in Firefox while the page still starts.
    check(page.evaluate("window.registeredAt") == "complete", "the service worker starts only after the page has loaded")
    stop()
    page.reload()
    check(says(page, PASTE), "it starts without network")
    page.goto(f"{url}#{FRAGMENT}")  # Only the part after “#” changes: the page loads itself anew.
    page.locator("#preview:visible").wait_for()
    check(True, "a link pasted into the address works without network")
    check(not violations, "manifest, icons and service worker fit the policy")
    context.close()


RING_USED = "This notification no longer opens a call. Ask for a new call."
# A contact as the page keeps it; chain and number are those of tests/vectors/ring.json.
CONTACT = """async ring => {
  const hex = text => Uint8Array.from(text.match(/../g), x => parseInt(x, 16));
  await contacts('readwrite', store => store.put(
    { contact: ring.contact, chain: hex(ring.chain), number: 0, name: 'Anna <b>' }));
}"""


def moved(browser):
    """web/moved/, which takes the place of the page at its old address: a link goes on to the new one, the old
    service worker goes, and nothing which cannot come along is left behind without a word."""
    new = "https://amsel-app.github.io/"
    published, asked = [ROOT / "web"], []

    class Old(Quiet):
        def translate_path(self, path):
            asked.append(path)
            # As published: the two files of web/moved/ over those of the page.
            name = path.split("?")[0].lstrip("/") or "index.html"
            found = next((f / name for f in (published[-1], ROOT / "web") if (f / name).is_file()), None)
            return str(found or ROOT / "web/missing")

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Old)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    old = f"http://localhost:{server.server_address[1]}/"
    # A file beside the page: its origin, without the script of the page.
    beside = old + "manifest.webmanifest"
    kept = """async () => [(await navigator.serviceWorker.getRegistrations()).length, await caches.has('amsel'),
      (await indexedDB.databases()).map(one => one.name)]"""

    def fresh():
        context = browser.new_context(locale="en-US")
        context.route(f"{new}**", lambda route: route.fulfill(
            path=ROOT / "web" / (route.request.url[len(new):].split("?")[0] or "index.html")))
        context.on("request", lambda r: asked.append(r.url))
        return context, context.new_page()

    context, page = fresh()
    page.goto(old)
    check(comes(page, "!!navigator.serviceWorker.controller", 10000), "the old page keeps itself, as before")
    published.append(ROOT / "web/moved")
    page.goto(f"{old}?lang=en#{FRAGMENT}")
    page.wait_for_url(f"{new}**")
    page.locator("#preview:visible").wait_for()
    check(page.url == f"{new}?lang=en#{FRAGMENT}", "an old link goes on to the new address with all behind “#”")
    check(not any(FRAGMENT[2:40] in one.split("#")[0] for one in asked), "no server is asked with what is behind “#”")
    page.goto(beside)
    check(page.evaluate(kept) == [0, False, []],
          "the old service worker and what it kept are gone, and no database was made")
    context.close()

    contacts = """() => new Promise(done => {
      const opening = indexedDB.open('amsel', 1);
      opening.onupgradeneeded = () => opening.result.createObjectStore('contacts', { keyPath: 'contact' });
      opening.onsuccess = () => {
        const change = opening.result.transaction('contacts', 'readwrite'), store = change.objectStore('contacts');
        store.put({ contact: 'phone' });
        store.put({ contact: '01', name: 'Anna' });
        change.oncomplete = () => { opening.result.close(); done(); };
      };
    })"""
    standalone = "Object.defineProperty(Navigator.prototype, 'standalone', { get: () => true })"
    for what, set_up, fragment, says_so, steps in (
            ("a contact", contacts, FRAGMENT, "Contacts (Anna) do not come along. Calls by them arrive again", 3),
            ("a setting", "() => localStorage.setItem('amsel-always', 'true')", FRAGMENT,
             "Your settings on this page do not come along.", 0),
            ("the icon on the Home Screen", None, "", "The icon on your Home Screen still opens the old address.", 3),
            ("a call by a contact", contacts, "ring=AQ", "Contacts (Anna) do not come along.", 3)):
        context, page = fresh()
        violations = []
        page.on("console", lambda m: violations.append(m.text) if "Content Security Policy" in m.text else None)
        page.goto(beside)
        if set_up:
            page.evaluate(set_up)
        else:
            page.add_init_script(standalone)
        page.goto(old + (f"#{fragment}" if fragment else ""))
        page.locator("main:visible").wait_for()
        shown = page.locator("#steps li").count() if page.is_visible("#how") else 0
        check(page.text_content("#lost").startswith(says_so) and shown == steps and not violations,
              f"with {what} which cannot come along the page stays and says so")
        onward = "" if fragment.startswith("ring=") or not fragment else f"#{fragment}"
        says = "Go to the call" if fragment == FRAGMENT else "Continue to the new address"
        check(page.get_attribute("#go", "href") == new + onward and page.text_content("#go") == says,
              f"{what}: one tap leads on, the link whole")
        if set_up == contacts:
            check(page.evaluate("async () => (await indexedDB.databases()).length") == 1, "and deletes no contact")
        if fragment == FRAGMENT:
            page.click("#go")
            page.locator("#preview:visible").wait_for()
            check(page.url == f"{new}#{FRAGMENT}", f"{what}: the tap opens the link on the new address")
        context.close()
    server.shutdown()
    server.server_close()


def ringing(browser):
    """A call by notification: the messages of core/src/ring.rs, shown and opened by the service worker."""
    ring = json.loads((ROOT / "tests/vectors/ring.json").read_text())
    sealed = [m["sealed"] for m in ring["messages"]]
    url, stop = serve()
    origin = url.rsplit("/", 1)[0]
    context = browser.new_context(locale="en-US")
    page = context.new_page()
    registrations = []
    session = context.new_cdp_session(page)
    session.on("ServiceWorker.workerRegistrationUpdated", lambda e: registrations.extend(e["registrations"]))
    session.send("ServiceWorker.enable")
    page.goto(url)
    comes(page, "!!navigator.serviceWorker.controller", 10000)
    worker = context.service_workers[0]

    # This browser never allows notifications, so the worker only notes what it would show.
    worker.evaluate("""() => { registration.showNotification = async (title, { body, data }) => {
      self.shown.push([title, body, data]); }; }""")

    def push(data):
        """Title, text and address of every notification a message leads to."""
        worker.evaluate("() => { self.shown = []; }")
        session.send("ServiceWorker.deliverPushMessage", {
            "origin": origin, "registrationId": registrations[0]["registrationId"], "data": data})
        for _ in range(50):
            page.wait_for_timeout(100)
            if shown := worker.evaluate("self.shown"):
                return shown
        return []

    def message(text):
        return json.dumps({"web_push": 8030, "notification": {
            "title": "Amsel", "body": "", "navigate": f"https://example.org/#{text}"}})

    def stored():
        return worker.evaluate("""async ([id]) => (await contacts('readonly', (store, found) => {
          const request = store.get(id);
          request.onsuccess = () => found(request.result);
        })).number""", [ring["contact"]])

    incoming = "Incoming call. Tap to open it."
    check(push(message(sealed[0])) == [["Amsel", incoming, f"{origin}/#{sealed[0]}"]],
          "a call of somebody unknown is shown without a name")
    check(push("no JSON") == [["Amsel", incoming, f"{origin}/"]], "a message of another kind opens nothing but the page")
    worker.evaluate(CONTACT, ring)
    check(push(message(sealed[1])) == [["Anna <b>", incoming, f"{origin}/#{sealed[1]}"]] and stored() == 0,
          "a call of a contact is shown with the name and stays closed until the tap")
    # The first 65 bytes are what the contact keeps; the addresses behind them follow the one who calls.
    kept = worker.evaluate("""async ([id, call]) => {
      const own = [...bytes(call).slice(0, 1), ...Array(64).fill(9)];
      await contacts('readwrite', store => { store.get(id).onsuccess = ({ target }) =>
        store.put({ ...target.result, link: url([...own, 4, 192, 0, 2, 99, ...bytes(call).slice(70, 72)]) }); });
      return url([...own, ...bytes(call).slice(65)]);
    }""", [ring["contact"], ring["link"]])
    push(message(sealed[1]))
    now = worker.evaluate("""async id => {
      const { link, last } = await contacts('readonly', (store, found) => {
        store.get(id).onsuccess = ({ target }) => found(target.result);
      });
      const seat = [7, 1, 65, 1, 66, 1, 67, 4, 192, 0, 2, 1, 1, 2];
      const beside = url([...bytes(link).slice(0, 65), 4, 192, 0, 2, 99, 1, 2]);
      return [link, last, moved(link, url([...bytes(link), ...seat])) === link, moved(link, 'BAAA') === link,
        moved(link, beside) === link];
    }""", ring["contact"])
    check(now == [kept, {"time": ring["messages"][1]["time"], "incoming": True}, True, True, True],
          "a call brings the new addresses of the contact along, but no server, no other secret and no other port")

    # The time of the vectors is long past or still to come, so the clock is set to it.
    def opens(n, seconds, fragment=None):
        other = context.new_page()
        other.clock.install(time=ring["messages"][n]["time"] + seconds)
        other.goto(f"{url}#{fragment or sealed[n]}")
        other.locator("#state:not(:empty)").wait_for()
        found = other.text_content("#state"), other.url.partition("#")[2], other.is_visible("#accept")
        other.close()
        return found

    changed = sealed[1][:-3] + ("A" if sealed[1][-3] != "A" else "B") + sealed[1][-2:]
    check(opens(1, 5, changed) == (RING_USED, "", False) and stored() == 0, "a changed message opens nothing")
    check(opens(1, 5) == ("Anna <b> is calling you.", ring["link"], True) and stored() == 2,
          "a notification opens the call, also after one was lost")
    check(opens(1, 5) == (RING_USED, "", False) and opens(0, 5) == (RING_USED, "", False),
          "neither the same message nor an older one opens a call again")
    text, _, offered = opens(2, 600)
    check(text.startswith("Anna <b> called you at ") and offered, "a late notification says when the call was")
    page.evaluate("window.same = true")
    worker.evaluate("address => show(address).catch(() => {})", f"{origin}/#{sealed[3]}")
    check(says(page, "Anna <b> called you at ") or says(page, "Anna <b> is calling you."),
          "a tap opens the call in the app which is already open")

    def incoming():
        worker.evaluate(CONTACT, ring)  # From the start again, so that the message counts once more.
        other = context.new_page()
        other.clock.set_fixed_time(ring["messages"][1]["time"] + 5)
        other.goto(f"{url}#{sealed[1]}")
        other.locator("#accept:visible").wait_for()
        return other

    other = incoming()
    check(other.text_content("#incomingName") == "Anna <b>" and other.text_content("#incomingText") == "is calling you"
          and other.is_visible("#decline") and other.is_hidden("#preview"), "the call has its own page with two answers")
    other.click("#decline")
    check(says(other, PASTE) and other.url.partition("#")[2] == "", "“Not now” leaves the call and its link")
    other.close()
    other = incoming()
    other.evaluate("() => { join = async () => view('connecting'); }")
    other.click("#accept")
    check(comes(other, f"{VIEW} === 'connecting'", 5000), "“Accept” joins without a preview")
    other.close()
    other = incoming()
    other.evaluate("() => { navigator.mediaDevices.getUserMedia = () => new Promise(() => {}); }")
    other.click("#accept")
    check(other.is_hidden("#decline") and other.is_visible("#leave") and other.url.partition("#")[2] == ring["link"],
          "while the camera starts “Not now” is gone and the link stays")
    other.close()
    context.close()
    stop()


# The same contact, stored by the page: only Chromium lets a test into the service worker.
STORE = """ring => new Promise((resolve, reject) => {
  const hex = text => Uint8Array.from(text.match(/../g), x => parseInt(x, 16));
  const opening = indexedDB.open('amsel', 1);
  opening.onupgradeneeded = () => opening.result.createObjectStore('contacts', { keyPath: 'contact' });
  opening.onsuccess = () => {
    const change = opening.result.transaction('contacts', 'readwrite');
    change.objectStore('contacts').put({ contact: ring.contact, chain: hex(ring.chain), number: 0, name: 'Anna' });
    change.oncomplete = () => { opening.result.close(); resolve(); };
    change.onabort = () => reject(change.error);
  };
})"""


def ringing_elsewhere(playwright):
    """The service worker of the other browsers opens a call too, WebKit as the closest to an iPhone."""
    ring = json.loads((ROOT / "tests/vectors/ring.json").read_text())
    # As in tests/call.py: this WebKit has the encryption of frames, but switched off.
    settings = {"webkit": {"args": ['--webkit-settings={"WebRTCEncodedTransformEnabled":true}']}, "firefox": {}}
    for name, options in settings.items():
        try:
            browser = getattr(playwright, name).launch(**options)
        except Error as error:
            check(False, f"{name} starts: {str(error).splitlines()[0]}")
            continue
        url, stop = serve()
        context = browser.new_context(locale="en-US")
        page = context.new_page()
        page.goto(url)
        comes(page, "!!navigator.serviceWorker.controller", 10000)
        page.evaluate(STORE, ring)
        found = []
        for message in (ring["messages"][1], ring["messages"][1]):
            other = context.new_page()
            other.goto(f"{url}#{message['sealed']}")
            other.locator("#state:not(:empty)").wait_for(timeout=15000)
            found.append((other.text_content("#state")[:18], other.url.partition("#")[2]))
        check(found == [("Anna called you at", ring["link"]), (RING_USED[:18], "")],
              f"{name}: a notification opens its call once")
        browser.close()
        stop()


# Sample contacts in place of the object which pairing and keeping will bring, see docs/development/planned.md.
BOOK = """window.amselContacts = (() => {
  const today = new Date().setHours(0, 0, 1) / 1000;
  let people = [{ id: 'a', name: 'Anna', last: { time: today, incoming: true } },
    { id: 'b', name: 'Ben <b>', last: { time: today - 3600, incoming: false } }, { id: 'c', name: 'Carla', last: null }];
  return {
    list: async () => people.map(one => ({ ...one })),
    link: async () => { await window.held; return window.broken ? 'x' : '%s'; },
    add: async text => {
      if (!text.includes('pair')) throw new Error(text.includes('old') ? 'old' : 'broken');
      people.push({ id: 'd', name: 'Dora', last: null });
    },
    scan: () => new Promise(resolve => { window.seen = resolve; }),
    rename: async (id, name) => { people = people.map(one => one.id === id ? { ...one, name } : one); },
    remove: async id => { people = people.filter(one => one.id !== id); },
  };
})();""" % FRAGMENT
NAMES = "[...document.querySelectorAll('#contactList .name')].map(e => e.textContent).join()"
# Notes what is asked of camera and microphone and keeps every track.
ASKED = """{ const real = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
  window.asked = []; window.tracks = [];
  Object.defineProperty(Navigator.prototype, 'onLine', { get: () => !window.offline }); // The container has no network.
  navigator.mediaDevices.getUserMedia = async wanted => {
    window.asked.push(wanted);
    const stream = await real(wanted);
    window.tracks.push(...stream.getTracks());
    return stream;
  }; }"""


def contacts_view(browser, url):
    """The list, the sheet of a contact, adding one and calling one, with sample contacts."""
    context = browser.new_context(locale="en-US", viewport={"width": 390, "height": 844}, service_workers="block")
    context.add_init_script(SEEN_TOUR)
    page = context.new_page()
    page.goto(url)
    check(says(page, PASTE) and page.is_hidden("#contacts") and page.is_hidden("#home"),
          "without contacts the page shows no list")
    page.close()
    context.add_init_script(BOOK + ASKED + "Object.defineProperty(Navigator.prototype, 'standalone', {get: () => true});")
    page = context.new_page()
    violations = []
    page.on("console", lambda m: violations.append(m.text) if "Content Security Policy" in m.text else None)
    page.goto(url)
    check(page.evaluate(VIEW) == "home" and page.is_visible(".brand") and page.is_hidden("#contacts") and page.is_hidden("#back"),
          "the app starts with its logo and the ways to everything")
    page.click("#settings")
    check(page.is_visible("#colours") and page.is_hidden("#codeOpen") and page.text_content("#panelTitle") == "Settings",
          "the settings open without a call")
    page.click("#pageBack")
    check(comes(page, "!$('panel').open && !history.state?.more") and page.evaluate(VIEW) == "home", "and lead back to the start")
    page.click("#contactsOpen")
    check(comes(page, f"{NAMES} === 'Anna,Ben <b>,Carla'") and page.is_hidden("#link") and page.is_hidden(".brand"),
          "the contacts are one step away, names are plain text")
    page.go_back()
    check(comes(page, f"{VIEW} === 'home'"), "Back leads from the list to the start")
    page.click("#contactsOpen")
    comes(page, "$('contactList').children.length === 3")
    check(not page.evaluate("window.asked.length"), "the list asks for no camera or microphone")
    page.click("#contactList li:nth-child(1) button")
    check(page.is_visible("#callVideo") and page.text_content("#sheetLast").startswith("called you today at "),
          "a tap on a contact opens the sheet with the last call")
    page.go_back()
    check(comes(page, "!$('sheet').open") and page.evaluate(VIEW) == "contacts", "Back closes the sheet")
    page.click("#contactList li:nth-child(3) button")
    check(page.text_content("#sheetLast") == "no call yet", "a contact without a call says so")
    page.keyboard.press("Escape")
    check(comes(page, "!$('sheet').open && !history.state?.sheet"), "Escape closes the sheet and its step")
    page.click("#contactList li:nth-child(3) button")
    page.click("#sheetClose")
    check(comes(page, "!$('sheet').open && !history.state?.sheet"), "so does its close button")

    page.click("#contactList li:nth-child(1) button")
    page.click("#edit")
    page.fill("#newName", "Somebody")
    page.click("#sheetClose")
    check(page.is_visible("#callVideo") and page.text_content("#sheetName") == "Anna", "“Cancel” drops the typed name")
    page.click("#edit")
    page.fill("#newName", "Anne")
    page.press("#newName", "Enter")
    check(comes(page, f"{NAMES} === 'Anne,Ben <b>,Carla' && !$('sheet').open"), "a new name shows in the list")
    page.click("#contactList li:nth-child(2) button")
    page.click("#remove")
    check(page.text_content("#removeText").startswith("Remove Ben <b>?") and page.evaluate("document.activeElement.id") == "keep",
          "removing asks first, the harmless answer has the focus")
    page.click("#keep")
    check(page.is_visible("#callVideo") and page.evaluate(NAMES).count(",") == 2, "“Cancel” keeps the contact")
    page.click("#remove")
    page.click("#removeNow")
    check(comes(page, f"{NAMES} === 'Anne,Carla'"), "a removed contact leaves the list")

    live = "window.tracks.filter(t => t.kind === 'video' && t.readyState === 'live').length"
    page.click("#addOpen")
    check(comes(page, f"{live} === 1 && !!window.seen", 5000) and page.is_visible("#viewfinder")
          and page.evaluate("window.asked.at(-1).video.facingMode") == "environment",
          "adding a contact opens the back camera")
    page.click("#back")
    check(comes(page, f"{VIEW} === 'contacts' && {live} === 0"), "“Contacts” leads back and the camera is off")
    page.click("#addOpen")
    comes(page, f"{live} === 1", 5000)
    for text, words in (("something", "This link does not add a contact."), ("an old one", "This link comes from another")):
        page.fill("#contactLink", text)
        page.press("#contactLink", "Enter")
        check(comes(page, f"$('addWrong').textContent.startsWith('{words}')") and page.evaluate(VIEW) == "add",
              f"pasting {text!r} says why and stays")
    page.fill("#contactLink", "pair by link")
    page.press("#contactLink", "Enter")
    check(comes(page, f"{VIEW} === 'contacts' && {NAMES} === 'Anne,Carla,Dora' && {live} === 0"),
          "a pasted link adds the contact and the camera is off")
    page.evaluate("window.seen = null")
    page.click("#addOpen")
    comes(page, "!!window.seen", 5000)
    page.evaluate("window.seen('pair by code')")
    check(comes(page, f"{VIEW} === 'contacts' && {NAMES} === 'Anne,Carla,Dora,Dora' && {live} === 0"),
          "a scanned code adds the contact")

    page.click("#back")
    comes(page, f"{VIEW} === 'home'")
    page.click("#linkOpen")
    check(says(page, PASTE) and page.is_visible("#link") and page.is_visible("#back"), "“Paste link” shows the field")
    page.click("#settings")
    named = page.text_content("#pageBack")
    page.click("#pageBack")
    check(comes(page, "!$('panel').open && !history.state?.more") and named == "Paste link" and page.evaluate(VIEW) == "link",
          f"Back in the settings names the field and leads to it: {named}")
    page.click("#back")
    check(comes(page, f"{VIEW} === 'home'"), "“Amsel” leads back from the field")
    page.click("#contactsOpen")
    comes(page, "$('contactList').children.length === 4")

    page.click("#contactList li:nth-child(1) button")
    page.evaluate("window.offline = true")
    page.click("#callVideo")
    check(comes(page, "$('sheetWrong').textContent.startsWith('You are offline.')"), "without a network a call says why")
    page.evaluate("window.offline = false")
    page.keyboard.press("Escape")
    comes(page, "!history.state?.sheet")
    # The contacts answer slowly: by then the sheet of another one is open.
    page.click("#contactList li:nth-child(1) button")
    page.evaluate("() => { window.asked.length = 0; window.held = new Promise(done => { window.release = done; }); }")
    page.click("#callVideo")
    page.click("#sheetClose")
    comes(page, "!history.state?.sheet")
    page.click("#contactList li:nth-child(2) button")
    page.evaluate("() => window.release()")
    page.wait_for_timeout(500)
    check(page.evaluate(VIEW) == "contacts" and page.evaluate("$('sheet').open && !window.asked.length"),
          "a call whose sheet was closed does not start, also with another one open")
    page.evaluate("window.broken = true")
    page.click("#callVideo")
    check(comes(page, "$('sheetWrong').textContent.startsWith('The call did not start.')"),
          "a contact without a usable link says so")
    page.evaluate("() => { window.broken = false; window.asked.length = 0; join = async () => view('connecting'); }")
    page.click("#callSound")
    check(comes(page, f"{VIEW} === 'connecting'", 5000) and not page.evaluate("$('sheet').open")
          and page.url.endswith("#" + FRAGMENT), "“Call with sound only” calls right away")
    check(page.evaluate("window.asked.length === 1 && !window.asked[0].video && !!window.asked[0].audio"),
          "and asks for the microphone only")
    page.go_back()
    check(page.evaluate(VIEW) == "connecting", "Back does not hang up")
    page.click("#leave")
    check(comes(page, "$('state').textContent === 'The call has ended.'") and page.is_visible("#home")
          and page.is_hidden("#link"), "after a call with a contact the way back is offered")
    page.click("#settings")
    check(page.text_content("#pageBack") == "Back", "in the settings after a call it is only “Back”")
    page.click("#pageBack")
    comes(page, "!$('panel').open && !history.state?.more")
    page.click("#home")
    check(comes(page, f"{VIEW} === 'home' && location.hash === ''", 5000), "“To the start page” starts anew")
    page.click("#contactsOpen")
    comes(page, "$('contactList').children.length > 0")

    # A camera which takes its time, as with the question of the browser.
    page.evaluate("""() => {
      const real = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
      navigator.mediaDevices.getUserMedia = wanted => new Promise(done => { window.start = () => real(wanted).then(done); });
      join = async () => { window.joined = true; };
    }""")
    page.click("#contactList li:nth-child(1) .ring") # The camera beside a name calls at once.
    check(comes(page, f"{VIEW} === 'connecting' && !!window.start", 5000) and page.is_hidden("#contacts")
          and page.is_visible("#leave"), "while the camera starts no second call can be begun")
    page.click("#leave")
    page.evaluate("() => window.start()")
    check(comes(page, "window.tracks.length > 0 && window.tracks.every(t => t.readyState === 'ended')", 5000)
          and not page.evaluate("!!window.joined"), "hung up while the camera starts: it goes off and nothing joins")
    check(not violations, "the views fit the policy of the page")
    context.close()


# Contacts as pairing stores them, beside the key of the phone.
KEPT = """async people => {
  const opening = indexedDB.open('amsel', 1);
  opening.onupgradeneeded = () => opening.result.createObjectStore('contacts', { keyPath: 'contact' });
  const database = await new Promise(done => { opening.onsuccess = () => done(opening.result); });
  const change = database.transaction('contacts', 'readwrite'), store = change.objectStore('contacts');
  if (people) {
    store.clear();
    for (const one of people) store.put(one.chain ? { ...one, chain: new Uint8Array(one.chain) } : one);
  }
  const all = store.getAll();
  await new Promise(done => { change.oncomplete = done; });
  database.close();
  return all.result.map(one => one.chain ? { ...one, chain: [...one.chain] } : one);
}"""
ANNA = {"contact": "00112233445566aa", "chain": list(range(32)), "number": 3, "name": "Anna Ünal", "link": FRAGMENT,
        "last": {"time": 1700000000, "incoming": True}}
BEN = {"contact": "ffeeddccbbaa0099", "chain": list(range(32, 64)), "number": 0, "name": "Ben", "link": FRAGMENT,
       "last": None}
PASSWORD = "sieben blaue Amseln"


def look(browser, url):
    """Mode and pure black: from the system at first, then as chosen, also after loading the page anew."""
    colour = "getComputedStyle(document.body).backgroundColor"
    light, dark, black = "rgb(245, 242, 238)", "rgb(19, 18, 21)", "rgb(0, 0, 0)"
    context = browser.new_context(locale="en-US", viewport={"width": 390, "height": 844}, color_scheme="dark",
                                  service_workers="block")
    page = context.new_page()
    page.goto(url)
    check(page.evaluate(colour) == black, "a dark system starts in pure black")
    page.emulate_media(color_scheme="light")
    check(comes(page, f"{colour} === '{light}'"), "the page follows the system")
    page.click("#settings")
    page.select_option("#colours", "dark")
    check(page.evaluate(colour) == black, "“Dark” is chosen against the system")
    ringing = f"(() => {{ const old = {VIEW}; document.body.dataset.view = 'incoming'; const is = {colour}; document.body.dataset.view = old; return is; }})()"
    check(page.evaluate(ringing) == black, "a call which comes in is black as well")
    page.click("#black")
    check(page.evaluate(colour) == dark and page.evaluate(ringing) == dark, "without pure black both are dark grey")
    page.reload()
    check(page.evaluate(colour) == dark and page.input_value("#colours") == "dark" and not page.is_checked("#black"),
          "both are kept on the device")
    page.click("#settings")
    page.select_option("#colours", "light")
    page.emulate_media(color_scheme="dark")
    check(page.evaluate(colour) == light, "“Light” stays in a dark system")
    context.close()


def backups(browser, url):
    """The contacts in a file locked with a password, and back, with the database the page really uses."""
    context = browser.new_context(locale="en-US", viewport={"width": 390, "height": 844}, service_workers="block",
                                  accept_downloads=True)
    context.add_init_script("Object.defineProperty(Navigator.prototype, 'standalone', {get: () => true});"
                            "Object.defineProperty(Navigator.prototype, 'canShare', {value: undefined});")
    page = context.new_page()
    violations = []
    page.on("console", lambda m: violations.append(m.text) if "Content Security Policy" in m.text else None)
    page.goto(url)
    page.click("#contactsOpen")
    check(comes(page, "!$('addFirst').hidden") and page.is_hidden("#tour"),
          "an empty list offers to add somebody and does not start the step of the contacts")
    check(page.is_visible("#restore") and page.is_disabled("#backupSave"), "without contacts there is nothing to save")
    page.evaluate(KEPT, [ANNA, BEN, {"contact": "phone", "sender": "secret-of-the-phone"}])
    page.reload()
    page.locator("#tour:visible").wait_for()
    check(page.text_content("#tourTitle") == "Your contacts" and page.text_content("#tourStep") == ""
          and page.evaluate("$('backupGroup').classList.contains('spot')"),
          "with contacts one step points at the backup")
    page.click("#tourNext")
    check(comes(page, "!$('tour').open && !document.querySelector('.spot') && history.state?.contacts"),
          "“Done” closes it")
    check(page.evaluate("localStorage.getItem('amsel-tour')") is None,
          "the introduction of the first call is still to come")
    page.reload()
    check(comes(page, "$('contactList').children.length === 2") and page.is_hidden("#tour"), "the step comes once")
    page.click("#contactsHelp")
    check(page.is_visible("#tour"), "“Introduction” brings it back")
    page.go_back()
    check(comes(page, "!$('tour').open && !document.querySelector('.spot')"), "and Back closes it")

    page.click("#backupSave")
    for first, second, told in [("short", "short", "at least 12"), (PASSWORD, PASSWORD + "x", "not the same")]:
        page.fill("#passwordNew", first)
        page.fill("#passwordAgain", second)
        page.press("#passwordAgain", "Enter")
        check(says_in(page, "#backupWrong", told) and page.is_hidden("#fileSave"), f"no backup: {told}")
    page.fill("#passwordAgain", PASSWORD)
    page.press("#passwordAgain", "Enter")
    page.locator("#fileSave:visible").wait_for()
    with page.expect_download() as download:
        page.click("#fileSave")
    saved = pathlib.Path(download.value.path()).read_text()
    held = json.loads(saved)
    check(download.value.suggested_filename.startswith("amsel-contacts-")
          and sorted(held) == ["amsel", "data", "iv", "salt", "version"] and held["version"] == 1,
          "the backup is a file with its version")
    check(not any(word in saved for word in ["Anna", "Ben", ANNA["contact"], FRAGMENT[:30], "secret-of-the-phone"]),
          "nothing of the contacts can be read in it")
    page.click("#backupClose")
    check(comes(page, "!$('backup').open && !history.state?.backup && !$('passwordNew').value"),
          "closing forgets the passwords")

    def restore(text, password=None):
        with page.expect_file_chooser() as chooser:
            page.click("#restore")
        chooser.value.set_files([{"name": "backup.txt", "mimeType": "text/plain", "buffer": text.encode()}])
        comes(page, "!!$('backupWrong').textContent || !$('passwordOpen').closest('form').hidden", 5000)
        if password and page.is_visible("#passwordOpen"):
            page.fill("#passwordOpen", password)
            page.press("#passwordOpen", "Enter")
            comes(page, "!!$('backupWrong').textContent || !$('restored').closest('div').hidden"
                        " || !$('replaceText').closest('div').hidden", 20000)

    def refused(text, told, name, password=None):
        page.evaluate(KEPT, [BEN])
        restore(text, password)
        check(says_in(page, "#backupWrong", told) and page.evaluate(KEPT) == [BEN], f"{name} is refused")
        if page.is_visible("#otherFile"):
            with page.expect_file_chooser(timeout=5000):
                page.click("#otherFile")
        page.click("#backupClose")
        comes(page, "!$('backup').open && !history.state?.backup")

    changed = held["data"][:20] + ("B" if held["data"][20] == "A" else "A") + held["data"][21:]
    refused(saved, "Wrong password", "a wrong password", "sieben blaue Drosseln")
    refused(json.dumps({**held, "data": changed}), "or the file is damaged", "a changed file", PASSWORD)
    refused(saved[:len(saved) // 2], "is damaged", "half a file")
    refused(json.dumps({**held, "salt": "AAAA"}), "is damaged", "a file with a short salt")
    refused("Dear Anna, …", "not a backup", "another file")
    refused(json.dumps({"contacts": [ANNA]}), "not a backup", "other data")
    refused(json.dumps({**held, "version": 0}), "another version", "an older format")
    refused(json.dumps({**held, "version": 2}), "another version", "a newer format")

    # The system has thrown away what the app had stored.
    page.evaluate(KEPT, [])
    restore(saved, PASSWORD)
    check(page.is_visible("#restored") and page.text_content("#restored").startswith("Contacts restored: 2."),
          "into an empty list the contacts come back without a question")
    check(page.evaluate(KEPT) == [ANNA, BEN], "every contact as it was, without the key of the phone")
    check(comes(page, f"{NAMES} === 'Anna Ünal,Ben'"), "and the list shows them")
    page.click("#backupClose")
    comes(page, "!history.state?.backup")

    # Anna has been renamed and has heard two more rings since the backup.
    later = {**ANNA, "name": "Anne", "number": 5, "chain": [7] * 32}
    older = {**BEN, "name": "Benni"}
    carla = {**BEN, "contact": "0123456789abcdef", "name": "Carla"}
    page.evaluate(KEPT, [later, older, carla])
    restore(saved, PASSWORD)
    check(page.is_visible("#replaceNow") and "Anne, Benni" in page.text_content("#replaceText")
          and "Carla" not in page.text_content("#replaceText"), "before it replaces contacts it asks, by name")
    check(page.evaluate(KEPT) == [later, carla, older], "and nothing has changed yet")
    page.click("#replaceNot")
    check(comes(page, "!$('backup').open") and page.evaluate(KEPT) == [later, carla, older],
          "“Cancel” leaves the list as it was")
    comes(page, "!history.state?.backup")
    restore(saved, PASSWORD)
    page.click("#replaceNow")
    page.locator("#restored:visible").wait_for()
    check(page.evaluate(KEPT) == [{**later, "name": "Anna Ünal"}, carla, BEN],
          "“Replace” takes the file, keeps who is not in it and never turns the rings of a contact back")
    page.go_back()
    check(comes(page, "!$('backup').open") and page.evaluate(VIEW) == "contacts", "Back closes the sheet")
    check(not violations, "no Content Security Policy violation")
    context.close()


def says_in(page, selector, words):
    return words in (page.text_content(selector) or "")


def pasting(browser, url):
    context = browser.new_context(locale="en-US", service_workers="block")
    page = context.new_page()
    page.goto(url)
    for text, answer, what in (("see you at 5", INCOMPLETE, "other text"), (f"{url}#{OLD_FRAGMENT}", OLD, "an old link")):
        page.fill("#link", text)
        page.click("#open")
        check(says(page, answer) and page.is_visible("#link"), f"pasting {what} says why it does not work")
    page.fill("#link", f"Call #1, here: {url}#{FRAGMENT}.")
    page.press("#link", "Enter")
    page.locator("#preview:visible").wait_for()
    check(page.is_hidden("#link") and page.url.split("#")[1] == FRAGMENT + ".",
          "a link pasted with the words around it opens the call")
    check(not page.evaluate("document.documentElement.classList.contains('app')")
          and page.evaluate("getComputedStyle(document.body).touchAction") == "auto",
          "in a tab zooming and marking stay")
    context.close()


def standalone(browser, url):
    """Started from the home screen, and camera and microphone after the phone was locked."""
    context = browser.new_context(locale="en-US", viewport={"width": 390, "height": 844}, service_workers="block")
    context.add_init_script(SEEN_TOUR + "Object.defineProperty(Navigator.prototype, 'standalone', {get: () => true});")
    page = in_call(context, url)
    page.evaluate("""() => {
      window.locks = [];
      Object.defineProperty(navigator, 'wakeLock', { configurable: true, value: {
        request: async kind => { window.locks.push(kind); return { release: async () => {} }; } } });
      document.dispatchEvent(new Event('visibilitychange'));
    }""")
    check(comes(page, "window.locks.join() === 'screen'"), "after unlocking the screen is kept awake again")
    check(page.evaluate("""(() => { const style = getComputedStyle(document.body);
            return [style.touchAction, style.userSelect, style.overscrollBehaviorY].join(); })()""")
          == "pan-x pan-y,none,none", "started from the home screen nothing zooms, pulls or gets marked")
    page.evaluate("""() => {
      window.wired = [];
      const sender = { replaceTrack: async track => window.wired.push(track) };
      Object.assign(pc, { confirmed: true, senders: [sender, sender] });
      toggleSound();
      window.before = media.getTracks().map(track => (track.stop(), track.id));
      document.dispatchEvent(new Event('visibilitychange'));
    }""")
    fresh = ("media.getTracks().length === 2 && media.getTracks().every(t => t.readyState === 'live' "
             "&& !window.before.includes(t.id))")
    check(comes(page, fresh, 5000), "after unlocking camera and microphone are taken anew")
    check(comes(page, "window.wired.length >= 2 && window.wired.slice(-2).every(t => t.readyState === 'live')"),
          "the call gets the new ones")
    check(not page.evaluate(SOUND), "a microphone which was off stays off")
    page.evaluate("end(T.ended)")
    check(page.is_visible("#link") and page.is_visible("#open"), "after the call the app offers to paste the next link")
    context.close()


# A microphone which cannot be had a second time; the camera still can.
NO_MIC = """() => {
  const real = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
  navigator.mediaDevices.getUserMedia = wanted => wanted.audio
    ? Promise.reject(new DOMException('text of the browser', 'NotReadableError')) : real(wanted);
}"""
# Stops both tracks, as iOS may do, and comes back to the front.
LOCKED = """() => {
  window.before = media.getVideoTracks()[0].id;
  media.getTracks().forEach(track => track.stop());
  document.dispatchEvent(new Event('visibilitychange'));
}"""


def lost_microphone(browser, url):
    """The camera comes back without the microphone, and the words fit the view."""
    context = browser.new_context(locale="en-US", viewport={"width": 390, "height": 844}, service_workers="block")
    context.add_init_script(SEEN_TOUR)
    back = ("media.getVideoTracks().length === 1 && media.getVideoTracks()[0].readyState === 'live' "
            "&& media.getVideoTracks()[0].id !== window.before")
    for view, words in (("ready", "Close this page and open the link again."), ("call", "Hang up and ask for a new link.")):
        if view == "call":
            page = in_call(context, url)
        else:
            page = context.new_page()
            page.goto(f"{url}#{FRAGMENT}")
            page.click("#preview")
            page.locator("#join:visible").wait_for()
        page.evaluate(NO_MIC)
        page.evaluate(LOCKED)
        check(comes(page, back, 5000), f"{view}: without a new microphone the camera comes back all the same")
        check(says(page, f"The microphone could not be switched on again. {words}"),
              f"{view}: the lost microphone is named with what helps there")
        page.close()
    context.close()


DOCTOR = """([{ good, cases }]) => cases.filter(c => c.sides.includes('guest')).map(({ name, signs, seconds, steps }) => {
  const one = new Doctor(), found = [];
  let now = {};
  for (let second = 0; second <= seconds; second++) {
    if (signs[second]) now = { ...good, ...signs[second] };
    for (const { rule, step, do: what, helped, told } of one.judge(second, now)) {
      found.push([second, rule.id, step, ...(step === 'try' ? [what] : step === 'over' ? [helped, told] : [])]);
    }
  }
  return { name, found, ok: JSON.stringify(found) === JSON.stringify(steps) };
})"""
MARKS = ["SECRETSECRET", "123 456", "192.0.2.7", "2001:db8::7", "Webcam of Alice", "/home/USER/x"]


def unanswered(playwright, url):
    """Nobody answers the link. A browser which offers no address is told of its setting, any other one not.

    Under the policy which only hides the address UDP works, and the page cannot tell it from the one
    which forbids UDP: the message has to name the link and the network as well.
    """
    hidden = "No connection: the browser hides its network address. Its setting “WebRTC IP handling policy”"
    for policy, start in ((None, "No connection. The link may have expired"),
                          ("disable_non_proxied_udp", hidden),
                          ("default_public_interface_only", hidden)):
        args = [f"--force-webrtc-ip-handling-policy={policy}"] if policy else []
        browser = playwright.chromium.launch(args=["--use-fake-device-for-media-stream",
                                                   "--use-fake-ui-for-media-stream", *args])
        context = browser.new_context(locale="en-US")
        context.add_init_script(SEEN_TOUR)
        page = context.new_page()
        page.clock.install()
        page.goto(f"{url}#{FRAGMENT}")
        page.click("#preview")
        page.locator("#join:visible").wait_for()
        page.click("#join")
        comes(page, "pc?.iceGatheringState === 'complete'", 5000)
        page.clock.fast_forward(21000)
        said = page.text_content("#state")
        ways = all(word in said for word in ("link may have expired", "network blocks calls", "a new link"))
        check(said.startswith(start) and ways and page.is_visible("#retry"),
              f"an unanswered link under the policy {policy or 'of Chromium'} says: {said[:60]}…")
        browser.close()


def local_network_question(playwright, url):
    """Chromium may hold the first try back with a question: the page says so before and waits longer."""
    raw = base64.urlsafe_b64decode(FRAGMENT + "=" * (-len(FRAGMENT) % 4))
    # A link-local address instead of the documentation address: only such a one brings the question.
    nearby = raw.replace(bytes((192, 0, 2, 1)), bytes((169, 254, 0, 1)))
    fragment = base64.urlsafe_b64encode(nearby).decode().rstrip("=")
    browser = playwright.chromium.launch(args=["--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream"])
    context = browser.new_context(locale="en-US")
    context.add_init_script(SEEN_TOUR)
    context.add_init_script("navigator.permissions.query = () => Promise.resolve({ state: 'prompt' });")
    page = context.new_page()
    page.clock.install()
    page.goto(f"{url}#{fragment}")
    check(comes(page, "document.getElementById('hint').textContent.includes('local network')"),
          "the page says before that the browser may ask for the local network")
    page.click("#preview")
    page.locator("#join:visible").wait_for()
    page.click("#join")
    comes(page, "pc?.iceGatheringState === 'complete'", 5000)
    page.clock.fast_forward(21000)
    check(not page.is_visible("#retry"), "while the question may be open, 20 seconds end nothing")
    page.clock.fast_forward(40000)
    check(comes(page, "document.getElementById('state').textContent.startsWith('No connection')"),
          "after a minute without an answer the page gives up")
    browser.close()


def troubles(context, url):
    """The page judges like core/src/trouble.rs, and nothing private can get into its report."""
    page = context.new_page()
    page.goto(f"{url}#{FRAGMENT}")
    vectors = json.loads((ROOT / "tests/vectors/troubles.json").read_text())
    found = page.evaluate(DOCTOR, [vectors])
    wrong = [f"{case['name']}: {case['found']}" for case in found if not case["ok"]]
    check(not wrong, f"page and program judge {len(found)} courses of signs alike {'; '.join(wrong)}")
    named = {step[1] for case in found for step in case["found"]}
    check(named == set(page.evaluate("RULES.rules.map(r => r.id)")), "every rule of the page has a course which finds it")
    quiet = page.evaluate("""([good]) => { const one = new Doctor(); let n = 0;
      for (let s = 0; s < 1800; s++) n += one.judge(s, good).length;
      return n + one.judge(1800, {}).length; }""", [vectors["good"]])
    check(quiet == 0, "half an hour without a trouble says nothing")
    report = page.evaluate("""([marks]) => {
      for (const mark of marks) {
        note({ camera: mark, rtt_ms: 12 });
        note({ [mark]: 1, reason: mark, path: [mark], step: { mark } });
      }
      return makeReport();
    }""", [MARKS])
    text = json.dumps(report)
    check(not any(mark in text for mark in [*MARKS, FRAGMENT, FRAGMENT[2:40]]), "a report leaves out what is not on the list")
    check(sum(e.get("rtt_ms") == 12 for e in report["timeline"]) == len(MARKS), "a report keeps what is on the list")
    grown = page.evaluate("() => { for (let i = 0; i < 2000; i++) note({ rtt_ms: i }); return timeline.length; }")
    check(grown == 600, "the timeline does not grow forever")
    page.close()


def meeting(page):
    """What the guest leaves at the meeting place, see core/src/meet.rs and core/src/link.rs."""
    found = page.evaluate("""async ([with_place, without]) => {
      const keys = await deriveKeys(readLink(with_place));
      const places = [{ip: '198.51.100.7', port: 50001}, {ip: '2001:db8:2::7', port: 50002}];
      const sealed = await sealPlaces(places, keys);
      const candidate = (ip, port, type) => `a=candidate:1 1 udp 1 ${ip} ${port} typ ${type}\\r\\n`;
      const sdp = candidate('192.168.1.2', 1, 'host') + candidate('10.64.0.1', 2, 'host') + candidate('100.64.0.1', 3, 'srflx')
        + candidate('198.51.100.7', 4, 'srflx') + candidate('203.0.113.9', 5, 'relay') + candidate('fd00::1', 6, 'host')
        + candidate('2001:db8::5', 7, 'host') + candidate('1234.local', 8, 'host');
      return { marked: readLink(with_place).meets, unmarked: !!readLink(without).meets, topic: keys.topic, sealed,
        places: placesOf({localDescription: {sdp}}).map(({port}) => port),
        events: [await makeEvent(sealed, keys.topic), await makeEvent(sealed, keys.topic)].map(e => JSON.parse(e)[1]) };
    }""", [WITH_PLACE, FRAGMENT])
    check(found["marked"] and not found["unmarked"], "the page reads from the link whether the caller waits at the meeting place")
    check((found["topic"], found["sealed"]) == (TOPIC, MET), "page and program use the same name there and the same seal")
    check(found["places"] == [4, 7], "only addresses of the internet are left there")
    check(all(nostr.wrong(e) is None for e in found["events"]), "the events and their signatures are what a server asks for")
    check(len({e["pubkey"] for e in found["events"]}) == 2, "every event has a key of its own")


def main():
    handler = functools.partial(Quiet, directory=str(ROOT / "web"))
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    url = f"http://localhost:{server.server_address[1]}/index.html"
    with sync_playwright() as playwright:
        try:
            browser = playwright.chromium.launch(args=["--use-fake-device-for-media-stream",
                                                       "--use-fake-ui-for-media-stream",
                                                       "--autoplay-policy=no-user-gesture-required"])
        except Error as error:
            print(f"BLOCKED  Chromium does not start: {str(error).splitlines()[0]}")
            return 3
        context = browser.new_context(locale="en-US")
        page = context.new_page()
        violations, requests = [], []
        page.on("console", lambda m: violations.append(m.text) if "Content Security Policy" in m.text else None)
        page.on("request", lambda r: requests.append(r.url.split("#")[0]))
        page.goto(f"{url}#{FRAGMENT}")
        link = page.evaluate("([f]) => readLink(f)", [FRAGMENT])
        check(link["addresses"] == [{"ip": "192.0.2.1", "port": 40000}, {"ip": "2001:db8:0:0:0:0:0:1", "port": 40001}],
              "the page reads the addresses and their ports")
        turn = page.evaluate("([f]) => { const l = readLink(f); return [l.addresses, l.seat, turnServers(l.turn)]; }", [WITH_TURN])
        check(turn == [link["addresses"], {"ip": "192.0.2.2", "port": 50000}, [{
            "urls": ["turn:turn.example.org:3478?transport=udp", "turn:turn.example.org:3478?transport=tcp",
                     "turns:turn.example.org:443?transport=tcp"],
            "username": "1700086400", "credential": "short"}]], "the page reads the access to a TURN server")
        password = page.evaluate("async ([f]) => (await deriveKeys(readLink(f))).password", [FRAGMENT])
        check(password == ICE_PWD, "page and program derive the same ICE password")
        meeting(page)
        check(page.evaluate(PACK, [FRAGMENT]) == UFRAG, "page and program pack the same ICE username")
        check(page.is_visible("#preview") and page.is_hidden("#join"), "a complete link offers the preview first")
        encryption(page)
        for name, part, says_so in (("no fragment", "", PASTE), ("a cut fragment", "#" + FRAGMENT[:40], INCOMPLETE),
                                    ("a link of version 1", "#" + OLD_FRAGMENT, OLD),
                                    ("a link of version 2", "#" + SECOND_FRAGMENT, OLD),
                                    ("a link of version 3", "#" + THIRD_FRAGMENT, OLD)):
            other = context.new_page()
            other.goto(url + part)
            ok = other.is_hidden("#preview") and other.text_content("#state") == says_so
            check(ok, f"{name}: the page offers no button and says why")
        check(not violations, "loading the page breaks no rule of its policy")
        own = {url.replace("index.html", name) for name in BESIDE} | {url, "data:,"}
        check(set(requests) <= own, "the page loads nothing but its own files")
        ran = page.evaluate("""() => {
          try {
            const script = document.createElement('script');
            script.textContent = 'window.injected = true';
            document.body.append(script);
          } catch {}
          return window.injected === true;
        }""")
        check(not ran, "a script added later does not run")
        outer = context.new_page()
        outer.goto(url.replace("index.html", "elsewhere"))
        outer.evaluate("u => document.body.append(Object.assign(document.createElement('iframe'), {src: u}))",
                       f"{url}#{FRAGMENT}")
        frame = outer.frame_locator("iframe")
        frame.locator("#state:not(:empty)").wait_for()
        check(frame.locator("#preview").is_hidden() and frame.locator("#state").text_content() == FRAMED,
              "inside another page there is no button")
        context.add_init_script(SEEN_TOUR)
        messages(context, url)
        preview_view(browser, url)
        call_view(browser, url)
        pasting(browser, url)
        standalone(browser, url)
        look(browser, url)
        contacts_view(browser, url)
        backups(browser, url)
        lost_microphone(browser, url)
        installable(browser)
        moved(browser)
        ringing(browser)
        troubles(context, url)
        browser.close()
        ringing_elsewhere(playwright)
        unanswered(playwright, url)
        local_network_question(playwright, url)
    server.shutdown()
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
