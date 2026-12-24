"""Moving average: each value replaced by the mean of the window of samples around it.

Samples without a value (NaN) are left out of the mean.
"""

import numpy as np

NAME = "Moving average"
SETTINGS = {
    "window": 21,
    "ends": ["shrink", "cut"],
}


def process(series, window, ends):
    window = max(1, min(window, len(series.values)))
    if window == 1:
        return series.values
    known = np.isfinite(series.values)
    sums = np.concatenate(([0.0], np.cumsum(np.where(known, series.values, 0.0))))
    counts = np.concatenate(([0], np.cumsum(known)))
    index = np.arange(len(series.values))
    first = np.maximum(index - (window - 1) // 2, 0)
    last = np.minimum(index + window // 2 + 1, len(index))
    with np.errstate(invalid="ignore", divide="ignore"):
        mean = (sums[last] - sums[first]) / (counts[last] - counts[first])
    if ends == "cut":
        mean[last - first < window] = np.nan
    return mean


TRANSLATIONS = {
    "de": {
        "name": "Gleitender Mittelwert",
        "description": (
            "Ersetzt jeden Wert durch den Mittelwert der Abtastwerte im Fenster um ihn herum."
        ),
        "notes": "Abtastwerte ohne Wert (NaN) bleiben dabei unberücksichtigt.",
        "settings": {
            "window": "Fenster",
            "ends": {
                "name": "Ränder",
                "choices": {"shrink": "Fenster verkürzen", "cut": "abschneiden"},
            },
        },
    },
}
