"""Key figures of every series of numbers in a file that a search finds, such as the mean of
each."""

from _shared import figures_of, search

NAME = "File overview"
INPUT = "file"
SETTINGS = {
    "called": "*",
    "figures": "max",
}


def process(dataset, called, figures):
    found = {}
    for series in search(dataset, called):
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
        "name": "Dateiübersicht",
        "description": (
            "Kennzahlen aller Zeitreihen aus Zahlen einer Datei, die eine Suche findet, etwa deren "
            "Höchstwerte."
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
