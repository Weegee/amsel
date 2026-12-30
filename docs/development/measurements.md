# Messungen

Alle Zahlen: Steam Deck (AMD), Container, je drei Läufe, Mittel ± Standardabweichung. Sie gelten nicht für luna (Intel, lüfterlos).
Neu messen: `make measure`, vergleichen: `python3 tests/compare.py ALT.json NEU.json`.

## 2026-12-30: Grafikpuffer der Vorschau in der App (Basis 28218ab)

**Ergebnis:** Die Puffer hinter dem eigenen Bild belegen 13,2 statt 29,6 MiB.

Emulator, Schirm auf 1008 × 2244 gestellt (er liefert 1008 × 1920), Vorschau als Gast vor „Join“, je ein Lauf von `make check-apk`. Puffer laut `dumpsys SurfaceFlinger`.

| Fläche | vorher | nachher |
|---|---|---|
| eigenes Bild | 4 × 1008 × 1920, 29,6 MiB | 4 × 672 × 1280, 13,2 MiB |
| Fenster der App | 3 × 1008 × 1920, 22,2 MiB | unverändert |
| PSS der App | 52 MB | 52 MB (der Emulator zählt Grafikspeicher nicht mit) |

- Das gilt, solange das eigene Bild groß ist: vor dem Gespräch oder mit getauschten Bildern. Im Gespräch ist es klein (28 % der kurzen Seite) und lag schon vorher unter der Grenze. Dem Ziel von 100 MB im Gespräch bringt die Änderung also sonst nichts.
- Am Handy gerechnet, nicht gemessen: bei 1008 × 2244 etwa 23 MiB weniger, bei 1344 × 2992 etwa 50 MiB.
- Das Ziel von 100 MB und die 265 MB vom Gerät sind damit nicht geprüft.
- Die Warteschlange der Kamera (5 Bilder zu 1280 × 720, etwa 7 MiB) steht nicht in dieser Liste und bleibt.

## 2026-12-29: Größe des APK (Basis 6166c92)

**Ergebnis:** Das APK für das Handy hat 11,3 MB statt 12,7 MB.

`make apk`, `arm64-v8a`, nicht signiert.

| Bau der Bibliothek | Byte |
|---|---|
| `lto = "thin"` | 12 733 989 |
| `lto = "fat"`, `codegen-units = 1` | 11 264 117 |

Bis dahin steckten die Bibliotheken für Handy und Emulator in einem APK. Jetzt hat jede ein eigenes.
Ob die volle Optimierung am Gerät auch Prozessorzeit spart, ist nicht gemessen.

## 2026-12-28: DTLS 1.3 mit ML-KEM (Basis df470d1)

**Ergebnis:** Der quantensichere Transport macht den Anruf nicht langsamer, und das Verbinden stockt seltener.

**Vorläufig:** Auf dem Rechner liefen andere Bauten und Messungen (Last 4 bis 9). Vorher ist DTLS 1.2 mit dimpl 0.9.

540p mit `--json` in Chromium, je vier Läufe zu etwa 31 s, in der Reihenfolge nachher, vorher, vorher, nachher:

| Kennzahl | vorher | nachher |
|---|---|---|
| Verbunden, ms ab dem ersten Paket | 68 ± 33 | 17 ± 8 |
| Erstes Bild im Programm, ms | 232 ± 20 | 175 ± 18 |
| CPU, % eines Kerns | 11,2 ± 0,8 | 9,9 ± 1,3 (in der Streuung) |
| Zum Browser, kbit/s | 830 ± 13 | 834 ± 5 (in der Streuung) |
| Speicher, MiB | 160 ± 1 | 162 ± 3 (in der Streuung) |

- Der Unterschied beim Verbinden kommt wahrscheinlich von einer Korrektur, nicht vom Verfahren: Schickte der Browser sein erstes DTLS-Paket, bevor er unsere Prüfung des Wegs beantwortet hatte, verwarf das Programm es, und es kam erst nach 50 ms oder mehr wieder. Im Mitschnitt belegt ist das für 1 von 16 Verbindungen vorher und 1 von 12 mit dem neuen Transport ohne die Korrektur. Bei der Messung in der Tabelle lief kein Mitschnitt.
- Geht vorher nichts verloren, dauert das Verbinden auch dort nur rund 10 ms (vier Läufe).
- Nur Verbinden, 16 Paare im Wechsel: Median vorher 34 ms, nachher 18 ms. Firefox, 8 Paare: 106 und 84 ms. Er wird nach seinem Anteil für ML-KEM gefragt, das kostet einen Umlauf.
- Über das Internet ist das Verbinden nicht gemessen. Das Programm ist mit beiden Fassungen von dimpl rund 1 MB größer.

## Fenster ohne GTK: vorher und nachher

