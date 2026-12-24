"""The highest and the lowest value, and the mean as a line."""

import numpy as np

NAME = "Extremes"
SETTINGS = {
    "mean": True,
}


def process(series, mean):
    known = np.isfinite(series.values)
    if not known.any():
        raise ValueError("the series has no values")
    time, values = series.time[known], series.values[known]
    unit = " " + series.unit if series.unit else ""

    def at(i, name):
        text = "%s %.4g%s" % (name, values[i], unit)
        return {"x": time[i], "y": values[i], "label": text}

    found = [at(np.argmax(values), "Max"), at(np.argmin(values), "Min")]
    if mean:
        middle = np.mean(values)
        found.append({"y": middle, "label": "Mean %.4g%s" % (middle, unit)})
    return found


TRANSLATIONS = {
    "de": {
        "name": "Extremwerte",
        "description": "Der höchste und der niedrigste Wert sowie der Mittelwert als Linie.",
        "settings": {"mean": "Mittelwert"},
        "results": {"Max {}": "Max. {}", "Min {}": "Min. {}", "Mean {}": "Mittelwert {}"},
    },
}
