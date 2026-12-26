# Direktanrufe per Link: Konzept

Stand 2026-12-26. Das Projekt heißt Amsel, nach dem Singvogel.

**Ergebnis:** Dein Vorhaben ist machbar. Bild und Ton laufen direkt zwischen den beiden Geräten, dein Programm ist auf beiden Seiten nativ. Ganz ohne fremde Hilfe klappt der Verbindungsaufbau aber nur, wenn dein Gerät zu Hause von außen erreichbar ist. Unterwegs braucht es für etwa eine Sekunde einen Vermittler, der nur verschlüsselte Verbindungsdaten weiterreicht.

Wer angreifen könnte und was davor schützt, steht in [security.md](security.md).

## So läuft ein Anruf

1. Du tippst auf „Link erzeugen“ und schickst ihn mit einem beliebigen Messenger.
2. Die andere Person öffnet ihn im Browser, auch in Safari auf dem iPhone, und tippt auf „Beitreten“. Sie braucht kein Konto und am iPhone keine App. Für Android und Linux gibt es eigene Programme, Android ist geplant.
3. Dein Gerät klingelt, du nimmst an, der Anruf läuft direkt.

Hinter dem Link muss eine kleine, feste Webseite liegen, weil Browser Kamera und Mikrofon nur auf sicheren Seiten freigeben. Der Schlüssel steht im Teil des Links, den der Browser nicht an die Seite sendet.

## Drei Wege

| Weg | Fremde Technik | Klappt |
|---|---|---|
| **1. Direkt, sonst kurz vermittelt** (Vorschlag) | feste Seite, winziger Vermittler | zu Hause und meist unterwegs; geschätzt einer von fünf Anrufen kommt nicht zustande |
| 2. Streng ohne Vermittler | nur die feste Seite | nur zu Hause mit offenem Port, und meist nur, wenn beide IPv6 haben |
| 3. Fertiges Webprogramm (Chitchatter) | fremde Vermittler | sofort nutzbar, aber im Browser statt nativ |

Weg 1 enthält Weg 2: Das Programm versucht es zuerst ganz ohne Vermittler. Die Lücke bei schwierigen Netzen schließt nur eine Weiterleitung, die den verschlüsselten Anruf durchreicht. Die lasse ich weg, solange du sie nicht willst.

## Technik

- **Ziel für beide Programme:** hohe Leistung, wenig Prozessorzeit, Speicher und Akku, gute Bedienung. Ob etwas schneller oder sparsamer ist, entscheidet eine Messung.
- **Linux:** eigenes natives Programm in Rust, ohne Browser. Kamera über PipeWire, Kodierung in der Grafikeinheit (VA-API), Anzeige ohne Umkopieren.
- **Android:** eigene native App, so schlank wie möglich: derselbe Rust-Kern für die Verbindung, dazu Androids Kamera, Hardware-Kodierer und Echounterdrückung direkt. Kotlin bleibt auf Oberfläche, Rechte und Anrufdienst beschränkt.
- **iPhone:** keine App, Gäste kommen über Safari.
- **Bild:** H.264 in Hardware als sichere Grundlage, AV1 oder HEVC, wo beide Geräte es in Hardware können. Start mit 540p bis 720p bei 400 bis 1.500 kbit/s, das sind je Richtung 0,2 bis 0,7 GB in der Stunde.
- **Ton:** Opus mit 16 bis 20 kbit/s.
- **Wechsel zwischen Handy und PC:** Das zweite Gerät tritt kurz dazu, dann legt das erste auf.

## Fenster

Stand 2026-12-26. Das Fenster ist GTK 4 (gtk4-rs) und zeigt das Bild des Gastes mit `gtk4paintablesink` in `GtkGraphicsOffload`: Ein dmabuf aus der VA-API-Dekodierung kann so ohne Umkopieren an den Compositor gehen. Das GStreamer-Element und die Bindungen werden gepflegt, das Programm bleibt klein, und unter Plasma übernimmt GTK Breeze und Hell/Dunkel. Verworfen: Qt 6 mit `qml6glsink` (ein zusätzlicher GL-Durchgang, geteilter GL-Kontext, schwächere Rust-Bindungen) und reines Wayland mit GL (Knöpfe, Menüs und Tastatur alles von Hand). Der Kern des Anrufs (`src/call.rs`) kennt das Fenster nicht: Er nimmt Befehle an und meldet Ereignisse, die spätere Android-App nutzt ihn ebenso. Der Ton läuft über die PipeWire-Bibliothek, 48 kHz mono in Blöcken von 10 ms; `src/speech.rs` ist die Naht für Echounterdrückung und Entrauschen.

## Was noch niemand gezeigt hat

- Weg 2 ist mit Bild und Ton am Rechner belegt, siehe `report.md`; ein echtes iPhone fehlt noch.
- Ob nativ weniger Strom braucht als der Browser, hat für deine Geräte niemand gemessen.
- Ob ein Anruf in Safari weiterläuft, wenn das iPhone gesperrt wird, ist offen.

## Nächster Schritt

Das Fenster steht. Als Nächstes prüfst du es mit Laptop und iPhone. Danach lohnen sich Sprachkette, Android und Klingeln.

Belege: Ordner `evidence/`
