"""For how long the values were in each of some zones, such as those of a heart rate."""

import numpy as np

NAME = "Time in zones"
SETTINGS = {
    "limits": "100, 120, 140, 160",
    "longest_gap": 60.0,
}


def process(series, limits, longest_gap):
    try:
        limits = sorted({float(limit) for limit in limits.replace(";", ",").split(",")})
    except ValueError:
        raise ValueError("limits are numbers with commas between them, not %r" % limits) from None
    names = ["Below %g" % limits[0]]
    names += ["%g to %g" % pair for pair in zip(limits, limits[1:])]
    names.append("From %g" % limits[-1])

    # A value holds until the next one, unless that is so late that nothing was recorded between.
    held = np.diff(series.time)
    known = np.isfinite(series.values[:-1]) & (held > 0) & (held <= longest_gap)
    zone = np.searchsorted(limits, series.values[:-1][known], side="right")
    times = np.bincount(zone, held[known], minlength=len(names))
    return {name: (time, series.time_unit) for name, time in zip(names, times)}


TRANSLATIONS = {
    "de": {
        "name": "Zeit in Zonen",
        "description": (
            "Wie lange die Werte in jeder von mehreren Zonen lagen, zum Beispiel denen einer "
            "Herzfrequenz."
        ),
        "settings": {"limits": "Grenzen", "longest_gap": "Längste Lücke"},
        "results": {"Below {}": "Unter {}", "{} to {}": "{} bis {}", "From {}": "Ab {}"},
    },
}
