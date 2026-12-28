# Changelog

## Unreleased

- Amsel watches the call and repairs what it can: it opens a camera or microphone which stopped anew, asks for a new picture when the old one stands still, and connects again. Only when that does not help, it says what is wrong and what helps most.
- Guest page: a card with one large button names the trouble. Under “More” you can switch to “Advanced”, which shows the values over the picture, and see what happened.
- Guest page: “Send to the other side” sends the report through the running call, encrypted like picture and sound. `amsel report` then prints both. “All parts of the call” under “More” shows camera, encoder, network, other side, sound and keys with their state.
- New: a report for finding a fault. `amsel report` prints it while a call runs; on the guest page it is under “More”, “Report a problem”. It holds no link, key, check code, address, name, picture or sound, and nothing is sent by itself.
- When nothing arrives from a guest for two minutes, Amsel names the firewall as a possible reason.
- A picture of the other side which stands still although the network is fine: the new connection which repairs it is now accepted.
- `--json`: new event `report` when the guest has sent its report.
- `--json`: new event `trouble` with `id`, `step` and what was done.
- The connection itself is now safe against future quantum computers as well, in Chrome and Firefox. Safari does not offer that yet; picture and sound are safe from end to end there too.
- In the window, the lock says that the call is encrypted from end to end, also against future quantum computers.
- `--json`: new value `transport` in `stats`, which names what protects the connection.
- Fixed: when the browser was quick, its first packet for the encryption was dropped, and connecting took at least 50 ms longer.
- Guest page: fixed, on a very small screen with large text the own picture could reach beyond the top edge.

## 0.5.0 (2026-12-26)

- `amsel call` opens a window: you see and hear your guest, and your microphone goes out. You accept the call before anything is sent.
- In the window: buttons for microphone, camera, more and hang up, the check code, a choice of devices and a short introduction. English and German.
- Scripts which used `amsel call` add `--no-window`; it behaves as before. `--camera=test` sends a test picture.
- Guest page: a new call view with the buttons on the picture; they hide after four seconds, and holding one explains it. Camera and microphone can be switched before joining. New: turning the camera, choosing the speaker, a short introduction.
- Guest page: Back no longer hangs up. Echo and noise removal and level control are on, sound uses up to 64 kbit/s.
- Needs GTK 4, the GStreamer plugin `gtk4` and PipeWire.
- No echo cancellation yet: wear headphones.
- `--json`: new events `ringing` and `accepted`, new values `audio_delay_ms` and `picture_memory`.
- Fixed: where the system sets the hard limit of core files to 0, a crash handler could still get the memory of a call.

## 0.4.1 (2026-12-26)

- Amsel is also available as a package for Arch Linux.

## 0.4.0 (2026-12-26)

- Lalia is renamed to Amsel: the command is now `amsel`. After an update, remove the old `lalia` from where you installed it.
- Links of older versions no longer work. Replace `web/index.html` together with the program; the guest page says so for an old link.
- New icon in a light and a dark version, also as the icon of the guest page.

## 0.3.0 (2026-12-26)

- Picture and sound are encrypted from end to end, safe against future quantum computers, in every browser. There is no call without it. What stays visible is in `docs/development/security.md`.
- Links hold a secret of 256 bits and have a new format: replace `web/index.html` together with the program. A link of an older version is refused with a message.
- The guest needs Safari 17, Chrome 141, Firefox 130 or newer. An older browser is told so before it asks for the camera.
- Both sides show a check code of six digits which reveals somebody in between.
- Guest page: a preview before joining, joining with sound only, buttons for microphone and camera, and the check code and values of the call under “More”.
- `--json`: new event `code`, new reason `unconfirmed`, and `sealed`, `opened` and `refused` in `stats`.

## 0.2.0 (2026-12-26)

- `--stats`, `--json` and the summary tell delay, loss and rates, and why a picture is less good.
- Cameras with JPEG at full size are used at full size, dim light lowers the frame rate, and an unusable camera is named with a way out.
- Lost sound packets are bridged, and pauses cost almost no data.
- After lost packets the picture is back sooner.
- On a narrow network the picture keeps moving and gets less sharp, and the data rate stays at most 6 % above its limit.
- A broken connection is shown on both sides and restored by itself. A broken packet no longer ends the call.
- Guest page: a new link in the open tab works, errors name a way out, and a guest without a camera joins with sound only.
- A link expires after 60 minutes, messages never repeat its secret, and the guest page runs only its own script.
- The program gives up rights it does not need and no longer wakes up 100 times a second.

## 0.1.0

- First version: one call by link, from the program to a guest in the browser.
