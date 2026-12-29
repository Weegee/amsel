# Abschluss-Audit vor 0.6.0

2026-12-29, Stand 857d64a, verglichen mit v0.5.0.

**Ergebnis:** Kein Fehler, der das Release aufhält. Die Last ist nicht gestiegen, Bild und Ton sind auf jedem Weg von Ende zu Ende verschlüsselt. Geändert ist nur Doku.

| Punkt | Befund | Beleg |
|---|---|---|
| Verschlüsselung | Bild und Ton auf jedem Weg gleich geschützt. Klartext nur beim Suchen des Wegs (Router, STUN, TURN-Steuerung, eigener Vermittler) | [post-quantum.md](post-quantum.md#wege-von-außen) |
| Last | keine Verschlechterung | Tabelle unten |
| Farben des Gastbilds | Decoder meldet die Kodierung richtig; Sway 1.11 kann sie nicht entgegennehmen. Unter KWin sollten die Farben stimmen (abgeleitet) | [window.md](window.md#offen) |
| Kontakte | nirgends sichtbar oder versprochen. Der Unterbau liegt in `core/` (wird nicht aufgerufen) und in der Gastseite (`web/sw.js`: Push-Empfang und Kontaktspeicher; `web/index.html`: Weg `#ring=` mit Texten); er bleibt unsichtbar, weil nirgends ein Push-Abo angelegt wird | Suche in README, CHANGELOG, Hilfe, Gastseite, App, `src/` |
| Bedienung | Anruf beginnen, beitreten, Vermittler eintragen, auflegen: nichts Blockierendes. Texte Englisch und Deutsch vollständig | Bilder aus `make check`; 310 Meldungen, 96 Texte der Seite, 99 der App |

`make check` und `make check-apk` (Emulator) liefen am 2026-12-29 ohne FAIL; einzige Warnung: WebKit bietet keinen quantensicheren Transport an.

## Last

Anruf mit 720p und 30 Bildern, Testbild und Testton, Programm ohne Fenster (`--no-window`), Gast in Chromium. Je fünf Läufe zu 30 s, abwechselnd, Median.

| Kennzahl | v0.5.0 | jetzt | Verhältnis |
|---|---|---|---|
| Programm, CPU in % eines Kerns | 3,5 | 3,4 | 0,95 |
| Programm, Speicher in MiB (PSS) | 207 | 201 | 0,97 |
| Programm, Aufwachen je s | 789 | 783 | 0,99 |
| Gast (ganzer Browser), CPU | 19,2 | 18,5 | 0,96 |
| Gast, Speicher in MiB | 360 | 331 | 0,92 |
| Gast, Aufwachen je s | 3008 | 3015 | 1,00 |

**Absolute Werte UNVERIFIED:** Der Rechner war belegt (Last 1 bis 10). CPU streut beim Programm von 3,3 bis 5,7 %, beim Gast von 17 bis 35 % (bis zum Doppelten), der Speicher des Gastes von 286 bis 417 MiB. Verhältnisse nahe 1 heißen „kein Unterschied messbar“.

Einzelwerte: [evidence/audit-2026-12-29.jsonl](evidence/audit-2026-12-29.jsonl). Nachmessen: [evidence/audit-load.py](evidence/audit-load.py), Aufruf steht darin.

## Nicht geprüft

- Messungen an echten Geräten: Intel-Laptop, Handy, iPhone, KWin.
- Das Fenster in dieser Last; sein Vergleich steht in [measurements.md](measurements.md#fenster-ohne-gtk-vorher-und-nachher).
- Mitschnitt der Pakete auf den Wegen von außen; die Aussage folgt aus dem Schichtaufbau.
