"""Takes out outliers, or what is beyond two limits, and fills the holes: from the samples around
them, with the limit, or not at all.

An outlier is far from the median of the samples around it, compared to how far these usually are.
"""

import numpy as np

from _shared import moving, windows

NAME = "Clean"
SETTINGS = {
    "take_out": ["outliers", "beyond the limits", "both", "nothing"],
    "lower": -1.0,
    "upper": 1.0,
    "window": 21,
    "threshold": 5.0,
    "instead": ["a line between the samples", "the value before", "the limit", "a gap"],
    "fill_gaps": False,
}


def process(series, take_out, lower, upper, window, threshold, instead, fill_gaps):
    values = series.values
    if len(values) == 0:
        return values
    least, most = np.full(len(values), -np.inf), np.full(len(values), np.inf)
    if take_out in ("outliers", "both"):
        if window < 3 or threshold <= 0:
            raise ValueError("outliers need a window of 3 samples or more, and a threshold above 0")
        first, last = windows(series.time, window, False)
        middle = moving(values, first, last, "median")
        off = np.abs(values - middle)
        # 1.4826 times the median is the standard deviation, where there is only noise. In a window
        # whose values are all the same it is 0: there it is what is usual in the whole series.
        spread = 1.4826 * moving(off, first, last, "median")
        usual = np.nanmean(off) if np.isfinite(off).any() else 0.0
        reach = threshold * np.maximum(spread, usual)
        least, most = middle - reach, middle + reach
    if take_out in ("beyond the limits", "both"):
        if lower > upper:
            raise ValueError("the lower limit is above the upper one")
        least, most = np.fmax(least, lower), np.fmin(most, upper)
    beyond = (values < least) | (values > most)
    if instead == "the limit":
        cleaned = np.where(values < least, least, np.where(values > most, most, values))
        return filled(series.time, cleaned, ~np.isfinite(values), False) if fill_gaps else cleaned
    cleaned = np.where(beyond, np.nan, values)
    if instead == "a gap" and not fill_gaps:
        return cleaned
    holes = ~np.isfinite(values) if fill_gaps else np.zeros(len(values), dtype=bool)
    if instead != "a gap":
        holes = holes | beyond
    return filled(series.time, cleaned, holes, instead == "the value before")


def filled(time, values, holes, before):
    """The values with something in the holes. Before the first of them and after the last there is
    nothing to go by."""
    known = np.flatnonzero(np.isfinite(values))
    if len(known) == 0:
        return values
    if before:
        at = np.searchsorted(known, np.arange(len(values)), side="right") - 1
        new = np.where(at >= 0, values[known[np.maximum(at, 0)]], np.nan)
    else:
        new = np.interp(time, time[known], values[known], left=np.nan, right=np.nan)
    return np.where(holes, new, values)


TRANSLATIONS = {
    "en": {
        "settings": {
            "take_out": {
                "name": "Take out",
                "description": (
                    "Outliers are single samples that stick out, whatever the values are. Beyond "
                    "the limits is what is below Lower or above Upper."
                ),
            },
            "lower": {
                "name": "Lower",
                "description": "The lower limit, in the unit of the series. Only for the limits.",
            },
            "upper": {
                "name": "Upper",
                "description": "The upper limit, in the unit of the series. Only for the limits.",
            },
            "window": {
                "name": "Window",
                "description": (
                    "How many samples each one is compared with. At least twice as many as there "
                    "are wrong ones in a row. Only for outliers."
                ),
            },
            "threshold": {
                "name": "Threshold",
                "description": (
                    "How many times as far off as usual an outlier is. Lower takes out more. Only "
                    "for outliers."
                ),
            },
            "instead": {
                "name": "Instead",
                "description": (
                    "What is there in place of what was taken out. The limit holds the values "
                    "between Lower and Upper."
                ),
            },
            "fill_gaps": {
                "name": "Fill gaps",
                "description": "Fill in samples that had no value before, too.",
            },
        },
    },
    "de": {
        "name": "Bereinigen",
        "description": (
            "Entfernt Ausreißer oder Werte außerhalb zweier Grenzen und füllt die Lücken: aus den "
            "Abtastwerten daneben, mit dem Grenzwert oder gar nicht."
        ),
        "notes": (
            "Ein Ausreißer liegt weit vom Median der Abtastwerte um ihn herum entfernt, verglichen "
            "mit deren üblicher Abweichung."
        ),
        "settings": {
            "take_out": {
                "name": "Entfernen",
                "description": (
                    "Ausreißer sind einzelne Abtastwerte, die herausstechen. Außerhalb der Grenzen "
                    "ist, was unter der Untergrenze oder über der Obergrenze liegt."
                ),
                "choices": {
                    "outliers": "Ausreißer",
                    "beyond the limits": "außerhalb der Grenzen",
                    "both": "beides",
                    "nothing": "nichts",
                },
            },
            "lower": {
                "name": "Untergrenze",
                "description": "In der Einheit der Zeitreihe. Nur für die Grenzen.",
            },
            "upper": {
                "name": "Obergrenze",
                "description": "In der Einheit der Zeitreihe. Nur für die Grenzen.",
            },
            "window": {
                "name": "Fenster",
                "description": (
                    "Mit wie vielen Abtastwerten jeder verglichen wird, mindestens doppelt so "
                    "viele, wie falsche aufeinanderfolgen. Nur für Ausreißer."
                ),
            },
            "threshold": {
                "name": "Schwelle",
                "description": (
                    "Das Wievielfache der üblichen Abweichung ein Ausreißer hat. Ein niedrigerer "
                    "Wert entfernt mehr. Nur für Ausreißer."
                ),
            },
            "instead": {
                "name": "Ersetzen durch",
                "description": (
                    "Was an die Stelle des Entfernten tritt. Der Grenzwert hält die Werte zwischen "
                    "Unter- und Obergrenze."
                ),
                "choices": {
                    "a line between the samples": "Linie zwischen den Abtastwerten",
                    "the value before": "vorherigen Wert",
                    "the limit": "Grenzwert",
                    "a gap": "Lücke",
                },
            },
            "fill_gaps": {
                "name": "Lücken füllen",
                "description": "Füllt auch Abtastwerte, die vorher keinen Wert hatten.",
            },
        },
    },
}
