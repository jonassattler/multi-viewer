"""The series at evenly spaced times: at a rate, or one sample every so often. Each is what the
series is at that time, or the mean, the highest or the lowest of all samples until the next one."""

import numpy as np

from _shared import MOST

NAME = "Resample"
SETTINGS = {
    "rate": 100.0,
    "every": 0.0,
    "take": ["linear", "previous", "nearest", "mean", "highest", "lowest"],
}


def process(series, rate, every, take):
    if every > 0:
        rate = 1 / every
    if rate <= 0:
        raise ValueError("the rate must be above 0")
    known = np.isfinite(series.values) & np.isfinite(series.time)
    time, values = series.time[known], series.values[known]
    if len(time) == 0:
        raise ValueError("the series has no values")
    count = np.floor((time[-1] - time[0]) * rate * (1 + 1e-12)) + 1
    if count > MOST:
        raise ValueError("%g samples: choose a lower rate" % count)
    new = time[0] + np.arange(int(count)) / rate
    if take == "linear":
        return {"values": np.interp(new, time, values), "time": new}
    if take in ("mean", "highest", "lowest"):
        return of_each(time, values, new, rate, take)
    before = np.clip(np.searchsorted(time, new, side="right") - 1, 0, len(time) - 1)
    if take == "nearest":
        after = np.minimum(before + 1, len(time) - 1)
        before = np.where(time[after] - new < new - time[before], after, before)
    return {"values": values[before], "time": new}


def of_each(time, values, new, rate, take):
    """What the samples in each piece of time come to, in the middle of it."""
    # The times are rounded: one that is at the start of a piece is in it.
    piece = np.floor((time - time[0]) * rate * (1 + 1e-12) + 1e-9).astype(int)
    piece = np.minimum(piece, len(new) - 1)
    counts = np.bincount(piece, minlength=len(new))
    if take == "mean":
        with np.errstate(invalid="ignore", divide="ignore"):
            out = np.bincount(piece, values, minlength=len(new)) / counts
    else:
        out = np.full(len(new), -np.inf if take == "highest" else np.inf)
        (np.maximum if take == "highest" else np.minimum).at(out, piece, values)
    # Where nothing was recorded there is a gap.
    return {"values": np.where(counts > 0, out, np.nan), "time": new + 0.5 / rate}


TRANSLATIONS = {
    "en": {
        "settings": {
            "rate": {
                "name": "Rate",
                "description": (
                    "Samples in each unit of the time: 100 is 100 Hz if that is in seconds."
                ),
            },
            "every": {
                "name": "Every",
                "description": (
                    "How far apart the samples are, in the unit of the time: 60 is one a minute if "
                    "that is in seconds. Used instead of the rate unless it is 0."
                ),
            },
            "take": {
                "name": "Take",
                "description": (
                    "What the series is at each time: on the line between two samples, the "
                    "previous or the nearest sample; or the mean, the highest or the lowest of all "
                    "samples in each piece of time, which then has its time in its middle."
                ),
            },
        },
    },
    "de": {
        "name": "Neu abtasten",
        "description": (
            "Die Zeitreihe zu gleichmäßig verteilten Zeitpunkten, mit einer Abtastrate oder einem "
            "festen Abstand: der Wert zu dieser Zeit oder Mittel-, Höchst- oder Tiefstwert aller "
            "Abtastwerte bis zum nächsten."
        ),
        "settings": {
            "rate": {
                "name": "Abtastrate",
                "description": (
                    "Abtastwerte je Einheit der Zeit: 100 sind 100 Hz, wenn diese Sekunden ist."
                ),
            },
            "every": {
                "name": "Abstand",
                "description": (
                    "Zeit zwischen zwei Abtastwerten, in der Einheit der Zeit. Gilt anstelle der "
                    "Abtastrate, sofern er nicht 0 ist."
                ),
            },
            "take": {
                "name": "Wert",
                "description": (
                    "Der Wert zu jedem Zeitpunkt oder der Mittel-, Höchst- oder Tiefstwert jedes "
                    "Zeitabschnitts, dessen Zeitpunkt dann seine Mitte ist."
                ),
                "choices": {
                    "linear": "linear",
                    "previous": "vorheriger Wert",
                    "nearest": "nächster Wert",
                    "mean": "Mittelwert",
                    "highest": "Höchstwert",
                    "lowest": "Tiefstwert",
                },
            },
        },
    },
}
