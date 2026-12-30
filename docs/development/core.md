# Der Kern und was ein Gerät dazu liefert

Stand 2026-12-28.

**Ergebnis:** `core/` (`amsel-core`) ist auf jedem Gerät gleich und kennt weder GStreamer noch Fenster, Ton-Server oder Sprache. Es lässt sich für Android auf ARM übersetzen, und seine Tests laufen dort im Emulator des Prozessors.

| Im Kern | Im Programm für Linux |
|---|---|
| Link, Verbindung, Wege durch Router, Verschlüsselung (`link`, `net`, `dtls`, `ways`, `turn`, `cover`, `upnp`, `keys`, `sframe`) | Kamera, Kodierer, Dekodierer, Opus (`src/media.rs`, GStreamer) |
| Tonpuffer, Gleichlauf von Bild und Ton, Sprachkette (`playout`, `speech`) | Mikrofon und Lautsprecher (`src/sound.rs`, PipeWire) |
| Datenrate, Bildgröße, Vollbilder (`rate`) | Fenster, Befehlszeile, Übersetzungen |
| Ablauf eines Anrufs, Messwerte (`call`, `measure`) | Landlock und seccomp (`src/sandbox.rs`) |

## Die Naht

- `media::Platform` nennt alles, was ein Gerät liefert. Für Linux steht es in `src/platform.rs`.
- Der Kern sieht nie ein rohes Bild. Kamera zu Kodierer und Dekodierer zu Anzeige bleiben Sache des Geräts, also im Grafikspeicher.
- `Platform::restrict` läuft einmal, wenn alles offen ist und bevor der Link bekannt wird. Das Programm gibt dort seine Rechte ab.
- Der Kern meldet Fehler als `Trouble` und Ereignisse als `call::Event`. Die Worte dafür wählt das Programm.

## Gastgeber und Gast

- Ohne `Settings::join` erzeugt der Kern einen Link und wartet (`Host::new`). Mit einem gelesenen Link (`link::Link::read`) ist er der Gast und klopft an (`Host::join`).
- Der Gast bekommt zuerst `Event::Ready` und sieht nur sich. Erst `Command::Accept` stellt die Verbindung her.
- Bisher nutzt nur die App die Rolle des Gastes; das Programm für Linux hat dafür noch keinen Befehl.

## Gast im selben WLAN hinter einer Firewall

Die Firewall des Anrufers lässt nur Antworten herein, und der Anrufer weiß nicht, wohin er zuerst senden müsste. Deshalb meldet sich der Gast im eigenen Netz (`core/src/near.rs`):

1. Er sendet aus den Sockets des Anrufs an die Gruppe von mDNS, `224.0.0.251` und `ff02::fb`, Port 5353. ufw lässt das in der Vorgabe herein, firewalld nur in Zonen mit dem Dienst `mdns`. Er tut das nur, wenn der Link eine Adresse aus seinem Netz nennt, und nur, bis die Verbindung steht.
2. Der Anrufer hört dort mit und sendet ein Byte an die gemeldete Adresse. Danach gelten die Pakete des Gastes als Antwort.

- **Inhalt:** eine Frage nach einem Namen, den es nicht gibt. Der Name ist mit Schlüsseln aus dem Link versiegelt und enthält Adresse und Port. Er gilt nur, wenn die Meldung genau von dort kommt.
- **Port 5353** teilt sich Amsel mit avahi. Der Socket ist an die Gruppe gebunden, nicht an alle Adressen, und nimmt avahi deshalb keine Pakete weg.
- **Browser** können sich so nicht melden. Für sie bleiben die Regel (`amsel firewall`) und der Vermittler.
- **Android** braucht zum Senden ab API 37 die Berechtigung `ACCESS_LOCAL_NETWORK`, nach der die App schon fragt. Ruft die App selbst an, hört sie nicht mit: Dort sperrt keine Firewall.
- Geprüft mit echter ufw und firewalld in `tests/outside.py`, nicht mit einem Telefon in einem echten WLAN.

## Mehrere Schnittstellen und VPN

`core/src/place.rs` liest mit `getifaddrs`, welche Adressen das Gerät hat, und fragt den Kern des Systems, welche es zu einem Ziel nähme. Android braucht dafür keine weitere Erlaubnis. Je Adresse gibt es einen eigenen Socket.

