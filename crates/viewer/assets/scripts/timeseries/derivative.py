"""Derivative over time, from the samples on both sides of each one.

Once more for the second derivative: run the script on its own result.
"""

import numpy as np

NAME = "Derivative"


def process(series):
    if len(series.values) < 2:
        raise ValueError("a derivative needs at least two samples")
    # Samples at the same time have no slope between them: the first of them is kept.
    keep = np.concatenate(([True], np.diff(series.time) > 0))
    time, values = series.time[keep], series.values[keep]
    if len(time) < 2:
        raise ValueError("all samples are at the same time")
    per = series.time_unit or "1"
    return {
        "values": np.gradient(values, time),
        "time": time,
        # Of values in no unit the derivative is in none either.
        "unit": f"{series.unit}/{per}" if series.unit else None,
    }


TRANSLATIONS = {
    "de": {
        "name": "Ableitung",
        "description": "Ableitung nach der Zeit, aus den Abtastwerten beiderseits jedes Punktes.",
        "notes": (
            "Für die zweite Ableitung führen Sie das Skript mit seinem eigenen Ergebnis noch "
            "einmal aus."
        ),
    },
}
