#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Make the blind listening comparison of the noise removal: sound pairs, form and key.

Usage: tools/listening-test.py SPEECH_TOOL NOISY.zip LOGS.zip FOLDER

“make listening” fetches what is needed and runs this. The pairs and form.txt go to FOLDER, the key
beside it. The sides are drawn anew every time, so it stops where a form has already been changed.
Needs GStreamer.
"""
import io
import pathlib
import random
import subprocess
import sys
import wave
import zipfile

RATE, SECONDS, WARM_UP = 48000, 8, 5
# Samples each stage is behind the microphone, from tools/measure-speech.py.
DELAY = {'deep': 1915, 'light': 952, 'off': 475}
NAMES = {'deep': 'DeepFilterNet 3', 'light': 'RNNoise', 'off': 'ohne Entfernung'}
# Speaker, noise, its distance to the voice in dB, and what DeepFilterNet 3 is compared with.
DUELS = [('p257', 'cafe', 2.5, 'light'), ('p232', 'bus', 7.5, 'off'), ('p232', 'psquare', 2.5, 'light'),
         ('p257', 'office', 2.5, 'off'), ('p257', 'bus', 2.5, 'light'), ('p232', 'living', 7.5, 'light'),
         ('p257', 'cafe', 7.5, 'off')]
FORM = '''# Amsel: Welche Fassung deines Mikrofons klingt besser?

Sieben Duelle, etwa 5 Minuten mit Kopfhörern. Du hörst je zweimal dieselbe Aufnahme, 8 Sekunden lang: So käme eine Stimme mit Störgeräusch bei deinem Gast an. Höre beide ganz und wähle die Fassung, die du im Anruf lieber hättest.

Welche Fassung was ist, steht neben diesem Ordner in listening-key.txt. Schau dort erst danach hinein.

So wird entschieden, festgelegt vor deinen Antworten:
In vier Duellen stehen die beiden Verfahren gegen das Rauschen gegeneinander. RNNoise wird nur dann die Vorgabe, wenn es mehr Duelle gewinnt als DeepFilterNet 3. Sonst bleibt DeepFilterNet 3.
In drei Duellen steht das Entfernen gegen das Rauschen selbst. Gewinnt das Rauschen mindestens zwei, ist „Hintergrundgeräusche entfernen“ künftig ab Werk aus.

%s
Aufnahmen: Noisy speech database, Universität Edinburgh, CC BY 4.0, https://datashare.ed.ac.uk/handle/10283/2791. Zusammengesetzt, durch Amsel geschickt und mit Opus bei 64 kbit/s kodiert.
'''
DUEL = '''### Duell %d: Welche Fassung klingt besser?
! %d-a.ogg: A
! %d-b.ogg: B
( ) A
( ) B
( ) Kein Unterschied
'''


def encode(sound, target):
    subprocess.run(
        ['gst-launch-1.0', '-q', 'fdsrc', '!', 'rawaudioparse', 'use-sink-caps=false', 'format=pcm',
         'pcm-format=s16le', f'sample-rate={RATE}', 'num-channels=1', '!', 'audioconvert', '!', 'opusenc',
         'bitrate=64000', 'bitrate-type=cbr', 'audio-type=voice', 'complexity=10', '!', 'oggmux', '!',
         'filesink', f'location={target}'], input=sound, check=True)


def main():
    if sys.argv[1:] in (['-h'], ['--help']):
        print(__doc__.strip())
        return
    if len(sys.argv) != 5:
        print(__doc__.split('\n\n')[1], file=sys.stderr)
        sys.exit(2)
    tool, noisy, logs, folder = sys.argv[1:]
    folder = pathlib.Path(folder)
    form = FORM % '\n'.join(DUEL % (n, n, n) for n in range(1, len(DUELS) + 1))
    target = folder / 'form.txt'
    if target.exists() and target.read_text() != form:
        print(f'listening-test: error: {target} has been filled in or changed, so nothing was made. New pairs would '
              f'no longer fit its answers.\nTo begin anew, move away {folder} and {folder.parent}/listening-key.txt.',
              file=sys.stderr)
        sys.exit(1)
    folder.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(logs) as archive:
        lines = [line.split() for line in archive.read('log_testset.txt').decode().splitlines() if line.strip()]
    key, microphone, cleaned = [], folder / 'microphone.raw', folder / 'cleaned.raw'
    with zipfile.ZipFile(noisy) as archive:
        files = {pathlib.Path(n).stem: n for n in archive.namelist() if n.endswith('.wav') and '__MACOSX' not in n}
        for number, (speaker, noise, distance, other) in enumerate(DUELS, 1):
            sound = b''
            for name, kind, decibel in lines:
                if name.startswith(speaker) and kind == noise and float(decibel) == distance:
                    with wave.open(io.BytesIO(archive.read(files[name]))) as recording:
                        assert recording.getparams()[:3] == (1, 2, RATE), name
                        sound += recording.readframes(recording.getnframes())
            microphone.write_bytes(sound[:(WARM_UP + SECONDS + 1) * RATE * 2])
            sides = ['deep', other]
            random.SystemRandom().shuffle(sides)
            for side, stage in zip('ab', sides):
                subprocess.run([tool, stage, microphone, cleaned], check=True, stdout=subprocess.DEVNULL)
                start = (WARM_UP * RATE + DELAY[stage]) * 2
                part = cleaned.read_bytes()[start:start + SECONDS * RATE * 2]
                assert len(part) == SECONDS * RATE * 2, 'the recordings are too short'
                encode(part, folder / f'{number}-{side}.ogg')
            key.append(f'Duell {number}: A = {NAMES[sides[0]]}, B = {NAMES[sides[1]]} ({noise}, {distance} dB)\n')
    microphone.unlink()
    cleaned.unlink()
    target.write_text(form)
    (folder.parent / 'listening-key.txt').write_text(''.join(key))
    print(f'Made {len(DUELS)} pairs. Next: claude-form {folder}/form.txt')


if __name__ == '__main__':
    main()
