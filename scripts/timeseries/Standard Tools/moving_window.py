"""Moving average, median, RMS, standard deviation, highest or lowest value of the window around
each sample. For smoothing, and for envelopes.

The window is so many samples long, or so long in time. Samples without a value (NaN) are left out.
"""

import numpy as np

from _shared import moving, windows

NAME = "Moving window"
SETTINGS = {
    "take": ["mean", "median", "RMS", "standard deviation", "highest", "lowest"],
    "window": 21.0,
    "window_in": ["samples", "unit of the time"],
    "ends": ["shrink", "cut"],
}


def process(series, take, window, window_in, ends):
    if window <= 0:
        raise ValueError("the window must be longer than 0")
    if len(series.values) == 0:
        return series.values
    in_time = window_in != "samples"
    first, last = windows(series.time, window, in_time)
    out = moving(series.values, first, last, take)
    if ends == "cut":
        if in_time:
            half = window / 2 * (1 - 1e-9)
            whole = (series.time - half >= series.time[0]) & (series.time + half <= series.time[-1])
        else:
            whole = last - first >= min(round(window), len(series.values))
        out = np.where(whole, out, np.nan)
    return out


TRANSLATIONS = {
    "en": {
        "settings": {
            "take": {
                "name": "Take",
                "description": (
                    "What each value is replaced by. The mean is the moving average; the median "
                    "takes out single wrong samples and keeps edges."
                ),
            },
            "window": {
                "name": "Window",
                "description": "How long the window around each sample is, in what Window in says.",
            },
            "window_in": {
                "name": "Window in",
                "description": "Samples, or the unit of the time, such as seconds.",
            },
            "ends": {
                "name": "Ends",
                "description": (
                    "Where the window goes beyond the first or the last sample: take what there is "
                    "of it, or leave those samples empty."
                ),
            },
        },
    },
    "de": {
        "name": "Gleitendes Fenster",
        "description": (
            "Gleitender Mittelwert, Median, Effektivwert, Standardabweichung, Höchst- oder "
            "Tiefstwert des Fensters um jeden Abtastwert. Zum Glätten und für Hüllkurven."
        ),
        "notes": (
            "Die Fensterlänge gilt in Abtastwerten oder in Zeit. Abtastwerte ohne Wert (NaN) "
            "bleiben unberücksichtigt."
        ),
        "settings": {
            "take": {
                "name": "Berechnen",
                "description": (
                    "Wodurch jeder Wert ersetzt wird. Der Median entfernt einzelne falsche "
                    "Abtastwerte und erhält Flanken."
                ),
                "choices": {
                    "mean": "Mittelwert",
                    "median": "Median",
                    "RMS": "Effektivwert",
                    "standard deviation": "Standardabweichung",
                    "highest": "Höchstwert",
                    "lowest": "Tiefstwert",
                },
            },
            "window": {
                "name": "Fenster",
                "description": "Wie lang das Fenster um jeden Abtastwert ist.",
            },
            "window_in": {
                "name": "Fenster in",
                "description": "Abtastwerte oder die Einheit der Zeit, etwa Sekunden.",
                "choices": {"samples": "Abtastwerten", "unit of the time": "Einheit der Zeit"},
            },
            "ends": {
                "name": "Ränder",
                "description": (
                    "Was geschieht, wo das Fenster über den ersten oder letzten Abtastwert "
                    "hinausreicht."
                ),
                "choices": {"shrink": "Fenster verkürzen", "cut": "abschneiden"},
            },
        },
    },
}
