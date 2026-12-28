# Versuch: Fenster ohne GTK

**Zweck:** nur die Anrufansicht, einmal als eigenes Wayland-Fenster und einmal mit Slint, im selben Anruf gegen das GTK-Fenster gemessen. Ergebnis und Entscheidung: [measurements.md](../../docs/development/measurements.md#fenster-wayland-slint-und-gtk).

```
tools/window-trial/run.sh      # baut alles im Container, misst sechs Runden, zeigt Mittel und Streuung
```

Ein ruhiger Rechner braucht dafür etwa 20 Minuten, das erste Bauen dazu. Auf dem Bildschirm erscheint nichts.

| Datei | Inhalt |
|---|---|
| `wayland.rs` | eigenes Fenster: smithay-client-toolkit, cairo und pango |
| `slint.rs`, `call.slint` | dieselbe Ansicht mit Slint |
| `layers.rs` | für beide: Bild des Gastes über `waylandsink` auf eigener Ebene, Hintergrund, eigenes Bild |
| `common.rs` | für beide: der Anruf in seinem Thread |
| `stage.sh` | setzt das Programm mit dem anderen Fenster in `target/window-trial/` zusammen; `src/` bleibt unberührt |
| `trial.py` | ein Anruf je Fenster in einer unsichtbaren Sitzung von Sway |

Es fehlt alles außer der Anrufansicht: Einführung, Warten, Klingeln, Menü, Meldungen, Ende, Bedienung ohne Maus, Schriftgröße und Skalierung. Der Versuch ist kein Teil des Programms und nicht Teil von `make check`. Er wird gelöscht, sobald das neue Fenster steht.
