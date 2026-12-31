# Gestaltung

Gewählt vom Nutzer am 2026-12-30; Entwürfe und Gründe: [views/look](views/look/README.md). Diese Seite und je eine Stelle im Code sind die einzigen Orte für die Werte.

## Farben im PC-Fenster

| Rolle | Hell | Dunkel | Wofür |
|---|---|---|---|
| Seite | `#f5f2ee` | `#131215` | Seitenleiste, Gruppen von Zeilen, Hinweise |
| Karte | `#fdfbf8` | `#211f24` | Grund von Ansicht, Blatt und Menü |
| Text | `#1c1b1f` | `#f1eef3` | |
| Zweiter Text | `#504c54` | `#aaa5ae` | Überschriften von Gruppen, Werte, Erklärungen |
| Linie | `#e2ddd6` | `#37343b` | zwischen Zeilen, um Karten |
| Chip | `#ebe6e0` | `#322f36` | ruhige Knöpfe |
| Auswahl | `#ded8d0` | `#3a363f` | gewählter Eintrag, neutral statt rosa |
| Aktion | `#9c2450` | `#ffb0c5` | Schalter an, Tastaturfokus |
| Rot | `#b3261e` | `#ff8f86` | Fehler, Löschen, Ablehnen |
| Gut | `#1a6e3e` | `#5fd68b` | Zeichen und Wort für „in Ordnung“ |
| Warnung | `#8a5100` | `#ffc94d` | Zeichen für einen Hinweis |
| Hauptknopf | `#ff91af` | `#ff91af` | höchstens einer je Ansicht, Text `#1c1b1f`, ohne Rand |

Auf dem Bild des Gastes gelten, hell wie dunkel, dieselben Farben:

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
- `the_design_guide_names_the_same_colours` (`src/theme.rs`) vergleicht jede Zeile dieser Tabellen mit dem Code.

## PC-Fenster

- Im Code: Farben in `Theme::of` (`src/theme.rs`), Abstände, Schriftgrößen und Ecken am Anfang von `src/view.rs`.
- Hell oder dunkel und die Schriftgröße kommen vom Desktop, auch während Amsel läuft. Das Farbschema des Desktops färbt das Fenster nicht mehr.
- Abstände: 4, 8, 12, 16, 24. Schriftgrößen: Titel 1,45, Zwischentitel 1,2, Text 1, klein 0,9, Ziffern 2, alle mal der Schrift des Desktops.
- Ecken: 8 Feld und Eintrag, 10 Gruppe, 16 Blatt und Menü. Knöpfe sind rund.
- Vor dem Anruf steht links die Seitenleiste mit „Neuer Link“ und, ganz unten, „Einstellungen“. Ist das Fenster zu schmal, liegt sie als Zeile oben; reicht auch das nicht, bleiben die Symbole.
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
