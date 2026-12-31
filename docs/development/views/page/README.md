# Gastseite: jede Ansicht

Das Gespräch ist gebaut nach der Wahl des Nutzers vom 2026-12-26 (runde Knöpfe auf dem Bild, die nach vier Sekunden verschwinden), alles andere nach der vom 2026-12-30: [Gestaltung](../../design.md). Die Bilder hier stammen aus der echten Seite mit gezeichneten Personen (Name: Zustand, Breite, `-dark` für dunkel). Neu rendern und messen:

```
tests/box.sh offline python3 tools/render-views.py
```

`make check` misst ein zweites Mal mit Noto Sans als Schrift (`tests/noto.sh`): Sie läuft breiter, auf vielen Linux-Desktops ist sie Standard.

| Start | Vorschau | Gespräch | Stumm | Erklärung | Mehr |
|---|---|---|---|---|---|
| ![Start](start-390.png) | ![Vorschau](ready-390.png) | ![Gespräch](call-390.png) | ![Stumm](muted-390.png) | ![Erklärung](explain-390.png) | ![Mehr](details-390.png) |

In der App auf dem Home-Bildschirm:

| Start | Kontakte | Kontakt | Hinzufügen | Einstellungen | Reines Schwarz |
|---|---|---|---|---|---|
| ![Start](home-390.png) | ![Kontakte](contacts-390.png) | ![Kontakt](contact-390.png) | ![Hinzufügen](add-390.png) | ![Einstellungen](settings-390.png) | ![Reines Schwarz](contacts-390-dark.png) |

So sahen die Ansichten vor dem Umbau aus: Commit `d2b1a28`, derselbe Ordner.

## Anders als im Entwurf

- Der Start der App hat keinen rosa Knopf: Einen Link erzeugt nur das Programm, die Gastseite öffnet ihn.
- Kontakte haben unten zusätzlich die Einführung, eine leere Liste zeigt „Kontakt hinzufügen“ als Hauptknopf.
- Statt „Die andere Seite sieht, dass du stumm bist“ steht dort, dass sie dich nicht hört: Das Programm zeigt den Zustand nicht an.
- „Nur Ton“ ist jetzt der Kameraschalter in der Vorschau.
- Die Wahl des Lautsprechers erscheint nur, wo der Browser sie kann.
- Die Messwerte unter „Mehr“ sind eingeklappt.

## Unscharfer Hintergrund

Einmal je Sekunde entsteht eine 48 Pixel breite, unscharfe und dunkle Kopie des Bildes. Zusatzlast: 3 % eines Kerns (26 statt 23 %). Mit einem CSS-Filter waren es 78 %, weil er bei jedem Bild neu gerechnet wird. Gemessen in Chromium ohne Grafikkarte im Container, 390 × 844 bei dreifacher Dichte, 30 Bilder je Sekunde, Median aus acht Läufen zu 10 s. Auf einem Handy nicht gemessen.

Die Zeichen sind Material Symbols Rounded von Google, Apache-Lizenz 2.0.
