[English](../outside.md) | Deutsch

# Jemanden außerhalb deines Netzes anrufen

Amsel bittet zuerst deinen Router, den Port für den Anruf zu öffnen. Macht er das nicht, hilft ein Vermittler: ein kleines Programm auf einem Rechner mit öffentlicher Adresse. Er sagt Amsel, von wo dein Gast anruft. Bild und Ton laufen nicht über ihn, und er speichert nichts.

`URL` ist die Adresse mit https, unter der deine Gastseite liegt.

## Ohne Vermittler

1. Öffne die Einstellungsseite deines Routers und suche nach „Portfreigabe“ oder „UPnP“. Gibt es einen Schalter, mit dem ein Gerät selbst Ports öffnen darf, schalte ihn für deinen Rechner ein.
2. Starte den Anruf: `amsel call --page=URL`

Meldet Amsel, dass der Router den Port nicht geöffnet hat, nimm einen Vermittler oder leite selbst einen UDP-Port weiter. `203.0.113.7` steht für die öffentliche Adresse deines Routers, seine Einstellungsseite zeigt sie:

```sh
amsel call --page=URL --address=203.0.113.7 --port=40000
```

## Vermittler einrichten

Du brauchst einen Rechner mit fester öffentlicher Adresse, zum Beispiel einen kleinen Mietserver. Auf einem Mietserver sind diese Schritte noch nicht erprobt.

1. Baue ihn auf deinem Rechner im Ordner von Amsel: `make relay`
2. Kopiere `target/release/amsel-relay` auf dem Server nach `/usr/local/bin/`.
3. Kopiere `data/amsel-relay.service` dort nach `/etc/systemd/system/`.
4. Öffne in der Firewall des Servers UDP 3478 und UDP 40000 bis 40099, mit ufw: `sudo ufw allow 3478/udp && sudo ufw allow 40000:40099/udp`. Manche Anbieter haben eine zweite Firewall auf ihrer Webseite.
5. Starte ihn: `sudo systemctl enable --now amsel-relay`
6. Rufe darüber an, mit dem Namen oder der Adresse deines Servers: `amsel call --page=URL --relay=relay.example.org`

Antwortet der Vermittler nicht, sagt Amsel das. Willst du andere Ports nehmen, hilft `amsel-relay --help`.

## Wenn es trotzdem nicht klappt

| Wenn | Dann |
|---|---|
| Der Router hat den Port geöffnet, oder Amsel meldet das Gegenteil, obwohl er es sollte | Vielleicht steht die Firewall deines eigenen Rechners im Weg. Nimm einen Vermittler, oder öffne dort einen Port und rufe mit ihm an. Mit ufw: `sudo ufw allow 40000/udp`, dann `amsel call --page=URL --port=40000` |
| Amsel meldet, dass der Vermittler nicht antwortet | Prüfe den Dienst und die Firewall des Servers |
| Der Gast ist im Mobilfunk oder in einem Firmennetz und wartet vergeblich | Versucht ein anderes Netz: Manche geben jeder Verbindung einen anderen Port, dann hilft kein Vermittler dieser Art |
| Die Seite sagt, der Link stamme aus einer älteren Fassung | Aktualisiere die Seite zusammen mit Amsel |
