"""The lowest, the highest and the mean value, and how far the values are spread around it."""

import numpy as np

NAME = "Statistics"


def process(series):
    values = series.values[np.isfinite(series.values)]
    if len(values) == 0:
        # The names are there all the same: the row goes into the table with the others, empty.
        return dict.fromkeys(["Minimum", "Maximum", "Mean", "Standard deviation", "RMS"])
    return {
        "Minimum": (values.min(), series.unit),
        "Maximum": (values.max(), series.unit),
        "Mean": (values.mean(), series.unit),
        "Standard deviation": (values.std(), series.unit),
        "RMS": (np.sqrt(np.mean(values**2)), series.unit),
    }


TRANSLATIONS = {
    "de": {
        "name": "Statistik",
        "description": (
            "Der niedrigste, der höchste und der mittlere Wert sowie die Streuung der Werte darum."
        ),
        "results": {
            "Minimum": "Minimum",
            "Maximum": "Maximum",
            "Mean": "Mittelwert",
            "Standard deviation": "Standardabweichung",
            "RMS": "Effektivwert",
        },
    },
}
