"""The series at evenly spaced times, at a rate of your own, over the time it has."""

import numpy as np

NAME = "Resample"
SETTINGS = {
    "rate": 100.0,
    "between": ["linear", "previous", "nearest"],
}

# More samples than this are taken for a mistake in the rate.
MOST = 50_000_000


def process(series, rate, between):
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
    if between == "linear":
        return {"values": np.interp(new, time, values), "time": new}
    before = np.clip(np.searchsorted(time, new, side="right") - 1, 0, len(time) - 1)
    if between == "nearest":
        after = np.minimum(before + 1, len(time) - 1)
        before = np.where(time[after] - new < new - time[before], after, before)
    return {"values": values[before], "time": new}


TRANSLATIONS = {
    "de": {
        "name": "Neu abtasten",
        "description": (
            "Die Zeitreihe zu gleichmäßig verteilten Zeitpunkten, mit einer frei wählbaren "
            "Abtastrate."
        ),
        "settings": {
            "rate": "Abtastrate",
            "between": {
                "name": "Interpolation",
                "choices": {
                    "linear": "linear",
                    "previous": "vorheriger Wert",
                    "nearest": "nächster Wert",
                },
            },
        },
    },
}
