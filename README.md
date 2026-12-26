English | [Deutsch](README.de.md)

# Amsel

Amsel makes one-to-one video calls by link: you create the link, the other person opens it in a browser, and audio and video go directly between the two computers. It is not yet a phone replacement: your side does not show the picture or play the sound, and sends no microphone.

For Linux. Your guest needs Safari or Chrome, no account and no app. The name is German for the common blackbird, a songbird.

## Install

Needs Rust 1.93, GStreamer 1.28.10 or newer (older H.264 parsers have a known flaw, CVE-2026-145196) with the base, good, bad, ugly and libav plugins, the GStreamer development files, gettext and a C compiler.

```sh
make install
```

## Use

Put `web/index.html` on any web space with https, then create a link:

```sh
amsel call --page=https://example.org/amsel/
```

Amsel prints the link. Send it to your guest with any messenger. The guest opens it, starts the preview, allows camera and microphone, and joins.

- The link works for one guest and one call, and expires after 60 minutes if nobody joins.
- Without `--camera=/dev/video0` Amsel sends a moving test picture. The sound is always a test tone.
- Amsel counts what arrives from your guest and prints a summary at the end. Press Ctrl+C to hang up.
- `amsel --help` lists all options.

## No connection

The link carries the addresses of your computer. Outside your own network your guest cannot reach them. Forward a UDP port in your router and give both:

```sh
amsel call --page=URL --address=203.0.113.7 --port=40000
```

Some mobile and company networks still block the call. There is no relay.

## More

- [Security: what protects a call and what does not](docs/development/security.md) (German)
- [Planned](docs/development/planned.md) (German)

## Licence

GPL-3.0-or-later, see [LICENSE](LICENSE).
