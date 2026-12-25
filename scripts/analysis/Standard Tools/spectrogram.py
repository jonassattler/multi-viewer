"""How the frequencies in the series change over time, as a heat map.

A segment of 0 is one that gives about as many times as frequencies.
"""

import numpy as np
from multi_viewer import progress

from _shared import evenly, frequency, segments, window

NAME = "Spectrogram"
SETTINGS = {
    "segment": 0.0,
    "overlap": 50.0,
    "highest_frequency": 0.0,
    "in_decibels": True,
}

# Pieces transformed at a time.
AT_ONCE = 256


def process(series, segment, overlap, highest_frequency, in_decibels):
    if not 0 <= overlap < 100:
        raise ValueError("the overlap is a share in %, below 100")
    values, rate, start = evenly(series)
    values = values - np.mean(values)
    length = segment * rate if segment > 0 else np.sqrt(2 * len(values))
    length = min(max(int(round(length)), 4), len(values))
    step = max(int(round(length * (1 - overlap / 100))), 1)
    pieces = segments(values, length, step)
    shape = window("Hann", length)
    y = np.fft.rfftfreq(length, 1 / rate)
    if highest_frequency > 0:
        # Two of them at the least, or it is no map.
        y = y[: max(np.count_nonzero(y <= highest_frequency * (1 + 1e-9)), 2)]
    rows = np.empty((len(y), len(pieces)))
    for i in range(0, len(pieces), AT_ONCE):
        some = np.abs(np.fft.rfft(pieces[i : i + AT_ONCE] * shape, axis=1)) * 2 / length
        rows[:, i : i + AT_ONCE] = some[:, : len(y)].T
        progress(i / len(pieces))
    result = {"z": rows, "label": "Amplitude", "unit": series.unit}
    if in_decibels:
        most = rows.max() or 1.0
        # What is not there at all is far down, and not infinitely far.
        result = {"z": 20 * np.log10(np.maximum(rows / most, 1e-6)), "label": "Level", "unit": "dB"}
    return dict(
        result,
        x=start + (np.arange(len(pieces)) * step + length / 2) / rate,
        x_label="Time",
        x_unit=series.time_unit,
        y=y,
        y_label="Frequency",
        y_unit=frequency(series.time_unit),
    )


TRANSLATIONS = {
    "en": {
        "settings": {
            "segment": {
                "name": "Segment",
                "description": (
                    "How long each piece is, in the unit of the time. Longer ones tell frequencies "
                    "apart better, shorter ones times."
                ),
            },
            "overlap": {
                "name": "Overlap",
                "description": "How much of each piece is in the next one too, in %.",
            },
            "highest_frequency": {
                "name": "Highest frequency",
                "description": (
                    "Up to which one it is shown. 0 is all, up to half the sample rate. What is "
                    "above it is cut off, and is not there for other scripts either."
                ),
            },
            "in_decibels": {
                "name": "In decibels",
                "description": (
                    "Below the strongest one, instead of amplitudes in the unit of the series."
                ),
            },
        },
    },
    "de": {
        "name": "Spektrogramm",
        "description": "Wie sich die Frequenzen in der Zeitreihe mit der Zeit ändern, als Heatmap.",
        "notes": "Bei der Segmentlänge 0 ergeben sich etwa gleich viele Zeitpunkte wie Frequenzen.",
        "settings": {
            "segment": {
                "name": "Segmentlänge",
                "description": (
                    "Dauer jedes Abschnitts, in der Einheit der Zeit. Längere trennen Frequenzen "
                    "besser, kürzere Zeitpunkte."
                ),
            },
            "overlap": {
                "name": "Überlappung",
                "description": "Wie viel jedes Abschnitts auch im nächsten liegt, in %.",
            },
            "highest_frequency": {
                "name": "Höchste Frequenz",
                "description": (
                    "Bis zu welcher es angezeigt wird. 0 steht für alle bis zur halben Abtastrate. "
                    "Was darüber liegt, wird abgeschnitten und fehlt auch anderen Skripten."
                ),
            },
            "in_decibels": {
                "name": "In Dezibel",
                "description": (
                    "Unter der stärksten Frequenz, statt Amplituden in der Einheit der Zeitreihe."
                ),
            },
        },
        "results": {
            "Amplitude": "Amplitude",
            "Level": "Pegel",
            "Time": "Zeit",
            "Frequency": "Frequenz",
        },
    },
}
