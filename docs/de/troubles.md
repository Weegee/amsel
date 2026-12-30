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

1. Tippe im Anruf auf „Mehr“, dann auf „Wie es dem Anruf geht“. Vor oder nach einem Anruf: „Einstellungen“ auf der Startseite, dann derselbe Knopf.
2. Tippe auf „Bericht teilen“ und wähle, wohin er gehen soll.

„Erweitert“ auf dieser Seite zeigt die Live-Werte über dem Bild.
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

Nie darin: Link, Schlüssel, Prüfcode, Adressen, Namen, Bild oder Ton. Von selbst wird nichts verschickt.

## „XDG_RUNTIME_DIR ist nicht gesetzt“

Ohne diese Variable deiner Anmeldung gibt es keinen Bericht. Starte Amsel vom Desktop oder aus einem Terminal deiner eigenen Anmeldung, nicht mit `sudo` oder `su`.
