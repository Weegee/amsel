# Fehler finden, Bericht sichern

Amsel behebt die meisten Störungen selbst. Bleibt eine, zeigt ein Bericht die letzten zehn Minuten des Anrufs.

Beide Berichte eines Anrufs tragen unter `calls` denselben zufälligen Namen und lassen sich so zusammenführen.

## Der Browser hält seine Netzadresse zurück

Das meldet die Gastseite, wenn nichts geantwortet hat und der Browser keine eigene Adresse angeboten hat. Oft verbietet er dann UDP, das Amsel braucht.

1. Suche im Browser die Einstellung „WebRTC IP handling policy“.
2. Wähle einen anderen Wert als „Disable non-proxied UDP“.
3. Tippe auf „Noch einmal versuchen“.

Eine Erweiterung oder ein VPN-Zusatz des Browsers kann dasselbe einstellen: Schalte das Zusatzprogramm für diese Seite ab. Oder öffne den Link in einem anderen Browser oder in der Amsel-App für Android.

Hilft das nicht, bitte um einen neuen Link. Manche Einstellungen verbergen nur die Adresse und erlauben UDP weiter: Dann ist der Link abgelaufen, oder das Netz sperrt Anrufe.

So verhält sich sehr wahrscheinlich Vanadium, der Browser von GrapheneOS. Mit einem anderen Wert der Einstellung ist das dort noch nicht bestätigt.

## Am Rechner

1. Klicke im Anruf auf „Mehr“, dann auf „Wie es dem Anruf geht“. Die Taste I tut dasselbe.
2. Klicke auf „Bericht kopieren“.
3. Füge ihn in eine Nachricht ein und lies ihn, bevor du sie sendest. Er ist reiner Text.

Im Terminal, solange der Anruf oder sein Fenster offen ist:

```sh
amsel report > bericht.json
```

Mit Amsel ist auch der Bericht weg.

## In der Android-App

1. Tippe im Anruf auf „Mehr“, dann auf „Wie es dem Anruf geht“. Vor oder nach einem Anruf: das Zahnrad, „Einstellungen“, auf der Startseite, dann dieselbe Zeile.
2. Tippe auf „Bericht teilen“ und wähle, wohin er gehen soll.

„Werte über dem Bild“ auf dieser Seite zeigt sie im Anruf live.
Der Bericht ist der des laufenden oder des letzten Anrufs. Er ist weg, sobald Android Amsel beendet hat.

## Auf der Gastseite

1. Tippe auf „Mehr“, nach dem Anruf auf das Zahnrad oben rechts.
2. Öffne „Problem melden“. Du siehst den ganzen Bericht.
3. Tippe auf „An mein Gegenüber senden“. Der Bericht geht durch den laufenden Anruf, verschlüsselt wie Bild und Ton.
4. Ist der Anruf vorbei, tippe stattdessen auf „Bericht teilen“ oder „Bericht sichern“.

Dein Gegenüber bekommt mit `amsel report` beide Berichte; der des Gastes steht unter `guest`.

## Was darin steht

- Zahlen wie Datenrate, Verzögerung und Verlust, alle fünf Sekunden.
- Was schiefging, was Amsel versucht hat und ob es half.
- Die Art von Browser, System und Netz, zum Beispiel „firefox“, „wlan“, „tunnel“ (ein VPN) oder „internet-v6“.

Nie darin: Link, Schlüssel, Prüfcode, Adressen, Namen, Bild oder Ton.

Alle Felder: `report` („amsel“), `format`, `side` (`host` oder `guest`), `version` (nicht vom Browser), `calls`, `made` (Zeit), `timeline` mit `at` (Sekunden) und diesen Werten: `path`, `camera`, `microphone`, `output`, `picture_in`, `picture_out`, `online`, `visible`, `battery`, `limited_by`, `height_out`, `fps_out`, `height_in`, `fps_in`, `kbit_out`, `kbit_in`, `rtt_ms`, `loss_out`, `loss_in`, `gaps`, `estimate_kbit`, `refused`, `decoder`, `audio_delay_ms`, `way`, `interface`, `vpn`, `network`, `router`, `server`, `stun`, `trouble`, `step`, `do`, `helped`, `reason`, `encoder`, `browser`, `browser_version`, `system`, `echo`, `overdriven`, `microphone_choice`, `speaker_choice`, `sound_system`.

## Anrufberichte beider Seiten

Bis Amsel 1.0.0 schicken sich beide Seiten ihren Bericht während des Anrufs und beim Auflegen. Ab 1.0.0 ist das aus, bis du es einschaltest. Deine Wahl bleibt bei Updates erhalten.

- Dein Rechner und die App speichern je Anruf eine Datei mit beiden Berichten, 14 Tage lang und höchstens 10 MiB.
- Ein Browser speichert nichts: Sein Bericht liegt bei der Person, die den Link erstellt hat.
- Ausschalten vor dem Beitritt oder beim Warten: „Anrufberichte austauschen“. In der App auch unter „Mehr“. Am Rechner auch `reports=off` unter `[call]` in `~/.config/amsel/amsel.conf`, oder `--no-reports` für einen Anruf.
- Wer es ausschaltet, sendet nichts. Ein Gast bekommt dann auch keinen Bericht. Wer selbst einlädt, speichert dann auch keinen.

Am Rechner die Dateien auflisten oder löschen:

```bash
amsel report --saved
amsel report --delete
```

In der App: „Mehr“, „Wie es dem Anruf geht“, dann „Anrufberichte teilen“ oder „Anrufberichte löschen“.

## „XDG_RUNTIME_DIR ist nicht gesetzt“

Ohne diese Variable deiner Anmeldung gibt es keinen Bericht. Starte Amsel vom Desktop oder aus einem Terminal deiner eigenen Anmeldung, nicht mit `sudo` oder `su`.
