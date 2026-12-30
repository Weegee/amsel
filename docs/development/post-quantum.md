# Quantensichere Verschlüsselung: Aufbau

Stand 2026-12-29.

**Ergebnis:** Bild und Ton sind in jedem Browser von Ende zu Ende quantensicher verschlüsselt. Der Transport darunter ist es auch, außer in Safari: Safari bietet dafür noch kein Verfahren an.

Was das schützt und was nicht, steht in [security.md](security.md).

## Ablauf

1. DTLS verbindet beide Seiten wie bisher, geprüft über die Fingerabdrücke aus Link und erstem Paket.
2. Über einen Datenkanal vereinbaren beide die Schlüssel. Vorher fließt weder Bild noch Ton, und der Gast hat seine Kamera noch nicht angeschlossen.
3. Danach verschlüsselt jede Seite jeden Rahmen, bevor er in die Pakete geht.

## Schlüsselvereinbarung

Der Ablauf ist der Schlüsselplan von TLS 1.3 (RFC 8446, 7.1) mit vereinbartem Schlüssel und Schlüsseltausch, Gruppe X25519MLKEM768, SHA-384. Nichts daran ist eigene Kryptografie; eigen sind nur Nachrichtenformat und Namen.

| Nachricht | Inhalt | Bytes |
|---|---|---|
| Gast | Art 1, Version, ML-KEM-Schlüssel, X25519-Schlüssel, Festlegung auf eine Zufallszahl | 1266 |
| Programm | Art 2, Version, ML-KEM-Chiffrat, X25519-Schlüssel, Zufallszahl, Bestätigung | 1202 |
| Gast | Art 3, Version, Zufallszahl, Bestätigung | 82 |

- Der vereinbarte Schlüssel kommt per HKDF aus dem Geheimnis des Links.
- In jede Bestätigung gehen beide Fingerabdrücke und alle Nachrichten davor ein.
- Jede neue Verbindung vereinbart neu, auch nach einer Unterbrechung.

**Warum ein Datenkanal?** Das erste Paket ist mit 128 Zeichen voll. Der Datenkanal zerlegt, ordnet und wiederholt selbst und läuft in allen Browsern; mehrere signierte STUN-Pakete hätten das nachbauen müssen. Er kostet einen Umlauf mehr beim Verbinden.

## Rahmen

- Format SFrame (RFC 9605), Verfahren `AES_256_GCM_SHA512_128`.
- Vier Schlüssel: Gast und Programm, je Bild und Ton. Der Zähler sitzt im Verschlüssler und steigt nur.
- Ton: der ganze Opus-Rahmen.
- Datenkanal nach der Vereinbarung: Der Bericht des Gastes und je Richtung der Zustand der Geräte (Mikrofon und Kamera an oder aus, zwei Byte) haben eigene Schlüssel. Den Zustand kann eine ältere Gegenstelle nicht öffnen und übergeht ihn, deshalb bleibt die Version von Link und Vereinbarung gleich. Die angerufene Seite sagt ihren erst, wenn die andere ihren gesagt hat.
- Bild: Das ganze Bild steckt verschlüsselt in einer NAL-Einheit. Lesbar bleiben Kopien von SPS und PPS (Auflösung, Profil) und drei Byte Kopf, weil die Browser daran Pakete schneiden. Der Empfänger benutzt nur, was in der geprüften Hülle steckt.
- Im Browser arbeitet ein Worker mit `RTCRtpScriptTransform`. Ohne Schlüssel lässt er nichts durch.
- WebKit reicht Bild und Ton unverschlüsselt weiter, solange der Worker noch nicht läuft (beobachtet mit WebKit für Linux am 2026-12-30; für Safari angenommen, nicht geprüft). Die Gegenseite verwirft solche Rahmen. Deshalb schließt die Seite die Schlüsselvereinbarung erst ab, wenn der Worker alle vier Ströme übernommen und die Schlüssel bestätigt hat. Prüfung: `late_worker` in `tests/call.py`.

## Transport

DTLS 1.3 mit X25519MLKEM768 liegt unter der Verschlüsselung von Ende zu Ende. Es schützt, was SFrame offen lässt: Auflösung, Profil und Art der Bilder. Adressen, Zeiten und Größen der Pakete sieht das Netz in jedem Fall.

