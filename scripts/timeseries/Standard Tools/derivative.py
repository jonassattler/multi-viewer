"""Derivative over time: how fast the series rises or falls. Of a speed it is the acceleration.

Without smoothing it is taken from the samples on both sides of each one. Noise grows much in a
derivative: smoothing takes the slope of the straight line through all samples of a window instead.
"""

import numpy as np

from _shared import in_unit, windows

NAME = "Derivative"
SETTINGS = {
    "order": 1,
    "smooth_over": 0.0,
    "per": ["unit of the time", "second", "minute", "hour", "day"],
}


def process(series, order, smooth_over, per):
    if not 1 <= order <= 4:
        raise ValueError("the order is from 1 to 4")
    if len(series.values) < 2:
        raise ValueError("a derivative needs at least two samples")
    # Samples at the same time have no slope between them: the first of them is kept.
    keep = np.concatenate(([True], np.diff(series.time) > 0))
    time, values = series.time[keep], series.values[keep]
    if len(time) < 2:
        raise ValueError("all samples are at the same time")
    factor, unit = in_unit(series.time_unit, per)
    for _ in range(order):
        if smooth_over > 0:
            values = slopes(time, values, smooth_over) / factor
        else:
            values = np.gradient(values, time) / factor
    return {
        "values": values,
        "time": time,
        # Of values in no unit the derivative is in none either.
        "unit": series.unit + ("/" + (unit or "1")) * order if series.unit else None,
    }


def slopes(time, values, window):
    """The slope of the straight line that fits the samples of each window best."""
    known = np.isfinite(values)
    if known.sum() < 2:
        return np.full(len(values), np.nan)
    first, last = windows(time, window, True)
    t, y = time - time[0], np.where(known, values - np.mean(values[known]), 0.0)
    t = np.where(known, t, 0.0)

    def total(of):
        sums = np.concatenate(([0.0], np.cumsum(of)))
        return sums[last] - sums[first]

    n, st, sy = total(known.astype(float)), total(t), total(y)
    with np.errstate(invalid="ignore", divide="ignore"):
        out = (total(t * y) - st * sy / n) / (total(t * t) - st * st / n)
    # A window with one sample in it has no slope.
    return np.where(known & (n >= 2) & np.isfinite(out), out, np.nan)


TRANSLATIONS = {
    "en": {
        "settings": {
            "order": {
                "name": "Order",
                "description": (
                    "1 is the slope, 2 the derivative of that, such as the acceleration of a "
                    "position."
                ),
            },
            "smooth_over": {
                "name": "Smooth over",
                "description": (
                    "How long the window is that each slope is taken from, in the unit of the "
                    "time. 0 is no smoothing."
                ),
            },
            "per": {
                "name": "Per",
                "description": (
                    "What the rate is told in: °C per hour of a time in seconds, for example."
                ),
            },
        },
    },
    "de": {
        "name": "Ableitung",
        "description": (
            "Ableitung nach der Zeit: wie schnell die Zeitreihe steigt oder fällt. Bei einer "
            "Geschwindigkeit ist das die Beschleunigung."
        ),
        "notes": (
            "Ohne Glättung aus den Abtastwerten beiderseits jedes Punktes. Eine Ableitung "
            "verstärkt Rauschen: Mit Glättung ist sie die Steigung der Geraden durch alle "
            "Abtastwerte eines Fensters."
        ),
        "settings": {
            "order": {
                "name": "Ordnung",
                "description": (
                    "1 ist die Steigung, 2 deren Ableitung, etwa die Beschleunigung aus einer "
                    "Position."
                ),
            },
            "smooth_over": {
                "name": "Glätten über",
                "description": (
                    "Wie lang das Fenster für jede Steigung ist, in der Einheit der Zeit. 0 steht "
                    "für keine Glättung."
                ),
            },
            "per": {
                "name": "Pro",
                "description": "Worauf sich die Änderung bezieht, zum Beispiel °C pro Stunde.",
                "choices": {
                    "unit of the time": "Einheit der Zeit",
                    "second": "Sekunde",
                    "minute": "Minute",
                    "hour": "Stunde",
                    "day": "Tag",
                },
            },
        },
    },
}
