# App für Android: Plan

Stand 2026-12-28.

**Ergebnis:** Das Gerüst steht: Die App startet im Emulator, und der Kern antwortet über JNI. Als Nächstes kommt Opus in den Kern, dann ein Anruf aus dem Testbild. Gemessen wird am Gerät, sobald Kamera, Ton und Oberfläche stehen.

## Bauen und prüfen

- `make apk`: baut im Container (`tests/Containerfile.apk`: NDK, SDK, `cargo-ndk`, Gradle) und prüft mit Lint. Das APK ist nicht signiert und liegt unter `target/android/app/outputs/apk/release/`.
- `make check-apk`: startet es zusätzlich im Emulator (braucht `/dev/kvm`), prüft den Selbsttest auf Englisch und Deutsch und `tools/sign-apk.sh`. Bilder unter `target/android/`.
- Release: `.github/workflows/release.yml` baut, signiert und hängt `amsel-VERSION.apk` an das GitHub-Release. Ohne die Geheimnisse `AMSEL_*` entfällt das APK mit einer Warnung.
- Die App heißt `de.wg.amsel`; `versionCode` ist MAJOR*10000 + MINOR*100 + PATCH aus `Cargo.toml`.

## Aufbau

- **Kern:** `amsel-core`, unverändert bis auf die Anbindung an Opus (Schritt 1). Neu ist `android/native/`, eine Bibliothek in Rust, die `media::Platform` für Android erfüllt und über eine schmale JNI-Schicht Befehle annimmt und Ereignisse meldet.
- **Bild:** Kamera (Camera2 aus dem NDK) in die Eingabefläche des Kodierers (`AMediaCodec_createInputSurface`), Dekodierer in die Fläche der Anzeige. Kein Bild kommt in den Speicher der App.
- **Ton:** AAudio mit der Voreinstellung `VOICE_COMMUNICATION`, dazu Opus im Kern. Ob die Echounterdrückung des Geräts an AAudio greift, ist abgeleitet und muss gemessen werden; Rückfall ist `AudioRecord` in Kotlin.
- **Kotlin:** Oberfläche, Rechte, Anrufdienst, Adressen des Geräts. Sonst nichts.
- **Aussehen:** wie gewählt, [Gastseite A und Fenster](views/).

## Schritte

Jeder Schritt ist für sich nützlich und hat seine Prüfung.

1. **Opus im Kern:** Anbindung an libopus samt Fehlerkorrektur und Überbrückung. Prüfung: die Tests für verlorenen Ton aus `src/media.rs`, im Emulator des Prozessors.
2. **Hülle (gebaut):** Container mit Android-SDK, `cargo-ndk`, leere App, JNI-Schicht, `make apk`. Prüfung: Start im Android-Emulator. Die JNI-Schicht hat bisher nur den Selbsttest.
3. **Anruf mit Testbild:** Kodierer und Dekodierer mit Flächen, noch ohne Kamera. Prüfung: Anruf aus dem Emulator gegen das Linux-Programm.
4. **Kamera und Ton:** Prüfung im Emulator mit dessen Testkamera, dann am Gerät.
5. **Oberfläche und Anrufdienst:** Link erzeugen, teilen, öffnen; Dienst mit Mitteilung, damit der Anruf im Hintergrund weiterläuft.
6. **Messen am Gerät:** Prozessorzeit je Minute, Watt, Verzögerung, Bildrate, Größe, Startzeit.
7. **Veröffentlichen:** signiertes APK. Der Schlüssel und die Freigabe kommen vom Nutzer.

## Festgelegt, leicht zu ändern

- Ab Android 14 (API 34), `arm64-v8a` und für den Emulator `x86_64`.
- Speicherseiten von 16 KiB. Memory Tagging im Manifest eingeschaltet, geprüft am Gerät.
- AES und ML-KEM wählen die Befehle des Prozessors beim Start, kein Bau für einen festen Prozessor.

## Fallen

- **Heimnetz:** Eine App für Android 17 (API 37) braucht die Erlaubnis `ACCESS_LOCAL_NETWORK`, sonst ist das lokale Netz gesperrt ([Android](https://developer.android.com/privacy-and-security/local-network-permission)). Ohne sie scheitert ein Anruf im selben WLAN vermutlich.
- **Hintergrund:** Mikrofon und Kamera gehen nur, wenn der Dienst startet, solange die App sichtbar ist. Er braucht ab Android 14 seine Arten im Manifest ([Android](https://developer.android.com/develop/background-work/services/fgs/service-types)).
- **Zeit:** Der Anruf braucht einen eigenen Thread mit hoher Priorität. `measure` zählt bisher den ersten Thread des Prozesses als Netz, das stimmt in einer App nicht.
- **Rechte:** Landlock und seccomp des Linux-Programms gelten hier nicht. Ersatz ist die Sandbox von Android; ein eigener Prozess für die Dekodierer wäre ein weiterer Schritt.

## Braucht den Nutzer

- Veröffentlichung. Der Signaturschlüssel liegt als Geheimnis im Repository.
- Messungen und Abnahme am Gerät.
