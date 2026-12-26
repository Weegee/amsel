# Messungen

Alle Zahlen: Steam Deck (AMD), Container, je drei Läufe, Mittel ± Standardabweichung. Sie gelten nicht für luna (Intel, lüfterlos).
Neu messen: `make measure`, vergleichen: `python3 tests/compare.py ALT.json NEU.json`.

## 2026-12-26: Aufwachen ohne --json (Basis 3a472a1)

**Ergebnis:** Die Schleife wacht nicht mehr alle 10 ms auf; der gemessene Gewinn liegt in der Streuung.

| chromium-540, ohne --json | vorher | nachher | Unterschied |
|---|---|---|---|
| Aufwachvorgänge je Sekunde | 674 ± 6 | 636 ± 2 | -6 % |
| CPU, % eines Kerns | 11,1 ± 0,6 | 8,6 ± 0,3 | -22 % |

Die Läufe mit `--json` messen einen unveränderten Weg und schwanken trotzdem stärker, als ihre Standardabweichung zeigt: CPU bei 720p 12,3 und 8,9 %, erstes Bild auf der Seite 228 und 311 ms (540p), 517 und 301 ms (720p). Unterschiede dieser Größe belegen daher nichts.

Ausgangswerte mit `--json`:

| Kennzahl | chromium-540 | chromium-720 |
|---|---|---|
| Erstes Bild Seite / Programm, ms | 228 ± 9 / 161 ± 1 | 517 ± 95 / 185 ± 21 |
| Zum / vom Browser, kbit/s | 915 ± 3 / 481 ± 0 | 1637 ± 24 / 552 ± 45 |
| CPU, % eines Kerns | 9,4 ± 1,4 | 12,3 ± 0,1 |
| Speicher, MiB | 151 ± 1 | 199 ± 1 |
| Aufwachvorgänge je Sekunde | 647 ± 18 | 688 ± 6 |

## 2026-12-26: schmales Netz (Plan 010, Basis 8b353d1)

**Ergebnis:** In einem schmalen Netz steht das Bild Sekunden statt fast die ganze Zeit, der Ton bleibt lückenlos, und die Datenrate zum Browser liegt höchstens 6 % über dem Höchstwert.

Aufbau: `tests/call.py`, 720p, nur die Richtung zum Browser begrenzt (`netem` im Netz des Containers), Begrenzung 3 s nach dem Verbinden, 25 s lang. Standbild: Summe aller Strecken über 0,5 s ohne neues Bild. Bilder/s und ersetzter Ton: letzte 10 s.

| Fall | Standbild vorher, s | nachher, s | Bilder/s vorher | nachher | ersetzter Ton vorher, % | nachher | Höhe nachher |
|---|---|---|---|---|---|---|---|
| 1000 kbit/s | 22,3 ± 3,2 | 2,9 ± 1,1 | 12 ± 14 | 27 ± 1 | 16 ± 7 | 0 ± 0 | 360 bis 540 |
| 600 kbit/s | 24,1 ± 0,5 | 4,6 ± 0,0 | 4 ± 7 | 30 ± 0 | 27 ± 4 | 0 ± 0 | 360 |
| 300 kbit/s | 24,4 ± 0,3 | 6,2 ± 0,6 | 0 ± 0 | 30 ± 0 | 48 ± 6 | 0 ± 0 | 270 |
| 5 % Verlust | 0 ± 0 | 0,9 ± 0,3 | 30 ± 0 | 30 ± 0 | 4,1 ± 1,2 | 4,3 ± 0,2 | 720 |
| 10 % Verlust | 1,4 ± 0,3 | 0,7 ± 0,2 | 32 ± 3 | 30 ± 0 | 8,1 ± 1,8 | 8,6 ± 0,5 | 720 |
| Schwankung 60 ± 20 ms | 0,5 ± 0,4 | 0,8 ± 0,3 | 31 ± 1 | 30 ± 0 | 0 ± 0 | 0 ± 0 | 540 bis 720 |

Bei 5 % Verlust und bei Schwankung steht das Bild etwas länger als vorher (unter 1,1 s): Jeder Wechsel der Rate kostet beim Kodierer der GPU ein Vollbild.

Ohne Begrenzung, mit Ton, zum Browser: 540p 846 ± 12 kbit/s (vorher 915 ± 3), 720p 1527 ± 5 kbit/s (vorher 1637 ± 24). CPU 7,9 ± 0,0 und 8,5 ± 0,1 % eines Kerns (vorher 9,4 ± 1,4 und 12,3 ± 0,1, mit der oben genannten Streuung).

Ohne GPU (`--software`, Stand kurz vor der letzten Feinabstimmung der Korrektur): Standbild 0, 1,0 und 3,1 s bei 1000, 600 und 300 kbit/s, 0 und 1,4 s bei 5 und 10 % Verlust, ersetzter Ton bei schmalem Netz 0 %. CPU 26 ± 0 % (540p) und 38 ± 3 % (720p), Bild zum Browser 773 ± 1 und 1372 ± 3 kbit/s. Bei 1000 kbit/s endet dieser Weg bei 360p.

### Nachgemessen nach der Korrektur des Faktors

Der Korrekturfaktor sinkt nicht mehr auf der kleinsten Stufe und nicht mehr, während Bilder zurückgehalten werden. Gleicher Aufbau:

| Fall | Läufe | Standbild, s | Bilder/s | ersetzter Ton, % | Höhe |
|---|---|---|---|---|---|
| 1000 kbit/s | 3 | 2,7 ± 0,4 | 28 ± 2 | 0 ± 0 | 360 bis 540 |
| 600 kbit/s | 8 | 5,1 ± 0,8 | 28 ± 2 (kleinster Wert 24,7, Grenze 24) | 0 ± 0 | 270 bis 360 |
| 300 kbit/s | 3 | 6,9 ± 1,7 | 29 ± 0 | 0 ± 0 | 270 |
| 5 % Verlust | 3 | 0,2 ± 0,3 | 30 ± 0 | 1,2 ± 0,4 | 720 |

Ohne Begrenzung je ein Lauf: 540p 829 kbit/s, 720p 1562 kbit/s.

Offen: luna (Intel, lüfterlos), echte Funknetze und iPhone sind UNGEPRÜFT.
