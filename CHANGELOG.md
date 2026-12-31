# Changelog

## 0.7.0 (2026-12-31)

- Fixed, security: a guest in Safari could send the first moments of a call without the end-to-end encryption, only with that of the connection (seen with WebKit for Linux; your side never showed them). Now nothing is sent before it runs. Update your own copy of the guest page, for this as for contacts and the waiting notice.
- Contacts, a first version: `amsel contact add NAME` shows a code for the guest page on an iPhone home screen, `amsel call NAME` then notifies that phone. “Contacts” in the sidebar of the PC window does both, removes with “Undo” and says whether the notification left. The Android app has “Contacts” on the start page to add, call and remove them. Not tried on a real iPhone, see `docs/contacts.md`. Screen readers such as Orca now find and press the window’s buttons (not tried with Orca, see `docs/screen-reader.md`).
- Guest page address: links now open <https://amsel-app.github.io/> without `--page`; old links work, on Android allow the new address once in the settings. Set your own with `page=` under `[call]` in `~/.config/amsel/amsel.conf`, with `AMSEL_PAGE` or in the window under “Settings”, see `docs/guest-page.md`.
- VPN such as Mullvad, fixed: on either side, calls in the same Wi-Fi now come about if the VPN allows the local network (Firefox guests still need your own server). Turning it on during a call no longer leaves it silent. Amsel never reveals the hidden public address, asks the router for no port, and says if the VPN or a changed network stops a call (Android too) and why it broke, see `docs/outside.md`.
- Firewall and troubles: if ufw or firewalld keeps guests out, Amsel asks once to add a lasting rule for home networks (`amsel firewall`). Calls now use UDP port 27843, or a free one. With ufw, the Android app in your Wi-Fi needs no rule. Amsel now also says when the other side may hear itself or your microphone is overdriven, and on the PC when your picture is black, a chosen device is gone or the sound system restarted (not tried with real devices).
- Guest page: your guest is told to wait until you accept (the clock starts only then), that you declined, or that the browser may ask for local-network access (and it waits longer then). A silent microphone is also told after reconnecting. It names the setting “WebRTC IP handling policy” if the browser offers no address. “Accept”, the introduction and the advanced values fit small screens with large text.
- Android: the app tells you at its start about a newer version and installs it with a tap (switch off under “Settings”; install 0.7.0 once by hand or with Obtainium, see `docs/updates.md`). Also “Settings” with your own guest page and help, an introduction which explains each permission (again before a call, if missing), and troubles as cards with live values and reports, which a guest can send straight to the other side. The camera stops when you switch away, a touch keeps the call’s buttons for four seconds, pop-ups no longer cover “Accept”, the preview needs less graphics memory and “Cancel” leads back to the start. With very large letters the words scroll instead of pushing the call’s buttons off the screen, and buttons side by side are no longer cut off. New look: rows in cards on a warm ground, everything to tap near the thumb, “Back” and “Done” always at the same place, switches instead of boxes, and pages of their own for “Paste a link”, the guest page and each contact. “Settings” has “Mode” (as the system, light, dark) and “Pure black”, which is on in dark mode; the colours no longer follow the wallpaper.
- Outside your Wi-Fi: calls between two home networks now come about directly without a server of your own, even if no router opens a port, also with links from the Android app. You and your guest tell each other your addresses at two public servers (Nostr), which see your IP addresses and the time; Cloudflare sees them too. `amsel relay only on` switches all of them off, see `docs/outside.md`. Update the guest page and the app, older apps call such links incomplete. Your own TURN server is spoken to with DTLS (ECDSA certificate needed, `amsel relay check` tells).
- Look: guest page and window are tidied up, with rows in groups, switches, one rose button at a time and the same warm colours, light or dark; “Back” and “Done” are always in the same place. The page has “Settings” (the gear) for light, dark or pure black, which is on in dark mode; on the home screen it opens with “Contacts” and “Paste link”, the camera beside a name calls at once, and the backup stands below the list. The window has a sidebar with “Settings” before a call, and colour schemes no longer tint it. Both have “Prüfcode” in German, the logo (also before and after a call and on Android) and Atkinson Hyperlegible (your own copy of the page needs the font files). The Android app uses that font too; its settings offer the system font or OpenDyslexic instead, on the PC `font=` under `[window]` in `amsel.conf`. In a call, both sides now see when the other one has switched off microphone or camera (both need this version).
- Reports and command line: before 1.0.0 both sides of a call exchange their reports (switch it off before joining; `amsel report --saved` and `--delete`, see `docs/troubles.md`). `man amsel` explains every command and option, `amsel log --help` those of the debug log, in English and German. `--json` names what a call runs over in `interface` (`wlan`, `lan`, `mobile`, `tunnel`, `other`; also in the report, without addresses), `refused_why` in `stats` and `turn_dtls` in `link`.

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