| Browser | DTLS | Schlüsseltausch | SRTP |
|---|---|---|---|
| Chromium | 1.3 | X25519MLKEM768 | AES-256-GCM |
| Firefox | 1.3 | X25519MLKEM768 | AES-256-GCM |
| WebKit für Linux | 1.3 | X25519, nicht quantensicher | AES-256-GCM |

- Das Programm wählt immer das beste Verfahren, das der Browser anbietet. Bringt er seinen Anteil für X25519MLKEM768 nicht gleich mit, fragt es danach; das kostet einen Umlauf.
- Was gilt, steht in `--json` unter `stats`, Feld `transport`.
- Die App für Android nutzt dieselben Schichten aus dem Kern. `make check-apk` prüft mit dem Programm und mit Chromium, dass dort DTLS 1.3 mit X25519MLKEM768 gilt.
- Kein Paket, das das Programm beim Verbinden schickt, ist größer als 1200 Byte, geprüft in `the_transport_is_as_safe_as_the_browser_allows`.
- str0m 0.26 bringt dimpl 0.9 ohne ML-KEM mit. `core/src/dtls.rs` reicht ihm dimpl 0.10 über die Schnittstelle, die str0m für fremde Bibliotheken hat. Darin steckt keine Kryptografie, nur die Übersetzung zwischen beiden Fassungen.
- AES-256-GCM steht an erster Stelle, ist aber nicht das einzige Angebot: Safari vor 17.4 kennt nur AES-128 mit SHA-1. Ohne dieses Angebot käme dort kein Anruf zustande. Der Inhalt bleibt auch dann mit AES-256-GCM von Ende zu Ende verschlüsselt.

## Wege von außen

Alle Wege liegen unter SFrame und DTLS: Bild, Ton, Datenkanal und Schlüssel sind auf jedem gleich geschützt, Router und Server sehen davon nichts (abgeleitet aus dem Schichtaufbau; `tests/outside.py` baut auf jedem Weg echte Anrufe auf, liest die Pakete aber nur bei TURN mit). Unverschlüsselt ist nur ein Teil dessen, womit der Weg gesucht wird:

| Weg | Wer sieht was | Unverschlüsselt | Grund | Auslöser für eine Änderung |
|---|---|---|---|---|
| Port am Router (PCP, UPnP) | der eigene Router: Rechner, Port, Dauer | alles, nur im Heimnetz | Beide Protokolle haben keine verschlüsselte Form, die ein Router anbietet (abgeleitet) | Router bieten eine an |
| Öffentlicher STUN-Server (Cloudflare) | Cloudflare und das Netz dazwischen: Adresse und Zeitpunkt | Frage und Antwort: Zufallskennung und eigene Adresse, kein Teil des Links | Cloudflare nennt für STUN nur UDP. Die Antwort enthält nur, was hinter dem Router ohnehin im Kopf der Pakete steht (abgeleitet) | Die Frage trägt je mehr als die Adresse |
| Treffpunkt (zwei Nostr-Relays) | Relays: beide Adressen, Zeitpunkt, der Name des Anrufs. Netz dazwischen: dass jemand das Relay besucht | nichts: TLS, und der Inhalt darin ist mit Schlüsseln aus dem Link versiegelt (AES-256, HMAC-SHA-256) | — | — |
| Eigener STUN-Server | wie oben, nur der eigene Server | wie oben | DTLS wäre mit `core/src/cover.rs` möglich, verbirgt aber nichts, was nicht im Kopf der Pakete steht. Schweigt ein Server ohne DTLS, fragte Amsel inzwischen den öffentlichen | wie oben |
| Eigener Vermittler `amsel-relay` | Vermittler und Netz: beide Adressen, Zeiten, Größen | STUN-Nachrichten und das eigene Format zwischen Programm und Vermittler (`relay/src/lib.rs`, Kennung `AMSR`: Zufallskennung, Cookie, Adressen, Port); das erste Paket des Gastes darin ist versiegelt (siehe [security.md](security.md)) | Der Vermittler hilft nur einem direkten Anruf, und dessen Pakete zeigen dieselben Adressen und Ports. Kommt keiner zustande, sieht das Netz des Anrufers die Adresse des Gastes trotzdem. DTLS brauchte im Vermittler eine Kryptobibliothek und Antworten, die länger sind als die Frage; beides hat er bewusst nicht | Der Vermittler gibt je mehr weiter als erste Pakete |
| TURN-Server | Server: beide Adressen, Zeiten, Größen. Netz: Adresse des Servers, Zeiten, Größen | Programm: nichts, wenn der Server DTLS mit ECDSA-Zertifikat anbietet; sonst Benutzername (Ablaufzeit), Art der Anfragen und Adressen. Gast: dasselbe über UDP und TCP, über `turns:` steckt es in TLS, dessen Verfahren Browser und Server wählen | Cloudflare nennt für TURN kein DTLS, nur TLS über TCP; TCP ist dem Programm verboten (`src/sandbox.rs`) | Cloudflare bietet DTLS an |
| Zugang bei Cloudflare holen | Cloudflare: Adresse, Schlüssel-ID, Zeitpunkt | nichts: HTTPS über `curl` | — | — |

