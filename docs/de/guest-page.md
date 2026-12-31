[English](../guest-page.md) | Deutsch

# Eine eigene Gastseite benutzen

Deine Links öffnen <https://amsel-app.github.io/>, solange du keine andere Seite nennst. Das hier brauchst du nur, wenn du die Seite selbst betreiben willst.

## Die Seite ins Netz stellen

Kopiere die Dateien aus `web/` (ohne die Ordner `mlkem/` und `moved/`) auf einen beliebigen Webspeicher mit https. Nimm sie aus derselben Version wie dein Amsel und kopiere sie nach jedem Update neu.

## Am Rechner

Während das Fenster auf deinen Gast wartet, klick links auf „Einstellungen“, dann auf „Gastseite“. Trag die Adresse ein und klick auf „Speichern“. Der Link ändert sich sofort; kopiere ihn erneut, wenn du den alten schon geschickt hast. „Vorgabe wiederherstellen“ und „Speichern“ führen zur Seite oben zurück. Die Zeile fehlt beim Anruf eines Kontakts und wenn `--page` oder `AMSEL_PAGE` die Seite nennt.

Oder trag in `~/.config/amsel/amsel.conf` ein:

```ini
[call]
page=https://example.org/amsel/
```

Für einen einzelnen Anruf nimmst du `amsel call --page=URL`. Die Variable `AMSEL_PAGE` gilt für eine Shell. `--page` hat Vorrang vor `AMSEL_PAGE`, diese vor der Datei.

## Am Handy

1. Tippe auf der Startseite auf das Zahnrad, „Einstellungen“. Im Anruf findest du sie unter „Mehr“.
2. Tippe auf „Gastseite“ und trag die Adresse ein.
3. Tippe auf „Speichern“.

„Vorgabe wiederherstellen“ führt zur Seite oben zurück.

Ein Tippen auf einen Link zu deiner eigenen Seite öffnet die App nicht. Tippe auf der Startseite auf „Link einfügen“ oder teile ihn an Amsel.
