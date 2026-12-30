English | [Deutsch](README.de.md)

# Amsel

Amsel makes one-to-one video calls by link: you create the link, the other person opens it in a browser, and audio and video go directly between the two computers. It is not yet a phone replacement: nothing rings, and you start every call yourself.

For Linux, and as a first test app for Android. Your guest needs Safari, Chrome or Firefox, no account and no app. The name is German for the common blackbird, a songbird.

## Install

Needs Rust 1.93, GStreamer 1.28.10 or newer (older H.264 parsers have a known flaw, CVE-2026-145196) with the base, good, bad, ugly and libav plugins, PipeWire, Wayland, libxkbcommon, Cairo, Pango, the development files of these, gettext, clang and a C compiler.

```sh
make install
```

## Use

Create a link:

```sh
amsel call
```

The link opens the page <https://amsel-app.github.io/>, or [your own](docs/guest-page.md). A guest can also add that page to the home screen as an app and paste the next link there.

A window opens with the link. Send it to your guest with any messenger. The guest opens it, starts the preview, allows camera and microphone, and joins. You accept, then you see and hear each other.

- Echo and background noise are taken out of your microphone. If your guest still hears themselves, wear headphones.
- If you or your guest switch off microphone or camera, the other side is told over the picture.
- The link works for one guest and one call, and expires after 60 minutes if nobody joins.
- In the call: M microphone, C camera, F full screen, H help, F2 check code, I how the call is doing, V exchanges the two pictures, Ctrl+W hang up. If something fails, Ctrl+C copies the message. “More” chooses camera, microphone and speaker, and switches the noise removal off.
- `amsel call --no-window` runs without a window, sends test sound and picture and counts what arrives.
- `amsel --help` lists the options of a call, `man amsel` every command.

## Android

Your guests need no app: they open your link in the browser, on the page <https://amsel-app.github.io/> when you create it on the phone. The app is for calling from your own phone.

The app can use [your own guest page](docs/guest-page.md) as well, see “Settings” on its start page.

It is a first test app for phones with Android 14 or later (arm64-v8a). Install it one of two ways:

- With [Obtainium](https://github.com/ImranR98/Obtainium), which also brings updates: tap the button on the phone.
- Without it: download `amsel-VERSION.apk` from the [latest release](../../releases/latest) and open it on the phone.

[<img src="docs/images/get-it-on-obtainium.png" alt="Get it on Obtainium" height="80">](https://apps.obtainium.imranr.dev/redirect?r=obtainium://add/https://github.com/Weegee/amsel)

If somebody elsewhere does not get through to you: [Calling someone outside your network](docs/outside.md#on-the-phone).

## No connection

Amsel asks your router to open the port. If a guest outside your network still does not get through, a relay of your own helps, see [Call someone outside your network](docs/outside.md). Some mobile and company networks block the call even then.

A guest whose browser blocks UDP cannot join at all: see [the guest page says “the browser hides its network address”](docs/troubles.md#the-browser-hides-its-network-address).

## More

- [Call contacts who use an iPhone](docs/contacts.md)
- [Use Amsel with a screen reader](docs/screen-reader.md)
- [Debug log: find out what went wrong](docs/debug-log.md)
- [Find a fault, save a report](docs/troubles.md)
- [Security: what protects a call and what does not](docs/development/security.md) (German)
- [Planned](docs/development/planned.md) (German)

## Licence

GPL-3.0-or-later, see [LICENSE](LICENSE). The fonts [Atkinson Hyperlegible](fonts/raw/licence_atkinson.txt) and [OpenDyslexic](fonts/raw/licence_opendyslexic.txt) come under the SIL Open Font License 1.1.

The Obtainium button comes from [ImranR98/Obtainium](https://github.com/ImranR98/Obtainium), GPL-3.0.
