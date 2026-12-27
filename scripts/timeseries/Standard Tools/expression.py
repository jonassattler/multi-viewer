"""A Python expression over one or more series of a file or of a group, such as
series[0] * series[1] or np.hypot(ax, ay). They can be of complex numbers, compounds and texts too.

A series of the list is written by its number, series[0]; by its alias, series["speed"], or speed
alone where that is a Python name; or by its name as it stands in the list, series["Engine/Speed"].
The groups in it can be left out where no other series of the list is called so.

t is the time and np is numpy.

np.where(speed > 5 and gear == 3, torque, np.nan): only where something is so, with a gap elsewhere.

np.gradient(speed, t): how fast it changes.

np.sum(series, axis=0): the sum of all series of the list.

speed - np.nanmean(speed[t < 2]): less its mean before 2 s.

np.abs(series[0]): the magnitude of a complex series; series[0]["a"]["b"] is a field of a compound.

What comes out is one value for each point in time, or a single number, which it then is all the
time. The values are the numbers as they are in the file: units are not converted.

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
    "expression": "series[0]",
    "times": list(HOW),
    "times_of": "0",
    "tolerance": 0.0,
    "unit": "",
}


def process(given, series, expression, times, times_of, tolerance, unit):
    both = brought_together(series, times, times_of, tolerance)
    values = np.asarray(evaluate(expression, both.variables()))
    if values.dtype.kind == "c":
        raise ValueError(
            "this gives complex numbers: take np.abs, np.angle, np.real or np.imag of them"
        )
    if values.dtype.kind not in "biuf":
        raise ValueError("this gives no numbers: compare a text, or take a field of a compound")
    if values.ndim == 0:
        # What came to a single number is that all the time.
        values = np.full(len(both.time), values, dtype=float)
    if values.shape != both.time.shape:
        raise ValueError(
            "this gives %s for %d points in time, and a series has one value for each"
            % (size(values), len(both.time))
        )
    values = values.astype(float)
    # Without one a result has that of the series it was made from.
    none = "1" if given.kind == "series" else None
    return {
        "time": both.time,
        "values": np.where(np.isfinite(values), values, np.nan),
        "unit": unit.strip() or none,
    }


def size(values):
    if values.ndim == 1:
        return "%d values" % len(values)
    return "an array of %s values" % " by ".join(map(str, values.shape))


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
            "expression": {
                "name": "Expression",
                "description": (
                    'Python with numpy as np, such as series[0] * series["speed"] or '
                    "np.where(speed > 5, torque, np.nan). t is the time. A series is written by "
                    "its number, its alias or its name, and an alias that is a Python name by "
                    "itself."
                ),
            },
            "times": {
                "name": "Different times",
                "description": (
                    "What is done where the series have other times than one another. Nothing is "
                    "made up before the first sample of a series or after its last one: the result "
                    "has a gap there."
                ),
            },
            "times_of": {
                "name": "Times of",
                "description": (
                    "The number, the alias or the name of the series whose times the result has, "
                    "where the others are interpolated or read at the previous or the nearest "
                    "value."
                ),
            },
            "tolerance": {
                "name": "Tolerance",
                "description": (
                    "By how much two points in time can differ and still be the same, in the unit "
                    "of the time."
                ),
            },
            "unit": {
                "name": "Unit",
                "description": "The unit of what comes out, such as kW. Empty is none.",
            },
        },
    },
    "de": {
        "name": "Ausdruck",
        "description": (
            "Ein Python-Ausdruck über eine oder mehrere Zeitreihen einer Datei oder einer Gruppe, "
            "etwa series[0] * series[1] oder np.hypot(ax, ay). Sie können auch aus komplexen "
            "Zahlen, Verbünden und Texten sein."
        ),
        "notes": (
            "Eine Zeitreihe der Liste wird mit ihrer Nummer geschrieben, series[0]; mit ihrem "
            'Alias, series["speed"], oder nur speed, wo das ein Python-Name ist; oder mit ihrem '
            'Namen, wie er in der Liste steht, series["Engine/Speed"]. Die Gruppen darin können '
            "wegbleiben, wenn keine andere Zeitreihe der Liste so heißt.\n\n"
            "t ist die Zeit und np ist numpy.\n\n"
            "np.where(speed > 5 and gear == 3, torque, np.nan): nur wo etwas zutrifft, sonst mit "
            "einer Lücke.\n\n"
            "np.gradient(speed, t): wie schnell sie sich ändert.\n\n"
            "np.sum(series, axis=0): die Summe aller Zeitreihen der Liste.\n\n"
            "speed - np.nanmean(speed[t < 2]): abzüglich des Mittelwerts vor 2 s.\n\n"
            'np.abs(series[0]): der Betrag einer komplexen Zeitreihe; series[0]["a"]["b"] ist ein '
            "Feld eines Verbunds.\n\n"
            "Heraus kommt ein Wert für jeden Zeitpunkt, oder eine einzelne Zahl, die dann "
            "durchgehend gilt. Gerechnet wird mit den Zahlen der Datei: Einheiten werden nicht "
            "umgerechnet.\n\n"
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
            "expression": {
                "name": "Ausdruck",
                "description": (
                    'Python mit numpy als np, etwa series[0] * series["speed"] oder np.where(speed '
                    "> 5, torque, np.nan). t ist die Zeit. Eine Zeitreihe wird mit ihrer Nummer, "
                    "ihrem Alias oder ihrem Namen geschrieben, ein Alias, der ein Python-Name ist, "
                    "auch allein."
                ),
            },
            "times": {
                "name": "Andere Zeitpunkte",
                "description": (
                    "Was geschieht, wenn die Zeitreihen nicht dieselben Zeitpunkte haben. Vor dem "
                    "ersten Messwert einer Zeitreihe und nach ihrem letzten wird nichts erfunden: "
                    "dort hat das Ergebnis eine Lücke."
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
                    "Nummer, Alias oder Name der Zeitreihe, deren Zeitpunkte das Ergebnis hat, wo "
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
            "unit": {
                "name": "Einheit",
                "description": "Die Einheit des Ergebnisses, etwa kW. Leer steht für keine.",
            },
        },
    },
}
