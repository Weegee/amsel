# Fehler finden: das Debug-Log

`amsel` führt ein Debug-Log. Es ist ab Werk an und verlässt deinen Rechner nicht.

Das Log liegt hier:

```sh
ls ~/.local/state/amsel/log/
```

`amsel.log` enthält je Zeile einen JSON-Datensatz: was im Anruf geschah, wie gut er war und was scheiterte.
Es wächst auf höchstens 5 Dateien zu 2 MiB, Einträge älter als 14 Tage werden beim Start gelöscht.
Ist `XDG_STATE_HOME` gesetzt, liegt der Ordner darunter.

## Ansehen oder löschen

```sh
less ~/.local/state/amsel/log/amsel.log
```

Zum Löschen den Ordner entfernen. Der nächste Start legt ihn neu an:

```sh
rm -r ~/.local/state/amsel/log
```

Das Fenster hat dafür keinen Eintrag: Amsel schottet sich von anderen Programmen und Dateien ab.

## Was nicht darin steht

- Nichts, was du sagst oder zeigst.
- Links, Vergleichscodes und Netzadressen, auch bei abgeschalteter Schwärzung.
- Passwörter, Tokens und Schlüssel.
- Ab Werk auch nicht die Namen deiner Geräte, deines Kontos und deines Rechners. Dein Home-Ordner erscheint als `~`.

Die Schwärzung findet bekannte Muster. Lies ein Log, bevor du es weitergibst.

## Abschalten oder ändern

In `~/.config/amsel/amsel.conf`:

```ini
[debuglog]
enabled=false
redact=false
```

`enabled=false` stoppt jedes Schreiben. `redact=false` nimmt Gerätenamen auf und lässt Pfade und Namen stehen.

Nur für einen Start:

```sh
amsel call --page=URL --log-level=debug --log-file=amsel-debug.log
```

Stufen: `debug`, `info`, `warning`, `error`, `off`.
Die Variablen `AMSEL_LOG` und `AMSEL_LOG_FILE` wirken genauso.
Eine Option geht vor einer Variablen, eine Variable vor der Datei.
Eine selbst genannte Datei bleibt unter 2 MiB: Ist sie voll, beginnt sie neu.
Eine Datei mit anderem Inhalt wird nie geleert.
