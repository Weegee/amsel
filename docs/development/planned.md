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

## Web-App für das iPhone

Eine eigene iPhone-App ist vorerst ausgeschlossen: Ohne bezahltes Entwicklerkonto läuft ihre Signatur nach sieben Tagen ab, und Updates brauchen einen Tipp.

- Nutzen: Amsel liegt auf dem Startbildschirm, startet ohne Adresszeile und fühlt sich an wie eine App.
- Weg: Manifest, Symbole, Start ohne Netz, Feld „Link einfügen“, Kamera und Mikrofon nach dem Entsperren neu holen.
- Aufwand: M.
- Stand 2026-12-28: gebaut, auf keinem iPhone geprüft (Schritt 4 der [Prüfliste](call-test.md)).
- Offen: Läuft der Ton bei gesperrtem Bildschirm weiter? Links aus Messengern öffnen in Safari statt in der Web-App.

### Kontakte und Anruf per Mitteilung

1. Erledigt: Mitteilung verschlüsseln und die Anfrage an den Push-Dienst bauen (`core/src/ring.rs`, `core/src/push.rs`), anzeigen und öffnen (`web/sw.js`). [Aufbau](post-quantum.md#anruf-per-mitteilung).
2. Erledigt: Kontaktliste C, Hinzufügen A und eingehender Anruf B sind gebaut ([Bilder](views/contacts/README.md)), gegen die [Schnittstelle](#schnittstelle-zwischen-ansichten-und-kontakten) unten.
3. Erledigt: Koppeln über eine gewöhnliche Amsel-Verbindung (`core/src/pair.rs`, `meet` in `web/index.html`). Der Rechner zeigt einen Link als QR-Code, die Web-App scannt ihn mit einem eigenen Leser (`readCode`) oder nimmt ihn eingefügt. [Ablauf](post-quantum.md#koppeln).
4. Erledigt im Terminal: `amsel contact` und `amsel call NAME` (`src/contactcmd.rs`), Schlüssel im Schlüsselbund. Kontakte erreichen den Rechner, solange Amsel auf einen Gast wartet, mit Fenster oder ohne. Kontakte und Code stehen seit 2026-12-31 auch im Fenster ([Varianten](views/pc-contacts/README.md), der Nutzer wählt vor dem Release). Offen: dauerhaft warten im Hintergrund. Die Android-App hat seit 2026-12-30 Kontakte ([android.md](android.md)); am echten iPhone nicht geprüft.
5. Web-App: Liste und `navigator.storage.persist()` sind erledigt. Sichern und Wiederherstellen als verschlüsselte Datei ist gebaut (`docs/contacts.md`, Bilder in `views/contacts-backup/`). Offen: die Wahl des Aufbaus und der Versuch am echten iPhone.
6. Versuch gegen ein echtes iPhone: Erlaubnis für Mitteilungen, Kamera, Zustellung, Rückruf.

Noch offen im Betrieb:

- Der Rechner bekommt eine andere Adresse: Das Telefon übernimmt sie aus der nächsten Mitteilung (`moved` in `web/sw.js`), sofern der Anruf auf dem Port der Kontakte läuft, also nicht neben einem zweiten oder mit `--port`. Bis dahin fällt die Richtung Telefon zum Rechner aus.
- Das Telefon entfernt einen von mehreren Kontakten: Dessen Rechner kann weiter Mitteilungen auslösen, aber keinen lesbaren Anruf. Erst mit dem letzten Kontakt endet das Abonnement.

Schnittstelle zum Senden (`src/post.rs`), für Schritt 4:

- Das Programm sperrt sich TCP. Senden tut ein eigener Prozess, `amsel post`, der nur für das Programm selbst da ist.
- `Post::start()` startet ihn, **bevor** `sandbox::files` und `sandbox::calls` greifen; danach kann das Programm nichts mehr starten.
- `Post::send(&push::Request)` gibt `Sent` zurück: `Taken` (angenommen), `Gone` (Adresse gilt nicht mehr, Kontakt neu koppeln), `Refused` (abgelehnt), `Silent` (nicht erreicht, ein zweiter Versuch kann gelingen). Der Aufruf wartet, also nicht im Faden der Oberfläche.
- Über die Pipes geht je Anfrage eine Zeile JSON hin (`host`, `path`, `headers`, `body` als Zahlen) und eine Zeile mit dem Ergebnis zurück. Vorweg meldet der Prozess `ready`.
- Er glaubt dem Programm nicht: nur die drei Dienste, nur die Kopfzeilen aus `push.rs`, höchstens 4096 Byte.
- Gesperrt ist er auf lesende Systemdateien, TCP nur zu den Ports 443 und 53, UDP nur zu Port 53 (Namensauflösung) und dieselben verbotenen Systemaufrufe wie das Programm. UDP sperrt erst Linux 7.2 (Landlock V10); auf älteren Kerneln bleibt es offen, TCP vor 6.7 ebenso. Landlock kennt keine Rechnernamen: die Liste der Dienste prüft der Prozess selbst.
- Ohne Stellvertreter (`HTTPS_PROXY` wird nicht gelesen).

#### Schnittstelle zwischen Ansichten und Kontakten

Die Ansichten in `web/index.html` kennen nur `book`: vom Startbildschirm aus das Objekt von `keepContacts`, in Tests `window.amselContacts`. Im gewöhnlichen Browser fehlt es, und die Seite zeigt keine Kontaktliste. Ein Anruf per Mitteilung zeigt auch dann die neue Seite mit „Annehmen“ und „Nicht jetzt“; „Annehmen“ tritt ohne Vorschau und Einführung bei.

| Aufruf | Ergebnis |
|---|---|
| `list()` | `[{ id, name, last }]`; `last` ist `null` oder `{ time, incoming }`, die Zeit in Sekunden seit 1970 |
| `link(id)` | der Teil nach `#` eines Links, der den Rechner dieses Kontakts erreicht |
| `add(text)` | koppelt mit dem gescannten oder eingefügten Text; lehnt mit `Error('old')`, `Error('muted')` (keine Mitteilungen erlaubt), `Error('silent')` (keine Antwort) oder einem anderen Fehler ab |
| `prepare()` | fragt nach Mitteilungen; gleich beim Tippen auf „Kontakt hinzufügen“, sonst lehnt Safari ab. Darf fehlen |
| `scan(video, signal)` | der Text des Codes im Bild; wartet, bis einer da ist, `signal` bricht ab |
| `rename(id, name)`, `remove(id)` | ändern die Liste |

Alle Aufrufe geben ein Promise zurück. Die Seite holt die Liste nach jeder Änderung neu. Ein Anruf per Mitteilung braucht das Objekt nicht: Den Namen liefert der Service Worker.

Erst nach dem Umzug der Gastseite nach `https://amsel-app.github.io/` nutzen (eigene Organisation, seit 2026-12-29): Seiten desselben Kontos bei github.io teilen sich den Speicher und damit die Schlüssel der Kontakte.

## Eigene App für Android

- Nutzen: Du rufst vom Telefon aus an und nimmst dort an, mit wenig Akkuverbrauch.
- Weg: native App auf dem gemeinsamen Rust-Kern; Kamera, Kodierer und Ton direkt über Android, Kotlin für Oberfläche, Rechte und Anrufdienst.
- Vorgabe: so schlank und schnell wie möglich. Größe, Startzeit, Prozessorzeit, Akku und Verzögerung werden gemessen.
- Aufwand: L. Der Kern ist getrennt und übersetzt für Android ([core.md](core.md)); die Schritte stehen in [android.md](android.md).
- Offen: Zielwerte und das Aussehen der App.

## Fenster ohne GTK

Gebaut am 2026-12-28: ein eigenes Wayland-Fenster mit allen Ansichten ([window.md](window.md)). Vergleich und Begründung stehen in [konzept.md](konzept.md#fenster), die Werte in [measurements.md](measurements.md#fenster-wayland-slint-und-gtk).

- Nutzen: weniger Speicher und Abhängigkeiten. Weniger Prozessorzeit hat die Messung auf AMD nicht gezeigt.
- Weg:
  1. Erledigt. Versuch: nur die Anrufansicht, einmal als eigenes Wayland-Fenster und einmal mit Slint.
  2. Erledigt für AMD, der Laptop mit Intel fehlt. Beide im selben Anruf gegen das GTK-Fenster messen, auf einem Laptop mit Intel und auf einem Rechner mit AMD: Prozessorzeit von Amsel und Compositor, Speicher, Aufwachvorgänge, Watt, Verzögerung, dazu die Zeilen eigenen Codes und die Zahl der Abhängigkeiten.
  3. Erledigt: das eigene Fenster gewinnt. Liegen beide in der Streuung, gewinnt der Weg mit weniger eigenem Code. Sonst gewinnt der sparsamere.
  4. Erledigt: alle Ansichten übertragen, GTK und `gtk4paintablesink` entfernt.
- Muss bleiben: Aussehen, Bedienung per Tastatur, hell und dunkel, 200 % Schriftgröße, die Rechte-Sperren und alle Prüfungen aus `tests/window.py`.
- Aufwand: Umbau L.
- Offen: Messung auf einem Laptop mit Intel und unter KWin; die Farben des Gastbilds weichen unter Sway ab ([window.md](window.md#offen)).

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

Gebaut ist die Kette aus Router, eigenen Vermittlern, öffentlichem STUN-Server und Treffpunkt, siehe [relays.md](relays.md).

- Offen: Treffpunkt mit den echten Relays und mit VPN am Gerät.
- Offen: Probe an echten Routern, im Mobilfunk, mit einem iPhone und mit einem Konto bei Cloudflare.
- Offen: Es läuft noch kein eigener Vermittler. Einen Server mietet nur der Nutzer.
- Idee ganz ohne Dienst, auch ohne Treffpunkt: Der Gast schickt einen kurzen Code zurück, dann kennen beide Seiten ihre Adressen. Das bringt übliche Heimrouter zusammen, kostet aber einen Schritt mehr.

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
3. Fenster ohne GTK, vor jeder neuen Ansicht im Fenster; sonst wird sie zweimal gebaut. Gebaut am 2026-12-28, die Ansichten für Störungen ([troubles.md](troubles.md)) am 2026-12-29.
4. Sprachkette, Klingelton und „Es klingelt“, Kontakte, Verschieben.
5. Abschluss-Audit über Android-App, Web-App und Linux-Programm: Leistung, Auslastung, Bild und Ton, Bedienung, Verschlüsselung.

Quantensicherer Transport am iPhone kommt von selbst dazu, sobald Safari ihn anbietet ([post-quantum.md](post-quantum.md)).
