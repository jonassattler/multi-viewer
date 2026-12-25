"""How often the series has which values: in how many samples, in what share of them, or for how
long. Or, summed up, how often it is no higher than each value."""

import numpy as np

from _shared import bins_of, held

NAME = "Histogram"
SETTINGS = {
    "bins": 50,
    "bin_width": 0.0,
    "show": ["samples", "share", "time"],
    "summed_up": False,
}


def process(series, bins, bin_width, show, summed_up):
    known = np.isfinite(series.values)
    if not known.any():
        raise ValueError("the series has no values")
    values = series.values[known]
    weights = held(series.time)[known] if show == "time" else None
    counts, edges = np.histogram(values, bins=bins_of(values, bins, bin_width), weights=weights)
    label, unit = "Samples", None
    if show == "share":
        counts, label, unit = 100 * counts / known.sum(), "Share", "%"
    elif show == "time":
        label, unit = "Time", series.time_unit
    if summed_up:
        counts, label = np.cumsum(counts), label + " up to here"
    return {
        "edges": edges,
        "counts": counts,
        "label": label,
        "unit": unit,
        "x_label": series.name,
        "x_unit": series.unit,
    }


TRANSLATIONS = {
    "en": {
        "settings": {
            "bins": {"name": "Bins", "description": "How many there are, unless a width is set."},
            "bin_width": {
                "name": "Bin width",
                "description": (
                    "How wide each one is, in the unit of the series: 5 is 0 to 5, 5 to 10 and so "
                    "on. Used instead of the number unless it is 0."
                ),
            },
            "show": {
                "name": "Show",
                "description": (
                    "How many samples there are in each, what share of all in %, or for how long "
                    "it was so."
                ),
            },
            "summed_up": {
                "name": "Summed up",
                "description": "Each bin has what is in those below it as well.",
            },
        },
    },
    "de": {
        "name": "Histogramm",
        "description": (
            "Wie häufig welche Werte vorkommen: in wie vielen Abtastwerten, in welchem Anteil "
            "davon oder wie lange. Auf Wunsch kumuliert."
        ),
        "settings": {
            "bins": {
                "name": "Klassen",
                "description": "Wie viele es gibt, sofern keine Breite festgelegt ist.",
            },
            "bin_width": {
                "name": "Klassenbreite",
                "description": (
                    "In der Einheit der Zeitreihe: 5 ergibt 0 bis 5, 5 bis 10 und so weiter. Gilt "
                    "anstelle der Anzahl, sofern sie nicht 0 ist."
                ),
            },
            "show": {
                "name": "Anzeigen",
                "description": (
                    "Wie viele Abtastwerte in jeder Klasse liegen, welcher Anteil in % oder wie "
                    "lange."
                ),
                "choices": {"samples": "Abtastwerte", "share": "Anteil", "time": "Zeit"},
            },
            "summed_up": {
                "name": "Kumuliert",
                "description": "Jede Klasse enthält auch alles aus den Klassen darunter.",
            },
        },
        "results": {
            "Samples": "Abtastwerte",
            "Share": "Anteil",
            "Time": "Zeit",
            "Samples up to here": "Abtastwerte bis hier",
            "Share up to here": "Anteil bis hier",
            "Time up to here": "Zeit bis hier",
        },
    },
}
