# App für Android: Plan

Stand 2026-12-30.

**Ergebnis:** Die App erzeugt und öffnet Links und führt den Anruf mit Bild und Ton. Geprüft wird das im Emulator mit erzeugtem Bild und Ton. Kamera, Mikrofon, Echounterdrückung und Verbrauch sind am Gerät noch nicht geprüft.

## Bauen und prüfen

- `make apk`: baut im Container (`tests/Containerfile.apk`: NDK, SDK, `cargo-ndk`, Gradle), lässt die Tests von Opus auf dem Rechner laufen und prüft mit Lint. Je Prozessor entsteht ein eigenes APK, nicht signiert, unter `target/android/app/outputs/apk/release/`: `arm64-v8a` für das Handy, `x86_64` für den Emulator.
- `make check-apk`: startet es zusätzlich im Emulator (braucht `/dev/kvm`), prüft den Start auf Englisch und Deutsch und `tools/sign-apk.sh`. Danach die Anrufe (`tests/app_call.py`), darunter zwei nur über einen TURN-Server: Das Linux-Programm erzeugt den Link und die App tritt bei; die App erzeugt den Link und Chromium öffnet ihn auf der Gastseite, im dritten Anruf WebKit für Linux, was Safari am iPhone nicht ersetzt. Zeigt oder kodiert WebKit nach seinen eigenen Zählern nichts mehr, macht der Test diesen Anruf bis zu zweimal neu und sagt es in einer Zeile mit `INFO` ([Belege](evidence/prototype.md)). Der Test tippt auf die Knöpfe wie ein Mensch und geht dabei die Einführung, „Mehr“, das Gedrückthalten, das Tauschen und Ziehen der Bilder und die versteckten Knöpfe durch. Er prüft, dass auch der Transport quantensicher ist. Zeilen mit `INFO` nennen Startzeit, Prozessorzeit und Speicher. Bilder unter `target/android/`.
- Emulator und Gegenseite laufen in zwei Containern mit einem gemeinsamen Netz ohne Ausgang (`tests/app-call.sh`).
- Testbild und Testton gibt es nur im Debug-APK (`android/app/src/debug/`).
- Release: `.github/workflows/release.yml` baut, signiert und hängt `amsel-VERSION.apk` (nur `arm64-v8a`) an das GitHub-Release. Ohne die Geheimnisse `AMSEL_*` entfällt das APK mit einer Warnung.
- Updates: `Updates.kt` liest das Ziel der Weiterleitung von `releases/latest` (Tag `vX.Y.Z`), lädt `amsel-X.Y.Z.apk.sha256` und das APK und gibt es einer `PackageInstaller`-Sitzung. Die Adresse ist in `src/release/` fest; nur der Debug-Bau nimmt eine aus `files/update-source`, für `tests/app_update.py` mit den APKs aus `tests/apk.sh`. Der Name des Repositorys, die Namen der Dateien im Release und der Signaturschlüssel dürfen sich nicht ändern, sonst findet oder installiert keine ausgelieferte App mehr ein Update.
- Die App heißt `de.wg.amsel`; `versionCode` ist MAJOR*10000 + MINOR*100 + PATCH aus `Cargo.toml`.

## Zielwerte

Festgelegt am 2026-12-29. Der Emulator rechnet Bild und Grafik auf dem Prozessor: Seine Werte taugen zum Vergleich zweier Stände, nicht als Aussage über das Handy.

| Größe | Ziel am Handy | Emulator, 2026-12-29 |
|---|---|---|
| APK für `arm64-v8a` | höchstens 13 MB, `make apk` bricht sonst ab | 11,3 MB (vom Bau, kein Emulatorwert) |
| Kaltstart bis zum ersten Fenster | höchstens 400 ms | 309 bis 315 ms (zwei Läufe) |
| Prozessorzeit der App im Gespräch, 720p | höchstens 25 % eines Kerns | 13 bis 21 % als Gast, 33 % als Gastgeber |
| Speicher (PSS) im Gespräch | höchstens 100 MB | 60 bis 64 MB |
| Akku, Videogespräch mit Bildschirm | höchstens 10 % in 30 Minuten | nicht messbar |
| Verzögerung im Heimnetz, eine Richtung | Ton höchstens 150 ms, Bild höchstens 200 ms | nicht gemessen |

