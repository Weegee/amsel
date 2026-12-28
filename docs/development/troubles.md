# Störungen: erkennen, beheben, erklären, sichern

Stand 2026-12-28.

**Ergebnis:** Programm und Gastseite urteilen nach derselben Liste `core/troubles.json` in denselben Schritten. Die Gastseite zeigt Karte und Live-Werte. Im Fenster gibt es bis zum Umbau ohne GTK nur eine kurze Meldung.

## So läuft eine Störung ab

1. **Erkannt:** Alle Anzeichen der Regel (`when`) gelten `hold` Sekunden lang.
2. **Versucht:** Amsel tut der Reihe nach, was unter `try` steht, je höchstens `most`-mal in zehn Minuten (`memory`), mit `wait` Sekunden dazwischen. Mit `fresh` zählen die Versuche bei jedem Auftreten neu.
3. **Gesagt:** Hilft nichts, erfährt der Mensch genau eine Sache: die erste der Liste, die noch gilt. Dieselbe höchstens einmal je Minute (`quiet`).
4. **Vorbei:** Die Anzeichen fehlen `clear` Sekunden lang.

Was unbekannt ist, löst nie etwas aus. Gemessen wird alle fünf Sekunden aus vorhandenen Zählern, bei unterbrochener Verbindung jede Sekunde, mit „Erweitert“ alle zwei.

`level`: `stop` beendet den Anruf oder verhindert ihn, `card` braucht den Menschen, `hint` ist eine kurze Zeile.

Gleiches Urteil auf beiden Seiten: `Doctor::judge` in `core/src/trouble.rs` und `Doctor.judge` in `web/index.html`, beide gegen `tests/vectors/troubles.json`. Jede Regel braucht dort einen Verlauf, sonst scheitert der Test.

## Eine Regel ändern

1. `core/troubles.json` ändern, englische Texte mit deutscher Übersetzung in `po/de.po`.
2. Verlauf in `tests/vectors/troubles.json` ergänzen.
3. `make page`, dann `make check`.

## Was erkannt wird und wie es geprüft ist

„Anruf“ heißt: in einem echten Anruf im Container ausgelöst. „Verlauf“ heißt: Das Urteil ist geprüft, die Auslösung im Gerät nicht.

| Störung | Regeln | Prüfung |
|---|---|---|
| Kamera verboten, belegt, fehlt | `devices-*`, `camera-blocked`, `camera-busy`, `camera-none` | Anruf (`devices`, `troubles`), `tests/test_page.py` |
| Kamera abgezogen, steht, schwarz, dunkel | `camera-gone`, `camera-frozen`, `camera-black`, `camera-dark` | Anruf |
| Kamera vom System abgeschaltet | `camera-stopped` | Verlauf |
| Mikrofon abgezogen, vom System abgeschaltet, stumm | `microphone-gone`, `microphone-stopped`, `microphone-silent` | Anruf (Gastseite), Verlauf (Programm) |
| Autoplay gesperrt, Lautsprecher weg | `sound-blocked`, `speaker-gone` | Anruf |
| Bild der Gegenseite steht, Dekodierer fällt aus | `picture-stuck`, `decoder-failed` | Verlauf |
| Kodierer liefert nichts | `encoder-stuck` | Verlauf |
| Netz weg oder gewechselt | `interrupted`, `offline`, `call-lost` | Anruf (`interrupted`); `offline` Verlauf |
| Netz verliert Pakete, langsam, schmal | `loss`, `loss-out`, `sound-gaps`, `delay`, `network-narrow` | Anruf; `sound-gaps` Verlauf |
| Gegenseite nicht da, Router oder Firewall sperrt | `no-answer`, `nobody-heard` | Anruf (`unheard`) |
| Link abgelaufen, benutzt, falsch kopiert, alt | `no-answer`, `link-broken`, `link-old` | `tests/test_page.py`, `tests/call.py` |
| Browser zu alt, eingebauter Browser, unsichere Seite | `page-*` | `tests/test_page.py` |
| Gerät überlastet oder heiß, Akku, kleines Bild | `device-busy`, `battery-low`, `picture-small` | Akku im Anruf, sonst Verlauf |
| Schlüsselprüfung scheitert | `keys-refused`, nie übergangen | `tests/call.py`, `core/src/net.rs` |
| Uhr falsch | keine Regel nötig: Gültigkeit läuft über die Zeit seit dem Start, nicht über die Uhr | `core/src/net.rs`, `since_boot` |

`tests/call.py calm` prüft 30 Minuten ohne Fehlalarm auf beiden Seiten. Stand 2026-12-28 ist dieser Lauf noch nicht bis zum Ende durch (UNVERIFIED).

## Bericht

- Ringspeicher im Arbeitsspeicher: zehn Minuten, höchstens 600 Einträge.
- Nur Namen aus `values` und Zahlen, Ja oder Nein oder Wörter der Liste kommen hinein. Alles andere fällt weg, auch wenn ein Aufrufer es übergibt.
- `calls` nennt je Verbindung 8 zufällige Bytes aus den vereinbarten Schlüsseln (`EXPORTER-amsel report`). Beide Seiten haben sie, ohne sie zu senden. Rückschlüsse auf Schlüssel oder Prüfcode erlauben sie nicht.
- `at` zählt auf beiden Seiten Sekunden ab dem Moment der ersten Verbindung.

## Umgesetzt aus der Kaltlesung

Ein Leser ohne Vorwissen (Modell, 2026-12-28) sah sechs Bilder. Geändert: Die Karte „Die Kamera ist gesperrt“ nennt jetzt den Weg zur Freigabe, die Hilfe fürs iPhone ist kürzer, der Bericht nennt den Empfänger, und mit Karte steht oben der technische Grund statt derselben Meldung.

## Offen

- **Fenster:** Karte und Live-Werte erst nach dem Umbau ohne GTK.
- **„An mein Gegenüber senden“:** Der Gast soll den Bericht verschlüsselt im Anruf schicken können. Dafür fehlt eine eigene Nachricht im Datenkanal, vermutlich mit neuer `VERSION` des Links.
- **Erweitert, Entwurf A (Kette):** unter „Mehr“ fehlt sie noch; der Verlauf (C) steht dort.
- **Programm:** erkennt schwarze und dunkle Bilder, einen Neustart von PipeWire und falsche Geräte nicht. Nach dem Neustart von PipeWire kann es wegen seiner eingeschränkten Rechte keine neue Verbindung öffnen.
- **Echo und Übersteuern:** kommen mit der Sprachkette als weitere Regeln.
- **iPhone:** noch auf keinem Gerät geprüft.
