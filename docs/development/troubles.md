# Störungen: erkennen, beheben, erklären, sichern

Stand 2026-12-29.

**Ergebnis:** Programm und Gastseite urteilen nach derselben Liste `core/troubles.json` in denselben Schritten. Gastseite und Fenster zeigen Karte, Live-Werte und Verlauf. Weist das Programm einen Gast ab, weil sich die Schlüssel nicht bestätigen lassen, steht das in der Warteansicht.

## So läuft eine Störung ab

1. **Erkannt:** Alle Anzeichen der Regel (`when`) gelten `hold` Sekunden lang.
2. **Versucht:** Amsel tut der Reihe nach, was unter `try` steht, je höchstens `most`-mal in zehn Minuten (`memory`), mit `wait` Sekunden dazwischen. Mit `fresh` zählen die Versuche bei jedem Auftreten neu.
3. **Gesagt:** Hilft nichts, erfährt der Mensch genau eine Sache: die erste der Liste, die noch gilt. Dieselbe höchstens einmal je Minute (`quiet`).
4. **Vorbei:** Die Anzeichen fehlen `clear` Sekunden lang.

Was unbekannt ist, löst nie etwas aus. Gemessen wird alle fünf Sekunden aus vorhandenen Zählern, bei unterbrochener Verbindung jede Sekunde, mit „Erweitert“ alle zwei.

`level`: `stop` beendet den Anruf oder verhindert ihn, `card` braucht den Menschen, `hint` ist eine kurze Zeile.

Gleiches Urteil auf beiden Seiten: `Doctor::judge` in `core/src/trouble.rs` und `Doctor.judge` in `web/index.html`, beide gegen `tests/vectors/troubles.json`. Jede Regel braucht dort einen Verlauf, sonst scheitert der Test.

Antworten von Router, STUN-Server und Vermittler zählen nicht als Zeichen eines Gastes. Kommt zwei Minuten nichts von ihm, rät `nobody-heard` zu einem eigenen Vermittler, im Fenster mit dem Knopf „Deine Vermittler zeigen“. Dass ein Vermittler schweigt, sagt schon die Warteansicht; dafür gibt es keine eigene Regel.

## Eine Regel ändern

1. `core/troubles.json` ändern, englische Texte mit deutscher Übersetzung in `po/de.po`.
2. Verlauf in `tests/vectors/troubles.json` ergänzen.
3. `make page`, dann `make check`.

## Was erkannt wird und wie es geprüft ist

„Anruf“ heißt: in einem echten Anruf im Container ausgelöst. „Verlauf“ heißt: Das Urteil ist geprüft, die Auslösung im Gerät nicht.

