# Changelog

## Unreleased

- Contacts, a first version: `amsel contact add NAME` shows a code which the guest page on the home screen of an iPhone scans, then `amsel call NAME` makes that phone show a notification. Not tried on a real iPhone yet, see `docs/contacts.md`. Update the guest page for this. Also new: screen readers such as Orca now find and press the buttons of the window, see `docs/screen-reader.md` (not yet tried with Orca).
- `man amsel` explains every command and option, and `amsel log --help` those of the debug log, in English and German.
- `amsel call` works without `--page`: links open <https://weegee.github.io/amsel-guest/>. Name your own page for good with `page=` under `[call]` in `~/.config/amsel/amsel.conf` or with `AMSEL_PAGE`, see `docs/guest-page.md`.
- Android: new “Settings” on the start page and under “More”, with your own guest page and the help. The camera no longer stays on when you switch away before you join or let a guest in. With Amsel open, a waiting guest is no longer a pop-up which could swallow your tap on “Accept”. A touch gives the buttons of a call their four seconds again, as on the guest page. They no longer vanish just after you tapped one.
- Android: new “Settings” on the start page and under “More”, with your own guest page and the help. The app takes the colours of your system (Material You), with the most important button and “Check” in pink. Its introduction now comes at the first start and explains each permission where it asks for it. What is missing is explained again before a call, with a way to the settings once Android asks no more.
- Fixed: with a VPN such as Mullvad, on your side or your guest's, no call came about in the same Wi-Fi. The VPN has to allow the local network, see `docs/outside.md`. A guest in Firefox with a VPN still needs a server of your own. With a VPN, Amsel never tells a guest or a server the public address the VPN hides, and does not ask your router to open a port. It says so if the VPN shuts off the home network, or if your network changed after the link was made (Android too). Also fixed: turning a VPN on during a call no longer leaves it silent. A guest with Amsel finds the new way, and on your side Amsel says why the connection broke.
- Android: new “Settings” on the start page and under “More”, with your own guest page and the help. The app takes the colours of your system (Material You), with the most important button and “Check” in pink. Its introduction now comes at the first start and explains each permission where it asks for it. What is missing is explained again before a call, with a way to the settings once Android asks no more. The camera no longer stays on when you switch away before you join or let a guest in. With Amsel open, a waiting guest is no longer a pop-up which could swallow your tap on “Accept”. A touch gives the buttons of a call their four seconds again, as on the guest page. They no longer vanish just after you tapped one. While your own picture is large, as before a talk, it needs much less graphics memory. “Cancel” before the call leads straight back to the start, without “The call has ended”.
- If ufw or firewalld keeps guests out, Amsel says so before the call and asks once whether it may add a lasting rule for home networks, see `docs/outside.md` and `amsel firewall`. For this, every call now uses UDP port 27843, or a free one if that is taken. With ufw, a guest with the Android app in your own Wi-Fi gets in without that rule.
- `--json`: `stats` and `ended` name in `interface` what the call runs over: `wlan`, `lan`, `mobile`, `tunnel` or `other`. The report names it as well, without addresses. `stats` names in `refused_why` why the last frame was refused.
- Guest page: until you accept the call, your guest is told to wait, and the clock starts only then. If you decline, the page says that the call was not accepted. It also says before that the browser may ask for access to your local network, and waits longer while it may be asking. A microphone which gives no sound is also told after the page had to connect anew, for example for a stuck picture. Update the guest page for this. If the browser offers no address of its own and nothing answers (probably the case in Vanadium on GrapheneOS), it names the setting “WebRTC IP handling policy”. Fixed, security: a guest in Safari could send the first moments of a call without the encryption from end to end, only with that of the connection (seen with WebKit for Linux). Your side never showed them, now nothing is sent before the encryption runs.
- Your own TURN server: Amsel speaks DTLS to it if the server has a certificate with an ECDSA key, so the network no longer sees what it asks. `amsel relay check` tells if it cannot, and `--json` names it as `turn_dtls` in `link`.
- The window on the PC and the guest page look more like the phone: round buttons, the main one and “Check” in rose, borders and focus easier to see, German “Prüfcode” instead of “Prüfzahl”. The window’s green and orange signs can now be seen on its light background too. The guest page has the logo and Atkinson Hyperlegible (a copy of your own needs the font files), and very large text no longer pushes “Accept” off it.
- The window on the PC looks more like the phone: round buttons, the main one and “Check” in rose, borders and focus easier to see. German: “Prüfcode” instead of “Prüfzahl”.
- The window on the PC looks more like the phone: round buttons, the main one and “Check” in rose, borders and focus easier to see. German: “Prüfcode” instead of “Prüfzahl”. Its green and orange signs can now be seen on the light window too. The window before and after a call, and the Android app, show the logo beside or above the name.
- Android: a trouble shows as a card, and “How the call is doing” has what happened, live values and buttons to share a report or a log.
- Guest page: new look with the logo, the typeface Atkinson Hyperlegible and the main button in rose instead of blue. A copy of your own needs the new font files too.
- Guest page: with very large text on a small screen, “Accept” and the top of the introduction no longer lie outside the screen.

## 0.6.0 (2026-12-29)

- Guests outside your network get in without `--address` and `--port`: your router opens the port, or a public server of Cloudflare helps, which sees your IP address. If neither is enough, add your own server with `amsel relay window` or `amsel relay`, see `docs/outside.md`.
- Amsel notices troubles in a call, repairs what it can and otherwise says what helps. `amsel report` prints a report without links, addresses, picture or sound, also of the guest. `--json`: new events `trouble` and `report`.
- Better sound: your guest no longer hears themselves when you use speakers, background noise is removed (switch under “More”) and your voice is more even and clearer.
- The connection is now safe against future quantum computers as well, in Chrome and Firefox (`transport` in `stats` with `--json`). Links have a new format: update the guest page together with the program.
- Window and guest page: help under “More” (window: also H), “Check” next to the lock (window: also F2), a tap on the small picture exchanges the pictures (window: also V).
- Window: about 30 % less memory, the colours of the desktop, Ctrl+C copies an error. Packages now need Cairo, Pango, libxkbcommon and Wayland instead of GTK 4 and the GStreamer plugin `gtk4`.
- Guest page: can be added to the home screen and starts without network (a copy needs all files of `web/` except `mlkem/`), has a button to change the camera and takes camera and microphone anew after the phone was locked.
- New: a debug log on your computer, on by default, without links, addresses or what you say and show; see `amsel log`.
- Android: a first test app (arm64-v8a, Android 14 or later) as an APK at the release, with calls by link.
- Fixed: connecting to a quick browser took longer than needed, and large text on a very small screen could push your picture off the guest page.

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
