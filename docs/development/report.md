# Prototyp: Anruf nur über einen Link

Auftrag: belegen oder widerlegen, dass ein Browser nur mit einem Link einem Rust-Programm beitritt, mit Bild und Ton in beide Richtungen. Stand: 2026-12-25, Rechner sd (Steam Deck OLED, SteamOS).

**Ergebnis: Es geht, ohne Vermittler, ohne Relais und ohne Änderung an str0m. Belegt in Chromium, Firefox und WebKit auf einem Rechner ohne Netz nach außen. Der Prototyp lief auf keinem iPhone.**

Nachtrag: Am 2026-12-26 lief ein Anruf zwischen dem späteren Programm und einem iPhone rund 20 Minuten ohne Abbruch. Was dabei offen blieb, steht in `security.md`, „Nicht geprüft“.

## Bewiesen

- Bild und Ton in beide Richtungen: Chromium 161 für 30 s bei 540p und 720p, Firefox 162 und WebKit 27.2 für 12 s (belegt; in etwa 1 von 5 Läufen stockt das Bild von WebKit, siehe unten).
- Kein Paket verlässt den Rechner; erlaubt sind nur Bekanntmachungen im eigenen Netzabschnitt (belegt).
- Falsches Geheimnis und zweiter Gast werden abgewiesen; nach dem Gespräch ist der Link wertlos (belegt, Chromium).
- Das Programm kodiert und dekodiert in Hardware (VA-API), Ausweichweg in Software (belegt in Tests).

## Nicht bewiesen

- Safari auf dem iPhone: WebKit unter Linux hat andere Kamera, Kodierer und Rechte (beim Prototyp nicht geprüft, zum späteren Anruf siehe oben).
- Verbindung über Router, IPv6 aus dem Internet und Mobilfunk (nicht geprüft).
- Echte Kamera (`--camera`), Mikrofon und Akkuverbrauch (nicht geprüft).
- WebKit unter Linux sendet kein Bild, sobald man seine Testkamera um 960×540 bittet; die Seite bittet um 1280×720 (belegt, Ursache nicht untersucht). Auch bei 1280×720 hört es in etwa 1 von 5 Läufen auf zu senden, nachdem WebRTC selbst das Bild verkleinert hat, einmal schon nach dem ersten Bild (abgeleitet: Kodierer unter Linux).

## Werte mit Chromium, Mitte aus drei Läufen

| Wert | 540p | 720p |
| --- | --- | --- |
| Seite öffnen bis erstes Bild | 230 ms | 332 ms |
| Programm → Browser | 916 kbit/s | 1661 kbit/s |
| Browser → Programm | 481 kbit/s | 576 kbit/s |
| CPU-Zeit des Programms je Bildpaar | 2,93 ms | 3,02 ms |
| Kodieren und Dekodieren im Programm | Hardware | Hardware |
| Kodieren und Dekodieren im Browser ohne Fenster | Software | Software |

Die Werte stammen von künstlichem Bild ohne echtes Netz. Die Datenrate zum Browser liegt über den Höchstwerten des Kodierers (800 und 1500 kbit/s); warum, ist nicht untersucht.

## Schutz

Ohne den Link gibt es keine Antwort. Wer sich dazwischenschaltet, scheitert an den Fingerabdrücken. **Nicht geschützt:** wer den Link vor dem Gast öffnet, ist der Gast; wer den Ort der Gastseite verändert, kann den Link lesen. Wer auf dem Netzweg sitzt, sieht Adressen und Datenmenge und kann stören, aber nicht mithören. Mehr in den [Belegen](evidence/prototype.md).

## Selbst prüfen mit Laptop und iPhone

Laptop mit Arch oder CachyOS. Diese Schritte hat niemand ausgeführt (nicht geprüft).

1. Installiere die Pakete:
   ```bash
   sudo pacman -S --needed base-devel rust clang cmake gettext gst-plugins-base gst-plugins-good gst-plugins-bad gst-plugins-ugly gst-libav gst-plugin-va
   ```
2. Baue das Programm im Projektordner:
   ```bash
   make build
   ```
3. Lege `web/index.html` an einen eigenen Ort mit HTTPS, zum Beispiel GitHub Pages. `SEITE` steht unten für seine Adresse, `https://…`.
4. **Stufe 1, iPhone im selben WLAN, im Router nichts öffnen.** Läuft eine Firewall, frage `amsel firewall` und erlaube Gäste mit `amsel firewall allow`.
5. Starte den Anruf:
   ```bash
   target/release/amsel call --page=SEITE
   ```
6. Schicke den Link an das iPhone und öffne ihn in Safari.
7. Tippe auf **Beitreten** und erlaube Kamera und Mikrofon.
8. Achte darauf: bewegtes Testbild und Ticken auf dem iPhone; am Laptop `Connected.`. Tippe nach 30 s auf **Auflegen**; die Zusammenfassung zeigt dekodierte Bilder und eine Tonspitze über 0 %.
9. Öffne den Link noch einmal. Er darf nicht mehr verbinden.
10. **Stufe 2, iPhone im Mobilfunk:** Gib im Router UDP 27843 für den Laptop frei (bei IPv6 für seine feste Adresse) und wiederhole 5 bis 9. Nur mit IPv4 ergänzt du `--address=ÖFFENTLICHE_IPV4`.
11. Lösche danach die Freigabe und, falls gesetzt, die Regel: `amsel firewall remove`.

| Wenn | Dann |
| --- | --- |
| **Beitreten** ist grau | Link ganz kopieren; die Seite muss `https://` haben. |
| Keine Verbindung in Stufe 1 | Selbes WLAN, kein Gastnetz; `amsel firewall` prüfen. |
| Keine Verbindung nur in Stufe 2 | Freigabe und Adresse prüfen; bei DS-Lite geht nur IPv6. |
| Bild ohne Ton | Stummschalter und Lautstärke am iPhone prüfen. |

Melde zurück: iOS-Version, Stufe, PASS oder FAIL und die Zusammenfassung vom Laptop ohne den Link.
