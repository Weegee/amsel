# Prüfliste: was nur echte Geräte zeigen

Stand 2026-12-26.

**Ergebnis:** Zehn Schritte, zusammen 34 Minuten. Am 2026-12-26 lief ein Anruf mit einem iPhone rund 20 Minuten ohne Abbruch, aber nicht nach dieser Liste: Kein Schritt ist vollständig geprüft.

Vorbereitung: Gastseite unter https bereitstellen, dann `amsel call --page=URL --stats`. Außerhalb deines WLANs zusätzlich `--address` und `--port` mit Weiterleitung im Router.

| Nr. | Min | Tun | Erwarten | Notieren |
|---|---|---|---|---|
| 1 | 4 | Link im selben WLAN in Safari auf dem iPhone öffnen, Vorschau starten, beitreten, sprechen, unter „Mehr“ den Prüfcode vergleichen | Verbunden in unter 5 s, Ton und Bild kommen an (Zahlen am Ende), gleicher Prüfcode wie im Programm | Zeit, Meldungen, Fassung von iOS |
| 2 | 3 | Kamera verweigern, dann „Noch einmal versuchen“ und erlauben | Meldung nennt den Weg; danach klappt es | Kam die Frage erneut? |
| 3 | 3 | Während des Anrufs WLAN ausschalten und innerhalb von 30 s wieder ein | „Verbindung unterbrochen“, dann weiter | Sekunden bis zum Bild |
| 4 | 6 | Im Safari-Tab: Bildschirm sperren, nach 10 s entsperren. Dann die Seite ohne Link öffnen, „Zum Home-Bildschirm“, dort starten, einen neuen Link einfügen und anrufen; zur Nachrichten-App und zurück, sperren und entsperren | Anruf läuft weiter oder verbindet neu, Ton und Bild kommen wieder; nichts zoomt oder lässt sich markieren | Was passiert; Frage nach Kamera und Mikrofon erneut? Ton bei gesperrtem Bildschirm? |
| 5 | 4 | Link aus WhatsApp und aus Signal öffnen | Seite öffnet in Safari oder sagt, was zu tun ist | App und Verhalten |
| 6 | 4 | iPhone über Mobilfunk, ohne `--address`, mit `--relay`, sobald ein Vermittler läuft | Verbunden, Bild und Ton kommen an (Zahlen am Ende) | Zeile von `--stats` |
| 7 | 3 | Lüfterloser Rechner: `--camera=/dev/video0`, 2 Minuten | Volles Bild, keine Meldung „zu beschäftigt“ | CPU, Datenrate zum Browser |
| 8 | 2 | Dort das Licht dimmen | Weniger Bilder, kaum Rauschen | Bilder/s aus `--stats` |
| 9 | 3 | Dort im Akkubetrieb 3 Minuten | Kein auffälliger Verbrauch | Prozent vorher und nachher |
| 10 | 2 | Steam Deck außerhalb des Containers (Programm siehe unten): Anruf mit `--json` | `"sandbox": "full"`, `"hardware": true` | Abweichungen |

**Programm auf dem Steam Deck:** `make install` geht dort nicht, weil die Entwicklungsdateien von GStreamer fehlen. Vorab im Container bauen und das fertige Programm starten, `--page` mit deiner Adresse (nicht in den 34 Minuten):

```sh
cd ~/Projects/Linux/amsel
tests/box.sh online cargo fetch --locked
tests/box.sh offline cargo build --release --locked --offline
target/box/target/release/amsel call --page=URL --json
```

Ob das im Container gebaute Programm außerhalb läuft, ist ungeprüft.

**Erst später prüfbar:** ob Sprache klar klingt, auch nach Pausen. Das Programm spielt noch keinen Ton ab und sendet nur einen Testton.
