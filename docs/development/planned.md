# Geplant, nicht gebaut

Stand 2026-12-26.

**Ergebnis:** Zuerst Sprachkette und Klingelton, weil beides ohne Server geht. Alles mit Vermittler, Kontakten und Verschieben braucht einen Dienst, der Nachrichten weitergibt.

Aufwand: S bis eine Sitzung, M zwei bis drei, L mehr. Die Schätzungen sind nicht gemessen.

## Klingelton und „Es klingelt“

Gebaut ist das Annehmen: Das Fenster fragt, vorher geht nichts hinaus.

- Nutzen: Du hörst, dass jemand wartet, und dein Gast sieht, dass noch niemand angenommen hat.
- Weg: Das Programm spielt einen Klingelton. Die Gastseite zeigt „Es klingelt“, bis das erste Bild kommt.
- Aufwand: S.
- Offen: Wie lange klingelt es?

## Sprachkette

- Nutzen: Anrufe ohne Kopfhörer, weniger Störgeräusche.
- Weg: Echounterdrückung und Entrauschen an der Naht `src/speech.rs`.
- Aufwand: M.

## Eigene App für Android

- Nutzen: Du rufst vom Telefon aus an und nimmst dort an, mit wenig Akkuverbrauch.
- Weg: native App auf dem gemeinsamen Rust-Kern; Kamera, Kodierer und Ton direkt über Android, Kotlin für Oberfläche, Rechte und Anrufdienst.
- Vorgabe: so schlank und schnell wie möglich. Größe, Startzeit, Prozessorzeit, Akku und Verzögerung werden gemessen.
- Aufwand: L. Zuerst den Kern vom Linux-Programm trennen und für Android übersetzen.
- Offen: Zielwerte und das Aussehen der App.

## Linux-Programm sparsamer machen

Gebaut ist das native Rust-Programm mit Fenster.

- Nutzen: weniger Prozessorzeit und Akku im Gespräch, bessere Bedienung.
- Weg: Bilder von der Kamera bis zur Anzeige im Grafikspeicher halten, seltener aufwachen, jede Änderung vorher und nachher messen.
- Aufwand: M.

## Klingeln auf den eigenen Geräten

- Nutzen: Ein Anruf erreicht dich auf Telefon und Rechnern, auch wenn kein Terminal offen ist.
- Weg Android ohne Google: die eigene App, geweckt über UnifiedPush oder eine eigene Verbindung, dazu eine Vollbild-Mitteilung mit Annehmen und Ablehnen. Ab Android 14 kann die Vollbild-Erlaubnis fehlen, dann bleibt eine Kurzmitteilung.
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

## Einstellungen im Gespräch, Gruppen

- Weitere Einstellungen zu Bild und Ton im Gespräch (heute: Geräte): M.
- Gruppenanrufe: irgendwann, ausdrücklich nicht jetzt.

## Widerspruch

„Kontakt antippen, es klingelt“ und „ohne App, ohne Konto, nur ein Link“ gehen nicht zusammen. Das betrifft das iPhone und Gäste im Browser; für Android und Linux gibt es eigene Programme.
Ein bloßer Link klingelt nirgends. Wer angerufen werden soll, braucht Amsel oder eine Seite auf dem Startbildschirm mit Web-Push, also einen Mitteilungsdienst. Am iPhone geht Web-Push ab iOS 16.4 nur für Seiten auf dem Startbildschirm ([WebKit, 2023](https://webkit.org/blog/13878/web-push-for-web-apps-on-ios-and-ipados/); nicht auf einem Gerät geprüft).
Sonst geht der Link über einen Messenger, und dort klingelt die Nachricht.

## Vorschlag zur Reihenfolge

1. Sprachkette.
2. Klingelton und „Es klingelt“.
3. Quantensicherer Transport, sobald str0m dimpl 0.10 nutzt ([post-quantum.md](post-quantum.md)).
4. Linux-Programm sparsamer machen, dabei den Kern abtrennen.
5. Vermittler, dann Android-App, dann Kontakte, dann Verschieben.
