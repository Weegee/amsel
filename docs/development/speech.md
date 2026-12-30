# Die Sprachkette

Stand 2026-12-28. Code: `core/src/speech.rs`.

**Ergebnis:** Echo und Hintergrundgeräusche werden aus dem eigenen Mikrofon entfernt, bevor es verschlüsselt wird. Das kostet auf dem Steam Deck rund 7 % eines Kerns und 40 ms.

## Reihenfolge

Das Mikrofon läuft in Blöcken von 10 ms durch, 48 kHz mono:

1. **Hochpass und Echo:** AEC3 aus WebRTC über `sonora`. Vergleichston ist, was der Lautsprecher spielt.
2. **Rauschen:** DeepFilterNet 3 über `dfn3_rs`, die Gewichte stecken im Programm.
3. **Lautstärke:** AGC2 aus WebRTC mit Begrenzer.
4. **Opus:** mono, 20 ms, Komplexität 10, DTX aus, 64 kbit/s. Unter 250 kbit/s geschätzter Bandbreite 24, ab 400 wieder 64.

- „Hintergrundgeräusche entfernen“ schaltet nur Schritt 2 ab.
- **Ausweichen:** Kostet die Kette über zwei Fenster zu je 2 s meistens mehr als 1 ms je Block, übernimmt RNNoise (`nnnoiseless`), danach keine Entfernung. Das gilt bis zum Ende des Anrufs.
- **Fenstertest:** Er setzt `AMSEL_NOISE_TEST`, dann bleibt es bei DeepFilterNet. RNNoise ließe seinen Testton durch.
- **Älteres RNNoise:** `nnnoiseless` 0.5.2 rechnet mit den Gewichten von RNNoise aus der Zeit vor Version 0.2 (April 2024). Messwerte und Hörvergleich gelten nur für dieses Modell. Grund: `nnnoiseless` ist reines Rust und baut ohne Weiteres auch für Android. RNNoise 0.2 ist C und lädt sein Modell erst beim Bauen aus dem Netz; die Bauten hier laufen ohne Netz. Sein Gewinn ist nicht gemessen.
- **Wechsel ohne Knacken:** Die neue Stufe läuft 60 ms ungehört mit, dann blendet die alte aus und die neue ein.
- **Schutz vor Verlust (FEC):** erst ab dem ersten verlorenen Paket, bis 10 s lang keines mehr fehlt. Der Schutz geht von denselben 64 kbit/s ab: Mit und ohne ihn sind die Pakete zusammen gleich groß.
- **Gast im Browser:** Die Seite verlangt Echo-, Rausch- und Lautstärkeregelung des Browsers, dazu 64 kbit/s und FEC. Das Programm filtert den Ton des Gastes nicht noch einmal.

## Die Schwellen von DeepFilterNet

`dfn3_rs` überspringt ab Werk Teile des Netzes in sehr sauberen und sehr verrauschten Blöcken. Das schadet der Stimme: Die Gesamtnote fiel auf 2,35, unter die der verrauschten Aufnahme (2,61). Mit den Schwellen des Originalprogramms (−15, 35, 35) stimmt der Ton mit diesem überein (Korrelation 1,0 über 100 s, `deep-filter` 0.5.6). Nach einem Update von `dfn3_rs` neu messen.

## Gemessen

Steam Deck, Container. Während der Messungen liefen andere Bauten; auf die Noten hat das keinen Einfluss, die Zeiten können dadurch zu hoch sein.

### Rauschen

48 Aufnahmen von zwei Stimmen mit fünf Arten von Geräusch, 2,5 bis 17,5 dB Abstand, zusammen 115 s. Noten von 1 bis 5, von DNSMOS P.835 geschätzt:

