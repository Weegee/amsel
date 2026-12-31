# Gestaltung

Diese Regeln gelten für Gastseite, Android-App und PC-Fenster. Grundlage ist der Hausleitfaden p94-hig; wo er nichts sagt, gilt am Handy Apples HIG für iOS, am PC das für macOS. Gewählt vom Nutzer am 2026-12-30; Entwürfe und Gründe: [views/look](views/look/README.md). Diese Seite und je eine Stelle im Code sind die einzigen Orte für die Werte.

Stand 2026-12-31: Umgestellt sind Gastseite und PC-Fenster. Die App folgt.

## Regeln für jede Ansicht

- Höchstens ein rosa Hauptknopf je Seite, ohne Umrandung. Alles andere ist eine Zeile, ein ruhiger Knopf (Farbe „Chip“) oder ein Textknopf (Farbe „Aktion“). Hat eine Seite nichts Wichtigstes, hat sie keinen.
- Listen und Einstellungen sind Zeilen in Karten, die Karten stehen in Gruppen mit Überschrift. Eine Erklärung steht klein unter ihrer Karte. An und aus ist am Handy ein Schalter.
- Eine Zeile, die weiterführt, endet mit einem Pfeil. Eine Zeile, die sofort etwas tut, steht in der Aktionsfarbe.
- Zurück steht oben links und nennt sein Ziel, „Fertig“ oben rechts, beide als Textknopf. Hat das Ziel keinen Titel, heißt es nur „Zurück“. Ginge etwas Getipptes verloren, heißt es dort „Abbrechen“.
- Löschen ist rot, steht in einer eigenen Karte und fragt nach.
- Das Logo steht nur auf dem Start: groß in der Mitte, der Name darunter, Zeilen und Hauptknopf unten beim Daumen. Im breiten Fenster steht beides zusammen in der Mitte.
- Über einem Bild ist alles hell auf dunkel, in jedem Modus.
- Rosa ist nur Fläche mit Tinte darauf, nie Textfarbe. Eine Auswahl ist neutral, nicht rosa.

## Farben im PC-Fenster

| Rolle | Hell | Dunkel | Reines Schwarz | Wofür |
|---|---|---|---|---|
| Seite | `#f5f2ee` | `#131215` | `#000000` | Grund der Ansichten am Handy; am PC Seitenleiste, Gruppen von Zeilen, Hinweise |
| Karte | `#fdfbf8` | `#211f24` | `#1a191c` | Zeilen am Handy; am PC Grund von Ansicht, Blatt und Menü |
| Text | `#1c1b1f` | `#f1eef3` | wie Dunkel |  |
| Zweiter Text | `#504c54` | `#aaa5ae` | wie Dunkel | Überschriften von Gruppen, Werte, Erklärungen |
| Linie | `#e2ddd6` | `#37343b` | `#333036` | zwischen Zeilen, um Karten |
| Chip | `#ebe6e0` | `#322f36` | wie Dunkel | ruhige Knöpfe |
| Auswahl | `#ded8d0` | `#3a363f` | wie Dunkel | gewählter Eintrag, neutral statt rosa |
| Aktion | `#9c2450` | `#ffb0c5` | wie Dunkel | Schalter an, Tastaturfokus |
| Rot | `#b3261e` | `#ff8f86` | wie Dunkel | Fehler, Löschen, Ablehnen |
| Gut | `#1a6e3e` | `#5fd68b` | wie Dunkel | Zeichen und Wort für „in Ordnung“ |
| Warnung | `#8a5100` | `#ffc94d` | wie Dunkel | Zeichen für einen Hinweis |
| Umriss | `#7d767f` | `#8f8a94` | wie Dunkel | Feld und Schalter der Gastseite |
| Hauptknopf | `#ff91af` | `#ff91af` | `#ff91af` | höchstens einer je Ansicht, Text `#1c1b1f`, ohne Rand |

Die Gesichter der Kontakte sind auf der Gastseite `#7a4b9e`, `#2c7a70`, `#a0443c` und `#34406b` mit Weiß.

