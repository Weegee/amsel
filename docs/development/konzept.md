# Direktanrufe per Link: Konzept

Stand 2026-12-27. Das Projekt heißt Amsel, nach dem Singvogel.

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
- **iPhone:** keine native App. Gäste kommen über Safari, eine Web-App für den Startbildschirm ist geplant.
- **Bild:** H.264 in Hardware als sichere Grundlage, AV1 oder HEVC, wo beide Geräte es in Hardware können. Start mit 540p bis 720p bei 400 bis 1.500 kbit/s, das sind je Richtung 0,2 bis 0,7 GB in der Stunde.
- **Ton:** Opus mit 64 kbit/s, bei engem Netz 24, siehe [speech.md](speech.md).
- **Wechsel zwischen Handy und PC:** Das zweite Gerät tritt kurz dazu, dann legt das erste auf.

## Fenster

Stand 2026-12-27. **Entscheidung des Nutzers:** Amsel baut nicht auf GTK auf. Das GTK-Fenster aus 0.5.0 bleibt, bis der Ersatz steht.

**Gewählt am 2026-12-28 nach [Messung](measurements.md#fenster-wayland-slint-und-gtk):** ein eigenes, dünnes Wayland-Fenster ohne Oberflächen-Bibliothek. Amsel zeichnet das Bild des Gastes nie selbst:

- **Bild:** Das dekodierte Bild bleibt im Grafikspeicher und geht auf einer eigenen Ebene (Subsurface) an den Compositor. Er wandelt und skaliert es, bei passender Hardware direkt in der Bildschirmausgabe. `waylandsink` aus GStreamer kann in ein fremdes Fenster zeichnen und nimmt dmabuf an.
- **Knöpfe und Texte:** eigene, durchsichtige Ebene darüber. Amsel zeichnet sie neu, wenn sich dort etwas ändert, nicht mit jedem Bild. Sind sie ausgeblendet, zeichnet Amsel nichts.
- **Bausteine:** `smithay-client-toolkit` für Fenster, Eingabe und Zwischenablage, dazu je eine kleine Bibliothek für Flächen und für Text. Texteingabe gibt es in Amsel nicht, das hält den eigenen Code klein.
- **Aussehen:** wie gewählt, siehe [views/window](views/window/README.md).

Eine vollständig von der GPU gezeichnete Oberfläche ist nicht von selbst sparsamer: Sie hält dauernd einen Grafikkontext und setzt das Bild ein zweites Mal zusammen, bevor der Compositor es noch einmal tut (abgeleitet). Ob GPU oder Prozessor die Knöpfe zeichnet, entscheidet die Messung.

| Weg | Dafür | Dagegen | Urteil |
|---|---|---|---|
| **Eigenes Wayland-Fenster** | kein zweiter Bilddurchgang, wenigste Abhängigkeiten | Knöpfe, Menü, Fokus und Schriftgröße selbst bauen | gewählt |
| Slint | Oberfläche in wenig Code, zeichnet auf GPU oder Prozessor, GPL-3.0 | viele Abhängigkeiten, mehr Speicher (gemessen) | Rückfall |
| Qt Quick | passt zu Plasma | QML-Laufzeit und zweite Sprache neben Rust, eigener Bilddurchgang (abgeleitet) | nur, wenn beide scheitern |
| egui | reines Rust, im Vergleich weniger Prozessorzeit als Slint | mehr Speicher als Slint, zeichnet bei jeder Änderung das ganze Fenster über die GPU neu | zurückgestellt |
| iced | reines Rust | brauchte im Vergleich fast einen ganzen Kern | verworfen |

Was zu erwarten ist:

- Im ersten echten Anruf auf luna entfielen 24 % der Prozessorzeit von Amsel auf das GTK-Fenster, bei vollen 30 Bildern 18 % (gemessen). Mehr ist in Amsel selbst durch ein anderes Fenster nicht zu holen. Bei vollen 30 Bildern ist die Kamerawandlung mit 33 % der größere Posten.
- Auf luna setzt der Compositor das Bild weiter mit der GPU zusammen: KWin hat die eigenen Bildebenen für Intel am 2026-11-27 wieder abgeschaltet, und die Grafikeinheit von luna kann das Bildformat dort nicht (abgeleitet). Auf AMD ist mehr möglich.
- Auf AMD unter Sway spart der Wechsel Speicher, aber keine Prozessorzeit ([Messung](measurements.md#fenster-wayland-slint-und-gtk)). Auf dem Intel-Laptop und unter KWin hat das niemand gemessen.

Quellen, abgerufen 2026-12-27: [waylandsink](https://gstreamer.freedesktop.org/documentation/waylandsink/index.html), [KWin zu Bildebenen](https://zamundaaa.github.io/wayland/2025/10/23/more-kms-offloading.html), [KWin schaltet sie für Intel ab](https://bugs.kde.org/show_bug.cgi?id=523237), [mpv `dmabuf-wayland`, derselbe Weg](https://github.com/mpv-player/mpv/blob/master/DOCS/man/vo.rst), [Zeichner von Slint](https://docs.slint.dev/latest/docs/slint/guide/backends-and-renderers/backends_and_renderers/), [Vergleich von Slint, egui und iced](https://github.com/LuisAyuso/uibench) (eine Testanwendung, ein Rechner, ohne Video).

Der Kern des Anrufs (`core/src/call.rs`) kennt das Fenster nicht: Er nimmt Befehle an und meldet Ereignisse. Deshalb lässt sich das Fenster tauschen, ohne den Anruf zu ändern; die spätere Android-App nutzt den Kern ebenso, siehe [core.md](core.md). Der Ton läuft über die PipeWire-Bibliothek, 48 kHz mono in Blöcken von 10 ms; `core/src/speech.rs` entfernt Echo und Rauschen, siehe [speech.md](speech.md).

## Was noch niemand gezeigt hat

- Weg 2 ist mit Bild und Ton am Rechner belegt, siehe `report.md`. Mit einem echten iPhone lief am 2026-12-26 ein Anruf von rund 20 Minuten; die Prüfliste `call-test.md` ist noch offen.
- Ob nativ weniger Strom braucht als der Browser, hat für deine Geräte niemand gemessen.
- Ob ein Anruf in Safari weiterläuft, wenn das iPhone gesperrt wird, ist offen.

## Nächster Schritt

Das Fenster steht. Als Nächstes prüfst du es mit Laptop und iPhone. Danach lohnen sich Sprachkette, ein Fenster ohne GTK, Android und Klingeln.

Belege: Ordner `evidence/`
