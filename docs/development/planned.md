# Geplant, nicht gebaut

Stand 2026-12-26.

**Ergebnis:** Zuerst Klingeln und Annehmen, weil es ohne Server geht. Alles mit Vermittler, Kontakten und Verschieben braucht einen Dienst, der Nachrichten weitergibt.

Aufwand: S bis eine Sitzung, M zwei bis drei, L mehr. Die Schätzungen sind nicht gemessen.

## Klingeln und Annehmen

- Nutzen: Niemand sieht oder hört dich, bevor du annimmst.
- Weg: Der Gast verbindet sich wie heute. Das Programm fragt „Annehmen?“ und startet Bild und Ton erst danach. Die Gastseite zeigt „Es klingelt“.
- Aufwand: M. Verbindung und Medienstart sind zu trennen, dazu Klingelton und Ablehnen.
- Offen: Wie nimmst du ohne Fenster an (Terminal, Benachrichtigung)? Wie lange klingelt es?
- Sicherheit: besser. Ein Fremder mit dem Link sieht nichts ohne deine Zustimmung.

## Klingeln auf den eigenen Geräten

- Nutzen: Ein Anruf erreicht dich auf Telefon und Rechnern, auch wenn kein Terminal offen ist.
- Weg Android ohne Google: eigene App, geweckt über UnifiedPush oder eine eigene Verbindung, dazu eine Vollbild-Mitteilung mit Annehmen und Ablehnen. Ab Android 14 kann die Vollbild-Erlaubnis fehlen, dann bleibt eine Kurzmitteilung.
- Weg KDE: ein Dienst spielt den Klingelton selbst und zeigt Annehmen und Ablehnen in der Mitteilung.
- Weg iPhone ohne App: höchstens eine Mitteilung per Web-Push über Apples Dienst, ohne Garantie für die Zustellung.
- Aufwand: L. Android-App, Hintergrunddienst und ein Weg, der die Geräte erreicht.
- Stand der Belege: nur teilweise belegt, nicht auf Geräten geprüft. Quellen: [UnifiedPush für Android](https://unifiedpush.org/developers/spec/android/), [Vollbild-Grenzen in Android](https://source.android.com/docs/core/permissions/fsi-limits), [Mitteilungs-Portal](https://raw.githubusercontent.com/flatpak/xdg-desktop-portal/HEAD/data/org.freedesktop.portal.Notification.xml), [Apple zu Web-Push](https://developer.apple.com/documentation/usernotifications/sending-web-push-notifications-in-web-apps-and-browsers).

## Dreistufiger Verbindungsaufbau

- Nutzen: Anrufe klappen auch hinter Routern ohne offenen Port.
- Weg: 1. direkt mit den Adressen aus dem Link (bis 3 s), 2. eigener Heimserver (bis 5 s), 3. öffentliche Vermittler, mehrere zugleich. Sie geben nur verschlüsselte Verbindungsdaten weiter; Bild und Ton laufen direkt.
- Aufwand: L. Vermittler, Format im Link, Verschlüsselung der Daten, Tests mit NAT.
- Offen: Welche öffentlichen Vermittler, und zu welchen Bedingungen? Ohne TURN scheitern manche Netze weiter.
- Sicherheit: Ein Vermittler erfährt beide Internetadressen, Zeitpunkt und Größe der Nachrichten, nicht den Inhalt.

## Kontakte mit einem Tipp

- Nutzen: Anrufen ohne Link verschicken.
- Weg: Kontakt ist ein gespeicherter Schlüssel plus Weg zum Klingeln. Quelle: auf dem Telefon die Kontakte von Android, unter Linux eine eigene Liste oder die der Desktopumgebung.
- Aufwand: L. Dauerhafte Schlüssel, Erreichbarkeit im Hintergrund, Android-App.
- Offen: Wie tauschen zwei Menschen beim ersten Mal ihre Schlüssel?
- Sicherheit: schlechter als heute, weil dauerhafte Schlüssel gestohlen werden können.

## Anruf zwischen Telefon und Rechner verschieben

- Nutzen: Am Telefon annehmen, am Schreibtisch weiterreden.
- Weg: Das zweite Gerät bekommt vom ersten eine Einladung und übernimmt; das erste legt auf.
- Aufwand: L. Setzt Kontakte und eigene Geräte voraus.
- Sicherheit: Es entsteht ein Weg, einen Anruf zu übernehmen; er braucht eine Bestätigung am ersten Gerät.

## Vergleichscode, Einstellungen im Gespräch, Gruppen

- Vergleichscode hinter einem Schloss-Symbol: S, siehe [security.md](security.md). Braucht die neue Ansicht.
- Einstellungen zu Bild und Ton im Gespräch: M. Braucht ein Fenster im Programm und die neue Ansicht.
- Gruppenanrufe: irgendwann, ausdrücklich nicht jetzt.

## Widerspruch

„Kontakt antippen, es klingelt“ und „ohne App, ohne Konto, nur ein Link“ gehen nicht zusammen.
Ein bloßer Link klingelt nirgends. Wer angerufen werden soll, braucht Lalia oder eine Seite auf dem Startbildschirm mit Web-Push, also einen Mitteilungsdienst. Am iPhone geht Web-Push ab iOS 16.4 nur für Seiten auf dem Startbildschirm ([WebKit, 2023](https://webkit.org/blog/13878/web-push-for-web-apps-on-ios-and-ipados/); nicht auf einem Gerät geprüft).
Sonst geht der Link über einen Messenger, und dort klingelt die Nachricht.

## Vorschlag zur Reihenfolge

1. Bild anzeigen und Ton abspielen im Programm, mit Mikrofon (ohne das ist kein echtes Gespräch möglich).
2. Quantensichere Verschlüsselung ([post-quantum.md](post-quantum.md)).
3. Klingeln und Annehmen.
4. Vermittler, dann Kontakte, dann Verschieben.