- `curl` handelte mit `rtc.live.cloudflare.com` X25519MLKEM768 aus (2026-12-29, OpenSSL 4.1.1). Ältere OpenSSL als 3.5 kennen das nicht.
- Die App für Android fragt selbst weder Router noch STUN-Server.

### TURN über DTLS

- Das Programm fragt den TURN-Server zuerst über DTLS (RFC 7350, `core/src/cover.rs`), mit derselben Bibliothek wie im Anruf. Eine neue Abhängigkeit gibt es nicht.
- **Nur gegen Mitlesen.** Wer sich dazwischensetzt, kann sich als Server ausgeben oder DTLS verhindern: dimpl gibt nur das Zertifikat des Servers heraus, nicht die Kette darüber, also ist der Aussteller nicht prüfbar. Er sieht dann, was sonst jeder im Netz sähe, nie Bild, Ton oder Schlüssel.
- **Ohne DTLS geht es im Klartext weiter,** weil ein Anruf, der zustande kommt, mehr zählt als verborgene Anfragen. Das gilt auch bei einem Zertifikat mit RSA, das dimpl nicht kennt. War DTLS einmal offen, fällt das Programm nicht mehr zurück.
- **Nicht immer quantensicher.** Das Programm bietet DTLS 1.3 mit X25519MLKEM768 an. coturn 4.6.1 mit OpenSSL 3.5.5 kann nur DTLS 1.2; dort ist auch das Zertifikat lesbar. Aufgezeichnete Anfragen ließen sich also mit einem Quantencomputer öffnen, Bild und Ton nicht.
- Auslöser für eine Prüfung des Servers: dimpl gibt die ganze Kette heraus.
- Geprüft mit coturn und einem Mitschnitt: `tests/outside.py`, Fälle `turn`, `turn-rsa`, `turn-tcp`. Nicht geprüft: Server im Internet.

## Anruf per Mitteilung

Web Push verschlüsselt Mitteilungen nur mit P-256 (RFC 8291). Deshalb steckt der Anruflink darin noch einmal verschlüsselt, mit Schlüsseln, die nur die beiden Kontakte haben.

