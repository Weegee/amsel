# Anforderungen und Stand

Stand 2026-12-28.

**Ergebnis:** Der direkte Anruf per Link steht, mit Fenster, Bild und Ton. Der Weg von außen ist gebaut, aber es läuft noch kein Vermittler. Klingeln und Kontakte fehlen.

| Anforderung | Stand | Beleg oder Lücke |
|---|---|---|
| Alle kommen zurecht, auch ohne Technikwissen | teilweise | Gastseite hat je Schritt einen Hauptknopf; das Programm startet als Befehl im Terminal, dann Fenster mit Einführung |
| Meist zu Hause, manchmal unterwegs | teilweise | Router öffnet den Port (PCP, UPnP), sonst hilft ein eigener Vermittler; `tests/outside.py`. Echte Router und Mobilfunk ungeprüft |
| Zuerst direkt ohne Server | erfüllt | `tests/call.py`, „the browser only knows the addresses of the link and no ICE server“ |
| Danach eigener Heimserver, dann öffentliche Vermittler | teilweise | Eigene Vermittler mit `amsel relay`, öffentlich nur STUN; [relays.md](relays.md) |
| Bild und Ton laufen direkt | erfüllt | keine ICE-Server; `tests/call.py` |
| Link für einen Anruf, höchstens 1 Stunde | erfüllt | `core/src/net.rs`, `VALID`; Test `an_expired_link_admits_nobody` |
| Klingeln und Annehmen, vorher sieht der Gast nichts | teilweise | Fenster fragt „Annehmen?“, `tests/window.py`; es klingelt nicht, und die Gastseite zeigt schon „verbunden“ |
| Vergleichscode hinter einem Schloss | erfüllt | Gastseite unter „Mehr“, Programm beim Annehmen und unter „Mehr“; `tests/call.py`, „page and program show the same check code“ |
| Die Gegenseite darf die Internetadresse sehen | erfüllt | Adresse steht im Link |
| Vorschau, dann Wahl mit oder ohne Bild | erfüllt | [Gastseite](views/guest-page/README.md); `tests/test_page.py` |
| Schlechtes Netz: erst Schärfe senken, Ton geht vor | erfüllt | `tests/call.py`, `narrow-1000`, `narrow-600`, `narrow-300` |
| Eigenes natives Programm für Linux, schnell und sparsam | teilweise | Rust-Programm mit Fenster steht; Verbrauch: [measurements.md](measurements.md) |
| Fenster ohne GTK | erfüllt | Direkt auf Wayland gezeichnet; [window.md](window.md) |
| Eigene native App für Android, schlank und schnell | geplant | [planned.md](planned.md) |
| Telefon (Android) und zwei Linux-Rechner klingeln | geplant | Das Telefon kann heute nur als Gast im Browser |
| Anruf zwischen Telefon und Rechner verschieben | geplant | |
| Kontakte mit einem Tipp | geplant | |
| Gruppenanrufe irgendwann | nicht jetzt | |
| Kein Bildschirmteilen, kein unscharfer Hintergrund, kein Chat | erfüllt | nicht gebaut |
| Öffentlich, sobald es stabil läuft | geplant | |
| Kein Konto, am iPhone keine App | erfüllt | `tests/call.py` mit Chromium, Firefox, WebKit |
| Freie Software ohne Anbieterbindung | erfüllt | `LICENSE` (GPL-3.0-or-later) |
| Freie Formate | teilweise | Opus ist frei, H.264 ist patentbelastet |
| Hardware wird genutzt | erfüllt | `vah264enc`, `vah264dec`; Test `pictures_survive_encoding_and_decoding_in_hardware` |
| Einstellungen | teilweise | `--size`, `--camera`, `--software`; im Gespräch Mikrofon, Kamera und Wahl der Geräte auf beiden Seiten |
| Grund für schlechte Qualität und Rat | teilweise | Eine Regelliste für beide Seiten: [troubles.md](troubles.md); im Fenster und auf der Gastseite als Karte mit Rat, dazu Live-Werte und Verlauf |
| Technische Werte während des Anrufs | erfüllt | `--stats`, `--json`; Gastseite unter „Mehr“ |
| Hilfreiche Hinweise bei Fehlern | erfüllt | `tests/test_page.py`, Fehlertexte |
| Wenig CPU, Speicher und Datenrate | teilweise | [measurements.md](measurements.md) |
| Nebenbei andere Apps nutzen | teilweise | Am Telefon ungeprüft |
| Durchgehend quantensicher verschlüsselt | teilweise | Bild und Ton ja, der Transport darunter in Chromium und Firefox, in Safari noch nicht: [security.md](security.md#quantensicherheit) |
