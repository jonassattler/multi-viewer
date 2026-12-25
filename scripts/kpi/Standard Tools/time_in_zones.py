"""For how long the values were in each of some zones, such as those of a heart rate, what share of
the time that is, or how often they came into it."""

import numpy as np

from _shared import lasting

NAME = "Time in zones"
SETTINGS = {
    "limits": "100, 120, 140, 160",
    "show": ["time", "share", "visits"],
    "longest_gap": 0.0,
}


def process(series, limits, show, longest_gap):
    try:
        limits = sorted({float(limit) for limit in limits.replace(";", ",").split(",")})
    except ValueError:
        raise ValueError("limits are numbers with commas between them, not %r" % limits) from None
    names = ["Below %g" % limits[0]]
    names += ["%g to %g" % pair for pair in zip(limits, limits[1:])]
    names.append("From %g" % limits[-1])

    known = np.isfinite(series.values)
    zone = np.searchsorted(limits, series.values[known], side="right")
    if show == "visits":
        # One begins wherever the zone is another than before.
        begins = np.append(True, zone[1:] != zone[:-1])[: len(zone)]
        counts = np.bincount(zone[begins], minlength=len(names))
        return {name + " (visits)": count for name, count in zip(names, counts)}
    times = np.bincount(zone, lasting(series.time, longest_gap)[known], minlength=len(names))
    if show == "share":
        total = times.sum()
        shares = [(100 * time / total, "%") if total > 0 else None for time in times]
        return {name + " (share)": share for name, share in zip(names, shares)}
    return {name: (time, series.time_unit) for name, time in zip(names, times)}


TRANSLATIONS = {
    "en": {
        "settings": {
            "limits": {
                "name": "Limits",
                "description": (
                    "Where one zone ends and the next begins, in the unit of the series, with "
                    "commas between them."
                ),
            },
            "show": {
                "name": "Show",
                "description": (
                    "For how long the values were in each zone, what share of the time in %, or "
                    "how many times they came into it."
                ),
            },
            "longest_gap": {
                "name": "Longest gap",
                "description": (
                    "Two samples further apart than this have a gap between them, which does not "
                    "count. In the unit of the time; 0 is ten times as far as usual."
                ),
            },
        },
    },
    "de": {
        "name": "Zeit in Zonen",
        "description": (
            "Wie lange die Werte in jeder von mehreren Zonen lagen, zum Beispiel denen einer "
            "Herzfrequenz, welcher Anteil der Zeit das ist oder wie oft sie hineinkamen."
        ),
        "settings": {
            "limits": {
                "name": "Grenzen",
                "description": (
                    "Wo eine Zone endet und die nächste beginnt, in der Einheit der Zeitreihe, "
                    "durch Kommas getrennt."
                ),
            },
            "show": {
                "name": "Anzeigen",
                "description": (
                    "Wie lange die Werte in jeder Zone lagen, welcher Anteil der Zeit in % das ist "
                    "oder wie oft sie hineinkamen."
                ),
                "choices": {"time": "Zeit", "share": "Anteil", "visits": "Besuche"},
            },
            "longest_gap": {
                "name": "Längste Lücke",
                "description": (
                    "Zwischen Abtastwerten mit größerem Abstand liegt eine Lücke, die nicht zählt. "
                    "In der Einheit der Zeit; 0 steht für das Zehnfache des üblichen Abstands."
                ),
            },
        },
        "results": {
            "Below {} (share)": "Unter {} (Anteil)",
            "{} to {} (share)": "{} bis {} (Anteil)",
            "From {} (share)": "Ab {} (Anteil)",
            "Below {} (visits)": "Unter {} (Besuche)",
            "{} to {} (visits)": "{} bis {} (Besuche)",
            "From {} (visits)": "Ab {} (Besuche)",
            "Below {}": "Unter {}",
            "{} to {}": "{} bis {}",
            "From {}": "Ab {}",
        },
    },
}
