# Belege zum Prototyp

Stand: 2026-12-25, Rechner sd. Zusammenfassung in [report.md](../report.md).

## Verfahren

Der Gast lässt sein Angebot unverändert. Er packt, was das Programm wissen muss, signiert mit HMAC-SHA256 aus dem Geheimnis des Links, samt seinem ICE-Passwort in den ICE-Namen der Gegenseite. Das Programm liest ihn aus dem ersten STUN-Paket und legt erst dann eine Sitzung an. Die Idee, das Passwort im Namen zu tragen, stammt aus libp2p WebRTC Direct v2: https://github.com/libp2p/specs/tree/master/webrtc (nur die Idee, kein Code).

Link, Teil hinter `#`, als Base64url (belegt, `src/link.rs`): Version (1 Byte), Geheimnis (16), Fingerabdruck des Programms (32), Port (2), dann je Adresse 4 oder 6 und die Bytes.

ICE-Name der Gegenseite im ersten Paket (belegt, `src/link.rs` und `web/index.html`):

| Teil | Länge | Inhalt |
| --- | --- | --- |
| Kennung | 6 Zeichen | `amsel1` |
| Daten in Base64 | 80 Zeichen | die 60 Bytes darunter |
| Passwort des Gasts | 24 Zeichen (Firefox 32) | aus seinem eigenen Angebot |

| Bytes | Inhalt |
| --- | --- |
| 0 bis 31 | SHA-256-Fingerabdruck des Zertifikats des Gasts |
| 32, 33, 34 | Nutzdatentypen für Opus, H.264 und Wiederholungen |
| 35 | Kennungen der Kopfzeilen für Mediennummer und Transportzähler |
| 36 bis 47 | drei SSRCs: Ton, Bild, Wiederholungen |
| 48 bis 59 | HMAC-SHA256 über Bytes 0 bis 47, Name des Gasts und Passwort, auf 12 Bytes gekürzt |

## Fundstellen

- str0m 0.26.0 (MIT oder Apache-2.0) reicht ohne Patch: `StunMessage::parse`, `split_username` und `verify` sind öffentlich (Crate `is` 0.12.1, `src/stun.rs:121`, `:264`, `:392`), die Direct API steht in `src/change/direct.rs:77` bis `:311` (belegt).
- `is` 0.12.1 stürzt ab, wenn es einen STUN-Namen über 128 Zeichen sendet (`src/stun.rs:1093`, `src/agent.rs:1820`). Das Format braucht 115 Zeichen bei Chromium und WebKit, 127 bei Firefox; längere weist das Programm vorher ab (belegt).
- libwebrtc und WebKits Kopie erlauben 4 bis 256 Zeichen im ICE-Namen (`p2p/base/transport_description.cc`, `p2p/base/p2p_constants.cc`; Recherche `20261225-194155-sd-webrtc-in-browsers-state-of-december-2026`).
- Chrome fragt für WebRTC ins Heimnetz derzeit nicht nach; geplant ist es (dieselbe Recherche).
- Safari braucht HTTPS mit vertrautem Zertifikat. GitHub Pages genügt und sieht die IP-Adresse des Besuchers, nicht den Teil hinter `#`. H.264 als 42e01f und 640c1f ist zuletzt für Safari 18.4.1 belegt (Recherche `20261225-194155-sd-webrtc-home-test-in-iphone-safari-on-ios-26-and-27`).
- FRITZ!Box: **Internet → Freigaben → Portfreigaben → Gerät für Freigaben hinzufügen → Neue Freigabe**, Protokoll UDP. Nicht jede Beschriftung von FRITZ!OS 8 ist belegt; bei IPv6 zählt die feste Interface-ID, bei DS-Lite geht nur IPv6 (Recherche `20261225-194155-sd-fritz-box-udp-port-release-ipv4-ipv6-and-iphone-mo`).
- Playwrights WebKit nutzt libwebrtc wie Safari, aber andere Kamera, Kodierer und Rechte: https://playwright.dev/docs/browsers

## Schutz und Grenzen

| Angriff | Ergebnis | Grundlage |
| --- | --- | --- |
| Fremder ohne Link findet den Port | keine Antwort, keine Sitzung | belegt, Modultest |
| Falsches Geheimnis | abgewiesen | belegt, Modultest und Chromium |
| Gast nennt einen fremden Fingerabdruck | DTLS scheitert | belegt, Modultest |
| Zweiter Gast mit gültigem Link | abgewiesen, der erste bleibt | belegt, Modultest und Chromium |
| Link nach dem Gespräch | verbindet nicht, auch nicht mit dem nächsten Anruf auf demselben Port | belegt, Chromium |
| Jemand gibt sich als Anrufer aus | scheitert am Fingerabdruck im Link | abgeleitet |
| Erstes Paket wird erneut abgespielt | scheitert an DTLS, weil der private Schlüssel des Gasts fehlt | abgeleitet |
| Jemand öffnet den Link vor dem Gast | **nicht verhindert** | abgeleitet |
| Veränderter Ort der Gastseite | **nicht verhindert**, fremder Code könnte den Link lesen | abgeleitet |
| Jemand auf dem Netzweg | sieht Adressen, Datenmenge und das ICE-Passwort des Gasts, kann stören, nicht mithören | abgeleitet |

