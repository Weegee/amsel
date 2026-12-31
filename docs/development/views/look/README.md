# Gemeinsames Erscheinungsbild

## Gewählt für 0.7.0

- Wahl (2026-12-30): am Handy Zeilen in Karten auf warm getöntem Grund mit dem Logo in der Mitte des Starts, im PC-Fenster Variante B, eine Seitenleiste mit neutraler Auswahl; dazu reines Schwarz als Schalter am Handy.
- Grund: Die Ansichten davor wirkten durcheinander und nicht durchdacht. Am PC steht mit der Leiste jedes Ziel an einem festen Ort, und Rosa bleibt dem einen Hauptknopf.
- Nicht gewählt am PC: Variante A, eine Leiste oben mit denselben Zielen.

Die Regeln und Farben daraus stehen in [design.md](../../design.md). `chosen-logo-mid.webp` zeigt die Anordnung des Starts noch auf neutralem Grund, und die Bilder des PC-Fensters entstanden vor der Wahl der dunklen Farben: Es gelten die Werte dort.

| Hell | Dunkel | Reines Schwarz | Start | PC-Fenster | PC-Fenster dunkel |
|---|---|---|---|---|---|
| ![Hell](chosen-tone-warm.webp) | ![Dunkel](chosen-dark.webp) | ![Reines Schwarz](chosen-black.webp) | ![Start](chosen-logo-mid.webp) | ![PC-Fenster](chosen-pc-light.webp) | ![PC-Fenster dunkel](chosen-pc-dark.webp) |

## Runde davor (2026-12-29)

Gewählt war B mit runden Knöpfen. Logo, Schrift und das Wort „Prüfcode“ gelten weiter, die Ränder um Rosa und die Farben nicht mehr.

Die Schrift der Gastseite ist auf Latein (bis U+017F) und wenige Zeichen gekürzt, alles andere zeigt die Systemschrift. Quelle: `ofl/atkinsonhyperlegible` in <https://github.com/google/fonts>, SIL OFL 1.1 ohne reservierten Namen, Lizenztext in `web/atkinson-licence.txt`. Je Schnitt neu erzeugen:

    pyftsubset AtkinsonHyperlegible-Regular.ttf --flavor=woff --layout-features+=tnum --name-IDs='*' \
        --unicodes='U+0020-007E,U+00A0-017F,U+2013-2014,U+2018-201E,U+2022,U+2026,U+2039-203A,U+20AC,U+2190-2193,U+2212' \
        --output-file=web/atkinson-400.woff

## Wahl für 0.7.0 (30.12.2026)

**Gewählt:** am Handy Zeilen in Karten auf warm getöntem Grund, das Logo groß in der Mitte des Starts, alles zum Tippen unten; am PC eine Seitenleiste mit den Kontakten. Regeln und Farben: [design.md](../../design.md).

**Grund:** Die bisherigen Ansichten wirkten durcheinander: gestapelte Knöpfe statt Gruppen.

- `chosen-logo-mid.webp`: Start am Handy (die Farben sind die der nächsten Bilder)
- `chosen-tone-warm.webp`: Start, Kontakte, Einstellungen, hell
- `chosen-black.webp`, `chosen-dark.webp`: dieselben mit reinem Schwarz und ohne
- `chosen-pc-tone-warm.webp`: das PC-Fenster

Die Android-App ist so gebaut: [vorher und nachher](../android-look/README.md).

## Erste Runde (29.12.2026)

In allen Varianten gleich: Logo aus `data/amsel.svg`, Atkinson Hyperlegible, die Symbole der Gastseite, dieselben Wörter und dieselbe Reihenfolge der Knöpfe, rotes Auflegen. Rosa #ff91af ist nur Fläche mit Schwarz #1c1b1f darauf, im Hellen mit schwarzem Rand, nie Textfarbe.

| Variante | Setzt auf | Text mindestens | Bedienteile mindestens |
|---|---|---|---|
| A, Rosa überall | Wiedererkennung: alle drei Geräte gleich | 7,71 : 1 | 4,43 : 1 |
| B, Rosa für den einen Knopf (erwartete Wahl) | derselbe Hauptknopf überall, sonst Farben des Geräts | 6,82 : 1 | 3,90 : 1 |
| C, Farben des Geräts | Material You und Plasma, Rosa nur im Logo | 6,46 : 1 | 3,90 : 1 |

## Bestand am 2026-12-29

| | Gastseite | Android | PC |
|---|---|---|---|
| Hauptfarbe | Blau #0a5bc4, dunkel #a9ccff | wie die Gastseite | Plasma |
| Schrift | Systemschrift | Systemschrift | Schrift von Plasma |
| Knöpfe | rund | rund | wenig gerundet, wie Breeze |
| Im Gespräch | Mikrofon, Kamera, Mehr, Auflegen; runde Knöpfe mit Wort | ebenso | ebenso |
| Logo auf dem Start | nein | nein | nein |
| Symbole | Material Symbols Rounded | ebenso | ebenso |
| Wort für die Ziffern | „Prüfcode“ | „Prüfcode“ | „Prüfzahl“ |
| Ecken: Knopf, Karte, Feld | rund, 20 px, rund | 26 dp, 20 dp, 14 dp | 5 px |
| Abstände | 14 px zwischen Blöcken | 12 und 16 dp | 20 px Rand |
| Reihenfolge beim Warten | — | Teilen, Kopieren, Abbrechen | Kopieren, Abbrechen |

Der Bau vereinheitlicht in jeder Variante auch das Wort: „Prüfcode“ überall.

## Neu rendern und messen

    docs/development/views/look/render.py ORDNER_MIT_DER_SCHRIFT

Der Ordner enthält `AtkinsonHyperlegible-Regular.ttf` und `-Bold.ttf` (SIL OFL 1.1).

Gemessen wird jeder Text und jedes Symbol gegen die Bildpunkte dahinter, bei Knöpfen und Feldern zusätzlich der Rand oder die Fläche gegen die Umgebung. Die Bilder sind Nachbauten in HTML, keine Aufnahmen der Programme: Material You steht für ein grünes Hintergrundbild, die Personen sind gezeichnet.
