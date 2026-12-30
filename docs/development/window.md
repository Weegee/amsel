# Fenster

Stand 2026-12-30. Amsel zeichnet sein Fenster selbst, direkt auf Wayland. Warum, steht in [konzept.md](konzept.md#fenster); die Messwerte in [measurements.md](measurements.md#fenster-wayland-slint-und-gtk).

## Aufbau

| Datei | Aufgabe |
|---|---|
| `src/window.rs` | Zustand, Ereignisse des Anrufs, Bedienung, was wann neu gezeichnet wird |
| `src/view.rs` | Aus dem Zustand werden Flächen, Texte und Knöpfe mit einem Platz; kennt kein Wayland |
| `src/view/servers.rs` | Die Seite „Eigene Vermittler“ mit Textfeldern; was sie tut, steht in `src/relaywindow.rs` |
| `src/paint.rs` | Zeichnet sie mit Cairo und Pango |
| `src/layers.rs` | Ebenen (Subsurfaces), Bild des Gastes über `waylandsink`, eigenes Bild, unscharfer Rand |
| `src/wayland.rs` | Größe, Skalierung, Tasten, Zeiger, Finger, Zwischenablage |
| `src/theme.rs` | Farben des Fensters, hell und dunkel; Schrift des Desktops |

- Jeder Teil einer Ansicht (`Part`) hat eine eigene Ebene. Neu gezeichnet wird nur, was sich geändert hat. Das eigene Bild und das Bild des Gastes ändern keine andere Ebene.
- Es gibt keinen festen Takt: Die Schleife schläft bis zum nächsten Ereignis oder Zeitpunkt (`deadline`).
- Die Farben sind eigene ([design.md](design.md)). Ob hell oder dunkel, und die Schrift, liest Amsel aus `gtk-4.0/settings.ini`, `gtk.css` und `colors.css`; am meisten zählt der Grund der Fenster (`theme_bg_color`). KDE schreibt sie dort für Programme ohne Qt; GTK braucht es dafür nicht.
- Vor die Schrift des Desktops stellt `src/font.rs` Atkinson Hyperlegible (oder OpenDyslexic, `font=` unter `[window]` in `amsel.conf`); die Größe bleibt die des Desktops, fehlende Zeichen kommen aus seiner Schrift. Das Fenster liest die Wahl beim Start, bevor die Sandbox ihm die Einstellungen von Amsel nimmt. Die Dateien liegen in `fonts/`, installiert in `share/amsel/fonts`; die App nimmt dieselben. Quellen: [google/fonts](https://github.com/google/fonts/tree/main/ofl/atkinsonhyperlegible), [antijingoist/opendyslexic](https://github.com/antijingoist/opendyslexic), beide OFL 1.1, unverändert. OFL-Schriften dürfen neben GPL-Code mitgeliefert werden ([FSF-Liste](https://www.gnu.org/licenses/license-list.html#SILOFL)).
- „Eigene Vermittler“ ist ein eigener Prozess mit demselben `App`, nur ohne Bild des Gastes (`window::servers`). Netz und Schlüsselbund fragt er in Threads, die Antworten kommen als `Answer` zurück.
- Eine neue Ansicht: Zustand in `Model`, Aussehen in `view::scene`, Bedienung in `App::act` und `App::key`.

## Abweichungen

Vom Fenster mit GTK unterscheidet sich:

- Knöpfe erscheinen und verschwinden ohne Überblendung.
- Das Menü unter „Mehr“ hat keine Spitze und bleibt im Fenster.
- Getauscht hat das kleine Bild des Gastes eckige Kanten.
- Die Fehlermeldung kopiert man mit Strg+C statt mit der Maus; das Fenster sagt es darunter.
- Groß gezeigt vergrößert der Compositor das eigene Bild (320×180). Wie weich es wird, hängt von seinem Filter ab: Sway wiederholt bei ganzzahliger Skalierung die Pixel, bei gebrochener glättet es. Mit GTK war es immer weich. Den unscharfen Rand und das kleine eigene Bild zeichnet Amsel selbst in passender Größe.

## Offen

- **Farben des Gastbilds:** Unter Sway 1.11 erscheint (198, 40, 40) als (192, 9, 30): Das Bild mit vollem Wertebereich nach BT.709 wird als eingeschränkter Bereich nach BT.601 gelesen (nachgerechnet). Der Decoder meldet das richtig (`colorimetry=1:3:7:1`: voller Bereich, Matrix BT.709, geprüft am 2026-12-29). `waylandsink` kann es dem Compositor über `wp_color_representation` sagen, Sway 1.11 kennt das Protokoll nicht. KWin 6.8.4 und GStreamer 1.28 kennen es, die Farben sollten dort stimmen (abgeleitet, am echten Bildschirm nicht geprüft; Eintrag yabteh). Eine Umrechnung nach BT.601 mit `vapostproc` wurde am 2026-12-29 versucht und verworfen: Rot kam näher (203, 37, 50), Blau wich stärker ab (0, 107, 194).
- Auf einem echten Bildschirm, mit KWin und mit Berührung hat das Fenster noch niemand benutzt. Geprüft ist es unsichtbar unter Sway mit Tasten und Zeiger, bei Skalierung 1 und 1,5 und mit doppelter Schriftgröße.