1. Beim [Koppeln](#koppeln) entsteht ein gemeinsames Geheimnis von 32 Byte.
2. Daraus leitet HKDF-SHA256 eine Kennung des Kontakts und eine Kette ab. Jede Mitteilung bekommt einen eigenen Schlüssel für AES-256-GCM aus der Kette, danach rückt die Kette weiter und der alte Stand wird gelöscht. Beim Absender geschieht das vor jedem Senden, am Telefon erst beim Öffnen.
3. Der Service Worker der Gastseite entschlüsselt. Eine geöffnete Mitteilung und alle älteren öffnen nichts mehr; bis zu 1000 verlorene dürfen dazwischen fehlen.

- Nach dem Koppeln kommt nur noch symmetrische Kryptografie vor. Ein eigener ML-KEM-Schlüssel je Mitteilung wäre 1088 Byte groß und brächte nichts dazu.
- Gestohlene Schlüssel des Absenders öffnen keine Mitteilung, die er schon gesendet hat. Gestohlene Schlüssel des Telefons öffnen keine bis zur zuletzt geöffneten, wohl aber alle danach, auch die nie angetippten. Der Anruflink darin gilt höchstens 60 Minuten.
- Der Name des Anrufers steht nicht in der Mitteilung. Der Service Worker setzt ihn aus der eigenen Kontaktliste ein; gelingt das nicht, steht dort „Amsel“.
- Eine Web-App hat nur ein Abonnement für Mitteilungen, und das ist an einen Absenderschlüssel gebunden (Push API, `subscribe`: ein anderer Schlüssel führt zu `InvalidStateError`). Ein Absenderschlüssel je Rechner ginge also nur mit einem einzigen Kontakt. Deshalb erzeugt das Telefon den Schlüssel und gibt ihn beim Koppeln weiter. Mit dem letzten Kontakt löscht das Telefon Abonnement und Schlüssel; es nach jedem Entfernen zu erneuern und den übrigen mitzuteilen, ist nicht gebaut.
- Beide Seiten prüfen dieselben Mitteilungen: `tests/vectors/ring.json`, unabhängig mit Node.js berechnet.

### Koppeln

Der Link hat die gewöhnliche Form, mit `pair=` vor dem Teil nach `#`. Er gilt einmal und 60 Minuten. Über den Datenkanal `keys` läuft zuerst die Schlüsselvereinbarung von oben, danach:

1. Telefon: Adresse für Mitteilungen, deren Schlüssel und der Absenderschlüssel, als JSON.
2. Programm: legt die Schlüssel in den Schlüsselbund und schickt erst dann seinen Namen und einen Link, der für diesen Kontakt dauerhaft gilt. Das Telefon wartet darauf 30 Sekunden und speichert den Kontakt.
3. Telefon: `kept`. Das Programm trägt den Kontakt in seine Liste ein und schließt die Verbindung. Schließt es nicht binnen 10 Sekunden, löscht das Telefon den Kontakt wieder.

Den Schlüsselbund öffnet das Programm schon vor dem Anzeigen des Codes. Geht das Telefon vor `kept`, nimmt das Programm die Schlüssel wieder heraus. Eine Ausnahme bleibt: Reißt die Verbindung genau zwischen `kept` und dem Schließen, kennt nur der Rechner den Kontakt. Dann hilft `amsel contact remove` und ein neuer Versuch.

- Jede Nachricht ist mit AES-256-GCM verschlüsselt, ein Schlüssel je Richtung (`EXPORTER-amsel guest contact`, `EXPORTER-amsel host contact`), die Nummer der Nachricht ist die Nonce. Das gemeinsame Geheimnis ist `EXPORTER-amsel contact root`. `tests/vectors/agreement.json` bindet beide Seiten.
- Jeder Kontakt hat einen eigenen dauerhaften Link mit eigenem Geheimnis und eigenem Zertifikat. Wird ein Telefon gestohlen, genügt es, diesen Kontakt zu entfernen.
- Jeder Anruf darüber macht eine neue Schlüsselvereinbarung mit ML-KEM. Wer den Link später stiehlt, liest alte Gespräche nicht mit, kann aber anrufen, bis der Kontakt entfernt ist.

## ML-KEM

| Seite | Bibliothek | Prüfung |
|---|---|---|
| Programm | aws-lc-rs | Vektoren von NIST |
| Browser mit eigenem ML-KEM (heute Chromium) | WebCrypto | Vektoren von NIST |
| andere Browser | mlkem-native 2.1.0 als WebAssembly, 10 KB in der Seite | Vektoren von NIST, Abgleich mit dem Programm |

mlkem-native statt noble-post-quantum: Der C-Code ist auf Speicherfehler formal geprüft und lässt sich im Container aus festgeschriebener Quelle nachbauen. Eine externe Prüfung ist für keine der beiden bekannt.

Nach einer Änderung: `make mlkem`, dann `make page`.

## Mindestversionen

Safari 17, Chrome 141, Firefox 130. Ältere bekommen eine Meldung und keinen Anruf.

## Offen

- **Transport in Safari.** Im Quelltext von WebKit hängt X25519MLKEM768 für DTLS an einem Schalter von libwebrtc (`WebRTC-EnableDtlsPqc`), den WebKit nicht setzt. Im Programm ist nichts zu tun: Sobald Safari das Verfahren anbietet, wird es benutzt. Auslöser: `tests/call.py webkit` meldet dann keine Warnung mehr.
- **`core/src/dtls.rs` kürzen.** Auslöser: str0m nutzt selbst dimpl 0.10 oder neuer.
- **iPhone.** Ein echter Anruf am 2026-12-26 lief rund 20 Minuten, die Schlüsselvereinbarung gelang also (abgeleitet). Offen sind der Vergleich des Prüfcodes und die Zähler `sealed`, `opened` und `refused` mit einem iPhone; Stand in `security.md`, „Nicht geprüft“.

- **Mitteilung an ein echtes iPhone.** Kein Teil davon ist an Apple geschickt worden. Auslöser: Das Koppeln ist gebaut.

## Quellen

Abruf 2026-12-26, RFC 9954 und RFC 10024 am 2026-12-28.

- [RFC 8446: TLS 1.3](https://www.rfc-editor.org/rfc/rfc8446.html), [RFC 8448: Beispiele dazu](https://www.rfc-editor.org/rfc/rfc8448.html)
- [RFC 9954: hybrider Schlüsseltausch in TLS 1.3](https://www.rfc-editor.org/rfc/rfc9954.html), [RFC 10024: die Gruppe X25519MLKEM768](https://www.rfc-editor.org/rfc/rfc10024.html)
- [RFC 8291: Verschlüsselung von Web Push](https://www.rfc-editor.org/rfc/rfc8291.html), [RFC 8292: VAPID](https://www.rfc-editor.org/rfc/rfc8292.html), [Push API](https://www.w3.org/TR/push-api/) und [Declarative Web Push](https://webkit.org/blog/16535/meet-declarative-web-push/), die letzten beiden am 2026-12-28
- [RFC 7350: STUN und TURN über DTLS](https://www.rfc-editor.org/rfc/rfc7350.html), [Cloudflare: Protokolle und Ports](https://developers.cloudflare.com/realtime/turn/), beide am 2026-12-29
- [RFC 9605: SFrame](https://www.rfc-editor.org/rfc/rfc9605.html)
- [NIST ACVP-Server, Vektoren für ML-KEM](https://github.com/usnistgov/ACVP-Server/tree/c719d09ba78c58c8a2083f0967c23fafb2e088bc/gen-val/json-files)
- [mlkem-native 2.1.0](https://github.com/pq-code-package/mlkem-native/tree/4d69d6b0358e678e3a694ea1bb8404a41770f68e)
- [dimpl CHANGELOG: X25519MLKEM768 ab 0.10.0](https://raw.githubusercontent.com/algesten/dimpl/HEAD/CHANGELOG.md), [str0m: dimpl 0.9.0](https://raw.githubusercontent.com/algesten/str0m/HEAD/Cargo.toml), beide am 2026-12-28
- WebKit am 2026-12-28: [Gruppen für DTLS](https://github.com/WebKit/WebKit/blob/main/Source/ThirdParty/libwebrtc/Source/webrtc/rtc_base/ssl_stream_adapter.cc), [gesetzte Schalter](https://github.com/WebKit/WebKit/blob/main/Source/WebCore/platform/mediastream/libwebrtc/LibWebRTCProvider.cpp), AES-GCM [aus in Safari 17.0](https://github.com/WebKit/WebKit/blob/safari-7616-branch/Source/ThirdParty/libwebrtc/Source/webrtc/api/crypto/crypto_options.h) und [an ab 17.4](https://github.com/WebKit/WebKit/blob/safari-7618-branch/Source/ThirdParty/libwebrtc/Source/webrtc/api/crypto/crypto_options.h)
- [RTCRtpScriptTransform](https://raw.githubusercontent.com/mdn/browser-compat-data/main/api/RTCRtpScriptTransform.json) und [X25519](https://raw.githubusercontent.com/mdn/browser-compat-data/main/api/SubtleCrypto.json) in den Browsern
