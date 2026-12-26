"""The highest and the lowest value, each with a label of your own, and the mean or the median as a
line."""

import numpy as np

from _shared import DOWN, UP, fill, readable

NAME = "Extremes"
INPUT = "any"
SETTINGS = {
    "look_for": ["highest and lowest", "highest", "lowest"],
    "mark": ["point", "line"],
    "label": "{which} {value} {unit}",
    "note": "",
    "mean": False,
    "median": False,
    "colors": ["one color", "each its own"],
}
# What each has if it has one of its own.
COLORS = {"Max": UP, "Min": DOWN, "Mean": "Purple", "Median": "Green"}


def process(given, look_for, mark, label, note, mean, median, colors):
    if given.kind == "heat map":
        raise ValueError("a heat map has no x and y to mark")
    known = np.isfinite(given.x) & np.isfinite(given.y)
    if not known.any():
        raise ValueError("the series has no values")
    x, y = given.x[known], given.y[known]
    unit = readable(given.unit)
    color = COLORS if colors == "each its own" else {}

    def at(i, which):
        says = {
            "which": which,
            "value": y[i],
            "unit": unit,
            "at": x[i],
            "x_unit": readable(given.x_unit),
            "name": given.name,
        }
        out = {"x": x[i], "label": fill(label, **says), "note": fill(note, **says)}
        out["color"] = color.get(which)
        return dict(out, y=y[i]) if mark == "point" else out

    found = []
    if "highest" in look_for:
        found.append(at(np.argmax(y), "Max"))
    if "lowest" in look_for:
        found.append(at(np.argmin(y), "Min"))
    for wanted, which, value in ((mean, "Mean", np.mean), (median, "Median", np.median)):
        if wanted:
            middle = value(y)
            says = fill("{which} {value} {unit}", which=which, value=middle, unit=unit)
            found.append({"y": middle, "label": says, "color": color.get(which)})
    return found


TRANSLATIONS = {
    "en": {
        "settings": {
            "look_for": {"name": "Look for", "description": "Which of the two are marked."},
            "mark": {"name": "Mark as", "description": "A point, or a line over the whole height."},
            "label": {
                "name": "Label",
                "description": (
                    "What stands beside each: any text, in which {which} (Max or Min), {value}, "
                    "{unit}, {at}, {x_unit} and {name} are filled in, as in \"Peak load {value} "
                    "{unit}\"."
                ),
            },
            "note": {
                "name": "Note",
                "description": (
                    "What is said besides, where there is room for it and under the pointer. The "
                    "same is filled in as in the label."
                ),
            },
            "mean": {"name": "Mean", "description": "Draw the mean of all values as a line."},
            "median": {"name": "Median", "description": "Draw the median of all values as a line."},
            "colors": {
                "name": "Colors",
                "description": (
                    "One for all, which can be chosen in the list, or one each for the highest and the "
                    "lowest value, the mean and the median."
                ),
            },
        },
    },
    "de": {
        "name": "Extremwerte",
        "description": (
            "Der höchste und der niedrigste Wert mit frei wählbarer Beschriftung sowie Mittelwert "
            "oder Median als Linie."
        ),
        "settings": {
            "look_for": {
                "name": "Suchen",
                "description": "Welcher der beiden Werte markiert wird.",
                "choices": {
                    "highest and lowest": "höchster und niedrigster",
                    "highest": "höchster",
                    "lowest": "niedrigster",
                },
            },
            "mark": {
                "name": "Markieren als",
                "description": "Ein Punkt oder eine Linie über die ganze Höhe.",
                "choices": {"point": "Punkt", "line": "Linie"},
            },
            "label": {
                "name": "Beschriftung",
                "description": (
                    "Beliebiger Text, in den {which} (Max oder Min), {value}, {unit}, {at}, "
                    "{x_unit} und {name} eingesetzt werden, zum Beispiel „Spitzenlast {value} "
                    "{unit}“."
                ),
            },
            "note": {
                "name": "Hinweis",
                "description": (
                    "Was zusätzlich angezeigt wird, wo Platz ist und unter dem Zeiger. Es wird "
                    "dasselbe eingesetzt wie in der Beschriftung."
                ),
            },
            "mean": {
                "name": "Mittelwert",
                "description": "Zeichnet den Mittelwert aller Werte als Linie.",
            },
            "median": {
                "name": "Median",
                "description": "Zeichnet den Median aller Werte als Linie.",
            },
            "colors": {
                "name": "Farben",
                "description": (
                    "Eine für alle, die in der Liste gewählt werden kann, oder je eine für den "
                    "höchsten und den niedrigsten Wert, den Mittelwert und den Median."
                ),
                "choices": {"one color": "eine Farbe", "each its own": "jeweils eigene"},
            },
        },
        "results": {
            "Max {}": "Max. {}",
            "Min {}": "Min. {}",
            "Mean {}": "Mittelwert {}",
            "Median {}": "Median {}",
        },
    },
}
