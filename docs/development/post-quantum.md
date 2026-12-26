# Quantensichere Verschlüsselung: Plan

Stand 2026-12-26.

**Ergebnis:** Heute ist kein Weg quantensicher. Die Pflicht trägt später eine eigene Ende-zu-Ende-Schicht auf den Bild- und Tonrahmen, weil Safari am iPhone quantensicheres DTLS noch nicht liefert. Gebaut wird das in einem eigenen Lauf.

## Heute

| Teil | Befund | Beleg |
|---|---|---|
| DTLS | 1.2, klassische Kurven | str0m 0.26, `config.rs`: Voreinstellung `Dtls12` |
| Hybrider Schlüsseltausch | fehlt | dimpl 0.9.0 kennt kein ML-KEM |
| Geheimnis im Link | 128 Bit, nicht 256 | `src/link.rs`, `Invite` |

## Recherchiert, nicht selbst geprüft

- Chrome führt X25519MLKEM768 in WebRTC ab 149 ein; Firefox 158 sendet den Anteil nicht mehr von sich aus; für Safari wurde keine ausgelieferte Fassung gefunden.
- dimpl 0.10.0 (2026-12-23) kann den hybriden Tausch, str0m 0.26 bindet noch 0.9.0.
- RTCRtpScriptTransform gibt es in Safari ab 15.4, Chrome ab 141, Firefox ab 117.

Vor dem Bau jede Angabe an der Quelle prüfen.

## Schritte

| Nr. | Schritt | Aufwand |
|---|---|---|
| 1 | Geheimnis im Link auf 256 Bit; Länge des ersten Pakets prüfen (128 Zeichen sind voll) | S |
| 2 | Je Anruf X25519 und ML-KEM-768, mit dem Geheimnis über HKDF, gebunden an Schlüssel, Chiffrat, Fingerabdrücke, Rollen, Version; beidseitig bestätigt | M |
| 3 | Rahmen mit AES-256-GCM: im Browser RTCRtpScriptTransform, in Rust das Gegenstück; Zähler nie doppelt, Schlüssel je Richtung und Spur | L |
| 4 | ML-KEM: im Browser WebCrypto, sonst eine festgeschriebene Bibliothek mit Prüfsumme und Testvektoren; in Rust AWS-LC | M |
| 5 | Ohne diese Schicht kein Anruf, mit verständlicher Meldung; kein Schalter, der das umgeht | S |
| 6 | DTLS 1.3 mit X25519MLKEM768, sobald str0m dimpl 0.10 nutzt; Pakete höchstens 1200 Byte; SRTP nur AES-256-GCM, wenn alle Browser es annehmen | M |
| 7 | Kosten je Rahmen und beim Verbinden messen | S |

Am Verfahren eines veröffentlichten Entwurfs ausrichten, nichts Eigenes erfinden.

## Restlücken auch danach

- Transport am iPhone vorerst klassisch: Kopfdaten der Pakete, nicht Bild und Ton.
- Signaturen der HTTPS-Zertifikate.
- Die ausgelieferte Gastseite: Wer sie austauscht, umgeht jede Schicht.
- Der Messenger, der den Link trägt.
