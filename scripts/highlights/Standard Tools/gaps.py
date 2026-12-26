"""Where nothing was recorded, or where a value is frozen: samples further apart than usual or
without a value, and stretches in which the value stays exactly the same. With a label of your own,
such as how long each lasts.

They are a matter of the time, not of the values: they are shown in everything that is plotted over
the same time.
"""

import numpy as np

from _shared import besides, few, fill, stretches

NAME = "Gaps"
# Seen in the other plots too, and not only where this series is.
ATTACH = "time"
SETTINGS = {
    "look_for": ["gaps", "frozen values", "both"],
    "times_the_usual_step": 5.0,
    "at_least": 0.0,
    "frozen_for": 10.0,
    "label": "{which}",
    "note": "Nothing new for {duration} {time_unit}",
    "colors": ["by kind", "one color"],
}
# Of what there is one kind of is in the color that the viewer has for it.
COLORS = {"Gap": "Orange", "Frozen": "Cyan"}


def process(series, look_for, times_the_usual_step, at_least, frozen_for, label, note, colors):
    known = np.isfinite(series.values)
    time, values = series.time[known], series.values[known]
    if len(time) < 2:
        return []
    steps = np.diff(time)
    found = []
    if look_for != "frozen values":
        usual = np.median(steps[steps > 0]) if (steps > 0).any() else 0.0
        wide = (steps > usual * max(times_the_usual_step, 1.0)) & (steps >= at_least)
        found += [(time[i], time[i + 1], "Gap", values[i]) for i in np.flatnonzero(wide)]
    if look_for != "gaps":
        # Where each sample is as the next one: the stretch goes on to that.
        same = np.append(values[1:] == values[:-1], False)
        first, last = stretches(same, time)
        last = np.minimum(last + 1, len(time) - 1)
        long = time[last] - time[first] >= max(frozen_for, at_least)
        some = zip(first[long], last[long])
        found += [(time[a], time[b], "Frozen", values[a]) for a, b in some]
    few(len(found), "gaps", "set how long they are at least")
    out, note = [], besides(note, label, SETTINGS)
    color = COLORS if colors == "by kind" and look_for == "both" else {}
    for n, (a, b, which, value) in enumerate(sorted(found), 1):
        says = {
            "n": n,
            "which": which,
            "duration": b - a,
            "from": a,
            "to": b,
            "time_unit": series.time_unit,
            "value": value,
            "name": series.name,
        }
        one = {"x": (a, b), "label": fill(label, **says), "note": fill(note, **says)}
        out.append(dict(one, color=color.get(which)))
    return out


TRANSLATIONS = {
    "en": {
        "settings": {
            "look_for": {
                "name": "Look for",
                "description": (
                    "Gaps in the recording, a value that does not change, as of a sensor that "
                    "failed, or both."
                ),
            },
            "times_the_usual_step": {
                "name": "Times the usual step",
                "description": (
                    "How many times as far apart as usual two samples have to be for a gap."
                ),
            },
            "at_least": {
                "name": "Least duration",
                "description": "What is shorter is left out, in the unit of the time.",
            },
            "frozen_for": {
                "name": "Frozen for",
                "description": (
                    "How long a value has to stay the same to be frozen, in the unit of the time."
                ),
            },
            "label": {
                "name": "Label",
                "description": (
                    "What stands beside each: any text, in which {which} (Gap or Frozen), {n}, "
                    "{duration}, {from}, {to}, {time_unit}, {value} and {name} are filled in, as "
                    "in \"{duration:.0f} s\"."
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
                    "By kind: where both are looked for, gaps in one color and frozen values in "
                    "another. Or one for all, which can be chosen in the list."
                ),
            },
        },
    },
    "de": {
        "name": "Lücken",
        "description": (
            "Wo nichts aufgezeichnet wurde oder ein Wert eingefroren ist: Abtastwerte mit größerem "
            "Abstand als üblich oder ohne Wert und Abschnitte, in denen der Wert genau gleich "
            "bleibt. Mit frei wählbarer Beschriftung, etwa der Dauer."
        ),
        "notes": (
            "Lücken betreffen die Zeit und nicht die Werte: Sie werden in allem angezeigt, was "
            "über derselben Zeit dargestellt ist."
        ),
        "settings": {
            "look_for": {
                "name": "Suchen",
                "description": (
                    "Lücken in der Aufzeichnung, ein Wert, der sich nicht ändert, etwa bei einem "
                    "ausgefallenen Sensor, oder beides."
                ),
                "choices": {
                    "gaps": "Lücken",
                    "frozen values": "eingefrorene Werte",
                    "both": "beides",
                },
            },
            "times_the_usual_step": {
                "name": "Abstandsfaktor",
                "description": (
                    "Ab dem Wievielfachen des üblichen Abstands zweier Abtastwerte eine Lücke "
                    "vorliegt."
                ),
            },
            "at_least": {
                "name": "Mindestdauer",
                "description": "Was kürzer ist, entfällt, in der Einheit der Zeit.",
            },
            "frozen_for": {
                "name": "Eingefroren ab",
                "description": "Wie lange ein Wert gleich bleiben muss, in der Einheit der Zeit.",
            },
            "label": {
                "name": "Beschriftung",
                "description": (
                    "Beliebiger Text, in den {which} (Lücke oder eingefroren), {n}, {duration}, "
                    "{from}, {to}, {time_unit}, {value} und {name} eingesetzt werden, zum Beispiel "
                    "„{duration:.0f} s“."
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
                    "Nach Art: Wird beides gesucht, haben Lücken eine Farbe und eingefrorene Werte "
                    "eine andere. Oder eine für alle, die in der Liste gewählt werden kann."
                ),
                "choices": {"by kind": "nach Art", "one color": "eine Farbe"},
            },
        },
        "results": {
            "Gap": "Lücke",
            "Frozen": "Eingefroren",
            "Nothing new for {}": "Seit {} nichts Neues",
        },
    },
}
