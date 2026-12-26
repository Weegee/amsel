# Gastseite

**Gebaut ist A**, vom Nutzer gewählt am 2026-12-26: Wer keine Technik kennt, trifft bei jedem Schritt nur eine Entscheidung. Davor steht „Vorschau starten“, damit der Browser erst nach einem Tipp nach der Kamera fragt.

| Einladung | Vorschau | Gespräch | Mehr |
|---|---|---|---|
| ![Einladung](built-start-phone-light.png) | ![Vorschau](built-ready-phone-light.png) | ![Gespräch](built-call-phone-light.png) | ![Mehr](built-details-phone-light.png) |

Anders als im Entwurf: sechs Ziffern statt vier Wörter als Prüfcode, weil sie in jeder Sprache gleich sind, und kein Knopf „Bild und Ton einstellen“, weil es dort nichts einzustellen gibt. Neu rendern und messen: `tests/box.sh offline python3 tools/render-views.py`.

## Die beiden Entwürfe

Ansehen: `a.html?state=call` und `b.html?state=call` (`ready`, `connecting`, `call`, `interrupted`, `blocked`, `ended`, `details`, bei B auch `code`; `&lang=en`).

- **A, ein Knopf je Schritt:** besser für Gäste ohne Technikwissen; Prüfcode, Werte und Einstellungen liegen unter „Mehr“. Aufwand: etwa 1 Sitzung.
- **B, alles sichtbar:** besser für Leute, die Werte und Prüfcode oft brauchen; dafür sechs Knöpfe im Gespräch. Aufwand: etwa 1 Sitzung.

### A

| Start | Verbinden | Gespräch | Unterbrochen |
|---|---|---|---|
| ![A Start](a-ready-phone-light.png) | ![A Verbinden](a-connecting-phone-light.png) | ![A Gespräch](a-call-phone-light.png) | ![A Unterbrochen](a-interrupted-phone-light.png) |

| Gesperrt | Beendet | Mehr |
|---|---|---|
| ![A Gesperrt](a-blocked-phone-light.png) | ![A Beendet](a-ended-phone-light.png) | ![A Mehr](a-details-phone-light.png) |

### B

| Start | Verbinden | Gespräch | Unterbrochen |
|---|---|---|---|
| ![B Start](b-ready-phone-light.png) | ![B Verbinden](b-connecting-phone-light.png) | ![B Gespräch](b-call-phone-light.png) | ![B Unterbrochen](b-interrupted-phone-light.png) |

| Gesperrt | Beendet | Werte | Prüfcode |
|---|---|---|---|
| ![B Gesperrt](b-blocked-phone-light.png) | ![B Beendet](b-ended-phone-light.png) | ![B Werte](b-details-phone-light.png) | ![B Prüfcode](b-code-phone-light.png) |
