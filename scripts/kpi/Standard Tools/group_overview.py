"""Key figures of every series of numbers in a group that a search finds, such as the mean of each,
and how long it was recorded."""

from _shared import figures_of, search

NAME = "Group overview"
INPUT = "group"
SETTINGS = {
    "called": "*",
    "figures": "mean",
}


def process(group, called, figures):
    found = {}
    lasts = [s.time[-1] - s.time[0] for s in search(group, "*") if s.time_unit == "s"]
    found["Duration"] = (max(lasts), "s") if lasts else None
    for series in search(group, called):
        for name, value in figures_of(series, figures).items():
            found["%s %s" % (name, series.name)] = value
    return found


TRANSLATIONS = {
    "en": {
        "settings": {
            "called": {
                "name": "Called",
                "description": (
                    "Which series: * is any text, as in *speed*. A * alone is all of them."
                ),
            },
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
        "name": "Gruppenübersicht",
        "description": (
            "Kennzahlen aller Zeitreihen aus Zahlen einer Gruppe, die eine Suche findet, etwa "
            "deren Mittelwerte, und wie lange aufgezeichnet wurde."
        ),
        "settings": {
            "called": {
                "name": "Name",
                "description": (
                    "Welche Zeitreihen: * steht für beliebigen Text, wie in *speed*. Ein * allein "
                    "findet alle."
                ),
            },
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
            "Duration": "Dauer",
            "Minimum {}": "Minimum {}",
            "Maximum {}": "Maximum {}",
            "Mean {}": "Mittelwert {}",
            "Median {}": "Median {}",
            "Standard deviation {}": "Standardabweichung {}",
            "RMS {}": "Effektivwert {}",
            "Range {}": "Spannweite {}",
            "Sum {}": "Summe {}",
            "First {}": "Erster Wert {}",
            "Last {}": "Letzter Wert {}",
            "Change {}": "Änderung {}",
            "Integral {}": "Integral {}",
            "Time of minimum {}": "Zeit des Minimums {}",
            "Time of maximum {}": "Zeit des Maximums {}",
            "Duration {}": "Dauer {}",
            "Samples {}": "Abtastwerte {}",
            "{} % percentile {}": "{}-%-Perzentil {}",
        },
    },
}
