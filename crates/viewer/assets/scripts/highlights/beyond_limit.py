"""Where the series is beyond a limit, and the limit itself.

Two stretches with less than the pause between them are one.
"""

import numpy as np

NAME = "Beyond limit"
SETTINGS = {
    "limit": 1.0,
    "look": ["above", "below"],
    "pause": 0.0,
}


def process(series, limit, look, pause):
    # A sample without a value is not beyond anything.
    beyond = series.values > limit if look == "above" else series.values < limit
    edges = np.flatnonzero(np.diff(np.concatenate(([False], beyond, [False])).astype(int)))
    first, last = edges[::2], edges[1::2] - 1
    if len(first) and pause > 0:
        new = np.concatenate(([True], series.time[first[1:]] - series.time[last[:-1]] >= pause))
        first, last = first[new], last[np.append(new[1:], True)]
    unit = " " + series.unit if series.unit else ""
    found = [{"y": limit, "label": "Limit %.4g%s" % (limit, unit)}]
    for n, (a, b) in enumerate(zip(first, last), 1):
        inside = series.values[a : b + 1]
        most = np.nanmax(inside) if look == "above" else np.nanmin(inside)
        found.append(
            {
                "x": (series.time[a], series.time[b]),
                "label": "%d" % n,
                "note": "%.4g %s long, up to %.4g%s"
                % (series.time[b] - series.time[a], series.time_unit, most, unit),
            }
        )
    return found


TRANSLATIONS = {
    "de": {
        "name": "Grenzwertverletzung",
        "description": (
            "Wo die Zeitreihe einen Grenzwert über- oder unterschreitet, und der Grenzwert selbst."
        ),
        "notes": "Zwei Abschnitte, zwischen denen weniger als die Pause liegt, gelten als einer.",
        "settings": {
            "limit": "Grenzwert",
            "look": {"name": "Suchen", "choices": {"above": "darüber", "below": "darunter"}},
            "pause": "Pause",
        },
        "results": {"Limit {}": "Grenzwert {}", "{} long, up to {}": "{} lang, bis {}"},
    },
}
