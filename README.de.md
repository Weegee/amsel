[English](README.md) | Deutsch

# Amsel

Amsel führt Videoanrufe zu zweit per Link: Du erzeugst den Link, die andere Person öffnet ihn im Browser, und Ton und Bild laufen direkt zwischen beiden Rechnern. Ein Ersatz fürs Telefon ist es noch nicht: Nichts klingelt, und jeden Anruf startest du selbst.

Für Linux, und als erste Test-App für Android. Dein Gast braucht Safari, Chrome oder Firefox, kein Konto und keine App. Benannt ist das Programm nach dem Singvogel Amsel.

## Installieren

Braucht Rust 1.93, GStreamer 1.28.10 oder neuer (ältere H.264-Parser haben eine bekannte Lücke, CVE-2026-145196) mit den Erweiterungen base, good, bad, ugly und libav, PipeWire, Wayland, libxkbcommon, Cairo, Pango, die Entwicklungsdateien dazu, gettext, clang und einen C-Compiler.

```sh
make install
```

## Benutzen

Erzeuge einen Link:

```sh
amsel call
```

Der Link öffnet die Seite <https://amsel-app.github.io/> oder [deine eigene](docs/de/guest-page.md). Ein Gast kann die Seite auch als App auf den Startbildschirm legen und den nächsten Link dort einfügen.

Ein Fenster mit dem Link geht auf. Schick ihn deinem Gast mit einem Messenger. Der Gast öffnet ihn, startet die Vorschau, erlaubt Kamera und Mikrofon und tritt bei. Du nimmst an, dann seht und hört ihr euch.

- Echo und Hintergrundgeräusche werden aus deinem Mikrofon entfernt. Hört dein Gast sich trotzdem selbst, trag Kopfhörer.
- Schaltest du oder dein Gast Mikrofon oder Kamera aus, steht das bei der Gegenseite über dem Bild.
- Der Link gilt für einen Gast und einen Anruf und verfällt nach 60 Minuten, wenn niemand beitritt.
- Im Anruf: M Mikrofon, C Kamera, F Vollbild, H Hilfe, F2 Prüfcode, I wie es dem Anruf geht, V tauscht die zwei Bilder, Strg+W auflegen. Geht etwas schief, kopiert Strg+C die Meldung. Unter „Mehr“ wählst du Kamera, Mikrofon und Lautsprecher und schaltest das Entfernen der Geräusche ab.
- `amsel call --no-window` läuft ohne Fenster, sendet Testton und Testbild und zählt, was ankommt.
- `amsel --help` nennt die Optionen eines Anrufs, `man amsel` alle Befehle.

## Android

Deine Gäste brauchen keine App: Sie öffnen deinen Link im Browser, bei einem am Handy erzeugten Link auf der Seite <https://amsel-app.github.io/>. Die App ist dafür da, vom eigenen Handy aus anzurufen.

Auch die App kann [deine eigene Gastseite](docs/de/guest-page.md) benutzen, siehe „Einstellungen“ auf ihrer Startseite.

Es ist eine erste Test-App für Handys ab Android 14 (arm64-v8a). Installiere sie auf einem von zwei Wegen:

- Mit [Obtainium](https://github.com/ImranR98/Obtainium), das auch Updates bringt: Tippe am Handy auf den Knopf.
- Ohne: Lade `amsel-VERSION.apk` aus dem [neuesten Release](../../releases/latest) und öffne die Datei am Handy.

[<img src="docs/images/get-it-on-obtainium.png" alt="Get it on Obtainium" height="80">](https://apps.obtainium.imranr.dev/redirect?r=obtainium://add/https://github.com/Weegee/amsel)

Kommt jemand anderswo nicht zu dir durch: [Jemanden außerhalb deines Netzes anrufen](docs/de/outside.md#am-handy).

## Keine Verbindung

Amsel bittet deinen Router, den Port zu öffnen. Kommt ein Gast außerhalb deines Netzes trotzdem nicht durch, hilft ein eigener Vermittler, siehe [Jemanden außerhalb deines Netzes anrufen](docs/de/outside.md). Manche Mobilfunk- und Firmennetze sperren den Anruf auch dann.

Blockiert der Browser deines Gastes UDP, kommt kein Anruf zustande: siehe [„Der Browser hält seine Netzadresse zurück“](docs/de/troubles.md#der-browser-hält-seine-netzadresse-zurück).

## Mehr

- [Kontakte mit iPhone anrufen](docs/de/contacts.md)
- [Amsel mit einem Bildschirmleser nutzen](docs/de/screen-reader.md)
- [Debug-Log: Fehler finden](docs/de/debug-log.md)
- [Fehler finden, Bericht sichern](docs/de/troubles.md)
- [Sicherheit: was einen Anruf schützt und was nicht](docs/development/security.md)
- [Geplant](docs/development/planned.md)

## Lizenz

GPL-3.0-or-later, siehe [LICENSE](LICENSE). Die Schriften [Atkinson Hyperlegible](fonts/raw/licence_atkinson.txt) und [OpenDyslexic](fonts/raw/licence_opendyslexic.txt) stehen unter der SIL Open Font License 1.1.

Der Obtainium-Knopf stammt aus [ImranR98/Obtainium](https://github.com/ImranR98/Obtainium), GPL-3.0.
