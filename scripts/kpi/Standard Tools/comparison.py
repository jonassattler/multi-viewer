"""How far the series and another one are apart: the mean of the difference, of its size, its RMS
and the largest one, and how closely they go together.

The difference is the series less the other one, at the times of the series. For the difference over
time there is the Formula x - [Other].
"""

import numpy as np
from multi_viewer import Channel

NAME = "Comparison"
SETTINGS = {
    "other": Channel(""),
}


def process(series, other):
    if series.unit and other.unit and series.unit != other.unit:
        raise ValueError(
            "%s is in %s and %s in %s: bring them into one unit first, with a Formula"
            % (series.name, series.unit, other.name, other.unit)
        )
    # Where the other one was at the times of this one: they need not be recorded together.
    theirs = other.at(series.time)
    known = np.isfinite(series.values) & np.isfinite(theirs)
    names = ["Mean difference", "Mean size of difference", "RMS difference", "Largest difference"]
    names.append("Correlation")
    if not known.any():
        return dict.fromkeys(names)
    a, b = series.values[known], theirs[known]
    off = a - b
    sizes = [off.mean(), np.abs(off).mean(), np.sqrt(np.mean(off**2)), np.abs(off).max()]
    found = {name: (size, series.unit) for name, size in zip(names, sizes)}
    # One that is the same all the time goes together with nothing.
    alike = a.std() > 0 and b.std() > 0
    found["Correlation"] = np.corrcoef(a, b)[0, 1] if alike else None
    return found


TRANSLATIONS = {
    "en": {
        "settings": {
            "other": {
                "name": "Other",
                "description": "The series that this one is compared with, in the same unit.",
            },
        },
    },
    "de": {
        "name": "Vergleich",
        "description": (
            "Wie weit die Zeitreihe und eine andere auseinanderliegen: Mittelwert der Differenz "
            "und ihres Betrags, ihr Effektivwert und die größte sowie wie eng beide zusammenhängen."
        ),
        "notes": (
            "Die Differenz ist die Zeitreihe abzüglich der anderen, zu den Zeitpunkten der "
            "Zeitreihe. Ihren Verlauf ergibt die Formel x - [Andere]."
        ),
        "settings": {
            "other": {
                "name": "Andere",
                "description": (
                    "Die Zeitreihe, mit der diese verglichen wird, in derselben Einheit."
                ),
            },
        },
        "results": {
            "Mean difference": "Mittlere Differenz",
            "Mean size of difference": "Mittlerer Betrag der Differenz",
            "RMS difference": "Effektivwert der Differenz",
            "Largest difference": "Größte Differenz",
            "Correlation": "Korrelation",
        },
    },
}
