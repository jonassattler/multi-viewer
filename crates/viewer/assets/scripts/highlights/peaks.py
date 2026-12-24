"""The highest peaks, or the lowest: of a time series, a spectrum or a histogram.

Two of them are at least the distance apart, in % of the x axis. What is no higher than the least
height, in % from the lowest value to the highest, is no peak but noise.
"""

import numpy as np

NAME = "Peaks"
INPUT = "any"
SETTINGS = {
    "count": 5,
    "look_for": ["highest", "lowest"],
    "apart": 2.0,
    "least_height": 1.0,
}


def process(given, count, look_for, apart, least_height):
    if given.kind == "heat map":
        raise ValueError("a heat map has no peaks")
    known = np.isfinite(given.x) & np.isfinite(given.y)
    x, y = given.x[known], given.y[known]
    if len(y) < 3:
        return []
    up = y if look_for == "highest" else -y
    # A peak is above the sample before it, and not below the next one.
    peaks = np.flatnonzero((up[1:-1] > up[:-2]) & (up[1:-1] >= up[2:])) + 1
    peaks = peaks[up[peaks] > up.min() + (up.max() - up.min()) * least_height / 100]
    apart = (x.max() - x.min()) * apart / 100
    found = []
    for i in peaks[np.argsort(-up[peaks], kind="stable")]:
        if len(found) >= count:
            break
        if all(abs(x[i] - x[j]) >= apart for j in found):
            found.append(i)
    unit = " " + given.unit if given.unit else ""
    x_unit = " " + given.x_unit if given.x_unit else ""

    def label(i):
        # Over time it is the value that is of interest, in a spectrum the frequency.
        if given.kind == "series":
            return "%.4g%s" % (y[i], unit)
        return "%.4g%s" % (x[i], x_unit)

    return [
        {
            "x": x[i],
            "y": y[i],
            "label": label(i),
            "note": "Peak %d: %.6g%s at %.6g%s" % (n, y[i], unit, x[i], x_unit),
        }
        for n, i in enumerate(found, 1)
    ]


TRANSLATIONS = {
    "de": {
        "name": "Spitzenwerte",
        "description": (
            "Die höchsten oder die niedrigsten Spitzen einer Zeitreihe, eines Spektrums oder eines "
            "Histogramms."
        ),
        "notes": (
            "Zwei Spitzen haben mindestens den Mindestabstand voneinander, in % der x-Achse. Was "
            "die Mindesthöhe nicht überschreitet, in % vom niedrigsten bis zum höchsten Wert, gilt "
            "als Rauschen."
        ),
        "settings": {
            "count": "Anzahl",
            "look_for": {
                "name": "Suchen",
                "choices": {"highest": "höchste", "lowest": "niedrigste"},
            },
            "apart": "Mindestabstand",
            "least_height": "Mindesthöhe",
        },
        "results": {"Peak {}: {} at {}": "Spitze {}: {} bei {}"},
    },
}
