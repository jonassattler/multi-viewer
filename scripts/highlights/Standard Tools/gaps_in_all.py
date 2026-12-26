"""Where the series of a group or of a file have gaps, all of them at once, each with the name of its
series beside it: samples further apart than usual or without a value. Or where values are NaN or
infinite instead.

What is usual is told for each series by itself: a slow one has no gaps for being slower than
another. One with less than two samples is left out.
"""

from collections import Counter

import numpy as np
from multi_viewer import progress

from _shared import MOST, besides, few, fill, stretches

NAME = "Gaps in all series"
INPUT = "group or file"
SETTINGS = {
    "look_for": ["gaps", "NaN", "infinite values", "NaN and infinite values"],
    "called": "*",
    "times_the_usual_step": 5.0,
    "at_least": 0.0,
    "at_once_as_one": True,
    "label": "{name}: {which}",
    "note": "{duration} {time_unit} in {names}",
}
# What is not a number is of one of these kinds.
ODD = {"NaN": np.isnan, "Infinite": np.isinf}
KINDS = {
    "NaN": ["NaN"],
    "infinite values": ["Infinite"],
    "NaN and infinite values": ["NaN", "Infinite"],
}
# So many names are in a label, and so many in the note.
IN_LABEL, IN_NOTE = 3, 20


def process(given, look_for, called, times_the_usual_step, at_least, at_once_as_one, label, note):
    some = [s for s in given.find(called) if s.is_number and not s.is_time]
    if not some:
        raise ValueError("no series of numbers is called %s" % called)
    found = {}
    names = told_apart(some)
    for i, (series, name) in enumerate(zip(some, names)):
        progress(i / len(some), name)
        if look_for == "gaps":
            marks = [("Gap", a, b) for a, b in gaps(series, times_the_usual_step, at_least)]
        else:
            marks = [(k, a, b) for k in KINDS[look_for] for a, b in odd(series, ODD[k], at_least)]
        for which, a, b in marks:
            # Series that were recorded together have their gaps together.
            key = (a, b, which) if at_once_as_one else (a, b, which, i)
            found.setdefault(key, []).append((name, series.time_unit))
    if len(found) > MOST:
        [(most, _)] = Counter(name for of in found.values() for name, _ in of).most_common(1)
        instead = "most are in %s. Set how long they are at least, or which series are looked at"
        few(len(found), "gaps" if look_for == "gaps" else "stretches", instead % most)
    out, note = [], besides(note, label, SETTINGS)
    for n, ((a, b, which, *_), of) in enumerate(sorted(found.items(), key=lambda f: f[0]), 1):
        says = {
            "n": n,
            "which": which,
            "name": listed([name for name, _ in of], IN_LABEL),
            "names": listed([name for name, _ in of], IN_NOTE),
            "duration": b - a,
            "from": a,
            "to": b,
            "time_unit": of[0][1],
        }
        at = (a, b) if b > a else a
        out.append({"x": at, "label": fill(label, **says), "note": fill(note, **says)})
    return out


def gaps(series, times_the_usual_step, at_least):
    """From which sample to which other nothing was recorded."""
    time = series.time[np.isfinite(series.values) & np.isfinite(series.time)]
    if len(time) < 2:
        return []
    steps = np.diff(time)
    usual = np.median(steps[steps > 0]) if (steps > 0).any() else 0.0
    wide = (steps > usual * max(times_the_usual_step, 1.0)) & (steps >= at_least)
    return [(time[i], time[i + 1]) for i in np.flatnonzero(wide)]


def odd(series, is_odd, at_least):
    """From when to when all values are like that."""
    at_all = np.isfinite(series.time)
    time, values = series.time[at_all], series.values[at_all]
    if len(time) < 2:
        return []
    first, last = stretches(is_odd(values), time, at_least=at_least)
    return [(time[a], time[b]) for a, b in zip(first, last)]


def told_apart(some):
    """What each series is called: after the groups it is in where another has the same name, but
    for those that they are all in."""
    paths = {}
    for series in some:
        paths.setdefault(series.name, []).append(list(series.groups))
    out = []
    for series in some:
        path, others = list(series.groups), paths[series.name]
        while path and len(others) > 1 and all(p[:1] == path[:1] for p in others):
            path, others = path[1:], [p[1:] for p in others]
        out.append(" › ".join([*path, series.name] if len(others) > 1 else [series.name]))
    return out


