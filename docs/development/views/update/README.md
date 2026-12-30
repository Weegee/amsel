# Update notice of the Android app

Picked on 2026-12-30: **B**, a bar at the bottom. The settings keep a part of their own for updates.

B had one weak point: with large text the bar could cover buttons. So it sits below the page, not over it, takes at most half of the height and scrolls beyond that (`Notice.kt`). `tests/app_update.py` tries this at 320 dp, 200 % text and with the keyboard open.

- `variant-a.png`: a card on top of the start page
- `variant-b.png`: a bar at the bottom, picked
- `variant-c.png`: one line below the buttons
- `compare.png`: the three start pages side by side
- `built.png`, `built-cramped.png`: as built, taken in the emulator
- `render.py`: renders the variants
