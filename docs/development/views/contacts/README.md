# Web-App: Kontakte, Koppeln, eingehender Anruf

Stand 2026-12-29. Gewählt ist eine Mischung, gebaut gegen Beispieldaten ([Schnittstelle](../../planned.md#schnittstelle-zwischen-ansichten-und-kontakten)):

- Kontakte wie in C: Liste, ein Tipp öffnet das Blatt mit „Anrufen“, „Nur mit Ton anrufen“ und „Umbenennen oder entfernen“.
- Hinzufügen wie in A: eigene Seite mit Kamera und Feld für den Link.
- Eingehender Anruf wie in B: ganze Seite mit zwei runden Knöpfen.

Wahl des Nutzers im Formular vom 2026-12-28, 22:03; ein Grund ist nicht vermerkt. Gebaut: [Liste](../page/contacts-390.png), [Blatt](../page/contact-390.png), [Umbenennen](../page/contact-edit-390.png), [Entfernen](../page/contact-remove-390.png), [Hinzufügen](../page/add-390.png), [Anruf](../page/incoming-390.png).

## Umgesetzt

Ein Leser ohne Vorwissen ging die vier Aufgaben an den Bildern durch, nichts blockierte.

- Geändert: „Einladungslink einfügen“ statt „Link einfügen“ unter der Liste; der Text beim Hinzufügen sagt, an wessen Rechner; die Felder sehen wie Felder aus; das Blatt hat ein ✕.
- Offen, weil es der Wahl B widerspräche: beim Annehmen ein dritter Knopf „Nur mit Ton“. Die Kamera lässt sich im Gespräch ausschalten.
- Offen bis zum Speichern der Kontakte: ob der letzte Anruf verpasst war, und ein Schritt der Einführung.

Jedes Bild zeigt von links: Startbildschirm der Web-App, Kontakt hinzufügen, eingehender Anruf.

- Wer: Menschen mit iPhone, die Amsel auf dem Startbildschirm haben und wenige feste Kontakte anrufen, mehrmals pro Woche.
- Hauptaufgaben: jemanden anrufen; einen Anruf annehmen; einmalig jemanden hinzufügen.
- Griff: eine Hand, die häufigen Knöpfe liegen unten. Zurück schließt das Offene und führt dann zur Liste.
- Ohne Netz: Die Liste ist da, ein Anruf nennt den Grund.
- Nicht dabei: Suche, Gruppen, Nachrichten, die Kontakte des iPhones.

| Variante | Aufbau | Wette |
|---|---|---|
| [A](variant-a.png), war empfohlen | Liste mit Anrufknopf je Zeile, eigene Seiten für Koppeln und Annehmen | Ein Tipp ruft an, und man sieht, wer angerufen hat |
| [B](variant-b.png) | große Kacheln, Schritte beim Koppeln, runde Knöpfe beim Annehmen | Wenige Menschen, große Ziele; ein versehentlicher Tipp ruft an |
| [C](variant-c.png) | Liste, alles Weitere in einem Blatt von unten | Zwei Tipps bis zum Anruf, dafür Platz für „Nur mit Ton“ und Umbenennen |

Dunkel: [A](variant-a-dark.png), [B](variant-b-dark.png), [C](variant-c-dark.png). Quelle: [variants.html](variants.html), Variante hinter `#`.

Vorhergesagt war A.
