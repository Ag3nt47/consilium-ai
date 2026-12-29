"""Make the bed of music under the narration: a slow, quiet loop in A minor, written out as numbers.

Nothing is sampled or downloaded, so the track is free to publish. It is pads, a bass note, a plucked
arpeggio with an echo, and a soft pulse that sits out the opening and the close.

    python music.py <seconds> <out.wav>
"""
import sys

import numpy as np
import soundfile as sf

RATE = 48000
BPM = 108
BEAT = 60 / BPM
BAR = 4 * BEAT
# Am9, Fmaj7, Cmaj7, G6: two bars each. Notes are MIDI numbers.
CHORDS = [(45, [57, 60, 64, 71]), (41, [57, 60, 64, 65]), (48, [55, 59, 60, 64]), (43, [55, 59, 62, 64])]
CHORD_LEN = 2 * BAR


def hz(note):
    return 440.0 * 2 ** ((note - 69) / 12)


def place(track, start, sound, left=1.0, right=1.0):
    """Add a mono sound into the stereo track at a time in seconds."""
    at = int(start * RATE)
    if at >= len(track):
        return
    sound = sound[: len(track) - at]
    track[at: at + len(sound), 0] += sound * left
    track[at: at + len(sound), 1] += sound * right


def pad(note, seconds, detune):
    t = np.arange(int(seconds * RATE)) / RATE
    f = hz(note)
    wave = sum(np.sin(2 * np.pi * f * (1 + d) * t + phase) for d, phase in ((-detune, 0.0), (detune, 1.3), (0.0, 2.1)))
    wave += 0.5 * np.sin(2 * np.pi * 2 * f * t + 0.4) + 0.2 * np.sin(2 * np.pi * 3 * f * t) + 0.08 * np.sin(2 * np.pi * 4 * f * t)
    attack, release = 1.4, 1.8
    envelope = np.minimum(1, t / attack) * np.minimum(1, (seconds - t) / release)
    shimmer = 1 + 0.12 * np.sin(2 * np.pi * 0.23 * t + note)
    return wave * envelope * shimmer / 3.4


def pluck(note, seconds=0.9):
    t = np.arange(int(seconds * RATE)) / RATE
    f = hz(note)
    wave = np.sin(2 * np.pi * f * t) + 0.35 * np.sin(2 * np.pi * 2 * f * t) * np.exp(-t * 9) + 0.12 * np.sin(2 * np.pi * 3 * f * t) * np.exp(-t * 14)
    return wave * np.exp(-t * 5.5) * np.minimum(1, t / 0.004)


def bass(note, seconds):
    t = np.arange(int(seconds * RATE)) / RATE
    f = hz(note)
    wave = np.sin(2 * np.pi * f * t) + 0.2 * np.sin(2 * np.pi * 2 * f * t)
    return wave * np.minimum(1, t / 0.05) * np.minimum(1, (seconds - t) / 0.4) * (0.75 + 0.25 * np.exp(-t * 2))


def pulse():
    t = np.arange(int(0.32 * RATE)) / RATE
    sweep = 48 + 60 * np.exp(-t * 28)
    return np.sin(2 * np.pi * np.cumsum(sweep) / RATE) * np.exp(-t * 13)


def tick(rng):
    t = np.arange(int(0.05 * RATE)) / RATE
    noise = rng.standard_normal(len(t))
    noise = np.diff(noise, prepend=0)  # a crude high-pass
    return noise * np.exp(-t * 90)


def main():
    seconds = float(sys.argv[1])
    out = sys.argv[2]
    rng = np.random.default_rng(7)
    track = np.zeros((int((seconds + 2) * RATE), 2))
    opening, closing = 14.5, seconds - 15.0
    kick, hat = pulse(), None
    chord_count = int(seconds / CHORD_LEN) + 1
    for index in range(chord_count):
        start = index * CHORD_LEN
        root, notes = CHORDS[index % len(CHORDS)]
        full = opening <= start < closing
        # Pads overlap the next chord, so one fades into the other.
        for voice, note in enumerate(notes):
            sound = pad(note, CHORD_LEN + 1.6, 0.0016 + 0.0004 * voice)
            lean = 0.5 + 0.35 * np.sin(voice * 1.7 + index)
            place(track, start - 0.5 if index else 0, sound * 0.1, 1 - 0.5 * lean, 0.5 + 0.5 * lean)
        place(track, start, bass(root, CHORD_LEN) * (0.05 if full else 0.035))
        # The arpeggio: eighth notes when the piece is going, quarter notes at either end.
        step = BEAT / 2 if full else BEAT
        order = [0, 2, 1, 3, 2, 1, 3, 2] if (index // 4) % 2 == 0 else [0, 1, 2, 3, 1, 2, 3, 1]
        for n in range(int(round(CHORD_LEN / step))):
            note = notes[order[n % len(order)]] + (24 if n % 8 in (3, 6) else 12)
            loud = (0.2 if full else 0.15) * (1.0 if n % 2 == 0 else 0.7) * (0.85 + 0.3 * rng.random())
            pan = 0.5 + 0.4 * (1 if n % 2 else -1)
            place(track, start + n * step, pluck(note) * loud, 1 - 0.6 * pan, 0.4 + 0.6 * pan)
        if full:
            for beat in range(8):
                if beat % 2 == 0:
                    place(track, start + beat * BEAT, kick * 0.09)
                place(track, start + beat * BEAT + BEAT / 2, tick(rng) * 0.03, 0.7, 1.0)
    # An echo on everything, a dotted eighth late, swapped left to right.
    delay = int(0.75 * BEAT * RATE)
    echoed = track.copy()
    for turn, amount in enumerate((0.26, 0.11, 0.045), start=1):
        echoed[delay * turn:, turn % 2] += track[: -delay * turn, (turn + 1) % 2] * amount
    track = echoed
    # A gentle low-pass, so it stays behind the voice.
    kernel = np.hanning(9)
    kernel /= kernel.sum()
    for channel in range(2):
        track[:, channel] = np.convolve(track[:, channel], kernel, mode="same")
    track = track[: int(seconds * RATE)]
    t = np.arange(len(track)) / RATE
    fade = np.minimum(1, t / 2.5) * np.minimum(1, (seconds - t) / 5.0)
    track *= fade[:, None]
    track = np.tanh(track * 1.2) / 1.2
    peak = np.abs(track).max()
    track *= 0.7 / peak
    sf.write(out, track, RATE, subtype="PCM_16")
    rms = 20 * np.log10(np.sqrt((track ** 2).mean()))
    print(f"{out}: {seconds:.1f} s, peak 0.70, level {rms:.1f} dBFS")


main()
