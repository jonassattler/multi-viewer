"""A spectrum smoothed over a part of an octave: as wide everywhere on a logarithmic axis.

It runs on what another analysis made, such as Spectrum. A 3 is a third of an octave.
"""

import numpy as np

NAME = "Octave smoothing"
INPUT = "analysis"
SETTINGS = {
    "part": 3,
}


def process(spectrum, part):
    if spectrum.kind != "line":
        raise ValueError("it smooths a line, and this is a %s" % spectrum.kind)
    if part < 1:
        raise ValueError("the part of an octave must be at least 1")
    # At 0 there are no octaves.
    there = (spectrum.x > 0) & np.isfinite(spectrum.y)
    x, y = spectrum.x[there], spectrum.y[there]
    if len(x) == 0:
        raise ValueError("the spectrum has no values above 0")
    if (np.diff(x) < 0).any():
        raise ValueError("the x of the line goes back")
    half = 2 ** (1 / (2 * part))
    first = np.searchsorted(x, x / half, side="left")
    last = np.searchsorted(x, x * half, side="right")
    power = np.concatenate(([0.0], np.cumsum(y**2)))
    return {
        "x": x,
        "y": np.sqrt((power[last] - power[first]) / (last - first)),
        "unit": spectrum.unit,
        "label": spectrum.label,
        "x_unit": spectrum.x_unit,
        "x_label": spectrum.x_label,
        "x_scale": "log",
        "y_scale": spectrum.y_scale,
    }


TRANSLATIONS = {
    "de": {
        "name": "Oktavglättung",
        "description": (
            "Glättet ein Spektrum über einen Teil einer Oktave: auf einer logarithmischen Achse "
            "überall gleich breit."
        ),
        "notes": (
            "Das Skript verarbeitet das Ergebnis einer anderen Analyse, zum Beispiel ein Spektrum. "
            "3 steht für eine Drittel-Oktave (Terz)."
        ),
        "settings": {"part": "Oktavteil"},
        "results": {
            "Frequency": "Frequenz",
            "Amplitude": "Amplitude",
            "Power density": "Leistungsdichte",
        },
    },
}
