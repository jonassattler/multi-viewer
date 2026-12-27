"""One expression of several series over another, such as the power over the speed, or a spectrum
over its frequencies: both are Python with numpy.

A series of the list is written by its number, series[0]; by its alias, series["speed"], or speed
alone where that is a Python name; or by its name as it stands in the list, series["Engine/Speed"].
The groups in it can be left out where no other series of the list is called so.

t is the time and np is numpy. x and y need as many values as one another, but not one for each
point in time.

x as speed and y as speed * torque: the power over the speed, best as points.

x as np.fft.rfftfreq(len(t), t[1] - t[0]) and y as np.abs(np.fft.rfft(series[0])): a spectrum.

x as np.sort(speed) and y as np.linspace(0, 100, len(t)): how many percent of the values are below
each.

The values are the numbers as they are in the file: units are not converted.

EXPRESSIONS.md in the scripts folder has more examples and every function there is.
"""

import numpy as np
from multi_viewer import Channels, evaluate

from _times import HOW, brought_together

NAME = "Expression"
INPUT = "series, group or file"
TAKES = "anything"
SETTINGS = {
    "series": Channels(),
    "x": "t",
    "y": "series[0]",
    "show": ["line", "points"],
    "times": list(HOW),
    "times_of": "0",
    "tolerance": 0.0,
    "x_label": "",
    "x_unit": "",
    "y_label": "",
    "unit": "",
}


def process(given, series, x, y, show, times, times_of, tolerance, x_label, x_unit, y_label, unit):
    both = brought_together(series, times, times_of, tolerance)
    names = both.variables()
    over = one_row("x", evaluate(x, names))
    values = one_row("y", evaluate(y, names))
    # A single number is that everywhere, as a limit is.
    if len(values) == 1 and len(over) > 1:
        values = np.full(len(over), values[0])
    if len(over) != len(values):
        raise ValueError(
            "x gives %d values and y %d: each point needs one of both" % (len(over), len(values))
        )
    of_time = x.strip() == "t"
    return {
        "x": over,
        "y": np.where(np.isfinite(values), values, np.nan),
        "style": "points" if show == "points" else "line",
        "x_label": x_label.strip() or ("Time" if of_time else x.strip()),
        "x_unit": x_unit.strip() or (both.time_unit if of_time else None),
        "label": y_label.strip() or y.strip(),
        "unit": unit.strip() or None,
    }


def one_row(name, values):
    values = np.asarray(values)
    if values.dtype.kind == "c":
        raise ValueError(
            "%s gives complex numbers: take np.abs, np.angle, np.real or np.imag of them" % name
        )
    if values.dtype.kind not in "biuf":
        raise ValueError(
            "%s gives no numbers: compare a text, or take a field of a compound" % name
        )
    if values.ndim > 1:
        shape = " by ".join(map(str, values.shape))
        raise ValueError("%s gives an array of %s values, and not one row of them" % (name, shape))
    return np.atleast_1d(values).astype(float)


