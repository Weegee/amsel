# Sicherheit: Wer angreifen könnte und was schützt

Stand 2026-12-26.

**Ergebnis:** Ohne das Geheimnis des Links kommt niemand in einen Anruf und bekommt keine Antwort. Die größten Lücken bleiben ein abgefangener Link und eine ausgetauschte Gastseite.

## Wer angreifen könnte

- Ein Fremder im Internet, der den Port findet.
- Wer den Link abfängt, zum Beispiel im Messenger.
- Der Gast selbst, mit manipulierten Daten.
- Der Betreiber des Webspeichers, auf dem die Gastseite liegt.
- Jemand im selben Netz, der mitliest.

## Angriffe und Schutz

| Angriff | Schutz | Beleg | Restrisiko |
|---|---|---|---|
| Fremder schickt Pakete an den Port | Keine Antwort ohne gültiges Geheimnis, also keine Verstärkung | `src/net.rs`, `packet`; Tests `nothing_is_answered_without_the_secret`, `a_wrong_secret_is_refused_once` | Der Port lässt sich als offen vermuten (abgeleitet) |
| Flut von Paketen | 50 Prüfungen je Quelle und 20000 insgesamt je Sekunde; je Quelle zählen nur die ersten 1024 Quellen der Sekunde, IPv6 je /64 | `src/net.rs`, `Limiter`; Tests `one_source_is_limited`, `the_limits_hold_over_all_sources` | Gegen eine volle Leitung hilft kein Programm; bei sehr vielen Absendern kann der Gast leer ausgehen |
| Raten des Geheimnisses | 128 Bit, neu je Anruf, Prüfung mit HMAC | `src/link.rs`, `check`; Tests `everything_else_is_refused`, `random_packets_are_refused` | keines bekannt |
| Link abgefangen und vor dem Gast geöffnet | Ein Gast, ein Anruf; ein zweiter wird gemeldet, nur derselbe Gast darf nach einem Abbruch wiederkommen | `src/net.rs`, `packet`; Tests `a_second_guest_is_refused`, `the_same_guest_may_come_back`, `a_replayed_first_packet_changes_nothing` | Der Erste gewinnt: Der richtige Gast kommt nicht hinein, du siehst einen Fremden |
| Alter Link wird benutzt | Gilt 60 Minuten und nur, solange das Programm läuft | `src/net.rs`, `VALID`; Test `an_expired_link_admits_nobody` | Innerhalb der Stunde wie beim abgefangenen Link |
| Erstes Paket mitgelesen und wiederholt | Ohne den privaten Schlüssel des Gastes scheitert DTLS, die Sitzung fällt nach 15 s | `src/net.rs`, `HANDSHAKE`; Test `another_certificate_fails` | Vor der ersten Verbindung prüft das Programm keine benutzten Namen: Wer mitliest, kann das Paket alle 15 s wiederholen und einen neu geladenen Gast aussperren, bis der Link abläuft (abgeleitet) |
| Mitlesen von Bild und Ton | DTLS-SRTP, Fingerabdrücke aus Link und signiertem ersten Paket | `src/link.rs`, `read`; `web/index.html`, `packOffer`, `buildAnswer` | Verbindungsdaten wie Adressen und Zeiten sind sichtbar |
| Kaputte Bild- oder Tondaten des Gastes | Anruf läuft weiter, Dekoder startet neu, höchstens fünfmal je Minute | `src/net.rs`, `damaged`; `src/main.rs`, `Restarts`; Tests `a_bad_picture_does_not_end_the_call`, `junk_from_the_guest_does_not_end_the_call`, `the_decoder_is_not_restarted_forever` | Der sechste Fehler in einer Minute beendet den Anruf; die Warteschlange vor dem Dekoder hat keine Obergrenze (`src/media.rs`, `counting`), ein böswilliger Gast kann Speicher füllen |
| Lücke in GStreamer (H.264-Parser vor 1.28.10, CVE-2026-145196) | Landlock und seccomp: keine persönlichen Dateien, kein TCP, keine Unix-Sockets mit Pfad, keine anderen Programme (auch nicht über x32) | `src/sandbox.rs`, `restrict`, `calls`; Test `a_restricted_process_keeps_only_what_a_call_needs` | UDP bleibt offen, Kamera und Grafik bleiben erreichbar; Kernel ohne Landlock-ABI 9 lassen den Sitzungsbus erreichbar, über den sich Programme außerhalb der Sperre starten lassen (abgeleitet); ohne volle Wirkung nur eine Meldung |
| Eingeschleustes Skript in der Gastseite | Nur das eigene Skript läuft, kein Rahmen um die Seite | `web/index.html`, Richtlinie; `tests/test_page.py` | `frame-ancestors` und Permissions-Policy wirken nicht aus der Seite selbst |
| Webspeicher liefert eine geänderte Seite | keiner | `web/index.html` liegt dort unsigniert | Wer die Seite austauscht, kann mithören; Abhilfe: eigene Kopie der Seite oder das Programm auf beiden Seiten |
| Geheimnis in Ausgabe, Protokoll oder Speicherabbild | Meldungen schneiden ab `#` ab, Grenze für Speicherabbilder 1 Byte (hält auch ein Absturzprogramm in `core_pattern` ab, am Kernelcode belegt), Schlüssel nur im Speicher und mit dem Prozess weg | `src/main.rs`, `without_secret`, `no_core_dump`; Tests `messages_never_repeat_a_secret`, `no_core_dump_is_written` | Der Link steht auf stdout, im Messenger und im Browserverlauf des Gastes |
| Seite verrät den Link weiter | Der Teil nach `#` geht nie an den Server, kein Referrer, nichts wird nachgeladen | `web/index.html`, `referrer`; `tests/test_page.py` | Erweiterungen im Browser sehen den Link |
| IP-Adresse ablesen | keiner, so gewollt | `src/link.rs`, `fragment` | Beide Seiten und jeder mit dem Link sehen die Adresse |
| Lücke in einer Abhängigkeit | `make check` prüft bekannte Lücken, Lizenzen und Quellen; `make fuzz` testet fremde Eingaben | `tests/deps.sh`, `deny.toml`, `fuzz/first_packet.rs` | Unbekannte Lücken; GStreamer und Systembibliotheken prüft das nicht |