| Störung | Regeln | Prüfung |
|---|---|---|
| Kamera verboten, belegt, fehlt | `devices-*`, `camera-blocked`, `camera-busy`, `camera-none` | Anruf (`devices`, `troubles`), `tests/test_page.py` |
| Kamera abgezogen, steht, schwarz, dunkel | `camera-gone`, `camera-frozen`, `camera-black`, `camera-dark` | Anruf (Gastseite); im Programm, nur schwarz und dunkel, Verlauf und erzeugte Bilder (`src/media.rs`) |
| Kamera vom System abgeschaltet | `camera-stopped` | Anruf (`faults`) |
| Gewähltes Mikrofon oder gewählter Lautsprecher weg (Programm) | `microphone-other`, `speaker-other` | Verlauf |
| Echo, Übersteuern (Programm, Android-App) | `echo-heard`, `microphone-overdriven` | Verlauf; die Messung mit erzeugtem Ton (`core/src/speech.rs`) |
| PipeWire neu gestartet (Programm) | `sound-lost` | Verlauf |
| Mikrofon abgezogen, vom System abgeschaltet, stumm | `microphone-gone`, `microphone-stopped`, `microphone-silent` | Anruf (Gastseite), Verlauf (Programm) |
| Autoplay gesperrt, Lautsprecher weg | `sound-blocked`, `speaker-gone` | Anruf |
| Bild der Gegenseite steht, Dekodierer fällt aus | `picture-stuck`, `decoder-failed` | Anruf (`faults`): falscher Schlüssel auf der Gastseite, unmögliche Bildgröße ans Programm. Im Programm `picture-stuck` nur aus Zählern (`counters_which_stand_still_become_troubles`) |
| Kodierer liefert nichts | `encoder-stuck` | Aus Zählern (`counters_which_stand_still_become_troubles`); im Anruf nicht auslösbar, ohne einen Schalter dafür ins Programm zu bauen |
| Netz weg oder gewechselt | `interrupted`, `offline`, `call-lost` | Anruf (`interrupted`, `faults`) |
| Netz verliert Pakete, langsam, schmal | `loss`, `loss-out`, `sound-gaps`, `delay`, `network-narrow` | Anruf (`troubles`, `devices`, `faults`) |
| Gegenseite nicht da, Router oder Firewall sperrt | `no-answer`, `nobody-heard`; die Firewall des Rechners erkennt Amsel schon vor dem Anruf (`src/firewall.rs`) | Anruf (`unheard`, `tests/outside.py ufw firewalld`) |
| VPN sperrt das Heimnetz | `vpn-closed` | Anruf (`tests/outside.py vpn-closed`) |
| Mit VPN kommt nichts vom Gast | `vpn-unheard` statt `nobody-heard` | Verlauf |
| Netz oder VPN des Anrufers wechselt | im Anruf `network-changed`, davor `link-outdated` | Anruf (`tests/outside.py vpn-late`), Verlauf (`link-outdated`) |
| Browser lässt kein UDP zu (Richtlinie oder Erweiterung) | `udp-blocked` | `tests/test_page.py`: Chromium mit erzwungener Richtlinie; in Vanadium ist die Ursache vermutet. `default_public_interface_only` löst die Regel auch aus, obwohl UDP geht; deshalb nennt der Text Link und Netz mit |
| Link abgelaufen, benutzt, falsch kopiert, alt | `no-answer`, `link-broken`, `link-old` | `tests/test_page.py`, `tests/call.py` |
| Browser zu alt, eingebauter Browser, unsichere Seite | `page-*` | `tests/test_page.py` |
| Gerät überlastet oder heiß, Akku, kleines Bild | `device-busy`, `battery-low`, `picture-small` | Anruf (`devices`, `faults`); Akku und Überlast meldet dabei ein nachgestellter Browser |
| Schlüsselprüfung scheitert | `keys-refused`, nie übergangen | `tests/call.py`, `core/src/net.rs` |
| Uhr falsch | keine Regel nötig: Gültigkeit läuft über die Zeit seit dem Start, nicht über die Uhr | `core/src/net.rs`, `since_boot` |

`make check-troubles` löst die Störungen in Anrufen aus und gehört zu `make check`. `make check-calm` prüft 30 Minuten ohne Fehlalarm; am 2026-12-28 meldeten beide Seiten in 30 Minuten nichts.

## Bericht

- Ringspeicher im Arbeitsspeicher: zehn Minuten, höchstens 600 Einträge.
- Nur Namen aus `values` und Zahlen, Ja oder Nein oder Wörter der Liste kommen hinein. Alles andere fällt weg, auch wenn ein Aufrufer es übergibt.
- `calls` nennt je Verbindung 8 zufällige Bytes aus den vereinbarten Schlüsseln (`EXPORTER-amsel report`). Beide Seiten haben sie, ohne sie zu senden. Rückschlüsse auf Schlüssel oder Prüfcode erlauben sie nicht.
- `at` zählt auf beiden Seiten Sekunden ab dem Moment der ersten Verbindung.

- `router`, `stun` und `server` nennen die Wege für einen Gast von außen: ob der Router den Port geöffnet hat (`pcp`, `upnp`, `none`), ob ein STUN-Server geantwortet hat und ob ein eigener Vermittler antwortet (`up`, `silent`). `way` ist der benutzte Weg, `relay` der über TURN.
- `interface` nennt die Art der Schnittstelle, über die der Anruf läuft (`wlan`, `lan`, `mobile`, `tunnel`, `other`), `vpn` den Zustand des VPN (`off`, `on`, `closed`) und `network`, ob das Netz noch das des Links ist (`same`, `changed`). Adressen und Namen von Schnittstellen stehen nicht darin.

## In der Android-App

