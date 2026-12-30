# Amsel mit einem Bildschirmleser nutzen

Beide Fenster, der Anruf und „Eigene Vermittler“, sagen Orca und anderen Bedienhilfen (über AT-SPI) ihre Knöpfe, Felder und Texte.

1. Installiere den Bus für Bedienhilfen: `sudo pacman -S at-spi2-core` (bei KDE und GNOME schon dabei).
2. Starte deinen Bildschirmleser, zum Beispiel `orca`.
3. Starte einen Anruf: `amsel call`.

Die Frage, ob du einen Gast annimmst, Warnungen und kurze Hinweise werden von selbst vorgelesen.
Die Knöpfe eines Anrufs bleiben erreichbar, auch wenn sie ausgeblendet sind.
Die Tasten gelten wie immer; „Hilfe“ unter „Mehr“ nennt sie.

## Was außen vor bleibt

- Der geheime Teil des Links. Der Link wird so weit vorgelesen, wie er angezeigt wird.
- Was du in das Feld für den Schlüssel eines eigenen Vermittlers tippst.

## Gut zu wissen

- Jedes Programm deiner Sitzung kann über AT-SPI das Fenster lesen und seine Knöpfe drücken, auch ohne laufenden Bildschirmleser, denn es kann den Bus für Bedienhilfen selbst einschalten. So kann es den Prüfcode lesen, einen Gast annehmen, das Mikrofon einschalten und den Link kopieren.
- Ein Knopf, den der Bildschirmleser drückt, kann den Link erst kopieren, wenn das Fenster einmal deine Tastatur hatte.