TRANSLATIONS = {
    "en": {
        "settings": {
            "series": {
                "name": "Series",
                "description": (
                    "The series the expression is of, in this order: the first is series[0]. Each "
                    "can have an alias, which is another name for it in the expression."
                ),
            },
            "x": {
                "name": "x",
                "description": (
                    "What is along the x axis: an expression as that of y. t is the time."
                ),
            },
            "y": {
                "name": "y",
                "description": (
                    'Python with numpy as np, such as series[0] * series["speed"] or '
                    "np.where(speed > 5, torque, np.nan). A series is written by its number, its "
                    "alias or its name, and an alias that is a Python name by itself."
                ),
            },
            "show": {
                "name": "Show",
                "description": "The points joined by a line in their order, or the points alone.",
            },
            "times": {
                "name": "Different times",
                "description": (
                    "What is done where the series have other times than one another, before x and "
                    "y are worked out. Nothing is made up before the first sample of a series or "
                    "after its last one: there is a gap."
                ),
            },
            "times_of": {
                "name": "Times of",
                "description": (
                    "The number, the alias or the name of the series whose times are taken, where "
                    "the others are interpolated or read at the previous or the nearest value."
                ),
            },
            "tolerance": {
                "name": "Tolerance",
                "description": (
                    "By how much two points in time can differ and still be the same, in the unit "
                    "of the time."
                ),
            },
            "x_label": {
                "name": "Name of x",
                "description": "What the x axis is called. Empty is the expression.",
            },
            "x_unit": {
                "name": "Unit of x",
                "description": "The unit of x, such as Hz. Empty is none, and for t that of the time.",
            },
            "y_label": {
                "name": "Name of y",
                "description": "What the y axis is called. Empty is the expression.",
            },
            "unit": {
                "name": "Unit of y",
                "description": "The unit of y, such as kW. Empty is none.",
            },
        },
    },
    "de": {
        "name": "Ausdruck",
        "description": (
            "Ein Ausdruck aus mehreren Zeitreihen über einem anderen, etwa die Leistung über der "
            "Drehzahl oder ein Spektrum über seinen Frequenzen: beide sind Python mit numpy."
        ),
        "notes": (
            "Eine Zeitreihe der Liste wird mit ihrer Nummer geschrieben, series[0]; mit ihrem "
            'Alias, series["speed"], oder nur speed, wo das ein Python-Name ist; oder mit ihrem '
            'Namen, wie er in der Liste steht, series["Engine/Speed"]. Die Gruppen darin können '
            "wegbleiben, wenn keine andere Zeitreihe der Liste so heißt.\n\n"
            "t ist die Zeit und np ist numpy. x und y brauchen gleich viele Werte, aber nicht "
            "einen für jeden Zeitpunkt.\n\n"
            "speed als x und speed * torque als y: die Leistung über der Geschwindigkeit, am "
            "besten als Punkte.\n\n"
            "np.fft.rfftfreq(len(t), t[1] - t[0]) als x und np.abs(np.fft.rfft(series[0])) als y: "
            "ein Spektrum.\n\n"
            "np.sort(speed) als x und np.linspace(0, 100, len(t)) als y: wie viel Prozent der "
            "Werte unter jedem liegen.\n\n"
            "Gerechnet wird mit den Zahlen der Datei: Einheiten werden nicht umgerechnet.\n\n"
            "EXPRESSIONS.md im Ordner der Skripte hat weitere Beispiele und alle Funktionen, die "
            "es gibt (auf Englisch)."
        ),
        "settings": {
            "series": {
                "name": "Zeitreihen",
                "description": (
                    "Die Zeitreihen des Ausdrucks in dieser Reihenfolge: die erste ist series[0]. "
                    "Jede kann einen Alias haben, einen anderen Namen dafür im Ausdruck."
                ),
            },
            "x": {
                "name": "x",
                "description": (
                    "Was auf der x-Achse liegt: ein Ausdruck wie der für y. t ist die Zeit."
                ),
            },
            "y": {
                "name": "y",
                "description": (
                    'Python mit numpy als np, etwa series[0] * series["speed"] oder np.where(speed '
                    "> 5, torque, np.nan). Eine Zeitreihe wird mit ihrer Nummer, ihrem Alias oder "
                    "ihrem Namen geschrieben, ein Alias, der ein Python-Name ist, auch allein."
                ),
            },
            "show": {
                "name": "Darstellung",
                "description": (
                    "Die Punkte in ihrer Reihenfolge durch eine Linie verbunden, oder nur die "
                    "Punkte."
                ),
                "choices": {"line": "Linie", "points": "Punkte"},
            },
            "times": {
                "name": "Andere Zeitpunkte",
                "description": (
                    "Was geschieht, wenn die Zeitreihen nicht dieselben Zeitpunkte haben, bevor x "
                    "und y berechnet werden. Vor dem ersten Messwert einer Zeitreihe und nach "
                    "ihrem letzten wird nichts erfunden: dort ist eine Lücke."
                ),
                "choices": {
                    "must be the same": "müssen gleich sein",
                    "shared points only": "nur gemeinsame",
                    "interpolate": "interpolieren",
                    "previous value": "vorheriger Wert",
                    "nearest value": "nächstliegender Wert",
                    "interpolate at all points": "an allen interpolieren",
                },
            },
            "times_of": {
                "name": "Zeitpunkte von",
                "description": (
                    "Nummer, Alias oder Name der Zeitreihe, deren Zeitpunkte genommen werden, wo "
                    "die anderen interpoliert oder beim vorherigen oder nächstliegenden Wert "
                    "gelesen werden."
                ),
            },
            "tolerance": {
                "name": "Toleranz",
                "description": (
                    "Um wie viel zwei Zeitpunkte abweichen dürfen und noch derselbe sind, in der "
                    "Einheit der Zeit."
                ),
            },
            "x_label": {
                "name": "Name von x",
                "description": "Wie die x-Achse heißt. Leer steht für den Ausdruck.",
            },
            "x_unit": {
                "name": "Einheit von x",
                "description": (
                    "Die Einheit von x, etwa Hz. Leer steht für keine, bei t für die der Zeit."
                ),
            },
            "y_label": {
                "name": "Name von y",
                "description": "Wie die y-Achse heißt. Leer steht für den Ausdruck.",
            },
            "unit": {
                "name": "Einheit von y",
                "description": "Die Einheit von y, etwa kW. Leer steht für keine.",
            },
        },
    },
}
