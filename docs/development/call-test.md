# Prüfliste: was nur echte Geräte zeigen

Stand 2026-12-26.

**Ergebnis:** Zehn Schritte, zusammen 30 Minuten. Alles hier ist bisher ungeprüft.

Vorbereitung: Gastseite unter https bereitstellen, dann `lalia call --page=URL --stats`. Außerhalb deines WLANs zusätzlich `--address` und `--port` mit Weiterleitung im Router.

| Nr. | Min | Tun | Erwarten | Notieren |
|---|---|---|---|---|
| 1 | 4 | Link im selben WLAN in Safari auf dem iPhone öffnen, beitreten, sprechen | Verbunden in unter 5 s, Ton und Bild kommen an (Zahlen am Ende) | Zeit, Meldungen |
| 2 | 3 | Kamera verweigern, dann „Noch einmal versuchen“ und erlauben | Meldung nennt den Weg; danach klappt es | Kam die Frage erneut? |
| 3 | 3 | Während des Anrufs WLAN ausschalten und wieder ein | „Verbindung unterbrochen“, dann weiter | Sekunden bis zum Bild |
| 4 | 2 | Bildschirm sperren, nach 10 s entsperren | Anruf läuft weiter oder verbindet neu | Was passiert |
| 5 | 4 | Link aus WhatsApp und aus Signal öffnen | Seite öffnet in Safari oder sagt, was zu tun ist | App und Verhalten |
| 6 | 4 | iPhone über Mobilfunk, mit `--address` und Weiterleitung | Verbunden, Sprache klar, auch nach Pausen | Zeile von `--stats` |
| 7 | 3 | Lüfterloser Rechner: `--camera=/dev/video0`, 2 Minuten | Volles Bild, keine Meldung „zu beschäftigt“ | CPU, Datenrate zum Browser |
| 8 | 2 | Dort das Licht dimmen | Weniger Bilder, kaum Rauschen | Bilder/s aus `--stats` |
| 9 | 3 | Dort im Akkubetrieb 3 Minuten | Kein auffälliger Verbrauch | Prozent vorher und nachher |
| 10 | 2 | Steam Deck außerhalb des Containers: Anruf mit `--json` | `"sandbox": "full"`, `"hardware": true` | Abweichungen |
