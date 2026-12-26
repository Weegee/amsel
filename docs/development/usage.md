# Anforderungen und Stand

Stand 2026-12-26.

**Ergebnis:** Der direkte Anruf per Link steht. Klingeln, Vermittler, Kontakte und quantensichere Verschlüsselung fehlen, und das Programm zeigt und spielt noch nichts ab.

| Anforderung | Stand | Beleg oder Lücke |
|---|---|---|
| Alle kommen zurecht, auch ohne Technikwissen | teilweise | Gastseite hat einen Knopf; das Programm ist ein Befehl im Terminal |
| Meist zu Hause, manchmal unterwegs | teilweise | Nur direkter Weg; Mobilfunk ungeprüft |
| Zuerst direkt ohne Server | erfüllt | `tests/call.py`, „the browser only knows the addresses of the link and no ICE server“ |
| Danach eigener Heimserver, dann öffentliche Vermittler | geplant | [planned.md](planned.md) |
| Bild und Ton laufen direkt | erfüllt | keine ICE-Server; `tests/call.py` |
| Link für einen Anruf, höchstens 1 Stunde | erfüllt | `src/net.rs`, `VALID`; Test `an_expired_link_admits_nobody` |
| Klingeln und Annehmen, vorher sieht der Gast nichts | geplant | Heute läuft Bild und Ton sofort |
| Vergleichscode hinter einem Schloss | geplant | [security.md](security.md) |
| Die Gegenseite darf die Internetadresse sehen | erfüllt | Adresse steht im Link |
| Vorschau, dann Wahl mit oder ohne Bild | teilweise | Ohne Kamera geht Ton allein (`tests/test_page.py`); Vorschau: [Entwürfe](views/guest-page/README.md) |
| Schlechtes Netz: erst Schärfe senken, Ton geht vor | erfüllt | `tests/call.py`, `narrow-1000`, `narrow-600`, `narrow-300` |
| Telefon (Android) und zwei Linux-Rechner klingeln | geplant | Das Telefon kann heute nur als Gast im Browser |
| Anruf zwischen Telefon und Rechner verschieben | geplant | |
| Kontakte mit einem Tipp | geplant | |
| Gruppenanrufe irgendwann | nicht jetzt | |
| Kein Bildschirmteilen, kein unscharfer Hintergrund, kein Chat | erfüllt | nicht gebaut |
| Öffentlich, sobald es stabil läuft | geplant | |
| Kein Konto, für den Gast keine App | erfüllt | `tests/call.py` mit Chromium, Firefox, WebKit |
| Freie Software ohne Anbieterbindung | erfüllt | `LICENSE` (GPL-3.0-or-later) |
| Freie Formate | teilweise | Opus ist frei, H.264 ist patentbelastet |
| Hardware wird genutzt | erfüllt | `vah264enc`, `vah264dec`; Test `pictures_survive_encoding_and_decoding_in_hardware` |
| Einstellungen | teilweise | `--size`, `--camera`, `--software`; nichts im Gespräch |
| Grund für schlechte Qualität und Rat | teilweise | Programm: Test `quality_names_a_cause_only_when_it_holds`; Gastseite zeigt nichts |
| Technische Werte während des Anrufs | teilweise | `--stats`, `--json`; Gastseite rechnet sie, zeigt sie nicht |
| Hilfreiche Hinweise bei Fehlern | erfüllt | `tests/test_page.py`, Fehlertexte |
| Wenig CPU, Speicher und Datenrate | teilweise | [measurements.md](measurements.md) |
| Nebenbei andere Apps nutzen | teilweise | Am Telefon ungeprüft |
| Durchgehend quantensicher verschlüsselt | geplant | Heute nicht, siehe [post-quantum.md](post-quantum.md) |
