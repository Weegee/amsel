# Anruffenster

Stand 2026-12-26. Gewählt hat der Nutzer die Variante „am Rechner“ der Anrufansicht in sieben Blindvergleichen (claude-post zyqqjm, Bild `final-8-computer.png`). Neue Varianten gab es deshalb nicht.

Seit 2026-12-29 hat das Fenster eine Seitenleiste und Einstellungen in Gruppen, mit warmen Farben. Gewählt hat der Nutzer die Variante B ([Entwürfe und Wahl](../look/README.md)); Farben, Abstände und Größen stehen in [design.md](../../design.md). Die Anrufansicht blieb die gewählte.

Seit 2026-12-28 zeichnet Amsel das Fenster ohne GTK. Das Aussehen ist das gewählte geblieben; Abweichungen stehen in [window.md](../../window.md#abweichungen).

`built-*.png` sind das gebaute Fenster bei 1280×800, hell und dunkel, aus `tests/window.py`: Statt zweier Menschen sieht man Testbilder, der Link ist ein Testlink ohne geheimen Teil.

`built-settings*.png` und `built-trouble-*.png` sind ohne Bildschirm gezeichnet, darunter Karte, Live-Werte, „Wie es dem Anruf geht“ und der abgewiesene Gast in der Warteansicht mit Beispielwerten (`AMSEL_SHOTS`). Gewählt am 2026-12-28 (z6qy2j): Karte als Standard, Live-Werte als „Erweitert“, alle Teile und der Verlauf unter „Mehr“.

## Umgesetzt

Ein Leser ohne Vorwissen hat die Hauptaufgaben an den Bildern durchgespielt ([cold-read.md](cold-read.md)); keine war blockiert.

| Befund | Umgang |
|---|---|
| Unklar, wann der Prüfcode verglichen wird | Text sagt jetzt „sobald ihr sprecht“ |
| Rohe englische Meldung, wenn der Port belegt ist | Eigene Meldung mit dem, was hilft |
| Mitten gekürzter Link wirkt kaputt | Zeigt die Adresse der Seite und `#…` |
| Grau stehende Kameraliste ohne Grund | Mit einer Kamera bleibt die Liste bedienbar |
| Kein sichtbarer Beleg, dass der Link kopiert ist | Nichts zu tun: Der Knopf sagt danach „Kopiert“ |
| Stumm-Zeichen bei versteckten Knöpfen ist klein | Offen: So wurde es gewählt |
| „Zeig auf ein Symbol …“ ist blass und überflüssig | Offen: Teil der gewählten Ansicht |

Zu Störungen sah ein zweiter Leser ohne Vorwissen (Modell, 2026-12-29) drei Bilder; nichts war blockiert.

| Befund | Umgang |
|---|---|
| „Prüfe seinen Schalter“: welcher Schalter? | Text nennt jetzt den Stummschalter an Mikrofon oder Headset |
| „Netz: gestört“ ohne Rat | Der Rat steht jetzt beim gestörten Teil |
| Karte hat kein „OK“ | Nichts zu tun: Sie geht von selbst, sobald die Störung vorbei ist |
| Fachwörter wie „Kodierer“ und „SFrame“ | Bleibt: gewählte Ansicht für den, der es genau wissen will |

Zur neuen Optik sah ein dritter Leser ohne Vorwissen (Modell, 2026-12-30) zehn Bilder; nichts war blockiert.

| Befund | Umgang |
|---|---|
| „Mehr“ verdeckt in niedrigen Fenstern das Auflegen | „Mehr“ endet jetzt über den Knöpfen und rollt |
| Hinweis zur Firewall breiter als der Link | Beide sind jetzt gleich breit |
| Zweizeiliger Wert klebt neben seinem Wort | Mehrzeilige Werte stehen jetzt darunter |
| „Hilfe“ verdeckt das Auflegen (2026-12-31, eigene Durchsicht) | Sie endet jetzt über den Knöpfen und rollt |
| „Prüfen“ und Hauptknopf eines Blatts zugleich rosa (2026-12-31, eigene Durchsicht) | „Prüfen“ ist so lange ruhig |
| Fachwörter bei den Vermittlern | Bleibt: Die Worte sind unverändert, nur wer einen Server betreibt, sieht sie |
