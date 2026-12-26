"""The highest peaks, or the lowest: of a time series, a spectrum or a histogram, with a label of
your own beside each: its value, where it is, or any text.

Two of them are at least the distance apart. What is no higher than the least height, in % from the
lowest value to the highest, is no peak but noise.
"""

import numpy as np

from _shared import besides, fill, readable

NAME = "Peaks"
INPUT = "any"
SETTINGS = {
    "count": 5,
    "look_for": ["highest", "lowest"],
    "apart": 2.0,
    "apart_in": ["% of the x axis", "units of the x axis"],
    "least_height": 1.0,
    "mark": ["point", "line"],
    "label": "",
    "note": "Peak {n}: {value} {unit} at {at} {x_unit}",
    "colors": ["one color", "each its own"],
}


def process(given, count, look_for, apart, apart_in, least_height, mark, label, note, colors):
    if given.kind == "heat map":
        raise ValueError("a heat map has no peaks")
    known = np.isfinite(given.x) & np.isfinite(given.y)
    x, y = given.x[known], given.y[known]
    if len(y) < 3:
        return []
    up = y if look_for == "highest" else -y
    # A peak is above the sample before it, and not below the next one.
    peaks = np.flatnonzero((up[1:-1] > up[:-2]) & (up[1:-1] >= up[2:])) + 1
    peaks = peaks[up[peaks] > up.min() + (up.max() - up.min()) * least_height / 100]
    if apart_in.startswith("%"):
        apart = (x.max() - x.min()) * apart / 100
    found = []
    for i in peaks[np.argsort(-up[peaks], kind="stable")]:
        if len(found) >= count:
            break
        if all(abs(x[i] - x[j]) >= apart for j in found):
            found.append(i)
    note = besides(note, label, SETTINGS)
    if not label:
        # Over time it is the value that is of interest, in a spectrum the frequency.
        label = "{value} {unit}" if given.kind == "series" else "{at} {x_unit}"

    def marked(n, i):
        says = {
            "n": n,
            "value": y[i],
            "unit": readable(given.unit),
            "at": x[i],
            "x_unit": readable(given.x_unit),
            "name": given.name,
        }
        out = {"x": x[i], "label": fill(label, **says), "note": fill(note, **says)}
        out["color"] = n if colors == "each its own" else None
        return dict(out, y=y[i]) if mark == "point" else out

    return [marked(n, i) for n, i in enumerate(found, 1)]


TRANSLATIONS = {
    "en": {
        "settings": {
            "count": {"name": "Count", "description": "So many of them at the most."},
            "look_for": {
                "name": "Look for",
                "description": "Peaks upwards, or the lowest points between them.",
            },
            "apart": {
                "name": "Apart",
                "description": "How far two of them are apart at least, in what Apart in says.",
            },
            "apart_in": {
                "name": "Apart in",
                "description": (
                    "A share of the whole x axis, or its own unit, such as seconds or Hz."
                ),
            },
            "least_height": {
                "name": "Least height",
                "description": (
                    "In % of the way from the lowest value to the highest. What is lower is left "
                    "out."
                ),
            },
            "mark": {"name": "Mark as", "description": "A point, or a line over the whole height."},
            "label": {
                "name": "Label",
                "description": (
                    "What stands beside each: any text, in which {n}, {value}, {unit}, {at}, "
                    "{x_unit} and {name} are filled in, as in \"{at:.0f} Hz: {value:.2f}\". Empty "
                    "is the value of a time series, and of an analysis the place on the x axis."
                ),
            },
            "note": {
                "name": "Note",
                "description": (
                    "What is said besides, where there is room for it and under the pointer. The "
                    "same is filled in as in the label. The usual note is left out beside a label "
                    "of your own."
                ),
            },
            "colors": {
                "name": "Colors",
                "description": (
                    "One for all, which can be chosen in the list; or one for each, which the first, "
                    "the second and so on have in every series and every analysis."
                ),
            },
        },
    },
    "de": {
        "name": "Spitzenwerte",
        "description": (
            "Die höchsten oder die niedrigsten Spitzen einer Zeitreihe, eines Spektrums oder eines "
            "Histogramms, mit frei wählbarer Beschriftung: Wert, Stelle oder beliebiger Text."
        ),
        "notes": (
            "Zwei Spitzen haben mindestens den Mindestabstand voneinander. Was die Mindesthöhe "
            "nicht überschreitet, in % vom niedrigsten bis zum höchsten Wert, gilt als Rauschen."
        ),
        "settings": {
            "count": {"name": "Anzahl", "description": "So viele höchstens."},
            "look_for": {
                "name": "Suchen",
                "description": "Spitzen nach oben oder die niedrigsten Stellen dazwischen.",
                "choices": {"highest": "höchste", "lowest": "niedrigste"},
            },
            "apart": {
                "name": "Mindestabstand",
                "description": "Wie weit zwei Spitzen mindestens auseinanderliegen.",
            },
            "apart_in": {
                "name": "Abstand in",
                "description": (
                    "Anteil der ganzen x-Achse oder deren Einheit, etwa Sekunden oder Hz."
                ),
                "choices": {
                    "% of the x axis": "% der x-Achse",
                    "units of the x axis": "Einheit der x-Achse",
                },
            },
            "least_height": {
                "name": "Mindesthöhe",
                "description": "In % vom niedrigsten bis zum höchsten Wert. Niedrigere entfallen.",
            },
            "mark": {
                "name": "Markieren als",
                "description": "Ein Punkt oder eine Linie über die ganze Höhe.",
                "choices": {"point": "Punkt", "line": "Linie"},
            },
            "label": {
                "name": "Beschriftung",
                "description": (
                    "Beliebiger Text, in den {n}, {value}, {unit}, {at}, {x_unit} und {name} "
                    "eingesetzt werden, zum Beispiel „{at:.0f} Hz: {value:.2f}“. Leer ist es bei "
                    "einer Zeitreihe der Wert und bei einer Analyse die Stelle auf der x-Achse."
                ),
            },
            "note": {
                "name": "Hinweis",
                "description": (
                    "Was zusätzlich angezeigt wird, wo Platz ist und unter dem Zeiger. Es wird "
                    "dasselbe eingesetzt wie in der Beschriftung. Neben einer eigenen Beschriftung "
                    "entfällt der voreingestellte Hinweis."
                ),
            },
            "colors": {
                "name": "Farben",
                "description": (
                    "Eine für alle, die in der Liste gewählt werden kann; oder jeweils eine eigene, "
                    "die erste, zweite und so weiter in jeder Zeitreihe und Analyse dieselbe."
                ),
                "choices": {"one color": "eine Farbe", "each its own": "jeweils eigene"},
            },
        },
        "results": {"Peak {}: {} at {}": "Spitze {}: {} bei {}"},
    },
}
