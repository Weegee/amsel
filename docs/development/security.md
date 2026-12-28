# Sicherheit: Wer angreifen könnte und was schützt

Stand 2026-12-28.

**Ergebnis:** Bild und Ton sind von Ende zu Ende quantensicher verschlüsselt, in jedem Browser und ohne Schalter. Ohne das Geheimnis des Links kommt niemand in einen Anruf. Die größten Lücken bleiben ein abgefangener Link und eine ausgetauschte Gastseite.

## Wer angreifen könnte

- Ein Fremder im Internet, der den Port findet.
- Wer den Link abfängt, zum Beispiel im Messenger.
- Der Gast selbst, mit manipulierten Daten.
- Der Betreiber des Webspeichers, auf dem die Gastseite liegt.
- Jemand im selben Netz, der mitliest.

## Angriffe und Schutz

| Angriff | Schutz | Beleg | Restrisiko |
|---|---|---|---|
| Fremder schickt Pakete an den Port | Keine Antwort ohne gültiges Geheimnis, also keine Verstärkung | `core/src/net.rs`, `packet`; Tests `nothing_is_answered_without_the_secret`, `a_wrong_secret_is_refused_once` | Der Port lässt sich als offen vermuten (abgeleitet) |
| Flut von Paketen | 50 Prüfungen je Quelle und 20000 insgesamt je Sekunde; je Quelle zählen nur die ersten 1024 Quellen der Sekunde, IPv6 je /64 | `core/src/net.rs`, `Limiter`; Tests `one_source_is_limited`, `the_limits_hold_over_all_sources` | Gegen eine volle Leitung hilft kein Programm; bei sehr vielen Absendern kann der Gast leer ausgehen |
| Raten des Geheimnisses | 256 Bit, neu je Anruf, Prüfung mit HMAC | `core/src/link.rs`, `check`; Tests `everything_else_is_refused`, `random_packets_are_refused` | keines bekannt |
| Link abgefangen und vor dem Gast geöffnet | Ein Gast, ein Anruf; ein zweiter wird gemeldet, nur derselbe Gast darf nach einem Abbruch wiederkommen | `core/src/net.rs`, `packet`; Tests `a_second_guest_is_refused`, `the_same_guest_may_come_back`, `a_replayed_first_packet_changes_nothing` | Der Erste gewinnt: Der richtige Gast kommt nicht hinein, du siehst einen Fremden |
| Alter Link wird benutzt | Gilt 60 Minuten und nur, solange das Programm läuft | `core/src/net.rs`, `VALID`; Test `an_expired_link_admits_nobody` | Innerhalb der Stunde wie beim abgefangenen Link |
| Erstes Paket mitgelesen und wiederholt | Ohne den privaten Schlüssel des Gastes scheitert DTLS, die Sitzung fällt nach 15 s | `core/src/net.rs`, `HANDSHAKE`; Test `another_certificate_fails` | Vor der ersten Verbindung prüft das Programm keine benutzten Namen: Wer mitliest, kann das Paket alle 15 s wiederholen und einen neu geladenen Gast aussperren, bis der Link abläuft (abgeleitet) |
| Mitlesen von Bild und Ton, auch Aufzeichnen für später | Jeder Rahmen ist mit AES-256-GCM verschlüsselt, der Schlüssel kommt aus X25519, ML-KEM-768 und dem Geheimnis des Links ([Aufbau](post-quantum.md)); darunter liegt DTLS-SRTP | `core/src/keys.rs`, `core/src/sframe.rs`, `web/index.html`; `tests/call.py`, „the browser sends nothing unencrypted“ | Adressen, Zeiten und Größen sind sichtbar; siehe Tabelle „Quantensicherheit“ |
| Jemand setzt sich zwischen beide | Der Schlüssel hängt an beiden Zertifikaten und am Geheimnis; Kamera und Mikrofon werden erst nach gegenseitiger Bestätigung angeschlossen | Tests `anything_else_fails`, `nothing_flows_before_the_keys` | Wer den Link kennt, kann es versuchen; der Prüfcode deckt es auf |
| Rahmen verändern, wiederholen oder zurückspiegeln | Prüfsumme über Inhalt und Kopf, Zähler mit Fenster von 128, eigener Schlüssel je Richtung und Art | Tests `a_changed_frame_is_refused`, `a_repeated_frame_is_refused`, `a_mirrored_frame_is_refused`; dieselben Fälle für die Seite in `tests/test_page.py` | Rahmen weglassen geht immer |
| Browser, der Rahmen nicht verschlüsseln kann | Kein Anruf, die Seite nennt den Grund; es gibt keinen Rückfall | `tests/call.py`, „a browser which cannot encrypt frames gets no call“ | keines bekannt |
| Fehler in ML-KEM im Browser | WebCrypto, wo vorhanden, sonst mlkem-native 2.1.0, im Container aus festgeschriebener Quelle gebaut | `tools/build-mlkem.py`; Vektoren von NIST in `tests/test_page.py` | mlkem-native ist nicht extern geprüft, soweit bekannt; Laufzeiten als WebAssembly sind nicht untersucht. Fällt ML-KEM aus, schützen X25519 und das Geheimnis weiter |
| Kaputte Bild- oder Tondaten des Gastes | Anruf läuft weiter, Dekoder startet neu, höchstens fünfmal je Minute | `core/src/net.rs`, `damaged`; `core/src/call.rs`, `Restarts`; Tests `a_bad_picture_does_not_end_the_call`, `junk_from_the_guest_does_not_end_the_call`, `the_decoder_is_not_restarted_forever` | Der sechste Fehler in einer Minute beendet den Anruf; die Warteschlange vor dem Dekoder hat keine Obergrenze (`src/media.rs`, `counting`), ein böswilliger Gast kann Speicher füllen |
| Lücke in GStreamer (H.264-Parser vor 1.28.10, CVE-2026-145196) | Landlock und seccomp: keine persönlichen Dateien, kein TCP, keine Unix-Sockets mit Pfad, keine anderen Programme (auch nicht über x32) | `src/sandbox.rs`, `restrict`, `calls`; Test `a_restricted_process_keeps_only_what_a_call_needs` | UDP bleibt offen, Kamera und Grafik bleiben erreichbar; Unix-Sockets sperrt seccomp auch auf Kerneln vor Landlock-ABI 9; Kernel vor ABI 4 sperren TCP nicht; `--json` nennt die Stufe, ohne jeden Schutz kommt eine Meldung |
| Eingeschleustes Skript in der Gastseite | Nur das eigene Skript läuft, kein Rahmen um die Seite. Erlaubt sind WebAssembly für ML-KEM und ein Worker aus dem eigenen Text | `web/index.html`, Richtlinie; `tests/test_page.py` | `'wasm-unsafe-eval'` erlaubt WebAssembly, kein `eval`; `frame-ancestors` und Permissions-Policy wirken nicht aus der Seite selbst |
| Webspeicher liefert eine geänderte Seite | keiner | `web/index.html` liegt dort unsigniert | Wer die Seite austauscht, kann mithören; Abhilfe: eigene Kopie der Seite oder das Programm auf beiden Seiten |
| Geheimnis in Ausgabe, Protokoll oder Speicherabbild | Meldungen schneiden ab `#` ab, Grenze für Speicherabbilder 1 Byte (hält auch ein Absturzprogramm in `core_pattern` ab, am Kernelcode belegt), Ist die harte Grenze schon 0, ist der Prozess stattdessen nicht abbildbar. Schlüssel nur im Speicher und mit dem Prozess weg | `src/main.rs`, `without_secret`, `no_core_dump`; Tests `messages_never_repeat_a_secret`, `no_core_dump_is_written` | Der Link steht auf stdout, im Messenger und im Browserverlauf des Gastes |
| Foto oder Aufnahme des Bildschirms zeigt den Link | Das Fenster zeigt nur die Adresse der Seite, den geheimen Teil nimmt „Link kopieren“ mit | `src/window.rs`, `shown` | Die Zwischenablage kann jedes Programm der Sitzung lesen; `--no-window` und die Ausgabe im Terminal zeigen den ganzen Link |
| Seite verrät den Link weiter | Der Teil nach `#` geht nie an den Server, kein Referrer, nichts wird nachgeladen | `web/index.html`, `referrer`; `tests/test_page.py` | Erweiterungen im Browser sehen den Link |
| Vermittler ist böswillig oder übernommen | Das Programm glaubt nur Paketen, die mit dem Schlüssel des Links versiegelt sind; der Vermittler kennt den Link nicht | `core/src/net.rs`, `seen`; `core/src/ways.rs` | Er sieht beide Adressen, kann den Anruf verhindern und das Programm höchstens 8 falsche Adressen je Verbindung anpingen lassen |
| Fremder missbraucht den Vermittler | Ein Port nur gegen ein Cookie, das an die eigene Adresse ging; keine Antwort länger als die Frage; nur STUN-Fragen gehen durch, 20 je Sekunde, nie etwas zum Gast; 8 Anrufe je Adresse | `relay/src/lib.rs`; Tests `a_port_needs_the_cookie_of_the_address`, `nothing_but_first_packets_passes`, `ports_are_limited_and_come_back` | Wer viele Adressen hat, kann alle Ports belegen |
| Offener Port am Router | Nur dieser eine UDP-Port zu diesem Rechner; PCP verfällt nach höchstens 2 Stunden, UPnP nach 4; Router, die nur für immer öffnen, bleiben zu | `core/src/ways.rs`, `core/src/upnp.rs`; Test `a_router_may_refuse` | Nach dem Anruf bleibt der Port bis zum Ablauf offen; dahinter hört dann niemand mehr |
| Falscher Router im Heimnetz antwortet auf UPnP | Nur die Adresse des Standardwegs zählt, Antworten sind in Länge und Zeit begrenzt; UPnP endet, bevor der Link bekannt ist | `core/src/upnp.rs`; Test `only_the_router_is_believed` | Wer den Router fälscht, sieht ohnehin allen Verkehr |
| IP-Adresse ablesen | keiner, so gewollt | `core/src/link.rs`, `fragment` | Beide Seiten und jeder mit dem Link sehen die Adresse |
| Lücke in einer Abhängigkeit | `make check` prüft bekannte Lücken, Lizenzen und Quellen; `make fuzz` testet fremde Eingaben | `tests/deps.sh`, `deny.toml`, `fuzz/first_packet.rs` | Unbekannte Lücken; GStreamer und Systembibliotheken prüft das nicht |

