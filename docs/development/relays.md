# Wege von außen und Vermittler

Stand 2026-12-30. Anleitung für Nutzer: [outside.md](../de/outside.md).

**Ergebnis:** Amsel probiert die Wege der Reihe nach. Der einzige öffentliche Dienst, dessen Betreiber die Nutzung ohne Konto klar anbietet, ist der STUN-Server von Cloudflare. Ein STUN-Server allein bringt aber nur selten jemanden durch; sicher hilft erst ein TURN-Server.

## Die Kette

| Schritt | Wann | Wer sieht die IP-Adresse |
|---|---|---|
| Heimnetz, IPv6, Portfreigabe (PCP, dann UPnP) | immer, gleichzeitig | nur die Gegenseite |
| Eigene Vermittler (`relays.conf`) | immer, gleichzeitig mit dem Router | der eigene Server |
| Öffentliche STUN-Server, höchstens drei auf einmal | nach 1 s, wenn noch kein Port nach außen bekannt ist; die nächsten nach 0,6 s | der Dienst |
| TURN beim Gast | erst wenn 4 s lang kein direkter Weg geht | der TURN-Server |

- Beim Erstellen des Links weiß niemand, wo der Gast sitzt. Öffnet der Router den Port nicht, fragt Amsel deshalb auch dann den STUN-Server, wenn der Anruf am Ende im Heimnetz bleibt. Der Anruf selbst läuft dort nie über einen Dienst. Ganz aus: `amsel relay only on`.
- Der Gast fragt nie einen öffentlichen Server. Seine Adresse würde niemandem nützen, weil es keinen Rückweg zum Programm gibt.
- Unter „Mehr“ steht im Anruf der benutzte Weg und wer deine IP-Adresse gesehen hat (`way` in `src/main.rs`).
- Eingerichtet wird mit `amsel relay` (`src/relaycmd.rs`) oder im Fenster (`src/relaywindow.rs`). Der Anruf selbst darf nichts starten und nichts in die Einstellungen schreiben; das Fenster öffnet deshalb eine Shell, die vor der Sandbox startet und auf eine Zeile wartet.
- In der App für Android stehen dieselben Wege und dieselbe Seite (`Relays.kt`, `RelayPage.kt`). Arten, Namen und Zugänge kennt der Kern für beide (`core/src/servers.rs`). Den Router nennt dort nur das System (`Plan::gateways`), und Cloudflare fragt die App selbst, weil der Kern nur UDP spricht.
- Amsel nimmt auch als Gast den Weg über den TURN-Server im Link, ebenfalls nach 4 s (`Host::join` in `core/src/net.rs`).
- Hilft ein eingerichteter Vermittler diesem Anruf nicht (kein Schlüssel im Schlüsselbund, von Cloudflare abgelehnt, keine Antwort), steht das im Terminal und auf der Warteseite.
- Sobald der Gast verbunden ist, wird kein STUN-Server mehr gefragt.

## Was ohne Weiterleitung nicht geht

Der Link geht nur in eine Richtung. Das Programm erfährt die Adresse des Gastes erst durch dessen erstes Paket, und das lässt ein üblicher Heimrouter nicht herein.

| Netz des Anrufers | Nur STUN | mit `amsel-relay` | mit TURN |
|---|---|---|---|
| Router öffnet den Port, oder er ist von Hand weitergeleitet | ja | ja | ja |
| Router lässt jeden herein, sobald ein Port benutzt wurde | ja | ja | ja |
| Üblicher Heimrouter | nein | ja, wenn auch der Gast einen üblichen hat | ja |
| Anderer Port je Ziel (symmetrisch, viele Mobilfunknetze) | nein | nein | ja |
| Netz des Gastes lässt nur TCP durch | nein | nein | ja |
| Netz des Anrufers sperrt UDP | nein | nein | nein, das Programm spricht nur UDP |

## Öffentliche Dienste

Die Liste steht nur in `core/src/ways.rs`, `PUBLIC`. Aufgenommen wird, wer die Nutzung ohne Konto ausdrücklich anbietet. Alle Seiten gelesen am 2026-12-28.

