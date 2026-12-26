[English](README.md) | Deutsch

# Amsel

Amsel führt Videoanrufe zu zweit per Link: Du erzeugst den Link, die andere Person öffnet ihn im Browser, und Ton und Bild laufen direkt zwischen beiden Rechnern. Ein Ersatz fürs Telefon ist es noch nicht: Deine Seite zeigt das Bild nicht, spielt den Ton nicht ab und sendet kein Mikrofon.

Für Linux. Dein Gast braucht Safari oder Chrome, kein Konto und keine App. Benannt ist das Programm nach dem Singvogel Amsel.

## Installieren

Braucht Rust 1.93, GStreamer 1.28.10 oder neuer (ältere H.264-Parser haben eine bekannte Lücke, CVE-2026-145196) mit den Erweiterungen base, good, bad, ugly und libav, die Entwicklungsdateien von GStreamer, gettext und einen C-Compiler.

```sh
make install
```

## Benutzen

Lege `web/index.html` auf einen beliebigen Webspeicher mit https und erzeuge dann einen Link:

```sh
amsel call --page=https://example.org/amsel/
```

Amsel gibt den Link aus. Schick ihn deinem Gast mit einem Messenger. Der Gast öffnet ihn, startet die Vorschau, erlaubt Kamera und Mikrofon und tritt bei.

- Der Link gilt für einen Gast und einen Anruf und verfällt nach 60 Minuten, wenn niemand beitritt.
- Ohne `--camera=/dev/video0` sendet Amsel ein bewegtes Testbild. Der Ton ist immer ein Testton.
- Amsel zählt, was vom Gast ankommt, und gibt am Ende eine Übersicht aus. Mit Strg+C legst du auf.
- `amsel --help` nennt alle Optionen.

## Keine Verbindung

Der Link enthält die Adressen deines Rechners. Außerhalb deines Netzes erreicht dein Gast sie nicht. Leite im Router einen UDP-Port weiter und gib beides an:

```sh
amsel call --page=URL --address=203.0.113.7 --port=40000
```

Manche Mobilfunk- und Firmennetze sperren den Anruf trotzdem. Es gibt keinen Vermittler.

## Mehr

- [Sicherheit: was einen Anruf schützt und was nicht](docs/development/security.md)
- [Geplant](docs/development/planned.md)

## Lizenz

GPL-3.0-or-later, siehe [LICENSE](LICENSE).
