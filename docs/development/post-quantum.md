# Quantensichere Verschlüsselung: Plan

Stand 2026-12-26.

**Ergebnis:** Heute ist kein Weg quantensicher. Die Pflicht trägt später eine eigene Ende-zu-Ende-Schicht auf den Bild- und Tonrahmen, weil für Safari keine ausgelieferte Fassung mit quantensicherem DTLS gefunden wurde. Gebaut wird das in einem eigenen Lauf.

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
| 2 | Je Anruf X25519 und ML-KEM-768, mit dem Geheimnis über HKDF, gebunden an Schlüssel, Chiffrat, Fingerabdrücke, Rollen, Version; beidseitig bestätigt. Die Übertragung ist offen, siehe unten | M |
| 3 | Rahmen mit AES-256-GCM: im Browser RTCRtpScriptTransform, in Rust das Gegenstück; Zähler nie doppelt, Schlüssel je Richtung und Spur | L |
| 4 | ML-KEM: im Browser WebCrypto, sonst eine festgeschriebene Bibliothek mit Prüfsumme und Testvektoren; in Rust AWS-LC | M |
| 5 | Kann ein Browser eine Schicht nicht, trägt die andere; ist keine quantensicher, kommt kein Anruf zustande; kein Schalter, der das umgeht | S |
| 5a | Beide Seiten zeigen ehrlich, welche Schicht gilt, ohne stillen Rückfall | S |
| 6 | DTLS 1.3 mit X25519MLKEM768, sobald str0m dimpl 0.10 nutzt; Pakete höchstens 1200 Byte; SRTP nur AES-256-GCM, wenn alle Browser es annehmen | M |
| 7 | Kosten je Rahmen und beim Verbinden messen | S |

Am Verfahren eines veröffentlichten Entwurfs ausrichten, nichts Eigenes erfinden.

## Offene Punkte

- Bibliothek im Browser: Du erlaubst nur geprüfte Bibliotheken. Die Recherche nennt für den Browser keine extern geprüfte (noble-post-quantum ist nur selbst geprüft). Solange WebCrypto ML-KEM fehlt, steht das im Konflikt mit der Vorgabe und braucht eine Entscheidung.
- Übertragung der Schlüssel: Ein öffentlicher ML-KEM-768-Schlüssel hat 1184 Byte, das erste Paket ist mit 128 Zeichen voll, und es gibt keinen Datenkanal. Der Weg (mehrere Pakete oder ein neuer Datenkanal) ist noch zu wählen.

## Restlücken auch danach

- Transport am iPhone vorerst klassisch: Kopfdaten der Pakete, nicht Bild und Ton.
- Signaturen der HTTPS-Zertifikate.
- Die ausgelieferte Gastseite: Wer sie austauscht, umgeht jede Schicht.
- Der Messenger, der den Link trägt.

## Quellen

Nummern wie in der Recherche, Abruf 2026-12-26.

