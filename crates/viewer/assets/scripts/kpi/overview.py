"""How long a group was recorded, and the mean of each series of numbers in it."""

import numpy as np

NAME = "Overview"
INPUT = "group"


def process(group):
    found = {"Duration": None}
    longest = 0.0
    for series in group.find("*"):
        if not series.is_number or series.is_time or len(series) == 0:
            continue
        lasts = float(np.ptp(series.time))
        if series.time_unit == "s" and lasts > longest:
            longest = lasts
            found["Duration"] = (lasts, "s")
        known = series.values[np.isfinite(series.values)]
        found["Mean " + series.name] = (known.mean() if len(known) else None, series.unit)
    return found


TRANSLATIONS = {
    "de": {
        "name": "Übersicht",
        "description": (
            "Wie lange eine Gruppe aufgezeichnet wurde, und der Mittelwert jeder ihrer Zeitreihen "
            "aus Zahlen."
        ),
        "results": {"Duration": "Dauer", "Mean {}": "Mittelwert {}"},
    },
}