Die Werte am Gerät sind noch nicht gemessen.

## Aufbau

- **Kern:** `amsel-core`. `android/native/` ist eine Bibliothek in Rust, die `media::Platform` für Android erfüllt. `app.rs` nimmt über JNI Befehle an und meldet Ereignisse, beides als kurze Texte.
- **Bild hinaus:** Camera2 aus dem NDK liefert Bilder im Grafikspeicher (`camera.rs`). Ein Schritt mit OpenGL ES dreht, schneidet und verkleinert sie in die Eingabefläche des Kodierers (`egl.rs`, `sending.rs`), weil die Kamera quer liegt und die Gastseite keine Drehung kennt. Kein Bild kommt in den Speicher der App. Die Fläche für das eigene Bild hat höchstens 1280 × 720 Pixel in der Form ihrer Ansicht, das Display vergrößert sie (`Pictures.kt`): In Bildschirmgröße belegt jeder ihrer vier Puffer ein Mehrfaches an Grafikspeicher, ohne dass das Bild schärfer wird.
- **Bild herein:** Der Dekodierer schreibt direkt in die Fläche der Anzeige (`receiving.rs`). Ist die App nicht zu sehen, nimmt eine Ersatzfläche die Bilder.
- **Ton:** AAudio mit `VOICE_COMMUNICATION` und Opus (`sound.rs`, `opus.rs`). Ob die Echounterdrückung des Geräts daran greift, ist abgeleitet und muss gemessen werden; Rückfall ist `AudioRecord` in Kotlin. Greift sie, bleibt die im Kern aus, siehe [speech.md](speech.md).
- **Kotlin:** `Call` hält den einen Anruf, `MainActivity` zeigt ihn, `CallService` hält ihn am Leben, während der Link in einem Messenger verschickt wird.
- **Im Hintergrund:** Vor dem Beitritt oder dem Hereinlassen ist die Kamera aus, solange die App nicht zu sehen ist (`Call.rest`); das Mikrofon öffnet der Kern erst mit dem Anruf. Beim Gast läuft dann auch der Dienst nicht: Android darf den Prozess beenden, dann öffnet man den Link noch einmal. Der Gastgeber behält den Dienst, sonst käme kein Gast an. Im Anruf läuft alles weiter.
- **Aussehen:** wie gewählt, [Gastseite A und Fenster](views/).
- **Wie auf der Gastseite:** `More` (das Blatt „Mehr“ samt Hilfe, Werten und Lautsprecher), `Tour` (Einführung) und `Pictures` (Lage, Tauschen und Ziehen der Bilder). Blatt und Einführung sind Teile des Fensters, keine Dialoge, damit Zurück sie einzeln schließt und der Emulatortest sie erreicht.
- **Anrufe von außen:** Bevor ein Link entsteht, sammelt `Relays` Router, öffentlichen Server und eigene Vermittler als Text; `plan` in `outside.rs` macht daraus den `Plan` des Kerns. Die Seite dafür (`RelayPage`) ist wie im Fenster am PC gewählt, Liste und Formular zusammen. Hilft ein eigener Vermittler nicht oder kommt vom Gast nichts an, führt ein Knopf beim Warten dorthin.
- **Tauschen:** Die beiden Flächen bleiben, nur ihre Größe und Reihenfolge ändern sich (`setZOrderMediaOverlay`); der Kern merkt davon nichts.

## Offen

1. **Von außen am Gerät:** Anruf aus dem Mobilfunk und durch einen echten Router, Cloudflare mit echtem Konto.
2. **Messen am Gerät:** Kamera, Echo, Prozessorzeit je Minute, Watt, Verzögerung, Bildrate, Startzeit, langes Warten bei ausgeschaltetem Bildschirm. Dazu die Wahl des Lautsprechers: Der Emulator hat nur einen Ausgang, der Test prüft dort nur, dass dann keine Wahl angeboten wird.
3. **Links direkt öffnen:** Android öffnet einen angetippten Link erst in der App, wenn der Nutzer das in den Einstellungen der App erlaubt. Von selbst geht es nur mit einer Datei `assetlinks.json` auf `amsel-app.github.io`. Wer es erlaubt hatte, muss es für die neue Adresse noch einmal tun.
4. **Veröffentlichen:** signiertes APK. Der Schlüssel und die Freigabe kommen vom Nutzer.