1. [Mozilla bug 2047968 comments](https://bugzilla.mozilla.org/rest/bug/2047968/comment)
2. [Upgrade to OpenSSL v4 (DTLS 1.3) · Issue #2092 · versatica/mediasoup](https://github.com/versatica/mediasoup/issues/2092)
3. [WebRTC: enable X25519MLKEM768 (post-quantum) key exchange in DTLS 1.3 (PR #84924)](https://github.com/WebKit/WebKit/pull/84924)
4. [rtc_base/openssl_stream_adapter.cc](https://webrtc.googlesource.com/src/+/refs/heads/main/rtc_base/openssl_stream_adapter.cc)
5. [dimpl CHANGELOG](https://raw.githubusercontent.com/algesten/dimpl/HEAD/CHANGELOG.md)
6. [crates.io API: dimpl versions](https://crates.io/api/v1/crates/dimpl/versions)
7. [str0m Cargo.toml](https://raw.githubusercontent.com/algesten/str0m/HEAD/Cargo.toml)
8. [The OpenSSL Library supports DTLS 1.3](https://openssl-library.org/post/2026-09-09-dtls-1.3/)
9. [Support DTLS 1.3, with a post-quantum key exchange (PR #1033)](https://api.github.com/repos/webrtc-rs/webrtc/pulls/1033)
10. [GitHub search: aws/aws-lc "DTLS 1.3"](https://api.github.com/search/issues?q=repo:aws/aws-lc+%22DTLS+1.3%22&per_page=8&sort=updated)
11. [api/crypto/crypto_options.h (libwebrtc main)](https://webrtc.googlesource.com/src/+/refs/heads/main/api/crypto/crypto_options.h)
12. [api/crypto/crypto_options.cc (libwebrtc main)](https://webrtc.googlesource.com/src/+/refs/heads/main/api/crypto/crypto_options.cc)
13. [transportlayerdtls.cpp (Firefox main)](https://raw.githubusercontent.com/mozilla-firefox/firefox/HEAD/dom/media/webrtc/transport/transportlayerdtls.cpp)
14. [WebKit vendored libwebrtc crypto_options.h](https://raw.githubusercontent.com/WebKit/WebKit/HEAD/Source/ThirdParty/libwebrtc/Source/webrtc/api/crypto/crypto_options.h)
15. [str0m CHANGELOG](https://raw.githubusercontent.com/algesten/str0m/HEAD/CHANGELOG.md)
16. [MDN browser-compat-data: RTCRtpScriptTransform](https://raw.githubusercontent.com/mdn/browser-compat-data/HEAD/api/RTCRtpScriptTransform.json)
17. [(webkit-changes) Enable RTCRtpScriptTransform by default](https://www.mail-archive.com/webkit-changes@lists.webkit.org/msg176742.html)
18. [livekit client-sdk-js e2ee/constants.ts](https://raw.githubusercontent.com/livekit/client-sdk-js/HEAD/src/e2ee/constants.ts)
19. [livekit client-sdk-js e2ee/worker/naluUtils.ts](https://raw.githubusercontent.com/livekit/client-sdk-js/HEAD/src/e2ee/worker/naluUtils.ts)
20. [livekit client-sdk-js e2ee/worker/FrameCryptor.ts](https://raw.githubusercontent.com/livekit/client-sdk-js/HEAD/src/e2ee/worker/FrameCryptor.ts)
21. [browser-compat-data: api/SubtleCrypto.json](https://raw.githubusercontent.com/mdn/browser-compat-data/main/api/SubtleCrypto.json)
22. [Chrome 155 Release Notes - Chrome Platform Status](https://chromestatus.com/release-notes/155)
23. [Modern Algorithms in the Web Cryptography API](https://wicg.github.io/webcrypto-modern-algos/)
24. [Bugzilla REST: ML-KEM bugs](https://bugzilla.mozilla.org/rest/bug?quicksearch=ML-KEM&include_fields=id,status,resolution,summary,target_milestone,cf_last_resolved&limit=60)
25. [noble-post-quantum README](https://raw.githubusercontent.com/paulmillr/noble-post-quantum/HEAD/README.md)
26. [libcrux-ml-kem README](https://raw.githubusercontent.com/cryspen/libcrux/HEAD/libcrux-ml-kem/README.md)
27. [mlkem-native README](https://raw.githubusercontent.com/pq-code-package/mlkem-native/HEAD/README.md)
28. [RustCrypto ml-kem README](https://raw.githubusercontent.com/RustCrypto/KEMs/HEAD/ml-kem/README.md)
29. [GitHub global security advisories query](https://api.github.com/advisories?affects=libcrux-ml-kem,libcrux-sha3,ml-kem,aws-lc-rs,aws-lc-sys,aws-lc-fips-sys,%40noble%2Fpost-quantum&per_page=50)
30. [CMVP Certificate #5314](https://csrc.nist.gov/projects/cryptographic-module-validation-program/certificate/5314)
31. [The PQXDH Key Agreement Protocol (Revision 3)](https://signal.org/docs/specifications/pqxdh/)
32. [Signal Protocol and Post-Quantum Ratchets](https://signal.org/blog/spqr/)
33. [iMessage with PQ3](https://security.apple.com/blog/imessage-pq3/)
34. [Your guide to post-quantum end-to-end encryption and how Zoom can help](https://www.zoom.com/en/blog/guide-to-post-quantum-end-to-end-encryption/)
35. [Discord Audio/Video End-to-End Encryption (DAVE) Protocol](https://daveprotocol.com/)
36. [Orange Me2eets: We made an end-to-end encrypted video calling app and it was easy](https://blog.cloudflare.com/orange-me2eets-we-made-an-end-to-end-encrypted-video-calling-app-and-it-was/)
37. [RFC 9257: Guidance for External Pre-Shared Key (PSK) Usage in TLS](https://www.rfc-editor.org/rfc/rfc9257.html)
38. [NIST Post-Quantum Cryptography FAQs](https://csrc.nist.gov/projects/post-quantum-cryptography/faqs)
39. [Hybrid PQ/T Key Encapsulation Mechanisms (draft-irtf-cfrg-hybrid-kems)](https://datatracker.ietf.org/doc/draft-irtf-cfrg-hybrid-kems/)
40. [RFC 8827: WebRTC Security Architecture](https://www.rfc-editor.org/rfc/rfc8827.html)
41. [Is your website quantum-safe? Check post-quantum TLS](https://roughworks.ca/blog/post-quantum-tls-check/)
42. [Cultivating a robust and efficient quantum-safe HTTPS](https://blog.google/security/cultivating-a-robust-and-efficient-quantum-safe-https/?hl=en)
43. [Chrome Enterprise and Education release notes](https://support.google.com/chrome/a/answer/10314655?hl=en)
44. [Mozilla bug 2047968](https://bugzilla.mozilla.org/show_bug.cgi?id=2047968)
45. [WebKit bug 324812](https://bugs.webkit.org/show_bug.cgi?id=324812)
46. [rtci issue #106](https://github.com/Brainwires/rtci/issues/106)
47. [Firefox 157 release notes for developers](https://developer.mozilla.org/en-US/docs/Mozilla/Firefox/Releases/157)
48. [Chrome 155 beta](https://developer.chrome.com/blog/chrome-155-beta)
49. [WhatsApp Begins Rolling Out Hybrid Post-Quantum Encryption](https://thehackernews.com/2026/12/whatsapp-begins-rolling-out-hybrid-post.html)
50. [Cloudflare PQC support](https://developers.cloudflare.com/ssl/post-quantum-cryptography/pqc-support/index.md)
