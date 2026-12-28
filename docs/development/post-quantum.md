# Quantensichere Verschlüsselung: Aufbau

Stand 2026-12-26.

**Ergebnis:** Bild und Ton sind in jedem Browser von Ende zu Ende quantensicher verschlüsselt. Offen ist nur der Transport darunter: Er wird quantensicher, sobald str0m dimpl 0.10 nutzt.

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
- Bild: Das ganze Bild steckt verschlüsselt in einer NAL-Einheit. Lesbar bleiben Kopien von SPS und PPS (Auflösung, Profil) und drei Byte Kopf, weil die Browser daran Pakete schneiden. Der Empfänger benutzt nur, was in der geprüften Hülle steckt.
- Im Browser arbeitet ein Worker mit `RTCRtpScriptTransform`. Ohne Schlüssel lässt er nichts durch.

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

- **DTLS 1.3 mit X25519MLKEM768.** Auslöser: sobald str0m dimpl 0.10 nutzt. Dann `Dtls13` einschalten, prüfen, dass jeder Browser den hybriden Tausch annimmt, und `tests/call.py` um die ausgehandelte Gruppe ergänzen.
- **iPhone.** Ein echter Anruf am 2026-12-26 lief rund 20 Minuten, die Schlüsselvereinbarung gelang also (abgeleitet). Offen sind der Vergleich des Prüfcodes und die Zähler `sealed`, `opened` und `refused` mit einem iPhone; Stand in `security.md`, „Nicht geprüft“.

## Quellen

Abruf 2026-12-26, RFC 9954 und RFC 10024 am 2026-12-28.

- [RFC 8446: TLS 1.3](https://www.rfc-editor.org/rfc/rfc8446.html), [RFC 8448: Beispiele dazu](https://www.rfc-editor.org/rfc/rfc8448.html)
- [RFC 9954: hybrider Schlüsseltausch in TLS 1.3](https://www.rfc-editor.org/rfc/rfc9954.html), [RFC 10024: die Gruppe X25519MLKEM768](https://www.rfc-editor.org/rfc/rfc10024.html)
- [RFC 9605: SFrame](https://www.rfc-editor.org/rfc/rfc9605.html)
- [NIST ACVP-Server, Vektoren für ML-KEM](https://github.com/usnistgov/ACVP-Server/tree/c719d09ba78c58c8a2083f0967c23fafb2e088bc/gen-val/json-files)
- [mlkem-native 2.1.0](https://github.com/pq-code-package/mlkem-native/tree/4d69d6b0358e678e3a694ea1bb8404a41770f68e)
- [dimpl CHANGELOG: X25519MLKEM768 ab 0.10.0](https://raw.githubusercontent.com/algesten/dimpl/HEAD/CHANGELOG.md), [str0m: dimpl 0.9.0](https://raw.githubusercontent.com/algesten/str0m/HEAD/Cargo.toml)
- [RTCRtpScriptTransform](https://raw.githubusercontent.com/mdn/browser-compat-data/main/api/RTCRtpScriptTransform.json) und [X25519](https://raw.githubusercontent.com/mdn/browser-compat-data/main/api/SubtleCrypto.json) in den Browsern
