# Changelog

## Unreleased

- Your guest no longer hears themselves when you use speakers: the echo is taken out of your microphone.
- Background noise is removed and your voice gets an even loudness. To keep the noise, for music for example, switch off “Remove background noise” under “More”; Amsel remembers it.
- Your voice is sent with 64 kbit/s instead of 32, and with 24 on a narrow network.
- The window no longer uses GTK: Amsel draws it itself, straight on Wayland, and the picture of your guest goes to the screen without passing through the program. It looks and works as before and needs less memory.
- Packages: GTK 4 and the GStreamer plugin `gtk4` are no longer needed; Cairo, Pango, libxkbcommon and Wayland are.
- In the window of a failed call, Ctrl+C copies the message; it can no longer be marked with the mouse.
- The connection itself is now safe against future quantum computers as well, in Chrome and Firefox; `--json` names its protection as `transport` in `stats`. Safari does not offer that yet; picture and sound are safe from end to end there too, and the lock in the window says so.
- Guest page: can be added to the home screen as an app. It starts without network, asks you to paste the link you were sent, and takes camera and microphone anew after the phone was locked. A copy of the page needs `manifest.webmanifest`, `sw.js` and the three PNG files of `web/` beside it.
- Help for people without technical knowledge under “More”, in the window (also with H) and on the guest page, also without network. A hint says how to get the buttons back each time they go; it can be switched off there.
- “Check” next to the lock until the digits of the call were compared once; a tap or click shows them. In the window also with F2.
- A tap or click on the small picture exchanges the two pictures (window: also V). On the guest page a sign on the own picture changes the camera during the call.
- Window: buttons, keyboard focus and the sign for a switched off microphone take the colours of the desktop, also when they change while it is open.
- In dim light the camera no longer drops to a few pictures per second: below 15 its rate is held, the window says that there is little light, and it tries again when it gets brighter.
- New: a debug log in `~/.local/state/amsel/log/`, on by default, without links, addresses or what you say and show. It stays on your computer. `amsel log` shows, opens and deletes it; off with `enabled=false` in `~/.config/amsel/amsel.conf`; options `--log-level` and `--log-file`.
- Android: a first test app for Android 14 and later, as an APK at the release. It creates links, opens them, and makes the call with picture and sound. It has no help, no “More” and no exchange of the two pictures yet.
- Fixed: connecting to a quick browser took at least 50 ms longer than needed, and on a very small screen with large text the own picture could reach beyond the top edge.
- Android: a first test app for Android 14 and later, as an APK at the release. It only checks itself; calls do not work in it yet.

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
