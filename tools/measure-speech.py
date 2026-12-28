#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Measure the speech chain on free recordings, for docs/development/speech.md.

Usage: tools/measure-speech.py SPEECH_TOOL CLEAN.zip NOISY.zip SIG_BAK_OVR.onnx WORK_FOLDER

SPEECH_TOOL is the example of amsel-core (cargo build --release --example speech). Where the
recordings and the model come from is in docs/development/speech.md. Needs numpy, scipy,
soundfile and onnxruntime. Keeps every cleaned recording in WORK_FOLDER.
"""
import io
import subprocess
import sys
import zipfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

RATE, BLOCK, FILES = 48000, 480, 48
STAGES = ('off', 'light', 'deep')


def recordings(path, np, soundfile):
    """Every so many-th recording, half of them from each of the two speakers."""
    with zipfile.ZipFile(path) as archive:
        names = sorted(n for n in archive.namelist() if n.endswith('.wav') and '__MACOSX' not in n)
        for name in names[::len(names) // FILES][:FILES]:
            sound, rate = soundfile.read(io.BytesIO(archive.read(name)), dtype='float64')
            assert rate == RATE and sound.ndim == 1, name
            yield Path(name).name, sound[:len(sound) // BLOCK * BLOCK]


def main():
    if sys.argv[1:] in (['-h'], ['--help']):
        print(__doc__.strip())
        return
    if len(sys.argv) != 6:
        print(__doc__.split('\n\n')[1], file=sys.stderr)
        sys.exit(2)
    import numpy as np
    import onnxruntime
    import soundfile
    from scipy.signal import correlate, fftconvolve, resample_poly
    tool, clean_zip, noisy_zip, model, work = sys.argv[1:]
    work = Path(work)
    work.mkdir(parents=True, exist_ok=True)
    options = onnxruntime.SessionOptions()
    options.intra_op_num_threads = 1
    session = onnxruntime.InferenceSession(model, options, providers=['CPUExecutionProvider'])

    def save(name, sound):
        (work / name).write_bytes((np.clip(sound, -1, 1) * 32767).astype('<i2').tobytes())

    def load(name):
        return np.frombuffer((work / name).read_bytes(), '<i2') / 32768

    def chain(stage, source, target, speaker=()):
        subprocess.run([tool, stage, work / source, work / target, *(work / s for s in speaker)],
                       check=True, stdout=subprocess.DEVNULL)

    def dnsmos(sound):
        """Speech, background and overall, 1 to 5, as dnsmos_local.py computes them."""
        sound = resample_poly(sound, 1, 3)
        length = int(9.01 * 16000)
        if len(sound) < length:
            # Once is enough: a second stretch would hear the same repeats.
            sound = np.resize(sound, length)
        found = [session.run(None, {'input_1': sound[None, at:at + length].astype('float32')})[0][0]
                 for at in range(0, len(sound) - length + 1, 16000)]
        fits = ([-0.08397278, 1.22083953, 0.0052439], [-0.13166888, 1.60915514, -0.39604546],
                [-0.06766283, 1.11546468, 0.04602535])
        return np.array([np.polyval(f, v) for f, v in zip(fits, np.mean(found, axis=0))])

    def delay(reference, sound):
        """Samples the sound is behind, looked for up to 100 ms."""
        n = min(len(reference), 20 * RATE)
        found = correlate(sound[:n], reference[:n], 'full', 'fft')[n - 1:n - 1 + RATE // 10]
        return int(np.argmax(np.abs(found)))

    def level(sound):
        return 10 * np.log10(np.mean(sound ** 2) + 1e-12)

    clean, noisy = (list(recordings(z, np, soundfile)) for z in (clean_zip, noisy_zip))
    assert [n for n, _ in clean] == [n for n, _ in noisy]
    ends = np.cumsum([len(s) for _, s in clean])
    whole = np.concatenate([s for _, s in clean])
    save('clean.raw', whole)
    save('noisy.raw', np.concatenate([s for _, s in noisy]))
    with ThreadPoolExecutor(4) as pool:
        list(pool.map(lambda s: chain(s, 'noisy.raw', f'noisy-{s}.raw'), STAGES))
        print(f'Noise: {FILES} recordings, {len(whole) / RATE:.0f} s in one go')
        print('version    speech  background  overall  delay ms')
        for name in ('clean', 'noisy', *(f'noisy-{s}' for s in STAGES)):
            sound = load(f'{name}.raw')
            late = delay(whole, sound)
            sound = np.append(sound[late:], np.zeros(late))
            parts = [sound[e - len(s):e] for e, (_, s) in zip(ends, clean)]
            scores = np.mean(list(pool.map(dnsmos, parts)), axis=0)
            print(f'{name:12}{scores[0]:5.2f}{scores[1]:12.2f}{scores[2]:9.2f}{late / 48:10.1f}')

    # The guest is one speaker, the own voice the other. A generated room of 0.3 s, 40 ms away,
    # behind a small speaker which distorts.
    far = np.concatenate([s for n, s in clean if n.startswith('p232')])[:40 * RATE]
    near = np.concatenate([s for n, s in clean if n.startswith('p257')])[:20 * RATE]
    near = np.concatenate([np.zeros(len(far) - len(near)), near])
    random = np.random.default_rng(1)
    room = random.standard_normal(RATE * 3 // 10) * np.exp(-6.9 * np.arange(RATE * 3 // 10) / (0.3 * RATE))
    echo = fftconvolve(np.tanh(3 * far), np.concatenate([np.zeros(RATE * 40 // 1000), room]))[:len(far)]
    both = slice(20 * RATE, 40 * RATE)
    echo *= 10 ** ((level(near[both]) - level(echo[both])) / 20)
    save('far.raw', far)
    save('near.raw', near)
    # Where the own voice pauses for 100 ms and where it speaks, while the guest goes on.
    volume = np.array([level(b) for b in near[both].reshape(-1, RATE // 10)])
    pause, voice = volume < level(near[both]) - 20, volume > level(near[both]) - 10
    print(f'\nEcho: 20 s of the guest alone, then 20 s with both; own voice alone scores {dnsmos(near[both])[0]:.2f}')
    print('Echo left, in dB against the own voice')
    print('echo as loud, then 10 dB below   guest alone  pauses of the own voice  speech score of both')
    for quieter in (0, 10):
        save('echo.raw', echo * 10 ** (-quieter / 20) + near)
        names = ['echo', *(f'echo-{s}-{quieter}' for s in STAGES)]
        with ThreadPoolExecutor(4) as pool:
            list(pool.map(lambda s: chain(s, 'echo.raw', f'echo-{s}-{quieter}.raw', ['far.raw']), STAGES))
        for name in names:
            sound = load(f'{name}.raw')
            late = delay(near[both], sound[both])
            sound = np.append(sound[late:], np.zeros(late))
            blocks = sound[both].reshape(-1, RATE // 10)
            own = level(blocks[voice])
            # The first ten seconds are for getting used to the room.
            alone = level(sound[10 * RATE:19 * RATE]) - own
            print(f'{name:29}{alone:15.1f}{level(blocks[pause]) - own:25.1f}{dnsmos(sound[both])[0]:22.2f}')


if __name__ == '__main__':
    main()
