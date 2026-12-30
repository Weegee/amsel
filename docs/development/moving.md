# Umzug der Gastseite

Seit 2026-12-29 liegt die Gastseite unter `https://amsel-app.github.io/` (eigene Organisation, eigener Ursprung). Vorher lag sie unter `https://weegee.github.io/amsel-guest/`, wo jede andere Seite desselben Kontos ihren Speicher lesen konnte.

| Ort | Inhalt |
|---|---|
| `amsel-app/amsel-app.github.io` | die Seite: die Dateien aus `web/`, ohne die Ordner `mlkem/` und `moved/` |
| `Weegee/amsel-guest` | bis zur Weiterleitung dieselben Dateien, danach `web/moved/` |

Die Vorgabe steht einmal, als `PAGE` in `core/src/link.rs`. Die App nimmt Links beider Adressen (`AndroidManifest.xml`, je ein eigener Filter).

## Beim Release veröffentlichen

Das macht Kedalion. Die neue Seite muss stehen, bevor die alte weiterleitet.

1. Die Dateien aus `web/` der neuen Version nach `amsel-app/amsel-app.github.io` legen.
2. Prüfen: `https://amsel-app.github.io/` lädt, und ein Anruf darüber kommt zustande.
3. In `Weegee/amsel-guest` `index.html` und `sw.js` durch die aus `web/moved/` ersetzen. Manifest und Symbole bleiben, damit abgelegte Seiten Namen und Symbol behalten.
4. Prüfen: ein alter Link endet unter der neuen Adresse, mit demselben Teil hinter `#`.

Die Weiterleitung bleibt für immer: Alte Links liegen in Verläufen von Messengern.

## Was die Weiterleitung tut

- Sie geht mit dem Teil hinter `#` zur neuen Adresse. Den behält der Browser, kein Server sieht ihn.
- Sie meldet den alten Service Worker ab und leert seinen Speicher, sonst nichts auf dem gemeinsamen Ursprung.
- Sie geht **nicht** von selbst weiter, wenn etwas zurückbleibt: Kontakte, eine gewählte Einstellung oder eine auf dem Home-Bildschirm abgelegte Seite. Gelöscht wird davon nichts.

Dann zeigt sie einen Hinweis: was zurückbleibt, einen Knopf zur neuen Adresse (mit dem Link) und zugeklappt die Schritte zum Neueinrichten. Gebaut ist die empfohlene [Variante B](views/moved/). Die Frage zur Wahl ist seit 2026-12-30 geschlossen: Noch benutzt niemand die alte Adresse, der Umzug ist nicht wichtig.

Kontakte lassen sich nicht übernehmen: Die Mitteilungen hängen am Ursprung. Version 0.6.0 hatte noch keine.

Prüfungen: `make check-page` (Weiterleitung, Speicher) und `tests/call.py moved` in `make check` (ein Anruf über die alte Adresse).
