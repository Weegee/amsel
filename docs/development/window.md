# Fenster

Stand 2026-12-29. Amsel zeichnet sein Fenster selbst, direkt auf Wayland. Warum, steht in [konzept.md](konzept.md#fenster); die Messwerte in [measurements.md](measurements.md#fenster-wayland-slint-und-gtk).

## Aufbau

| Datei | Aufgabe |
|---|---|
| `src/window.rs` | Zustand, Ereignisse des Anrufs, Bedienung, was wann neu gezeichnet wird |
| `src/view.rs` | Aus dem Zustand werden Flächen, Texte und Knöpfe mit einem Platz; kennt kein Wayland |
| `src/view/servers.rs` | Die Seite „Eigene Vermittler“ mit Textfeldern; was sie tut, steht in `src/relaywindow.rs` |
| `src/paint.rs` | Zeichnet sie mit Cairo und Pango |
| `src/layers.rs` | Ebenen (Subsurfaces), Bild des Gastes über `waylandsink`, eigenes Bild, unscharfer Rand |
| `src/wayland.rs` | Größe, Skalierung, Tasten, Zeiger, Finger, Zwischenablage |
| `src/theme.rs` | Farben und Schrift des Desktops |

- Jeder Teil einer Ansicht (`Part`) hat eine eigene Ebene. Neu gezeichnet wird nur, was sich geändert hat. Das eigene Bild und das Bild des Gastes ändern keine andere Ebene.
- Es gibt keinen festen Takt: Die Schleife schläft bis zum nächsten Ereignis oder Zeitpunkt (`deadline`).
- Farben und Schrift liest Amsel aus `gtk-4.0/settings.ini`, `gtk.css` und `colors.css`. KDE schreibt sie dort für Programme ohne Qt; GTK braucht es dafür nicht.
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

- **Farben des Gastbilds:** Unter Sway erscheint (198, 40, 40) als (192, 9, 30). Die Werte passen zu einem Bild mit vollem Wertebereich nach BT.709, das als eingeschränkter Bereich nach BT.601 gelesen wird (nachgerechnet). Ob KWin die Angaben von `waylandsink` richtig auswertet, ist nicht geprüft.
- Auf einem echten Bildschirm, mit KWin und mit Berührung hat das Fenster noch niemand benutzt. Geprüft ist es unsichtbar unter Sway mit Tasten und Zeiger, bei Skalierung 1 und 1,5 und mit doppelter Schriftgröße.
