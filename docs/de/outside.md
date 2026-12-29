[English](../outside.md) | Deutsch

# Jemanden außerhalb deines Netzes anrufen

Starte den Anruf wie immer: `amsel call --page=URL`. `URL` ist die Adresse mit https, unter der deine Gastseite liegt.

Amsel probiert jeden Weg selbst: dein Heimnetz, IPv6 und deinen Router, den es bittet, den Port zu öffnen. Macht der Router das nicht, fragt Amsel einen öffentlichen Server von Cloudflare, von wo das Internet dich sieht, auch wenn dein Gast am Ende bei dir zu Hause ist. Der Server erfährt deine IP-Adresse und sonst nichts.

## Wenn dein Gast „Keine Verbindung“ sieht

1. Öffne die Einstellungsseite deines Routers und suche nach „Portfreigabe“ oder „UPnP“. Gibt es einen Schalter, mit dem ein Gerät selbst Ports öffnen darf, schalte ihn für deinen Rechner ein.
2. Rufe noch einmal mit einem neuen Link an.
3. Hilft das nicht, richte einen eigenen Vermittler ein. Einer davon genügt:

| Vermittler | Hilft | Du brauchst |
|---|---|---|
| `turn` | in jedem Netz, auch im Mobilfunk und in Firmennetzen; der verschlüsselte Anruf läuft über ihn | einen TURN-Server, zum Beispiel coturn |
| `cloudflare` | wie `turn` | ein Konto bei Cloudflare |
| `amsel` | hinter den meisten Heimroutern; Bild und Ton laufen nicht über ihn | einen Rechner mit öffentlicher Adresse |
| `stun` | wenn du am Router selbst einen Port weiterleitest | einen STUN-Server |

Einrichten musst nur du etwas, nie dein Gast. Bild und Ton sind auf jedem Weg von Ende zu Ende verschlüsselt, aber dein Router, diese Server und die Netze dazwischen können Internetadressen und Zeitpunkte sehen, auch schon während Amsel den Weg noch sucht.

## Wenn du oder dein Gast ein VPN nutzt

1. Erlaube in den Einstellungen des VPN das lokale Netz, bei Mullvad „Teilen im lokalen Netzwerk“. Dann klappt der Anruf im selben WLAN.
2. Schalte das VPN ein, bevor du den Link erzeugst, und lass es während des Anrufs, wie es ist.
3. Kommt ein Gast in einem anderen Netz oder einer mit VPN in Firefox nicht durch, richte einen Vermittler aus der Tabelle oben ein.

Mit VPN nennt Amsel dem Gast nur deine Adresse im Heimnetz und die des VPN, nie die öffentliche Adresse, die das VPN verbirgt.

## Vermittler hinzufügen

1. Öffne das Fenster: `amsel relay window`
2. Wähle die Art und trage Adresse und Schlüssel ein. Der Schlüssel kommt in den Schlüsselbund deines Desktops.
3. Drücke „Prüfen und hinzufügen“.

Amsel probiert den Vermittler sofort aus und nimmt ihn nur auf, wenn er funktioniert. Mit „Nur eigene Vermittler verwenden“ fragt es nie einen öffentlichen Server.

Dasselbe geht im Terminal: `amsel relay add turn turn.example.org` fügt einen Vermittler hinzu, `amsel relay --help` zeigt den Rest.

### TURN-Server

Schalte den Zugang per Schlüssel ein. Bei coturn steht das in `turnserver.conf`:

```
use-auth-secret
static-auth-secret=SCHLÜSSEL
realm=example.org
```

Verbietet die Konfiguration Adressen mit `denied-peer-ip`, trage außerdem die Adresse des Servers als `allowed-peer-ip` ein, denn dort trefft ihr euch.

Damit das Netz nicht sieht, was Amsel den Server fragt, gib dem Server ein Zertifikat mit ECDSA-Schlüssel:

```
cert=/etc/coturn/cert.pem
pkey=/etc/coturn/key.pem
```

Amsel spricht dann von selbst DTLS mit ihm; `amsel relay check` sagt dir, wenn das nicht geht. Bild und Ton sind in jedem Fall verschlüsselt.

Dein Gast bekommt mit dem Link Zugang für einen Tag, nie den Schlüssel. Ein Server mit festem Namen und Passwort geht nicht, weil das Passwort dann im Link stehen müsste. Für Netze, die nur Webseiten durchlassen, braucht der Server außerdem ein Zertifikat und TLS auf Port 443; dieser Weg ist noch nicht erprobt.

### Cloudflare

1. Lege im Dashboard von Cloudflare unter „Realtime“ einen TURN-Schlüssel an.
2. Öffne `amsel relay window` und wähle „Konto bei Cloudflare“.
3. Füge ID und API-Token des Schlüssels ein und drücke „Prüfen und hinzufügen“.

Über der freien Menge kann Cloudflare Geld verlangen. Das ist nach der Dokumentation gebaut und noch mit keinem echten Konto erprobt.

### Der Vermittler von Amsel

1. Baue ihn auf deinem Rechner im Ordner von Amsel: `make relay`
2. Kopiere `target/release/amsel-relay` auf dem Server nach `/usr/local/bin/`.
3. Kopiere `data/amsel-relay.service` dort nach `/etc/systemd/system/`.
4. Öffne in der Firewall des Servers UDP 3478 und UDP 40000 bis 40099, mit ufw: `sudo ufw allow 3478/udp && sudo ufw allow 40000:40099/udp`. Manche Anbieter haben eine zweite Firewall auf ihrer Webseite.
5. Starte ihn: `sudo systemctl enable --now amsel-relay`
6. Auf deinem Rechner: `amsel relay add amsel relay.example.org`

Auf einem Mietserver sind diese Schritte noch nicht erprobt. Für einen einzelnen Anruf macht `--relay=HOST` dasselbe.

## Wenn es trotzdem nicht klappt

| Wenn | Dann |
|---|---|
| Dein Router öffnet Ports, aber niemand kommt durch | Vielleicht steht die Firewall deines eigenen Rechners im Weg. Öffne dort einen Port und rufe mit ihm an. Mit ufw: `sudo ufw allow 40000/udp`, dann `amsel call --page=URL --port=40000` |
| Du hast selbst einen Port weitergeleitet | Rufe mit `--port=PORT` an; findet Amsel deine öffentliche Adresse nicht, ergänze `--address=203.0.113.7` mit der, die dein Router zeigt |
| Amsel meldet, dass dein Vermittler nicht antwortet | Prüfe den Dienst und die Firewall des Servers |
| Die Seite sagt, der Link stamme aus einer älteren Fassung | Aktualisiere die Seite zusammen mit Amsel |
