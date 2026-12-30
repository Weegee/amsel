# Gestaltung

Diese Regeln gelten für Gastseite, Android-App und PC-Fenster. Grundlage ist der Hausleitfaden p94-hig; wo er nichts sagt, gilt am Handy Apples HIG für iOS, am PC das für macOS. Gewählt am 2026-12-30, die Entwürfe stehen in [views/look](views/look).

Stand 2026-12-31: Umgestellt ist die Gastseite. App und PC-Fenster folgen.

## Regeln für jede Ansicht

- Höchstens ein rosa Hauptknopf je Seite, ohne Umrandung. Alles andere ist eine Zeile, ein ruhiger Knopf (Farbe „Chip“) oder ein Textknopf (Farbe „Aktion“). Hat eine Seite nichts Wichtigstes, hat sie keinen.
- Listen und Einstellungen sind Zeilen in Karten, die Karten stehen in Gruppen mit Überschrift. Eine Erklärung steht klein unter ihrer Karte. An und aus ist am Handy ein Schalter.
- Eine Zeile, die weiterführt, endet mit einem Pfeil. Eine Zeile, die sofort etwas tut, steht in der Aktionsfarbe.
- Zurück steht oben links und nennt sein Ziel, „Fertig“ oben rechts, beide als Textknopf. Ginge etwas Getipptes verloren, heißt es dort „Abbrechen“.
- Löschen ist rot, steht in einer eigenen Karte und fragt nach.
- Das Logo steht nur auf dem Start: groß in der Mitte, der Name darunter, Zeilen und Hauptknopf unten beim Daumen. Im breiten Fenster steht beides zusammen in der Mitte.
- Über einem Bild ist alles hell auf dunkel, in jedem Modus.
- Rosa ist nur Fläche mit Tinte darauf, nie Textfarbe. Eine Auswahl ist neutral, nicht rosa.

## Farben

| Rolle | Hell | Dunkel | Reines Schwarz |
|---|---|---|---|
| Seite, Leiste | `#f5f2ee` | `#131215` | `#000000` |
| Karte | `#fdfbf8` | `#211f24` | `#1a191c` |
| Linie zwischen Zeilen | `#e2ddd6` | `#37343b` | `#333036` |
| Chip, ruhiger Knopf | `#ebe6e0` | `#322f36` | wie Dunkel |
| Auswahl, gedrückt | `#ded8d0` | `#3a363f` | wie Dunkel |
| Text | `#1c1b1f` | `#f1eef3` | wie Dunkel |
| Zweiter Text | `#504c54` | `#b9b4bd` | wie Dunkel |
| Aktion, Schalter an | `#9c2450` | `#ffb0c5` | wie Dunkel |
| Umriss von Feld und Schalter | `#7d767f` | `#8f8a94` | wie Dunkel |
| Löschen, Fehler | `#b3261e` | `#ff8f86` | wie Dunkel |
| Gut | `#146c2e` | `#6fdc8c` | wie Dunkel |
| Achtung | `#7a5200` | `#ffd166` | wie Dunkel |

Überall gleich: Hauptknopf `#ff91af` mit Text `#1c1b1f`; roter Knopf und Auflegen `#c62828` mit Weiß; Gesichter der Kontakte `#7a4b9e`, `#2c7a70`, `#a0443c`, `#34406b` mit Weiß.

**Modus** (Wie das System, Hell, Dunkel) und **Reines Schwarz** stehen unter Einstellungen, Aussehen. Reines Schwarz gibt es nur auf Handy und Gastseite, es ist ab Werk an und wirkt nur im dunklen Modus.

Gemessener Kontrast, jeweils der schlechteste Wert auf Seite, Karte, Chip und Auswahl (Umriss, Gut und Achtung: Seite und Karte). Text braucht 4,5 : 1, Umrisse und Symbole brauchen 3 : 1.

| Rolle | Hell | Dunkel | Reines Schwarz |
|---|---|---|---|
| Text | 12,10 | 10,26 | 10,26 |
| Zweiter Text | 5,93 | 5,80 | 5,80 |
| Aktion | 5,33 | 6,89 | 6,89 |
| Löschen, Fehler | 4,62 | 5,35 | 5,35 |
| Gut | 5,85 | 9,56 | 10,25 |
| Achtung | 6,20 | 11,32 | 12,14 |
| Umriss | 3,95 | 4,84 | 5,19 |

Text auf dem Hauptknopf 8,09 : 1, Weiß auf Rot 5,62 : 1. Die Fläche des Hauptknopfs hebt sich im Hellen nur 1,90 : 1 von der Seite ab: Ohne Umrandung trägt ihn sein Text, so gewählt vom Nutzer.

## Maße

- Abstände: 4, 8, 12, 16, 24. Der Rand der Seite ist 16.
- Linke Kante: Titel, Karten und Knöpfe auf dem Seitenrand, Überschrift und Erklärung einer Gruppe auf der Kante des Zeilentextes.
- Schrift: Atkinson Hyperlegible, 14 (klein), 17 (Text), 22 (Kartentitel), 32 (Titel).
- Ecken: Karte und Feld 14 bis 16, Blatt 24, Knöpfe ganz rund.
- Ziele am Handy mindestens 48, Zeilen 52, Zeilen mit Gesicht 64, Hauptknopf 52.
- Bei 320 Pixel und 200 % Schrift bricht kein Wort in der Mitte und nichts verdeckt etwas. Dafür wächst die Schrift auf der Gastseite nur, bis ein langes Wort noch in die schmale Seite passt.

## Wo es im Code steht

| Oberfläche | Farben und Maße | Prüfung |
|---|---|---|
| Gastseite | `:root` am Anfang von `web/index.html`, die Wahl trifft `showLook()` | `make check-page-views`: Kontrast, Umrisse, Ziele, Umbrüche, höchstens ein rosa Knopf |

Ausnahmen der Gastseite von den vier Schriftgrößen: die Wörter unter den runden Knöpfen (13), die Werte über dem Bild und die Buchstaben der Gesichter.