2026-12-28, vorher dd11283 (GTK), nachher das eigene Wayland-Fenster mit allen Ansichten. Aufbau und Rechner wie im Abschnitt darunter, Einzelwerte in [evidence/window-rebuild.jsonl](evidence/window-rebuild.jsonl).

**Ergebnis:** Das neue Fenster braucht etwa 30 % weniger Speicher und halb so viel Grafikspeicher. Weniger Prozessorzeit zeigt die Messung nicht.

**Prozessorzeit nur vorläufig:** Andere Bauten belegten den Rechner zu 75 bis 90 %. Das trifft beide Fenster, macht Prozessorzeit und Watt aber unsicher. Vier Runden, abwechselnd, Mittel ± Standardabweichung:

| Kennzahl | Knöpfe | vorher | nachher |
|---|---|---|---|
| Speicher (PSS), MiB | sichtbar | 237 ± 50 | 164 ± 4 |
| | ausgeblendet | 232 ± 59 | 169 ± 8 |
| Grafikspeicher, MiB | beides | 118 ± 2 | 59 ± 0 |
| Aufwachen je s, Amsel | sichtbar | 1484 ± 15 | 1669 ± 16 |
| | ausgeblendet | 1370 ± 10 | 1654 ± 2 |
| davon Hauptthread | sichtbar | 246 ± 2 | 187 ± 7 |
| | ausgeblendet | 195 ± 2 | 179 ± 1 |
| Aufwachen je s, Compositor | ausgeblendet | 185 ± 2 | 371 ± 1 |
| CPU Amsel, % eines Kerns | sichtbar | 12,3 ± 1,5 | 11,4 ± 1,5 |
| | ausgeblendet | 10,8 ± 1,2 | 11,6 ± 0,3 |
| CPU Compositor, % eines Kerns | sichtbar | 1,2 ± 0,2 | 2,2 ± 0,4 |
| | ausgeblendet | 1,2 ± 0,2 | 2,2 ± 0,1 |
| Verzögerung bis zum Bildschirm, ms | | 138 ± 7 | 127 ± 6 |

- Programmdatei: 9,9 MB vorher, 11,6 MB nachher. Pakete in `Cargo.lock`: 234 vorher, 254 nachher; dafür entfallen GTK 4 und `gst-plugin-gtk4` als Systempakete.
- Der Compositor arbeitet mehr, weil er das Bild des Gastes jetzt selbst wandelt und einsetzt (abgeleitet).
- Nicht gemessen: ein ruhiger Rechner, ein Laptop mit Intel, KWin, ein echter Bildschirm.

## Fenster: Wayland, Slint und GTK

2026-12-28, Basis df470d1. Der Versuch lag in `tools/window-trial` (bis Commit dd11283), Einzelwerte in [evidence/window-trial.jsonl](evidence/window-trial.jsonl).

**Ergebnis:** Das eigene Wayland-Fenster gewinnt gegen Slint: gleiche Prozessorzeit, weniger Speicher. Gegen GTK spart es Speicher, aber **keine Prozessorzeit**.

Nur für diesen Abschnitt: Desktop mit AMD Ryzen 5 7500X3D und Radeon RX 6800 XT, Mesa 26.3.3, Linux 7.4. Container, unsichtbare Sitzung von Sway mit 1280×800, Chromium als Gast, 720p mit 30 Bildern in beide Richtungen. Sechs Runden je Fenster in wechselnder Reihenfolge, Mittel ± Standardabweichung. Zeitweise liefen andere Bauten; Abschnitte mit mehr als 32 % Last wurden wiederholt.

| Kennzahl (CPU in % eines Kerns) | GTK | Wayland | Slint | Slint, eigenes Bild als Ebene |
|---|---|---|---|---|
| CPU Amsel und Compositor, Knöpfe sichtbar | 8,9 ± 1,0 | 8,8 ± 0,5 | 9,2 ± 0,3 | 9,2 ± 0,8 |
| CPU Amsel und Compositor, ausgeblendet | 7,3 ± 0,8 | 8,7 ± 0,8 | 9,0 ± 0,6 | 8,8 ± 0,9 |
| CPU Amsel allein, sichtbar | 8,2 ± 0,9 | 7,6 ± 0,4 | 8,2 ± 0,3 | 8,0 ± 0,6 |
| CPU Amsel allein, ausgeblendet | 6,7 ± 0,7 | 7,5 ± 0,6 | 8,0 ± 0,5 | 7,7 ± 0,7 |
| Speicher (PSS), MiB | 290 ± 12 | 178 ± 7 | 200 ± 7 | 194 ± 9 |
| Grafikspeicher, MiB | 116 ± 3 | 60 ± 2 | 86 ± 1 | 83 ± 1 |
| Aufwachen je s, Amsel und Compositor | 1725 ± 52 | 2111 ± 58 | 2189 ± 33 | 2126 ± 63 |
| davon Hauptthread von Amsel | 248 ± 3 | 175 ± 3 | 227 ± 6 | 184 ± 5 |
| Leistung der Grafikkarte, W | 27,0 ± 2,4 | 26,0 ± 3,6 | 26,7 ± 2,3 | 26,9 ± 2,4 |
| Verzögerung bis zum Bildschirm, ms | 136 ± 5 | 129 ± 5 | 131 ± 2 | 129 ± 6 |
| Eigener Code nur für diesen Weg, Zeilen | | 683 | 442 | 442 |
| Abhängigkeiten des Programms, Crates | 200 | 213 | 454 | 454 |
| Programmdatei, MB | 8,6 | 9,7 | 25,0 | 25,0 |

