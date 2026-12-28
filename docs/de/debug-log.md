# Fehler finden: das Debug-Log

`amsel` führt ein Debug-Log. Es ist ab Werk an und verlässt deinen Rechner nicht.

```sh
amsel log          # wo es liegt und wie groß es ist
amsel log show     # alles ausgeben, Ältestes zuerst
amsel log open     # den Ordner öffnen
amsel log delete   # fragt vorher; -y löscht sofort, -n sagt nur, was geschähe
```

Es liegt in `~/.local/state/amsel/log/`, mit gesetztem `XDG_STATE_HOME` darunter.
`amsel.log` enthält je Zeile einen JSON-Datensatz: was im Anruf geschah, wie gut er war und was scheiterte.
Es wächst auf höchstens 5 Dateien zu 2 MiB, Einträge älter als 14 Tage werden beim Start gelöscht.

Das Fenster hat dafür keinen Eintrag: Im Anruf schottet sich Amsel von anderen Programmen und Dateien ab.
Zum Weitergeben alles in eine Datei schreiben:

```sh
amsel log show > amsel-debug.jsonl
```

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
