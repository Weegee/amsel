# Die Android-App aktualisieren

Ab 0.7.0 sucht die App beim Start nach einer neueren Version. Gibt es eine, steht ein Hinweis auf der Startseite. Ein Anruf hat immer Vorrang.

## Ein Update installieren

1. Tippe im Hinweis auf „Aktualisieren“.
2. Beim ersten Mal: Tippe auf „Einstellungen öffnen“, erlaube Amsel, Apps zu installieren, und geh zurück.
3. Warte, bis sich Amsel schließt, und öffne die App wieder.

Fragt Android, ob aktualisiert werden soll, bestätige es. Geht etwas schief, bleibt deine Version.

„Später“ blendet den Hinweis aus, bis die App beendet ist.

## Abschalten

1. Tippe auf der Startseite auf „Einstellungen“.
2. Entferne den Haken bei „Beim Start nach Updates suchen“.

Dann fragt die App gar nicht. „Jetzt suchen“ auf derselben Seite sucht weiterhin, wenn du darauf tippst.

## Was GitHub sieht

Die App fragt github.com nach dem neuesten Release und lädt das Update von GitHub. GitHub sieht deine Internetadresse und dass die Anfrage von „Amsel“ kommt. Sonst wird nichts über dich oder dein Handy gesendet.

## Was geprüft wird

Die App lädt nur per HTTPS von GitHub und vergleicht die Datei mit der Prüfsumme des Releases. Android installiert sie nur, wenn sie mit demselben Schlüssel signiert ist wie deine App und nicht älter ist.
