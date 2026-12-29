# Der Kern und was ein Gerät dazu liefert

Stand 2026-12-28.

**Ergebnis:** `core/` (`amsel-core`) ist auf jedem Gerät gleich und kennt weder GStreamer noch Fenster, Ton-Server oder Sprache. Es lässt sich für Android auf ARM übersetzen, und seine Tests laufen dort im Emulator des Prozessors.

| Im Kern | Im Programm für Linux |
|---|---|
| Link, Verbindung, Wege durch Router, Verschlüsselung (`link`, `net`, `dtls`, `ways`, `turn`, `cover`, `upnp`, `keys`, `sframe`) | Kamera, Kodierer, Dekodierer, Opus (`src/media.rs`, GStreamer) |
| Tonpuffer, Gleichlauf von Bild und Ton, Sprachkette (`playout`, `speech`) | Mikrofon und Lautsprecher (`src/sound.rs`, PipeWire) |
| Datenrate, Bildgröße, Vollbilder (`rate`) | Fenster, Befehlszeile, Übersetzungen |
| Ablauf eines Anrufs, Messwerte (`call`, `measure`) | Landlock und seccomp (`src/sandbox.rs`) |

## Die Naht

- `media::Platform` nennt alles, was ein Gerät liefert. Für Linux steht es in `src/platform.rs`.
- Der Kern sieht nie ein rohes Bild. Kamera zu Kodierer und Dekodierer zu Anzeige bleiben Sache des Geräts, also im Grafikspeicher.
- `Platform::restrict` läuft einmal, wenn alles offen ist und bevor der Link bekannt wird. Das Programm gibt dort seine Rechte ab.
- Der Kern meldet Fehler als `Trouble` und Ereignisse als `call::Event`. Die Worte dafür wählt das Programm.

## Gastgeber und Gast

- Ohne `Settings::join` erzeugt der Kern einen Link und wartet (`Host::new`). Mit einem gelesenen Link (`link::Link::read`) ist er der Gast und klopft an (`Host::join`).
- Der Gast bekommt zuerst `Event::Ready` und sieht nur sich. Erst `Command::Accept` stellt die Verbindung her.
- Bisher nutzt nur die App die Rolle des Gastes; das Programm für Linux hat dafür noch keinen Befehl.

## Prüfen

- `make check` prüft Kern und Programm für Linux.
- `make check-android` nach jeder Änderung in `core/`: übersetzt mit dem NDK (nur im Container), prüft die Ausrichtung auf Speicherseiten von 16 KiB und lässt die Tests des Kerns auf einem nachgebildeten ARM-Prozessor laufen. Ein Android-System ist nicht dabei.

## Offen

- **Opus** steckt für Linux in GStreamer, für Android in `android/native/src/opus.rs`. Ob das Linux-Programm die eigene Anbindung auch nutzt, entscheidet eine Messung; dann zieht sie in den Kern.
- **Eigene Adressen:** Wo `/proc/net/if_inet6` nicht lesbar ist, nimmt `net::own_addresses` die IPv6-Adresse, über die das Gerät hinausgeht.
- **iOS:** nicht übersetzt. An Linux und Android hängen im Kern nur `eventfd` und die Uhr seit dem Start (`net.rs`) sowie `/proc` (`net.rs`, `measure.rs`).

Der Plan für die App steht in [android.md](android.md).
