# Gestaltung

Gewählt vom Nutzer am 2026-12-30; Entwürfe und Gründe: [views/look](views/look/README.md). Diese Seite und je eine Stelle im Code sind die einzigen Orte für die Werte.

## Farben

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
- Kontakte sind ein eigenes Fenster mit derselben Seitenleiste (`src/view/contacts.rs`). Der Code zum Scannen ist hell wie dunkel schwarz auf weiß.
- Einstellungen und „Mehr“ sind Zeilen in Gruppen (`Stack::group`): links das Wort, rechts Wert, Schalter oder Pfeil. Passt beides nicht nebeneinander, steht der Wert darunter.
- Knöpfe eines Blatts stehen unten rechts, der Hauptknopf zuletzt. Passen sie nicht nebeneinander, stehen sie untereinander, der Hauptknopf zuerst.
- Im Anruf ist höchstens ein Knopf rosa: „Prüfen“, bis eine Karte oder ein Blatt einen eigenen Hauptknopf zeigt. Hilfe und „Wie es dem Anruf geht“ enden über den Knöpfen, solange das Fenster hoch genug ist.
- Was entfernt oder ablehnt, hat rote Schrift und steht weiter weg.
- Auf dem Bild des Gastes bleibt alles dunkel, gleich ob hell oder dunkel gewählt ist.
