# Fehler finden, Bericht sichern

Amsel behebt die meisten Störungen selbst. Bleibt eine, zeigt ein Bericht die letzten zehn Minuten des Anrufs.

Beide Berichte eines Anrufs tragen unter `calls` denselben zufälligen Namen und lassen sich so zusammenführen.

## Am Rechner

1. Lass den Anruf oder sein Fenster offen. Mit Amsel ist auch der Bericht weg.
2. Sichere den Bericht in einem zweiten Terminal:

   ```sh
   amsel report > bericht.json
   ```

3. Lies ihn, bevor du ihn weitergibst. Er ist reiner Text.

## Auf der Gastseite

1. Tippe auf „Mehr“.
2. Öffne „Problem melden“. Du siehst den ganzen Bericht.
3. Tippe auf „Bericht teilen“ oder „Bericht sichern“.

## Was darin steht

- Zahlen wie Datenrate, Verzögerung und Verlust, alle fünf Sekunden.
- Was schiefging, was Amsel versucht hat und ob es half.
- Die Art von Browser, System und Netz, zum Beispiel „firefox“ oder „internet-v6“.

Nie darin: Link, Schlüssel, Prüfcode, Adressen, Namen, Bild oder Ton. Von selbst wird nichts verschickt.