| | Stimme | Hintergrund | gesamt | Verzögerung |
|---|---|---|---|---|
| saubere Aufnahme | 3,45 | 4,02 | 3,16 | |
| verrauscht, unbearbeitet | 3,25 | 3,07 | 2,61 | |
| Kette ohne Entfernung | 3,33 | 3,07 | 2,67 | 10 ms |
| Kette mit RNNoise | 3,30 | 3,82 | 2,93 | 20 ms |
| **Kette mit DeepFilterNet 3** | 3,38 | 4,09 | 3,14 | 40 ms |

Ziel waren höchstens 45 ms.

### Echo

Nachgebildeter Raum (Nachhall 0,3 s, 40 ms Weg) hinter einem verzerrenden Lautsprecher. Echo in dB gegen die eigene Stimme:

| | Gast spricht allein | beide sprechen, in Pausen der eigenen Stimme | Note der Stimme, beide sprechen |
|---|---|---|---|
| Echo so laut wie die Stimme, unbearbeitet | −6 | −4 | |
| Kette mit DeepFilterNet 3 | −88 | −37 | 2,37 |
| Kette ohne Entfernung | −34 | −25 | 2,31 |
| Echo 10 dB leiser, unbearbeitet | −14 | −12 | |
| Kette mit DeepFilterNet 3 | −79 | −42 | 2,71 |
| Kette ohne Entfernung | −44 | −24 | 2,59 |

**Schwäche:** Sprechen beide zugleich, leidet die eigene Stimme: Allein hat sie die Note 3,58. Mit Kopfhörern entfällt das.

### Rechenzeit

Je Block von 10 ms, im Takt eines Anrufs, zwei Läufe zu 12 s:

| | Mittel | 99 % unter | Anteil eines Kerns |
|---|---|---|---|
| mit DeepFilterNet 3 | 0,70 und 0,72 ms | 1,2 und 1,1 ms | rund 7 % |
| mit RNNoise | 0,32 und 0,32 ms | 0,5 und 0,5 ms | rund 3 % |
| ohne Entfernung | 0,27 und 0,21 ms | 1,2 und 0,3 ms | 2 bis 3 % |

Ziel waren höchstens 10 % eines Kerns. Im ganzen Anruf nicht gemessen, auf einem lüfterlosen Laptop und auf ARM auch nicht.

## Neu messen

1. Aufnahmen holen: `clean_testset_wav.zip` und `noisy_testset_wav.zip` aus der [Noisy speech database](https://datashare.ed.ac.uk/handle/10283/2791) der Universität Edinburgh (CC BY 4.0).
2. Modell holen: `sig_bak_ovr.onnx` aus [DNS-Challenge](https://github.com/microsoft/DNS-Challenge/tree/master/DNSMOS/DNSMOS).
3. Werkzeug bauen: `cargo build --release -p amsel-core --example speech`.
4. Messen: `tools/measure-speech.py` nennt mit `--help` seine Angaben.
5. Rechenzeit: `speech --paced auto MIKROFON.raw ERGEBNIS.raw` zeigt auch, welche Stufe das Gerät schafft.

## Offen

- **Hörvergleich:** sieben Duelle. `make listening` erzeugt sie in `target/listening/`, dann starten mit `claude-form target/listening/form.txt`. Die Regel für die Entscheidung steht oben im Formular, der Schlüssel in `target/listening-key.txt`. Ein ausgefülltes Formular überschreibt der Befehl nicht.
- **Deep PLC**, das verlorene Pakete beim Empfänger ergänzt: GStreamers `opusdec` kann es nicht einschalten. Das geht erst mit einer eigenen Anbindung an libopus, siehe [core.md](core.md). DRED ebenso.
- **RED im Browser des iPhones:** nicht geprüft, dafür braucht es ein iPhone. Bis dahin schützt FEC.
- **FastEnhancer** nicht gemessen: Die Lizenz der Gewichte ist ungeklärt, ausgeliefert würde es nicht.
- **Android:** die Echounterdrückung des Geräts oder AEC3, nie beide. `dfn3_rs` hat für ARM keine schnellen Rechenwege; ob ein Telefon DeepFilterNet 3 schafft oder auf RNNoise ausweicht, zeigt erst das Gerät.
