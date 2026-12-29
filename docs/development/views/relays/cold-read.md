# Kaltlesen: Fenster „Eigene Vermittler“

2026-12-28. Ein Leser ohne Vorwissen hat fünf Aufgaben an vier Bildern des gebauten Fensters durchgespielt: hinzufügen, Fehlversuch verstehen, Zustand erkennen, entfernen und zurücknehmen, öffentliche Server abschalten.

## Blockiert

Nichts.

## Bremst

- „Vermittler“ und „TURN-Server“: Dass beides ein Server ist, muss man raten.
- „Adresse“ ohne Beispiel.
- Der Schlüssel „steht in der Konfiguration des Servers“, aber den Server hat jemand anderes.
- Nach dem Fehlversuch fehlt der Rat, den Betreiber zu fragen.
- Ein Tippfehler im Schlüssel ist nicht zu finden.
- „seine Firewall ihn lässt“ ist unklar, und es gibt keinen Knopf zum erneuten Prüfen.
- „… ist entfernt“ steht weit weg von der Liste.
- Keine Warnung, wenn nur eigene Vermittler erlaubt sind und keiner funktioniert.
- „Sonst fragt Amsel auch …“ ist bei eingeschaltetem Schalter schwer zu verstehen.

## Umgesetzt

- Der erste Satz sagt: „Ein Vermittler ist ein Server, der hilft, …“
- „Adresse, zum Beispiel turn.example.org“
- „Ihn kennt, wer den Server betreibt; bei coturn heißt er static-auth-secret.“
- Die Meldung rät, den Betreiber zu fragen.
- Ein Auge im Feld zeigt den Schlüssel.
- „… ob der Server läuft und seine Firewall Amsel durchlässt“, dazu der Knopf „Erneut prüfen“.
- Meldung und „Rückgängig“ stehen direkt unter der Liste.
- Am Schalter steht dann, dass von den eigenen keiner funktioniert.
- Am Schalter steht, was jetzt gilt, in beiden Stellungen.
- Außerdem: Abstand hinter ✗ und ✓. Die Titelzeile zeichnet der Desktop, im Testbild fehlt sie.