**Modus** (Wie das System, Hell, Dunkel) und **Reines Schwarz** stehen am Handy unter Einstellungen, Aussehen. Reines Schwarz gibt es nur auf Handy und Gastseite, es ist ab Werk an und wirkt nur im dunklen Modus. Das PC-Fenster folgt dem Desktop.

Im PC-Fenster gelten auf dem Bild des Gastes, hell wie dunkel, dieselben Farben:

| Rolle | Farbe |
|---|---|
| Runder Knopf, Grund hinter Worten | `#1b1d22`, 82 % deckend |
| Nicht benutzbar | `#9a9ea6` |
| Zweiter Text auf dem Bild | `#c3c7ce` |
| Auflegen | `#d92d20` |
| Mikrofon oder Kamera aus | `#f7d0cd` mit Zeichen `#8c1d18` |
| Tastaturfokus | `#ffb0c5` zwischen schwarzer und weißer Kante |

Text hat auf jedem Grund mindestens 4,5:1, Symbole und Umrisse von Feldern und Schaltern mindestens 3:1, auch gesperrt, beim Zeigen und beim Drücken. Ein runder Knopf hebt sich nicht von jedem Bild ab; erkennbar macht ihn sein Zeichen, das 3:1 gegen den Knopf hat.

- Zierde ohne Mindestwert (etwa 1,3:1): die Linie zwischen Zeilen, um Blätter und um den Link beim Warten, wie im gewählten Entwurf.
- Worte unter den runden Knöpfen stehen ohne Grund auf dem Bild; eine dunkle Kante um die Buchstaben hält sie lesbar.
- `everything_can_be_read_in_every_state` (`src/view.rs`) zeichnet die Ansichten des PC-Fensters und misst jedes Wort und Zeichen gegen seinen Grund: hell, dunkel, über einem weißen und einem schwarzen Bild, in Ruhe, beim Zeigen und beim Drücken.
- `the_design_guide_names_the_same_colours` (`src/theme.rs`) vergleicht die Zeilen dieser Tabellen mit dem Code des PC-Fensters, außer dem Umriss.

Auf der Gastseite, jeweils der schlechteste Wert auf Seite, Karte, Chip und Auswahl (Gut, Warnung und Umriss: Seite und Karte):

| Kontrast | Hell | Dunkel | Reines Schwarz |
|---|---|---|---|
| Text gegen Grund | 12,10 | 10,26 | 10,26 |
| Zweiter Text gegen Grund | 5,93 | 4,89 | 4,89 |
| Aktion gegen Grund | 5,33 | 6,89 | 6,89 |
| Rot gegen Grund | 4,62 | 5,35 | 5,35 |
| Gut gegen Grund | 5,63 | 8,92 | 9,57 |
| Warnung gegen Grund | 5,78 | 10,66 | 11,43 |
| Umriss gegen Grund | 3,95 | 4,84 | 5,19 |

Text auf dem Hauptknopf 8,09 : 1, Weiß auf dem roten Knopf 4,83 : 1. Die Fläche des Hauptknopfs hebt sich im Hellen nur 1,90 : 1 von der Seite ab: Ohne Umrandung trägt ihn sein Text, so gewählt vom Nutzer.

## Handy

- Abstände: 4, 8, 12, 16, 24. Der Rand der Seite ist 16.
- Linke Kante: Titel, Karten und Knöpfe auf dem Seitenrand, Überschrift und Erklärung einer Gruppe auf der Kante des Zeilentextes.
- Schrift: Atkinson Hyperlegible, 14 (klein), 17 (Text), 22 (Kartentitel), 32 (Titel).
- Ecken: Karte und Feld 14 bis 16, Blatt 24, Knöpfe ganz rund.
- Ziele am Handy mindestens 48, Zeilen 52, Zeilen mit Gesicht 64, Hauptknopf 52.
- Bei 320 Pixel und 200 % Schrift bricht kein Wort in der Mitte und nichts verdeckt etwas. Dafür wächst die Schrift auf der Gastseite nur, bis ein langes Wort noch in die schmale Seite passt: bei 320 Pixel und 200 % der Text auf 25,6 statt 34, klein auf 23,7 statt 28, Kartentitel auf 28,8 statt 44, der Titel bleibt bei 32 statt 64. Gemessen wird mit diesen Größen.
- Ausnahmen der Gastseite von den vier Schriftgrößen: die Wörter unter den runden Knöpfen (13), die Werte über dem Bild und die Buchstaben der Gesichter.
- Im Code der Gastseite: `:root` am Anfang von `web/index.html`, die Wahl trifft `showLook()`. `make check-page-views` misst Kontrast, Umrisse, Ziele, Umbrüche und höchstens einen rosa Knopf.

