# Fenster: Gastseite vor dem Anruf ändern

**Steckbrief** (2026-12-30)

- Wer: wer eine eigene Kopie der Gastseite betreibt; selten, meist einmal.
- Wofür: die Seite ändern, die der Link öffnet, solange das Fenster auf den Gast wartet.
- Aufgaben: „eigene Seite eintragen“, „zurück zur Vorgabe“; „Link schicken“ darf nicht leiden.
- Nicht: keine weiteren Einstellungen, nichts während eines Anrufs.
- Wo sie steht: `page=` unter `[call]` in `amsel.conf`.

| Variante | Wette | Bilder |
|---|---|---|
| A: Zeile im Wartebild, klappt zum Feld auf | Man sieht die Seite ohne Klick | `variant-a-light.png`, `variant-a-dark.png` |
| B: dritter Knopf, Blatt darüber (gebaut) | Das Wartebild bleibt ruhig und wird nicht höher | `variant-b-light.png`, `variant-b-dark.png` |
| C: Feld immer sichtbar | Kein Klick bis zum Feld | `variant-c-light.png`, `variant-c-dark.png` |

`compare.png` zeigt alle drei. Vorhergesagte Wahl: B. Gebaut ist B ohne Antwort des Nutzers, wie im Eintrag bm2-k7p verlangt; die Wahl steht noch aus.

Seit 2026-12-30 öffnet das Blatt sich aus „Einstellungen“ in der Seitenleiste statt über einen dritten Knopf im Wartebild (Wahl des PC-Fensters, [look](../look/README.md)); das Blatt ist geblieben, der Weg hat einen Schritt mehr.

## Durchgang

| Aufgabe | Schritte |
|---|---|
| Link schicken | „Copy link“ (1) |
| Eigene Seite eintragen | „Settings“, „Guest page“, Adresse tippen oder einfügen, „Save“ (4) |
| Zurück zur Vorgabe | „Settings“, „Guest page“, „Restore default“, „Save“ (4) |

Die Kaltlesung durch einen Leser ohne Vorwissen steht aus: Beim Bau war das Starten eines zweiten Lesers gesperrt.

Die Bilder von B und `built-*` kommen aus `AMSEL_SHOTS` (Test `the_guest_page_is_changed_before_a_call`), A und C aus einem Wegwerf-Stand desselben Codes.