## Quantensicherheit

Heute ist kein Weg quantensicher. Plan: [post-quantum.md](post-quantum.md).

| Weg | Verfahren | Quantensicher | Beleg | Restlücke |
|---|---|---|---|---|
| Bild und Ton | SRTP, Schlüssel aus DTLS 1.2 | nein | str0m 0.26, Voreinstellung `Dtls12` | Wer heute aufzeichnet, kann später entschlüsseln, sobald ein Quantenrechner das kann |
| Datenkanal | gibt es nicht | entfällt | `src/net.rs` | |
| Erstes Paket | signiert mit HMAC-SHA256, Inhalt lesbar | Signatur ja (abgeleitet), Inhalt nicht geheim | `src/link.rs` | Fingerabdruck und Kennungen sind sichtbar |
| Link | 128 Bit Geheimnis, Weg über den Messenger | hängt vom Messenger ab | `src/link.rs` | 128 Bit reichen gegen Quantenrechner nur knapp (abgeleitet) |
| Gastseite | HTTPS des Webspeichers | nicht geprüft | | Signaturen der Zertifikate sind klassisch |
| Vermittler, Aktualisierungen | gibt es nicht | entfällt | | |

## Vergleichscode (Vorschlag, nicht gebaut)

Beide Seiten zeigen vier Wörter oder sechs Ziffern, abgeleitet aus beiden Fingerabdrücken und dem Geheimnis, freiwillig hinter einem Schloss-Symbol. Ihr lest ihn euch vor.
Er deckt auf, wenn jemand anderes in der Leitung ist, vor allem zwischen zwei Programmen. Eine ausgetauschte Gastseite kann den Code selbst fälschen.
Aufwand: klein (Ableitung, Test, Anzeige), braucht aber die neue Ansicht.

## Nicht geprüft

- Safari auf einem iPhone und die Richtlinie dort.
- Echte Kamera mit eingeschränkten Rechten.
- luna und das Steam Deck außerhalb des Containers.