- `android/native/src/app.rs` meldet jeden Schritt als Ereignis `trouble`; `Health.kt` merkt sich Störungen, Verlauf und Werte wie `src/health.rs`.
- `make page` schreibt die Regeln des Programms nach `Rules.kt` und `values*/troubles.xml`. Nennt ein Text einen Befehl des Rechners, hat die Regel unter `app` einen eigenen.
- Karte über den Knöpfen; „Wie es dem Anruf geht“ unter „Mehr“ und „Einstellungen“ zeigt Teile, Verlauf, „Bericht teilen“, „Protokoll teilen“ und „Erweitert“ (Live-Werte über dem Bild); als Gast in einem lebenden Anruf dazu „An mein Gegenüber senden“.
- Geteilt wird über `Shared.kt`: nur diese zwei Dateien, nur an die gewählte App.

## Nachrichten nach der Schlüsselvereinbarung

Der Gast darf im Datenkanal weitersprechen. Jede Nachricht ist wie ein Tonrahmen verschlüsselt, mit eigenem Schlüssel (`EXPORTER-amsel guest report`, Nummer 4). Das erste Byte sagt, was folgt:

- `0`: letzter Teil eines Berichts, `1`: ein früherer. Teile zu 4000 Byte, zusammen höchstens 512 KiB. Ist er lesbar, antwortet das Programm mit einem Byte (`4`); ohne Antwort in 15 Sekunden sagt die Seite, dass er nicht ankam.
- `2`: „Ich verbinde neu, obwohl diese Verbindung lebt.“ Zehn Sekunden lang nimmt das Programm dann eine neue Verbindung desselben Gastes an. Ohne dieses Wort konnte `restart-picture` nie wirken.

Für diese Nachrichten wurde `VERSION` nicht erhöht: Ein Programm ohne sie überhört sie, und die Seite nennt den Bericht dann nicht angekommen.

Für den Austausch von selbst sagt das Programm mit dem Byte `5`, dass es Berichte nimmt. Der Gast schickt seinen dann mit `3` als letztem Teil, und das Programm antwortet mit dem eigenen. Teile eines Berichts, der von selbst geht, haben 50 ms Abstand; nur der letzte beim Auflegen geht ohne.

Vom Bericht der Gegenseite behält jede Seite nur, was auf der Liste steht (`Timeline::other_sent`).

## Umgesetzt aus der Kaltlesung

Ein Leser ohne Vorwissen (Modell, 2026-12-28) sah sechs Bilder. Geändert: Die Karte „Die Kamera ist gesperrt“ nennt jetzt den Weg zur Freigabe, die Hilfe fürs iPhone ist kürzer, der Bericht nennt den Empfänger, und mit Karte steht oben der technische Grund statt derselben Meldung.

## Im Fenster

- `src/health.rs` merkt sich Schritte und Werte, `src/view.rs` zeigt sie: Karte (Standard A), Live-Werte unter „Mehr“, „Ansicht“ (Erweitert B), alle Teile und Verlauf unter „Wie es dem Anruf geht“ (A und C).
- Die Werte kommen alle fünf Sekunden mit `stats`, ohne eigenen Takt.
- Die Karte liegt über den Knöpfen; das eigene Bild weicht ihr aus. Die Live-Werte zeigen so viele Zeilen, wie Platz ist.
- Bilder der Ansichten: `AMSEL_SHOTS=ORDNER cargo test a_card_lies` schreibt sie ohne Bildschirm.

## Offen

- **Android:** Am Gerät noch nicht geprüft. Als Gast in einem lebenden Anruf hat die App den Knopf „An mein Gegenüber senden“ wie die Gastseite; als Gastgeber und ohne lebende Verbindung fehlt er.
- **„An <Kontaktname> senden“:** Der Knopf heißt immer „An mein Gegenüber senden“, bis es Kontakte gibt und der Link einen Namen trägt.
- **Programm:** Schwarzes Bild, falsches Gerät, PipeWire-Neustart, Echo und Übersteuern sind an keinem echten Gerät und an keinem laufenden PipeWire geprüft. Nach einem Neustart von PipeWire hilft nur, Amsel neu zu starten: Die aufgegebenen Rechte erlauben keine neue Verbindung.
- **Echo** heißt: Der Verlauf des Gesendeten folgt 5 Sekunden lang dem des Lautsprechers, bis 300 ms später (Korrelation ab 0,6). **Übersteuern** heißt: 10 von 500 Blöcken am Anschlag. Beide Schwellen sind gesetzt, nicht gemessen. Beides misst der gemeinsame Kern, also im Programm und in der Android-App; die Gastseite misst es nicht.
- **iPhone:** noch auf keinem Gerät geprüft.
