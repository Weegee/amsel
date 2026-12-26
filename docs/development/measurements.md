# Messungen

Alle Zahlen: Steam Deck (AMD), Container, je drei Läufe, Mittel ± Standardabweichung. Sie gelten nicht für luna (Intel, lüfterlos).
Neu messen: `make measure`, vergleichen: `python3 tests/compare.py ALT.json NEU.json`.

## 2026-12-26: Aufwachen ohne --json (Basis 3a472a1)

**Ergebnis:** Ohne `--json` wacht das Programm seltener auf und braucht weniger CPU.

| chromium-540, ohne --json | vorher | nachher | Unterschied |
|---|---|---|---|
| Aufwachvorgänge je Sekunde | 674 ± 6 | 636 ± 2 | -6 % |
| CPU, % eines Kerns | 11,1 ± 0,6 | 8,6 ± 0,3 | -22 % |

Die Läufe mit `--json` messen einen unveränderten Weg und schwanken trotzdem stärker, als ihre Standardabweichung zeigt: CPU bei 720p 12,3 und 8,9 %, erstes Bild auf der Seite 228 und 311 ms (540p), 517 und 301 ms (720p). Unterschiede dieser Größe belegen daher nichts.

Ausgangswerte mit `--json`:

| Kennzahl | chromium-540 | chromium-720 |
|---|---|---|
| Erstes Bild Seite / Programm, ms | 228 / 161 | 517 / 185 |
| Zum / vom Browser, kbit/s | 915 / 481 | 1637 / 552 |
| CPU, % eines Kerns | 9,4 ± 1,4 | 12,3 ± 0,1 |
| Speicher, MiB | 151 | 199 |
| Aufwachvorgänge je Sekunde | 647 ± 18 | 688 ± 6 |