| Dienst | In der Liste | Beleg |
|---|---|---|
| Cloudflare STUN, Port 3478 und 443 | ja | „free and unlimited“ ([FAQ](https://developers.cloudflare.com/realtime/turn/faq/)); Port 443 nur im Beispiel der [Anleitung](https://developers.cloudflare.com/realtime/turn/generate-credentials/) |
| Google STUN | nein | frei nur „for development purposes“, Aussage von 2014 ([Forum](https://groups.google.com/g/discuss-webrtc/c/shcPIaPxwo8)) |
| Nextcloud STUN | nein | vorgesehen für Nextcloud Talk, nichts zu anderen Programmen ([Doku](https://nextcloud-talk.readthedocs.io/en/latest/TURN/)) |
| stunprotocol.org | nein | Server genannt, keine Bedingungen ([Seite](https://www.stunprotocol.org/)) |
| Twilio, Metered (Open Relay) | nein | zu STUN ohne Konto nichts gefunden; TURN braucht ein Konto ([Metered](https://www.metered.ca/tools/openrelay/)) |
| Relais von iroh | nein | „suitable for development and testing“ ([Doku](https://docs.iroh.computer/concepts/relays)); eigenes Protokoll, das kein Browser über WebRTC spricht (abgeleitet) |
| Relais von libp2p | nein | voreingestellt 2 Minuten und 128 KiB je Verbindung, zu wenig für einen Anruf |

## TURN

- `core/src/turn.rs` spricht nur, was nötig ist: Adresse auf dem Server holen, erneuern, Pakete ein- und auspacken. Verpackt wird mit „Send indication“, das kostet 36 Byte je Paket.
- Das Programm fragt zuerst über DTLS (`core/src/cover.rs`), auf demselben Port und Socket wie sonst. RFC 7350 nennt für DTLS Port 5349; coturn nimmt es auch auf 3478 an, für andere Server lässt sich der Port mit eintragen. Im Klartext fragt es erst, wenn der Server ablehnt, 1 s schweigt oder nach 2,5 s nicht fertig ist. Bei einem Server ohne DTLS wartet der Link also bis zu 1 s länger. Was gilt, steht in `--json` unter `link`, Feld `turn_dtls`, und in `amsel relay check`. Gründe und Grenzen: [post-quantum.md](post-quantum.md#turn-über-dtls).
- Beide Seiten holen sich eine Adresse auf demselben Server. Das Programm lässt dort nur Pakete von der eigenen Adresse des Servers herein, denn die Adresse des Gastes kennt es noch nicht. Hat ein Betreiber mehrere Adressen und gibt beiden Seiten verschiedene, geht dieser Weg nicht.
- In den Link kommen Name, Benutzer und Passwort für höchstens 24 Stunden (`Access::from_key`, wie `use-auth-secret` von coturn). Der Schlüssel bleibt im Schlüsselbund. Ein festes Passwort müsste in den Link, deshalb gibt es diese Art nicht.
- Wer den Link hat, kann den TURN-Server bis zu 24 Stunden lang benutzen, auch für anderes.

## Cloudflare

Ohne eigenen Server möglich: Das Programm des Anrufers holt mit dem Schlüssel des Nutzers selbst kurzlebige Zugangsdaten (`src/relaycmd.rs`, `cloudflare`). Cloudflare beschreibt dafür einen eigenen Server, weil der Schlüssel nie zu fremden Nutzern soll; hier gehört er dem Nutzer selbst.

**Mit echtem Konto UNVERIFIED.** Geprüft ist nur gegen einen nachgebauten Endpunkt. Offen ist auch, ob beide Seiten dort dieselbe Adresse bekommen.

## Prüfen

- `make check-outside`: Anrufe mit Chromium durch nachgebaute Netze, je Weg ein Fall. Mit coturn: `turn` (DTLS), `turn-rsa` und `turn-tcp` (beide ohne DTLS, weil das Zertifikat nicht passt oder fehlt). Ein Mitschnitt prüft, dass die Fragen nur ohne DTLS lesbar sind.
- `make check-apk`: die App als Anrufer und als Gast nur über coturn (DTLS), jeder direkte Weg gesperrt, dazu ein nachgebauter Router mit PCP (`app-relay-host`, `app-relay-guest` in `tests/app_call.py`).
- Nicht geprüft: Cloudflare und UPnP aus der App, echte Router, Mobilfunk, iPhone, TURN über TLS auf Port 443.