Wayland und Slint teilen sich weitere 416 Zeilen. Das GTK-Fenster enthält alle Ansichten, seine Zeilen sind nicht vergleichbar.

**Entscheidung: eigenes Wayland-Fenster.** Nach der [Regel](planned.md#fenster-ohne-gtk) gewinnt bei Werten in der Streuung der Weg mit weniger eigenem Code, sonst der sparsamere. Prozessorzeit, Watt und Verzögerung liegen in der Streuung, Speicher, Grafikspeicher und Aufwachen des Hauptthreads nicht. Zählte man nur Prozessorzeit und Watt, gewänne Slint.

Was der Umbau beachten muss:

- **Prozessorzeit:** Bei ausgeblendeten Knöpfen brauchen beide neuen Wege zusammen mit dem Compositor mehr als GTK. Vermutlich setzt Sway die Ebenen selbst zusammen (abgeleitet).
- **Farben:** Das Rot des Testbilds (198, 40, 40) erscheint bei Wayland und Slint als (192, 9, 30), bei GTK als (197, 39, 40). Vermutlich deutet der Compositor die Farbmatrix des Bildes falsch (abgeleitet).
- **Nicht gemessen:** der lüfterlose Laptop mit Intel, KWin, die Leistung des Prozessors.

## 2026-12-28: Kern als eigene Bibliothek (Basis 689f0e6)

**Ergebnis:** Kein Rückschritt erkennbar: Vorher und nachher liegen in der Streuung.

**Vorläufig:** Auf dem Rechner liefen zeitweise andere Bauten und Messungen. Die wechselnde Reihenfolge gleicht das nur teilweise aus. Eine Wiederholung ohne Fremdlast steht aus.

540p mit `--json`, je vier Läufe zu etwa 31 s, abwechselnd in wechselnder Reihenfolge:

| Kennzahl | vorher | nachher | nachher, volle Optimierung beim Binden |
|---|---|---|---|
| CPU, % eines Kerns | 8,8 ± 0,6 | 9,0 ± 0,7 | 8,9 ± 0,5 |
| CPU je Bild, ms | 3,03 ± 0,20 | 3,09 ± 0,22 | 3,05 ± 0,16 |

- Unterschiede unter etwa 0,7 Prozentpunkten kann diese Messung nicht zeigen. Drei Paare in fester Reihenfolge ergaben nachher 2 % mehr, der Wechsel der Reihenfolge nicht.
- Volle Optimierung (`lto = "fat"`, eine Einheit) bringt nichts und verlängert den Bau um Minuten. Es bleibt bei `thin`.
- `make measure` vorher und nachher: Datenrate, Speicher, Aufwachvorgänge und Verbindungszeit bei 540p und 720p in der Streuung. Außerhalb lagen dort Dekodierer der GPU bei 540p (2,4 ± 0,0 und 3,4 ± 0,9 %) und Rate vom Browser bei 720p (536,9 ± 0,2 und 538,7 ± 1,3 kbit/s); beide Wege sind unverändert.

### Verschlüsselung mit den Befehlen des Prozessors

**Ergebnis:** Das Programm wählt die Befehle beim Start selbst, ohne Bau für einen festen Prozessor. Ein Bild verschlüsselt es mit ihnen 2- bis 3-mal so schnell.

| Median aus fünf Reihen, µs | alle Befehle | ohne AES-Befehle | ohne jede Erweiterung |
|---|---|---|---|
| Bild von 6 KB ver- und entschlüsseln | 40 | 81 | 130 |
| ML-KEM-768, ein Schlüssel hin und zurück | 51 | 43 | 91 |

Bei 30 Bildern je Sekunde sind das rund 0,1 % eines Kerns. Die Zeiten entstanden ebenfalls bei möglicher Fremdlast. Beim Bild und in der Spalte „ohne jede Erweiterung“ ist der Abstand weit größer als die Schwankung. Der Unterschied bei ML-KEM zwischen 51 und 43 µs kann Streuung sein: Beim Nachmessen lagen beide bei 45 bis 49 µs, einzelne Reihen bei 42 bis 57 µs.
Nachmessen: `what_encryption_costs` in `core/src/keys.rs`. Auf ARM nicht gemessen, der Emulator sagt nichts über die Zeit.

## 2026-12-28: Gastseite als Web-App (Basis 689f0e6)

**Ergebnis:** Der Start kostet etwas mehr: rund 10 ms länger, beim ersten Besuch rund 70 ms mehr CPU-Zeit und doppelt so viele Daten.

WebKit im Container, ein Skript außerhalb des Repositorys, je 40 Paare, vorher und nachher abwechselnd in zufälliger Folge, Testserver mit `Cache-Control: max-age=600`. CPU-Zeit: alle Prozesse im Container vom Aufruf bis 1 s nach dem Start, mit dem Messwerkzeug selbst; nur der Unterschied zählt.

| Seite bis „Vorschau starten“, Median | vorher | nachher | Unterschied je Paar, Mittel ± Standardfehler |
|---|---|---|---|
| Erster Besuch, ms | 54 | 63 | +10 ± 1 |
| Erster Besuch, CPU-Zeit ms | 220 | 290 | +77 ± 9 |
| Erster Besuch, ausgeliefert kB | 91 | 195 | +105 |
| Wiederholter Besuch, ms | 43 | 53 | +8 ± 5 (nicht belegt) |
| Wiederholter Besuch, CPU-Zeit ms | 120 | 140 | +15 ± 4 |
| Wiederholter Besuch, ausgeliefert kB | 0 | 99 | +99 |

- Die Seite kommt ein zweites Mal, weil der Service Worker sie für den Start ohne Netz ablegt und sie bei jedem Start zuerst im Netz sucht (sonst bliebe eine alte Fassung liegen).
- Ob ein echter Webspeicher mit Komprimierung und `ETag` weniger überträgt, ist ungeprüft.
- Start ohne Netz: läuft in WebKit und Chromium (`tests/test_page.py` nur Chromium). Auf einem iPhone ungeprüft.

## 2026-12-26: Verschlüsselung von Ende zu Ende (Basis 3159e6c)

**Ergebnis:** Der Anruf leidet nicht spürbar: Die Verbindung steht im selben Netz etwa 6 ms später, die CPU des Programms bleibt in der Streuung.

| Kennzahl, mit `--json` | 540p vorher | 540p nachher | 720p vorher | 720p nachher |
|---|---|---|---|---|
| Verbunden, ms ab dem ersten Paket | 4,0 ± 0,0 | 10,3 ± 0,6 | 4,0 ± 0,0 | 10,0 ± 0,0 |
| Erstes Bild im Programm, ms | 161 ± 0 | 169 ± 7 | 194 ± 0 | 198 ± 4 |
| CPU, % eines Kerns | 8,7 ± 0,1 | 8,7 ± 0,0 (in der Streuung) | 9,2 ± 0,2 | 9,1 ± 0,1 (in der Streuung) |
| CPU je Bild, ms | 2,9 ± 0,0 | 2,9 ± 0,1 (in der Streuung) | 3,1 ± 0,1 | 3,1 ± 0,0 (in der Streuung) |
| Zum Browser, kbit/s | 837 ± 12 | 839 ± 2 (in der Streuung) | 1528 ± 12 | 1567 ± 17 |
| Speicher, MiB | 150 ± 3 | 150 ± 3 | 195 ± 1 | 196 ± 1 |

Die Grenze für die Rate zum Browser bei 720p in `tests/call.py` ist um diesen Mehrbedarf von 1590 auf 1630 kbit/s angehoben, damit der Abstand wie vorher bleibt; 540p bleibt bei 860.

Über das Internet kommt beim Verbinden ein Umlauf dazu. Das erste Bild auf der Seite ist nicht vergleichbar, weil jetzt ein Tipp mehr davor liegt. Ein erster Lauf bei Fremdlast auf dem Rechner zeigte nachher bis zu 3 Prozentpunkte mehr CPU; die Wiederholung in umgekehrter Reihenfolge nicht.

| Gastseite, je Bild von 6 KB, zwei Läufe | Verschlüsseln, ms | Entschlüsseln, ms | Erste Nachricht, ms |
|---|---|---|---|
| Chromium (ML-KEM des Browsers) | 0,12 bis 0,15 | 0,08 bis 0,10 | 1 |
| Firefox (mitgeliefert) | 0,29 bis 0,42 | 0,16 bis 0,32 | 7 bis 12 |
| WebKit (mitgeliefert) | 0,28 bis 0,33 | 0,17 bis 0,31 | 5 bis 7 |

Auf einem Telefon ist das ungeprüft.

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
