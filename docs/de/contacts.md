# Kontakte mit iPhone anrufen

Ein Kontakt hat die Gastseite auf dem Startbildschirm seines Telefons. Rufst du an, zeigt das Telefon eine Mitteilung, und du musst keinen Link schicken. Das ist eine erste Fassung: Auf einem echten iPhone ist sie noch nicht erprobt.

Du brauchst `secret-tool` (Paket `libsecret`) und einen offenen Schlüsselbund, etwa KWallet oder GNOME-Schlüsselbund.

## Im Fenster

Wähle „Kontakte“ in der Seitenleiste des Startfensters, oder führe `amsel contact window` aus.

1. Öffne auf dem iPhone die Gastseite in Safari, tippe auf „Teilen“ und „Zum Home-Bildschirm“. Dafür braucht es iOS 16.4 oder neuer.
2. Wähle am Rechner „Kontakt hinzufügen“, gib den Namen der anderen Person und deinen ein, dann „Code zeigen“.
3. Öffne auf dem iPhone Amsel vom Home-Bildschirm, tippe auf „Kontakte“, dann auf „+“, und scanne den Code, oder nimm „Link kopieren“ und schicke ihn. Beides gilt 60 Minuten.

„Anrufen“ öffnet das Anruffenster, das sagt, ob die Mitteilung hinausging. „Entfernen“ vergisst den Kontakt; „Rückgängig“ holt ihn zurück, bis du das Fenster schließt.

Hast du vorher den Link des Startfensters kopiert, bleibt jenes Fenster offen, damit dein Gast noch kommen kann. Schließe es, bevor du einen Kontakt hinzufügst.

## Kontakt im Terminal hinzufügen

1. Öffne auf dem iPhone die Gastseite in Safari, tippe auf „Teilen“ und „Zum Home-Bildschirm“. Das geht ab iOS 16.4.
2. Starte am Rechner diesen Befehl. Er zeigt einen Code und einen Link:

   ```sh
   amsel contact add Anna
   ```

3. Öffne auf dem iPhone Amsel vom Startbildschirm, tippe auf „Kontakte“, dann auf „+“, und erlaube Mitteilungen und Kamera.
4. Scanne den Code. Ist Anna woanders, schick ihr stattdessen den Link zum Einfügen.

Danach steht jeder in der Liste des anderen. `--as NAME` legt fest, wie du bei Anna heißt. Der Kontakt nutzt dieselbe Gastseite wie deine Links; ändern kannst du sie wie in [eigene Gastseite](guest-page.md) beschrieben.

## Anrufen

```sh
amsel call Anna
```

Anna tippt auf die Mitteilung und nimmt an. Der Link im Fenster gilt weiter, falls die Mitteilung nicht ankommt.

Anna kann auch dich anrufen: „Kontakte“, dann die Kamera neben deinem Namen. Das geht nur, solange Amsel an deinem Rechner auf einen Gast wartet. Hat sich deine Adresse geändert, ruf Anna einmal an: Dann kennt ihr Telefon die neue.

## Sichern und wiederherstellen

iOS löscht unter Umständen, was eine App auf dem Home-Bildschirm gespeichert hat. Eine Sicherung bringt die Kontakte auf dem iPhone zurück.

1. Tippe in Amsel auf dem iPhone auf „Kontakte“, dann unter der Liste auf „Sicherung speichern“.
2. Gib zweimal ein Kennwort mit mindestens 12 Zeichen ein und tippe auf „Sicherung verschlüsseln“.
3. Tippe auf „Datei speichern“ und bewahre die Datei außerhalb von Amsel auf, zum Beispiel in der App „Dateien“.

Zum Wiederherstellen tippe an derselben Stelle auf „Aus Datei wiederherstellen“, wähle die Datei und gib ihr Kennwort ein. Amsel fragt, bevor es einen Kontakt ersetzt, der schon in der Liste steht; Kontakte, die nicht in der Datei sind, bleiben.

Einen wiederhergestellten Kontakt kannst du vom Telefon aus anrufen. Wurde der Speicher der App gelöscht, kann er das Telefon nicht mehr anklingeln: Entferne ihn am Rechner und fügt euch neu hinzu.

Ohne das Kennwort kann niemand die Datei öffnen. Sie enthält die Schlüssel deiner Kontakte, gib sie also niemandem.

## Mit der Android-App

1. Tippe auf der Startseite auf „Kontakte“, dann auf „Kontakt hinzufügen“ oder das Plus oben.
2. Gib den Namen des Kontakts und deinen ein, dann tippe auf „Code zeigen“.
3. Öffne auf dem iPhone Amsel vom Startbildschirm, tippe auf „Kontakte“, dann auf „+“, und scanne den Code, oder füge den geschickten Link ein. Lass Amsel offen, bis es den Kontakt meldet: Komm nach dem Schicken des Links zurück.

Die Kamera neben einem Namen ruft an: Die App zeigt die Warteseite und schickt die Mitteilung. Tippe auf den Namen für „Kontakt entfernen“.

Ein Kontakt erreicht dich nur, solange Amsel auf deinem Telefon auf einen Gast wartet. Die Schlüssel bleiben auf dem Telefon, mit dem Android Keystore versiegelt, und sind in keiner Sicherung.

## Anzeigen und entfernen

```sh
amsel contact
amsel contact remove Anna
```

Geht ein Telefon verloren, entferne den Kontakt sofort.