def listed(names, most):
    """Some names one after the other, and how many there are besides."""
    more = " +%d" % (len(names) - most) if len(names) > most else ""
    return ", ".join(names[:most]) + more


TRANSLATIONS = {
    "en": {
        "settings": {
            "look_for": {
                "name": "Look for",
                "description": (
                    "Gaps in the recording, or samples that are there and have no number: NaN, "
                    "infinite, or both."
                ),
            },
            "called": {
                "name": "Called",
                "description": (
                    "Which series: * is any text, as in *speed*. A * alone is all of them."
                ),
            },
            "times_the_usual_step": {
                "name": "Times the usual step",
                "description": (
                    "How many times as far apart as usual two samples of a series have to be for a "
                    "gap."
                ),
            },
            "at_least": {
                "name": "Least duration",
                "description": "What is shorter is left out, in the unit of the time.",
            },
            "at_once_as_one": {
                "name": "At once as one",
                "description": (
                    "Series that were recorded together have the same gaps: one mark for those of "
                    "all of them, with their names. Off, each series has its own."
                ),
            },
            "label": {
                "name": "Label",
                "description": (
                    "What stands beside each: any text, in which {name} (of the series, up to "
                    "three), {names} (up to twenty), {which} (Gap, NaN or Infinite), {n}, "
                    "{duration}, {from}, {to} and {time_unit} are filled in, as in \"{name}: "
                    "{duration:.0f} s\"."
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
        },
    },
    "de": {
        "name": "Lücken in allen Zeitreihen",
        "description": (
            "Wo die Zeitreihen einer Gruppe oder einer Datei Lücken haben, alle auf einmal und "
            "jeweils mit dem Namen der Zeitreihe: Abtastwerte mit größerem Abstand als üblich oder "
            "ohne Wert. Oder stattdessen, wo Werte NaN oder unendlich sind."
        ),
        "notes": (
            "Was üblich ist, wird für jede Zeitreihe einzeln bestimmt: Eine langsame hat keine "
            "Lücken, nur weil sie langsamer ist als eine andere. Zeitreihen mit weniger als zwei "
            "Abtastwerten werden ausgelassen."
        ),
        "settings": {
            "look_for": {
                "name": "Suchen",
                "description": (
                    "Lücken in der Aufzeichnung oder vorhandene Abtastwerte ohne Zahl: NaN, "
                    "unendlich oder beides."
                ),
                "choices": {
                    "gaps": "Lücken",
                    "NaN": "NaN",
                    "infinite values": "unendliche Werte",
                    "NaN and infinite values": "NaN und unendliche Werte",
                },
            },
            "called": {
                "name": "Name",
                "description": (
                    "Welche Zeitreihen: * steht für beliebigen Text, wie in *speed*. Ein * allein "
                    "findet alle."
                ),
            },
            "times_the_usual_step": {
                "name": "Abstandsfaktor",
                "description": (
                    "Ab dem Wievielfachen des üblichen Abstands zweier Abtastwerte einer Zeitreihe "
                    "eine Lücke vorliegt."
                ),
            },
            "at_least": {
                "name": "Mindestdauer",
                "description": "Was kürzer ist, entfällt, in der Einheit der Zeit.",
            },
            "at_once_as_one": {
                "name": "Zusammenfassen",
                "description": (
                    "Gemeinsam aufgezeichnete Zeitreihen haben dieselben Lücken: eine Markierung "
                    "für alle, mit deren Namen. Aus: Jede Zeitreihe hat ihre eigene."
                ),
            },
            "label": {
                "name": "Beschriftung",
                "description": (
                    "Beliebiger Text, in den {name} (der Zeitreihen, bis zu drei), {names} (bis zu "
                    "zwanzig), {which} (Lücke, NaN oder unendlich), {n}, {duration}, {from}, {to} "
                    "und {time_unit} eingesetzt werden, zum Beispiel „{name}: {duration:.0f} s“."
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
        },
        "results": {
            "Gap": "Lücke",
            "Infinite": "Unendlich",
            "{}: Gap": "{}: Lücke",
            "{}: Infinite": "{}: Unendlich",
        },
    },
}
