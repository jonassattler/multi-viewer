"""How often the series has which values: in how many samples, or for how long."""

import numpy as np

NAME = "Histogram"
SETTINGS = {
    "bins": 50,
    "show": ["samples", "share", "time"],
}


def process(series, bins, show):
    if bins < 1:
        raise ValueError("there must be at least one bin")
    known = np.isfinite(series.values)
    if not known.any():
        raise ValueError("the series has no values")
    weights = None
    if show == "time":
        # Each sample holds until the next one.
        weights = np.append(np.diff(series.time), 0.0)[known]
    counts, edges = np.histogram(series.values[known], bins=bins, weights=weights)
    label, unit = "Samples", None
    if show == "share":
        counts, label, unit = 100 * counts / known.sum(), "Share", "%"
    elif show == "time":
        label, unit = "Time", series.time_unit
    return {
        "edges": edges,
        "counts": counts,
        "label": label,
        "unit": unit,
        "x_label": series.name,
        "x_unit": series.unit,
    }


TRANSLATIONS = {
    "de": {
        "name": "Histogramm",
        "description": (
            "Wie häufig welche Werte vorkommen: in wie vielen Abtastwerten oder wie lange."
        ),
        "settings": {
            "bins": "Klassen",
            "show": {
                "name": "Anzeigen",
                "choices": {"samples": "Abtastwerte", "share": "Anteil", "time": "Zeit"},
            },
        },
        "results": {"Samples": "Abtastwerte", "Share": "Anteil", "Time": "Zeit"},
    },
}
