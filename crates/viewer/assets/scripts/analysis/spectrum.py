"""What frequencies there are in the series, and how strong: the amplitude of a sine is its own.

With a segment longer than 0 the series is cut into pieces of that many seconds, and their spectra
are averaged: fewer frequencies, and less noise.
"""

import numpy as np

from _evenly import evenly, frequency, segments, squared, window

NAME = "Spectrum"
SETTINGS = {
    "show": ["amplitude", "power density"],
    "segment": 0.0,
    "window": ["Hann", "flat top", "none"],
    "remove_mean": True,
}


def process(series, show, segment, remove_mean, **more):
    values, rate, _ = evenly(series)
    if remove_mean:
        values = values - np.mean(values)
    length = int(round(segment * rate)) if segment > 0 else len(values)
    length = min(max(length, 2), len(values))
    shape = window(more["window"], length)
    power = np.zeros(length // 2 + 1)
    pieces = segments(values, length, max(length // 2, 1))
    for piece in pieces:
        power += np.abs(np.fft.rfft(piece * shape)) ** 2
    power /= len(pieces)
    # What is above half the rate is the mirror of what is below: its share is added to it.
    share = np.full(len(power), 2.0)
    share[0] = 1.0
    if length % 2 == 0:
        share[-1] = 1.0
    result = {
        "x": np.fft.rfftfreq(length, 1 / rate),
        "x_unit": frequency(series.time_unit),
        "x_label": "Frequency",
    }
    if show == "amplitude":
        return dict(result, y=share * np.sqrt(power) / length, unit=series.unit, label="Amplitude")
    per = frequency(series.time_unit)
    unit = "%s/%s" % (squared(series.unit), per) if series.unit and per else None
    density = share * power / (rate * np.sum(shape**2))
    return dict(result, y=density, unit=unit, label="Power density", y_scale="log")
