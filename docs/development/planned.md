# Geplant, nicht gebaut

Stand 2026-12-28.

**Ergebnis:** Zuerst Sprachkette und Klingelton, weil beides ohne Server geht. Der eigene Vermittler ist gebaut, läuft aber noch nirgends. Kontakte und Verschieben brauchen einen Dienst, der Nachrichten weitergibt.

Aufwand: S bis eine Sitzung, M zwei bis drei, L mehr. Die Schätzungen sind nicht gemessen.

## Klingelton und „Es klingelt“

Gebaut ist das Annehmen: Das Fenster fragt, vorher geht nichts hinaus.

- Nutzen: Du hörst, dass jemand wartet, und dein Gast sieht, dass noch niemand angenommen hat.
- Weg: Das Programm spielt einen Klingelton. Die Gastseite zeigt „Es klingelt“, bis das erste Bild kommt.
- Aufwand: S.
- Offen: Wie lange klingelt es?

## Sprachkette

- Nutzen: Anrufe ohne Kopfhörer, weniger Störgeräusche.
- Weg: Echounterdrückung und Entrauschen an der Naht `core/src/speech.rs`.
- Aufwand: M.

## Web-App für das iPhone

Eine eigene iPhone-App ist vorerst ausgeschlossen: Ohne bezahltes Entwicklerkonto läuft ihre Signatur nach sieben Tagen ab, und Updates brauchen einen Tipp.

- Nutzen: Amsel liegt auf dem Startbildschirm, startet ohne Adresszeile und fühlt sich an wie eine App.
- Weg: Manifest, Symbole, Start ohne Netz, Feld „Link einfügen“, Kamera und Mikrofon nach dem Entsperren neu holen.
- Aufwand: M.
- Offen: Läuft der Ton bei gesperrtem Bildschirm weiter? Links aus Messengern öffnen in Safari statt in der Web-App.

## Eigene App für Android

- Nutzen: Du rufst vom Telefon aus an und nimmst dort an, mit wenig Akkuverbrauch.
- Weg: native App auf dem gemeinsamen Rust-Kern; Kamera, Kodierer und Ton direkt über Android, Kotlin für Oberfläche, Rechte und Anrufdienst.
- Vorgabe: so schlank und schnell wie möglich. Größe, Startzeit, Prozessorzeit, Akku und Verzögerung werden gemessen.
- Aufwand: L. Der Kern ist getrennt und übersetzt für Android ([core.md](core.md)); die Schritte stehen in [android.md](android.md).
- Offen: Zielwerte und das Aussehen der App.

## Fenster ohne GTK

Gebaut ist das Fenster mit GTK 4. Es wird ersetzt; Vergleich und Begründung stehen in [konzept.md](konzept.md#fenster).

- Nutzen: weniger Prozessorzeit und Speicher, weniger Abhängigkeiten.
- Weg:
  1. Versuch: nur die Anrufansicht, einmal als eigenes Wayland-Fenster und einmal mit Slint.
  2. Beide im selben Anruf gegen das GTK-Fenster messen, auf luna und auf einem Rechner mit AMD: Prozessorzeit von Amsel und Compositor, Speicher, Aufwachvorgänge, Watt, Verzögerung, dazu die Zeilen eigenen Codes und die Zahl der Abhängigkeiten.
  3. Liegen beide in der Streuung, gewinnt der Weg mit weniger eigenem Code. Sonst gewinnt der sparsamere.
  4. Alle Ansichten übertragen, dann GTK und `gtk4paintablesink` entfernen.
- Muss bleiben: Aussehen, Bedienung per Tastatur, hell und dunkel, 200 % Schriftgröße, die Rechte-Sperren und alle Prüfungen aus `tests/window.py`.
- Aufwand: Versuch M, Umbau L.
- Offen: Ein eigenes Fenster braucht eigene Lösungen für Menü, Fokus und gebrochene Skalierung.

## Linux-Programm sparsamer machen

- Nutzen: weniger Prozessorzeit und Akku im Gespräch, bessere Bedienung.
- Weg: Kamerabilder in der Grafikeinheit wandeln und bis zum Kodierer im Grafikspeicher halten, seltener aufwachen, jede Änderung vorher und nachher messen.
- Aufwand: M.

## Klingeln auf den eigenen Geräten

- Nutzen: Ein Anruf erreicht dich auf Telefon und Rechnern, auch wenn kein Terminal offen ist.
- Weg Android ohne Google: die eigene App, geweckt über UnifiedPush oder eine eigene Verbindung, dazu eine Vollbild-Mitteilung mit Annehmen und Ablehnen. Ab Android 14 kann die Vollbild-Erlaubnis fehlen, dann bleibt eine Kurzmitteilung.
- Weg KDE: ein Dienst spielt den Klingelton selbst und zeigt Annehmen und Ablehnen in der Mitteilung.
- Weg iPhone ohne App: höchstens eine Mitteilung per Web-Push über Apples Dienst, ohne Garantie für die Zustellung.
- Aufwand: L. Android-App, Hintergrunddienst und ein Weg, der die Geräte erreicht.
- Stand der Belege: nur teilweise belegt, nicht auf Geräten geprüft. Quellen: [UnifiedPush für Android](https://unifiedpush.org/developers/spec/android/), [Vollbild-Grenzen in Android](https://source.android.com/docs/core/permissions/fsi-limits), [Mitteilungs-Portal](https://raw.githubusercontent.com/flatpak/xdg-desktop-portal/HEAD/data/org.freedesktop.portal.Notification.xml), [Apple zu Web-Push](https://developer.apple.com/documentation/usernotifications/sending-web-push-notifications-in-web-apps-and-browsers).

## Wege von außen

Gebaut sind PCP, UPnP und der eigene Vermittler `amsel-relay`, siehe [outside.md](../de/outside.md). `tests/outside.py` ruft mit Chromium durch nachgebaute Router und Firewalls an.

- Offen: Es läuft noch kein Vermittler. Ein Server mit öffentlicher Adresse kostet Geld, den mietet nur der Nutzer. Danach kommt sein Name als Vorgabe ins Programm.
- Offen: Probe an echten Routern, im Mobilfunk und mit einem iPhone.
- Offen: Hinweis im Fenster, wenn weder Router noch Vermittler helfen; heute steht er nur im Terminal.
- Grenze: Netze, die jeder Verbindung einen anderen Port geben, bräuchten eine Weiterleitung für Bild und Ton (TURN). Die gibt es nur auf Entscheidung des Nutzers.
- Fremde öffentliche Vermittler sind nicht nötig und nicht geplant.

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

## Reihenfolge

Vom Nutzer festgelegt, 2026-12-27.

1. Web-App für das iPhone: zuerst alles, was ohne Server geht, dann die Prüfung auf einem echten iPhone.
2. Gemeinsamer Kern in Rust, danach die App für Android.
3. Fenster ohne GTK, vor jeder neuen Ansicht im Fenster; sonst wird sie zweimal gebaut. Version 0.6.0 mit den Ansichten für Störungen wartet darauf.
4. Sprachkette, Klingelton und „Es klingelt“, Kontakte, Verschieben.
5. Abschluss-Audit über Android-App, Web-App und Linux-Programm: Leistung, Auslastung, Bild und Ton, Bedienung, Verschlüsselung.

Quantensicherer Transport kommt dazu, sobald str0m dimpl 0.10 nutzt ([post-quantum.md](post-quantum.md)).