## Festgelegt, leicht zu ändern

- Ab Android 14 (API 34), `arm64-v8a` und für den Emulator `x86_64`.
- Speicherseiten von 16 KiB. Memory Tagging im Manifest eingeschaltet, geprüft am Gerät.
- AES und ML-KEM wählen die Befehle des Prozessors beim Start, kein Bau für einen festen Prozessor.

## Fallen

- **Dekodierer:** Der bevorzugte Dekodierer des Emulators (`c2.goldfish.h264.decoder`) nimmt auf Android 17 keine Daten von Apps an. Hat ein Dekodierer nie ein Bild geliefert, nimmt `receiving.rs` beim Neustart den in Software; das gilt auch am Gerät.
- **Kodierer:** `prepend-sps-pps-to-idr-frames` lehnt der Kodierer von Android ab. `codec.rs` setzt die Parameter selbst vor jedes Vollbild.
- **Netz im Emulator:** Ohne Internet startet Android das Mobilnetz immer wieder neu, und `adb emu redir` erreicht nur dieses Netz, nicht das WLAN. `tests/apk.sh` schaltet deshalb die Suche nach dem Internet und das WLAN ab.
- **Heimnetz:** Eine App für Android 17 (API 37) braucht die Erlaubnis `ACCESS_LOCAL_NETWORK`, sonst ist das lokale Netz gesperrt; die App erklärt sie in der Einführung und fragt dort, fehlt sie noch, erklärt und fragt sie beim Anruf erneut (`Ask` in `Tour.kt`) ([Android](https://developer.android.com/privacy-and-security/local-network-permission)). Ohne sie scheitert ein Anruf im selben WLAN vermutlich.
- **Hintergrund:** Mikrofon und Kamera gehen nur, wenn der Dienst startet, solange die App sichtbar ist. Er braucht ab Android 14 seine Arten im Manifest ([Android](https://developer.android.com/develop/background-work/services/fgs/service-types)).
- **Zeit:** Der Anruf läuft in einem eigenen Thread mit hoher Priorität. `measure` zählt bisher den ersten Thread des Prozesses als Netz, das stimmt in einer App nicht.
- **Router:** Android gibt ihn nicht über `/proc/net` heraus. Er kommt aus `LinkProperties`, dafür steht `ACCESS_NETWORK_STATE` im Manifest. Ohne die Erlaubnis für das Heimnetz fragt die App ihn nicht.
- **Kontakte:** Die App ist die Seite des Programms (`android/native/src/contacts.rs`, Speicherform in `core/src/contact.rs`). `Book.kt` legt alles in eine Datei in `noBackupFilesDir`, mit einem Schlüssel des Keystore versiegelt; `Ring.kt` schickt die Mitteilung an den Push-Dienst. Die Einführung bleibt bei fünf Schritten, der sechste zu Kontakten kommt beim ersten Öffnen ihrer Seite. Varianten: [Ansicht](views/android-contacts/README.md).
- **Rechte:** Landlock und seccomp des Linux-Programms gelten hier nicht. Ersatz ist die Sandbox von Android; ein eigener Prozess für die Dekodierer wäre ein weiterer Schritt.

## Braucht den Nutzer

- Veröffentlichung. Der Signaturschlüssel liegt als Geheimnis im Repository.
- Messungen und Abnahme am Gerät.

## Look

Rules, colours and where they are in the code: [design.md](design.md). Pictures: [before and after](views/android-look/README.md).

## Fonts

The app and the program on the PC share the files in `fonts/` (Gradle adds it as a second resource folder). `Theme.Amsel` sets Atkinson Hyperlegible, the styles `Font.*` lay the choice from the settings over it. `make check-apk` chooses each font, checks that it is kept over a new start and takes pictures with large text (`target/android/start-*`, `settings-*`, `tour-opendyslexic-*`).