Das ICE-Passwort des Gasts steht offen im ersten Paket. Es erlaubt Stören, nicht Mithören.

## Messwerte

Testbild (Zonenplatte) und Testton, alle Pakete über die Schleife des Rechners, Browser ohne Fenster. Die Dateien liegen nach `make check` in `target/e2e/`; die Kopien der drei Läufe in `target/runs/` sind nicht versioniert. „Zum Browser“ und „vom Browser“ zählt der Browser als RTP-Nutzdaten. Die CPU-Zeit ist die des ganzen Programms je Paar aus gesendetem und empfangenem Bild.

| Datei | erstes Bild im Browser, ms | erstes Bild im Programm, ms | zum Browser, kbit/s | vom Browser, kbit/s | CPU ms | CPU % eines Kerns |
| --- | --- | --- | --- | --- | --- | --- |
| `1-chromium-540.json` | 229 | 161 | 916,3 | 480,8 | 2,85 | 8,5 |
| `2-chromium-540.json` | 230 | 170 | 916,5 | 480,8 | 2,93 | 8,8 |
| `3-chromium-540.json` | 236 | 161 | 910,9 | 480,8 | 2,98 | 8,9 |
| `1-chromium-720.json` | 339 | 226 | 1670,4 | 576,0 | 3,07 | 9,2 |
| `2-chromium-720.json` | 325 | 226 | 1660,5 | 576,0 | 3,02 | 9,0 |
| `3-chromium-720.json` | 332 | 226 | 1660,5 | 576,0 | 3,01 | 9,0 |
| `firefox.json` (540p, 12 s) | 552 | 190 | 926,9 | 284,2 | 2,75 | 8,2 |
| `webkit.json` (540p vom Programm, 12 s) | 795 | 360 | 944,2 | 1338,1 | 2,59 | 7,6 |

- **Programm:** `vah264enc` und `vah264dec` in allen Läufen. Grafikeinheit bei 540p etwa 10 % Kodieren und 3 % Dekodieren, bei 720p 14 % und 3 %, dazu rund 9 % Rechenwerk.
- **Chromium:** kodiert mit OpenH264, dekodiert mit FFmpeg, also in Software. Firefox und WebKit nennen den Kodierer nicht.
- **WebKit:** sendet 1280×720, deshalb die höhere Rate vom Browser.

## Rechner und Versionen

Steam Deck OLED (AMD Custom APU 0932), SteamOS, Kernel 7.3.9-valve1. Im Container: GStreamer 1.28.2, Rust 1.93.1, Mesa 26.2.4, Playwright 1.66.1 mit Chromium 161.0.8219.4, Firefox 162.0.1 und WebKit 27.2.

## Befunde beim Testen

- **Ton ohne Bild:** Das Programm blieb stumm, wenn nie ein Bild ankam. Behoben, Test `sound_arrives_without_pictures` (belegt).
- **WebKit und die Kameragröße:** Bittet der Test die Testkamera um 960×540, kodiert WebKit unter Linux kein Bild (0 Bilder in fünf Läufen). Ohne die Bitte kamen in fünf Läufen 343 bis 351 Bilder an. Der WebKit-Test verzichtet deshalb darauf (belegt, Ursache nicht untersucht).
- **WebKit stockt:** Der Vorversuch sah das Senden in 2 von 5 Läufen nach rund 114 Bildern enden. Im fertigen Test stockt WebKit in etwa 1 von 5 Läufen, auch bei 1280×720, nach einer Verkleinerung durch WebRTC selbst, einmal schon nach dem ersten Bild (abgeleitet: Kodierer unter Linux). Der Test meldet das als WARN, wenn alle kodierten Bilder angekommen sind.
- **WebKit unter Last (2026-12-30):** Mit der Android-App als Gegenseite, der Browser auf einem einzigen Kern, hörte WebKit in 6 von 16 Anrufen binnen Sekunden auf zu kodieren, obwohl seine Kamera weiterlief. In 3 von 16 dekodierte es die Bilder der App (über 200), das Videoelement blieb trotzdem leer (`videoWidth` 0, nicht angehalten, Spuren aktiv); den Bildstrom neu zu setzen half nur in einem der drei. Mit dem Linux-Programm als Gegenseite blieb das Element in 112 Anrufen nie leer. Die Ursache in WebKit ist nicht untersucht, für Safari sagt das nichts. `tests/app_call.py` wiederholt den Anruf höchstens zweimal, und nur wenn die Zähler von WebKit einen dieser beiden Fehler belegen und nichts anderes fehlschlug.

## Wiederholen

```bash
make check
tests/box.sh offline bash -c '. tests/net.sh && python3 tests/call.py chromium-540 chromium-720'
tests/box.sh offline bash -c '. tests/net.sh && python3 tests/call.py firefox webkit'
```

## Nicht ausgeführt

iPhone und Safari, Mobilfunk, Router und Portfreigabe, IPv6 aus dem Internet, ufw, echte Kamera und echtes Mikrofon, Bau auf Arch oder CachyOS, Akkumessung.