## PC-Fenster

- Im Code: Farben in `Theme::of` (`src/theme.rs`), Abstände, Schriftgrößen und Ecken am Anfang von `src/view.rs`.
- Hell oder dunkel und die Schriftgröße kommen vom Desktop, auch während Amsel läuft. Das Farbschema des Desktops färbt das Fenster nicht mehr.
- Abstände: 4, 8, 12, 16, 24. Schriftgrößen: Titel 1,45, Zwischentitel 1,2, Text 1, klein 0,9, Ziffern 2, alle mal der Schrift des Desktops.
- Ecken: 8 Feld und Eintrag, 10 Gruppe, 16 Blatt und Menü. Knöpfe sind rund.
- Vor dem Anruf steht links die Seitenleiste mit „Neuer Link“ und, ganz unten, „Einstellungen“. Ist das Fenster zu schmal, liegt sie als Zeile oben; reicht auch das nicht, bleiben die Symbole.
- Kontakte sind ein eigenes Fenster mit derselben Seitenleiste (`src/view/contacts.rs`). Der Code zum Scannen ist hell wie dunkel schwarz auf weiß.
- Einstellungen und „Mehr“ sind Zeilen in Gruppen (`Stack::group`): links das Wort, rechts Wert, Schalter oder Pfeil. Passt beides nicht nebeneinander, steht der Wert darunter.
- Knöpfe eines Blatts stehen unten rechts, der Hauptknopf zuletzt. Passen sie nicht nebeneinander, stehen sie untereinander, der Hauptknopf zuerst.
- Im Anruf ist höchstens ein Knopf rosa: „Prüfen“, bis eine Karte oder ein Blatt einen eigenen Hauptknopf zeigt. Hilfe und „Wie es dem Anruf geht“ enden über den Knöpfen, solange das Fenster hoch genug ist.
- Was entfernt oder ablehnt, hat rote Schrift und steht weiter weg.
- Auf dem Bild des Gastes bleibt alles dunkel, gleich ob hell oder dunkel gewählt ist.

## Android-App

Wo der Haus-HIG nichts sagt, gilt am Handy der iOS-HIG von Apple. Zurück arbeitet, wie Android es verlangt.

### Regeln für jede Seite

- Höchstens ein rosa Knopf je Seite, ohne Rand. Alles andere ist eine Zeile, ein ruhiger Knopf oder ein Textknopf.
- Einstellungen und Listen sind Zeilen in Karten, Überschrift darüber, Hinweis darunter. An und aus ist ein Schalter.
- Zurück steht oben links mit dem Namen der Seite, zu der es führt, „Fertig“ oben rechts. Beide sehen überall gleich aus.
- Was löscht, ist rot und steht in einer eigenen Karte.
- Das Logo steht nur auf der Startseite.
- Eine linke Kante bei 16, ein Satz Abstände (4, 8, 12, 16, 24), ein Satz Schriftgrößen (32 Titel, 20 Überschrift der Einführung, 17 Text, 15 Hinweis, 13 unter einem Symbol).
- Ziele sind mindestens 48 dp groß. Bei 320 dp Breite und 200 % Schrift ist nichts verdeckt und kein Wort zerschnitten.

### Farben in der App

Der rosa Knopf ist in jedem Modus `#ff91af` mit `#1c1b1f` darauf. Reines Schwarz ist im Dunkeln ab Werk an und gibt es nur am Handy („Einstellungen“, „Aussehen“).