## Rechte mit Fenster

Das Fenster braucht mehr als `--no-window`: Schriften, Symbole und die Einstellungen von GTK, Fontconfig und PipeWire lesen, `~/.local/state/amsel` schreiben und die Sockets von Wayland und PipeWire erreichen. D-Bus ist abgeschaltet, deshalb erreichen Bildschirmleser das Fenster nicht. Kameras, die erst nach dem Start angesteckt werden, sind nicht zugänglich.

Restrisiko: Wer den Prozess übernimmt, spricht mit PipeWire wie jedes Programm der Sitzung und kann dort andere Ton- und Bildströme erreichen (abgeleitet, nicht geprüft). Mit `--no-window` gibt es diese Verbindung nicht.

## Quantensicherheit

| Weg | Verfahren | Quantensicher | Beleg | Restlücke |
|---|---|---|---|---|
| Inhalt von Bild und Ton, Ende zu Ende | SFrame (RFC 9605) mit AES-256-GCM; Schlüssel aus X25519MLKEM768 und 256 Bit Geheimnis | ja | `core/src/keys.rs`, `core/src/sframe.rs`; `tests/vectors/`; `tests/call.py` in Chromium, Firefox und WebKit | keine bekannt, solange Gastseite und Link echt sind |
| Transport darunter (DTLS-SRTP) | DTLS 1.2 mit ECDHE; SRTP mit AES-256-GCM | nein | `tests/call.py`, „the transport uses“; dimpl 0.9.0 kennt kein ML-KEM | Wer später DTLS bricht, sieht Auflösung, Größe, Art und Zeit der Bilder, nicht den Inhalt. Auslöser: sobald str0m dimpl 0.10 nutzt, DTLS 1.3 mit X25519MLKEM768 einschalten |
| Datenkanal | trägt nur die drei Nachrichten der Schlüsselvereinbarung | ja | `core/src/keys.rs` | öffentliche Schlüssel sind lesbar, das ist so vorgesehen |
| Erstes Paket | AES-256-CTR, Siegel und Startwert aus HMAC-SHA256 (12 Byte), Schlüssel aus dem Link | ja (abgeleitet) | `core/src/link.rs`; Test `the_name_shows_nothing_of_the_guest` | Der kurze ICE-Name des Browsers ist sichtbar; die Bauart ist nicht extern geprüft |
| Link | 256 Bit Geheimnis, Weg über den Messenger | hängt vom Messenger ab | `core/src/link.rs` | Wer den Link liest, solange er gilt, kommt vor dem Gast hinein. Ein später gelesener Link öffnet keinen aufgezeichneten Anruf (abgeleitet: ML-KEM und X25519 sind je Anruf neu) |
| Gastseite | HTTPS des Webspeichers; GitHub Pages handelt X25519MLKEM768 aus | Schlüsseltausch ja, Signaturen nein | `openssl s_client`, 2026-12-26 | Zertifikate sind klassisch signiert; das wird erst mit einem Quantenrechner während der Übertragung angreifbar |
| Vermittler (nur mit `--relay`) | reicht das versiegelte erste Paket weiter | Inhalt ja (abgeleitet) | `core/src/link.rs`, `seal`; `relay/src/lib.rs` | Er erfährt beide Adressen und den Zeitpunkt; die Nachrichten zwischen Programm und Vermittler sind sonst nicht verschlüsselt |
| Aktualisierungen | gibt es nicht | entfällt | | |

