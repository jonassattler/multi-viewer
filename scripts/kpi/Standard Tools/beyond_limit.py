"""For how long the series was above or below a limit, or outside or inside a band, what share of
the time that is, how often it was, and how long the longest time.

What the highlights of the same name mark, as numbers.
"""

import numpy as np

from _shared import beyond, lasting, stretches

NAME = "Beyond limit"
SETTINGS = {
    "limit": 1.0,
    "look": ["above", "below", "outside the band", "inside the band"],
    "other_limit": 0.0,
    "limits_are": ["values", "% of the range", "percentiles"],
    "pause": 0.0,
    "at_least": 0.0,
    "longest_gap": 0.0,
}


def process(series, limit, look, other_limit, limits_are, pause, at_least, longest_gap):
    there, limits = beyond(series.values, look, limit, other_limit, limits_are)
    first, last = stretches(there, series.time, pause, at_least)
    lasts = lasting(series.time, longest_gap)
    # Each stretch goes on until the sample after it.
    sums = np.concatenate(([0.0], np.cumsum(lasts)))
    each = sums[last + 1] - sums[first]
    recorded = np.sum(lasts[np.isfinite(series.values)])
    where = "%s %s" % (look.split()[0], " to ".join("%.6g" % v for v in limits))
    return {
        "Time " + where: (each.sum(), series.time_unit),
        "Share " + where: (100 * each.sum() / recorded, "%") if recorded > 0 else None,
        "Times " + where: len(first),
        "Longest " + where: (each.max(), series.time_unit) if len(each) else None,
    }


TRANSLATIONS = {
    "en": {
        "settings": {
            "limit": {
                "name": "Limit",
                "description": "In the unit of the series, unless Limits are says otherwise.",
            },
            "look": {
                "name": "Look for",
                "description": (
                    "What counts: what is above the limit, below it, or outside or inside the band "
                    "between the two limits."
                ),
            },
            "other_limit": {
                "name": "Other limit",
                "description": "The other end of the band. Only for outside and inside the band.",
            },
            "limits_are": {
                "name": "Limits are",
                "description": (
                    "Values as they are; or a share of the way from the lowest value (0) to the "
                    "highest (100); or percentiles: 95 is what 95 % of the samples are below."
                ),
            },
            "pause": {
                "name": "Pause",
                "description": (
                    "Stretches with less than this between them count as one, in the unit of the "
                    "time."
                ),
            },
            "at_least": {
                "name": "Least duration",
                "description": "Stretches shorter than this do not count, in the unit of the time.",
            },
            "longest_gap": {
                "name": "Longest gap",
                "description": (
                    "Two samples further apart than this have a gap between them, which does not "
                    "count. In the unit of the time; 0 is ten times as far as usual."
                ),
            },
        },
    },
    "de": {
        "name": "Grenzwertverletzung",
        "description": (
            "Wie lange die Zeitreihe über oder unter einem Grenzwert oder außerhalb oder innerhalb "
            "eines Bandes lag, welcher Anteil der Zeit das ist, wie oft es vorkam und wie lange am "
            "längsten."
        ),
        "notes": "Was die Markierungen desselben Namens zeigen, als Zahlen.",
        "settings": {
            "limit": {
                "name": "Grenzwert",
                "description": (
                    "In der Einheit der Zeitreihe, sofern „Grenzwerte sind“ nichts anderes "
                    "festlegt."
                ),
            },
            "look": {
                "name": "Suchen",
                "description": (
                    "Was zählt: Werte über oder unter dem Grenzwert oder außerhalb oder innerhalb "
                    "des Bandes zwischen beiden Grenzwerten."
                ),
                "choices": {
                    "above": "darüber",
                    "below": "darunter",
                    "outside the band": "außerhalb des Bandes",
                    "inside the band": "innerhalb des Bandes",
                },
            },
            "other_limit": {
                "name": "Zweiter Grenzwert",
                "description": (
                    "Das andere Ende des Bandes. Nur für außerhalb und innerhalb des Bandes."
                ),
            },
            "limits_are": {
                "name": "Grenzwerte sind",
                "description": (
                    "Werte; oder ein Anteil des Weges vom niedrigsten (0) zum höchsten Wert (100); "
                    "oder Perzentile: Unter 95 liegen 95 % der Abtastwerte."
                ),
                "choices": {
                    "values": "Werte",
                    "% of the range": "% der Spanne",
                    "percentiles": "Perzentile",
                },
            },
            "pause": {
                "name": "Pause",
                "description": (
                    "Abschnitte mit kürzerem Abstand zählen als einer, in der Einheit der Zeit."
                ),
            },
            "at_least": {
                "name": "Mindestdauer",
                "description": "Kürzere Abschnitte zählen nicht, in der Einheit der Zeit.",
            },
            "longest_gap": {
                "name": "Längste Lücke",
                "description": (
                    "Zwischen Abtastwerten mit größerem Abstand liegt eine Lücke, die nicht zählt. "
                    "In der Einheit der Zeit; 0 steht für das Zehnfache des üblichen Abstands."
                ),
            },
        },
        "results": {
            "Time above {}": "Zeit über {}",
            "Time below {}": "Zeit unter {}",
            "Time outside {} to {}": "Zeit außerhalb {} bis {}",
            "Time inside {} to {}": "Zeit innerhalb {} bis {}",
            "Share above {}": "Anteil über {}",
            "Share below {}": "Anteil unter {}",
            "Share outside {} to {}": "Anteil außerhalb {} bis {}",
            "Share inside {} to {}": "Anteil innerhalb {} bis {}",
            "Times above {}": "Anzahl über {}",
            "Times below {}": "Anzahl unter {}",
            "Times outside {} to {}": "Anzahl außerhalb {} bis {}",
            "Times inside {} to {}": "Anzahl innerhalb {} bis {}",
            "Longest above {}": "Längste Dauer über {}",
            "Longest below {}": "Längste Dauer unter {}",
            "Longest outside {} to {}": "Längste Dauer außerhalb {} bis {}",
            "Longest inside {} to {}": "Längste Dauer innerhalb {} bis {}",
        },
    },
}