| Name | Hell | Reines Schwarz | Dunkel | Wofür |
|---|---|---|---|---|
| `page` | `#f5f2ee` | `#000000` | `#131215` | hinter allem |
| `card` | `#fdfbf8` | `#1a191c` | `#211f24` | zusammengehörige Zeilen, Felder |
| `line` | `#e2ddd6` | `#333036` | `#37343b` | zwischen Zeilen; Zierde ohne Mindestwert |
| `chip` | `#ebe6e0` | `#322f36` | `#322f36` | ruhiger Knopf, Schalter aus |
| `ink` | `#1c1b1f` | `#f1eef3` | `#f1eef3` | Text |
| `soft` | `#504c54` | `#aaa5ae` | `#aaa5ae` | zweite Zeile, Hinweis, Symbol, Rand eines Felds |
| `action` | `#9c2450` | `#ffb0c5` | `#ffb0c5` | Text und Symbol zum Antippen, Schalter an |
| `red` | `#b3261e` | `#ff8f86` | `#ff8f86` | was löscht |
| `good` | `#1b6e3a` | `#7fe0a0` | `#7fe0a0` | Zeichen ● |
| `warn` | `#8a4b00` | `#ffc266` | `#ffc266` | Zeichen ▲ |
| `bad` | `#b3261e` | `#ff9a92` | `#ff9a92` | Zeichen ✖ |

### Kontrast in der App

Die Tabelle kommt unverändert aus `tools/app-colours.py --table`.

| Pair | Light | Pure black | Dark | At least |
|---|---|---|---|---|
| ink on page | 15.35 | 18.26 | 16.23 | 4.5 |
| ink on card | 16.58 | 15.22 | 14.20 | 4.5 |
| soft on page | 7.52 | 8.70 | 7.74 | 4.5 |
| soft on card | 8.12 | 7.25 | 6.77 | 4.5 |
| action on page | 6.76 | 12.27 | 10.90 | 4.5 |
| action on card | 7.31 | 10.23 | 9.54 | 4.5 |
| red on page | 5.86 | 9.53 | 8.47 | 4.5 |
| red on card | 6.33 | 7.94 | 7.41 | 4.5 |
| ink on chip | 13.81 | 11.45 | 11.45 | 4.5 |
| good on card | 6.09 | 10.90 | 10.16 | 4.5 |
| warn on card | 6.59 | 10.97 | 10.23 | 4.5 |
| bad on card | 6.33 | 8.58 | 8.00 | 4.5 |
| soft on chip | 6.76 | 5.45 | 5.45 | 3 |
| card on action | 7.31 | 10.23 | 9.54 | 3 |
| text of the pink button | 8.09 | 8.09 | 8.09 | 4.5 |
| avatar_1 | 6.20 | 6.20 | 6.20 | 4.5 |
| avatar_2 | 5.12 | 5.12 | 5.12 | 4.5 |
| avatar_3 | 10.26 | 10.26 | 10.26 | 4.5 |
| avatar_4 | 7.07 | 7.07 | 7.07 | 4.5 |
| avatar_5 | 6.35 | 6.35 | 6.35 | 4.5 |

### Im Code

- Farben: `values/colors.xml` und `values-night/colors.xml` (reines Schwarz), für Dunkel ohne Schwarz der Stil `Grey`. Seite, Karte, Linie und Chip werden als `?page` und so weiter benutzt, nie als `@color/page`: Nur so erreicht sie `Grey`.
- Abstände und Schriftgrößen: `values/dimens.xml`. Arten von Zeilen und Knöpfen: `Row.*`, `Card`, `Group`, `Note`, `Pill.*` in `values/styles.xml`; eine neue Ansicht nimmt eine davon und setzt keine eigene Farbe oder Größe.
- `More.kt` enthält jede Seite hinter der Startseite und ihre Leiste. Im Gespräch ist sie ein Blatt über dem Bild.
- `Tools.kt` setzt die Knöpfe im Anruf in zwei Reihen, wo ihre Namen nicht passen, statt die Schrift zu verkleinern.
- `tools/app-colours.py --check` (Teil von `make check-text`) vergleicht den Code mit dieser Datei und misst die Kontraste.
