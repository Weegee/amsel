# Kontakte mit iPhone anrufen

Ein Kontakt hat die Gastseite auf dem Startbildschirm seines Telefons. Rufst du an, zeigt das Telefon eine Mitteilung, und du musst keinen Link schicken. Das ist eine erste Fassung: Auf einem echten iPhone ist sie noch nicht erprobt.

Du brauchst `secret-tool` (Paket `libsecret`) und einen offenen Schlüsselbund, etwa KWallet oder GNOME-Schlüsselbund.

## Kontakt hinzufügen

1. Öffne auf dem iPhone die Gastseite in Safari, tippe auf „Teilen“ und „Zum Home-Bildschirm“. Das geht ab iOS 16.4.
2. Starte am Rechner diesen Befehl. Er zeigt einen Code und einen Link:

   ```sh
   amsel contact add Anna
   ```

3. Öffne auf dem iPhone Amsel vom Startbildschirm, tippe auf „Kontakt hinzufügen“ und erlaube Mitteilungen und Kamera.
4. Scanne den Code. Ist Anna woanders, schick ihr stattdessen den Link zum Einfügen.

Danach steht jeder in der Liste des anderen. `--as NAME` legt fest, wie du bei Anna heißt. Der Kontakt nutzt dieselbe Gastseite wie deine Links; ändern kannst du sie wie in [eigene Gastseite](guest-page.md) beschrieben.

## Anrufen

```sh
amsel call Anna
```

Anna tippt auf die Mitteilung und nimmt an. Der Link im Fenster gilt weiter, falls die Mitteilung nicht ankommt.

Anna kann auch dich aus ihrer Liste anrufen, aber nur, solange Amsel an deinem Rechner auf einen Gast wartet. Hat sich deine Adresse geändert, ruf Anna einmal an: Dann kennt ihr Telefon die neue.

## Anzeigen und entfernen

```sh
amsel contact
amsel contact remove Anna
```

Geht ein Telefon verloren, entferne den Kontakt sofort.
