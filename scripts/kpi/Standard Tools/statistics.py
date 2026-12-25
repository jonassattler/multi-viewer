"""Key figures of a series: minimum, maximum, mean, median, standard deviation, RMS, percentiles,
sum, integral, duration and when the highest value was, whichever are wanted."""

from _shared import figures_of

NAME = "Statistics"
SETTINGS = {"figures": "min, max, mean, std, rms"}


def process(series, figures):
    return figures_of(series, figures)


TRANSLATIONS = {
    "en": {
        "settings": {
            "figures": {
                "name": "Figures",
                "description": (
                    "Which ones, with commas between them: min, max, mean, median, std, rms, "
                    "range, sum, first, last, change, integral, min_at, max_at (when that was), "
                    "duration, samples, and percentiles as p95."
                ),
            },
        },
    },
    "de": {
        "name": "Statistik",
        "description": (
            "Kennzahlen einer Zeitreihe: Minimum, Maximum, Mittelwert, Median, Standardabweichung, "
            "Effektivwert, Perzentile, Summe, Integral, Dauer und der Zeitpunkt des Höchstwerts, "
            "je nach Auswahl."
        ),
        "settings": {
            "figures": {
                "name": "Kennzahlen",
                "description": (
                    "Welche, durch Kommas getrennt: min, max, mean, median, std, rms, range, sum, "
                    "first, last, change, integral, min_at, max_at (wann das war), duration, "
                    "samples und Perzentile wie p95."
                ),
            },
        },
        "results": {
            "Minimum": "Minimum",
            "Maximum": "Maximum",
            "Mean": "Mittelwert",
            "Median": "Median",
            "Standard deviation": "Standardabweichung",
            "RMS": "Effektivwert",
            "Range": "Spannweite",
            "Sum": "Summe",
            "First": "Erster Wert",
            "Last": "Letzter Wert",
            "Change": "Änderung",
            "Integral": "Integral",
            "Time of minimum": "Zeit des Minimums",
            "Time of maximum": "Zeit des Maximums",
            "Duration": "Dauer",
            "Samples": "Abtastwerte",
            "{} % percentile": "{}-%-Perzentil",
        },
    },
}