## Prüfcode

Beide Seiten leiten sechs Ziffern aus der Schlüsselvereinbarung ab. Sind sie gleich, sitzt niemand dazwischen.
Der Gast legt sich fest, bevor er die Zahl des Programms sieht. Ein Angreifer kann deshalb nicht nach gleichen Ziffern suchen: Ein Versuch gelingt mit 1 zu 1 000 000, und ein Link erlaubt höchstens 64 Vereinbarungen.
Eine ausgetauschte Gastseite kann den Code fälschen.
Der Gast findet ihn unter „Mehr“, das Programm nennt ihn nach „Verbunden.“. Nach einer Unterbrechung gilt ein neuer.

## Nicht geprüft

- Safari auf einem iPhone, nur teilweise belegt: Am 2026-12-26 lief ein echter Anruf mit einem iPhone rund 20 Minuten ohne Abbruch, mit Bild und Ton zum Programm. Die Gastseite sendet erst nach bestätigter Schlüsselvereinbarung, Richtlinie und Vereinbarung liefen dort also (abgeleitet). Nicht festgehalten sind der Vergleich des Prüfcodes, die Zähler der verschlüsselten und abgewiesenen Rahmen, die Fassung von iOS und was am iPhone zu sehen und zu hören war. Vollständig geprüft ist nur WebKit für Linux mit eingeschalteter Funktion.
- Echte Kamera mit eingeschränkten Rechten.
- luna und das Steam Deck außerhalb des Containers.