- **Hinaus:** die Adresse, über die das Gerät ins Internet geht, mit VPN die des Tunnels. Nur diese Sockets fragen STUN, Vermittler und TURN.
- **Nah:** private Adressen der übrigen Schnittstellen. Sie sprechen nur mit privaten Adressen, sonst mit niemandem.
- **Mit VPN** kommt die öffentliche IPv6-Adresse des WLAN nie in den Link, und der Router wird nicht gefragt: PCP und UPnP nennten die Adresse, die das VPN verbirgt.
- **Der Gast** sucht zu jeder Adresse des Links die passende eigene und tut das bei jedem Anklopfen neu. Schaltet er sein VPN im Anruf ein, geht es deshalb weiter. Wechselt der Anrufer, stimmt der Link nicht mehr, und das Programm sagt es.
- **Sperrt das VPN das Heimnetz**, hilft nur ein Vermittler; `vpn-closed` nennt die Einstellung.

Browser wählen ihre Adressen selbst, die Gastseite kann daran nichts ändern (gemessen 2026-12-29 im Container, `tests/outside.py`):

| Browser, Gast mit VPN | Bietet an | Im selben WLAN |
|---|---|---|
| Chromium 161 mit freigegebener Kamera | Tunnel und WLAN | verbindet direkt; schickt dabei einzelne Pakete mit der Adresse des Tunnels ins WLAN |
| Firefox 162 | nur den Tunnel | nur mit Vermittler |

Grenzen:

- Als Tunnel gilt eine Punkt-zu-Punkt-Schnittstelle oder ein üblicher Name (`tun`, `wg` und ähnliche). Ein VPN als Netzwerkkarte mit eigenem Namen erkennt Amsel nicht.
- Die App als Anrufer fragt STUN und eigene Vermittler wie der PC, mit VPN also durch den Tunnel. Geprüft ist das im Emulator nur ohne VPN.
- Mit echtem Mullvad auf einem Handy ist es noch nicht gemessen.

## Prüfen

- `make check` prüft Kern und Programm für Linux.
- Ein neuer Arbeitsordner übersetzt die Abhängigkeiten nicht neu: Nach einem grünen Lauf legt `tests/cache.sh` sie in `~/.cache/amsel/deps` ab, ohne alles aus diesem Projekt. Der Schlüssel steht für die Abhängigkeiten aus den Lock-Dateien, das Container-Image samt Compiler, die Schalter und das Skript selbst; die zwei zuletzt genutzten Stände bleiben. `AMSEL_CACHE=off make check` baut alles neu, `AMSEL_CACHE=/pfad` legt den Speicher woanders ab. Releases bauen ohne ihn (`PKGBUILD` und `make apk` kennen ihn nicht).
- `JOBS` begrenzt die Container nebeneinander (Vorgabe 4). Ohne eigene Angabe richtet sich der Compiler nach `claude-jobs`, wo es installiert ist, höchstens 6.
- Die Unit-Tests werden ohne LTO gebaut, das spart je Lauf mehrere Minuten; die Testanrufe und das Paket nutzen das Programm mit LTO. Der Preis: Ist der Speicher leer, werden die Abhängigkeiten mit und ohne LTO gebaut, und der Lauf dauert länger als früher (gemessen 1036 statt 905 s).
- `make check-android` nach jeder Änderung in `core/`: übersetzt mit dem NDK (nur im Container), prüft die Ausrichtung auf Speicherseiten von 16 KiB und lässt die Tests des Kerns auf einem nachgebildeten ARM-Prozessor laufen. Ein Android-System ist nicht dabei.

## Offen

- **Opus** steckt für Linux in GStreamer, für Android in `android/native/src/opus.rs`. Ob das Linux-Programm die eigene Anbindung auch nutzt, entscheidet eine Messung; dann zieht sie in den Kern.
- **Eigene Adressen:** Wo `/proc/net/if_inet6` nicht lesbar ist, nimmt `core/src/place.rs` die IPv6-Adresse, über die das Gerät hinausgeht.
- **iOS:** nicht übersetzt. An Linux und Android hängen im Kern nur `eventfd` und die Uhr seit dem Start (`net.rs`) sowie `/proc` (`net.rs`, `measure.rs`).

Der Plan für die App steht in [android.md](android.md).
