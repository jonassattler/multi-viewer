"""Where the series is above or below a limit, or outside or inside a band, with a label of your own
beside each stretch: its highest value, how long it lasts, or any text.

Two stretches with less than the pause between them are one, and those shorter than the least
duration are left out. A band is what is between the limit and the other limit. What is above can be
in another color than what is below, or each stretch in one of its own.
"""

import numpy as np

from _shared import DOWN, UP, besides, beyond, few, fill, readable, stretches

NAME = "Beyond limit"
SETTINGS = {
    "limit": 1.0,
    "look": ["above", "below", "outside the band", "inside the band"],
    "other_limit": 0.0,
    "limits_are": ["values", "% of the range", "percentiles"],
    "pause": 0.0,
    "at_least": 0.0,
    "mark": ["stretch", "box", "point"],
    "label": "{n}",
    "label_at": ["the stretch", "start", "middle", "end", "highest", "lowest", "nowhere"],
    "note": "{duration} {time_unit} long, {lowest} to {highest} {unit}",
    "show_limit": True,
    "colors": ["one color", "above and below", "each its own"],
}


def process(series, limit, look, other_limit, limits_are, pause, at_least, **more):
    time, values = series.time, series.values
    there, limits = beyond(values, look, limit, other_limit, limits_are)
    first, last = stretches(there, time, pause, at_least)
    few(len(first), "stretches", "set a pause, or a least duration")

    unit = readable(series.unit)
    sides = more["colors"] == "above and below"
    found = []
    if more["show_limit"]:
        for v in limits:
            line = {"y": v, "label": fill("Limit {limit} {unit}", limit=v, unit=unit)}
            if sides:
                # The lower one of two is what something can be below.
                low = look == "below" or (len(limits) == 2 and v == limits[0])
                line["color"] = DOWN if low else UP
            found.append(line)
    for n, (a, b) in enumerate(zip(first, last), 1):
        inside = values[a : b + 1]
        high, low = a + int(np.nanargmax(inside)), a + int(np.nanargmin(inside))
        says = {
            "n": n,
            "value": values[low] if look == "below" else values[high],
            "highest": values[high],
            "lowest": values[low],
            "mean": np.nanmean(inside),
            "unit": unit,
            "from": time[a],
            "to": time[b],
            "duration": time[b] - time[a],
            "time_unit": series.time_unit,
            "highest_at": time[high],
            "lowest_at": time[low],
            "limit": limits[0],
            "other_limit": limits[-1],
            "name": series.name,
        }
        color = None
        if more["colors"] == "each its own":
            color = n
        elif sides:
            color = side(look, values[high], values[low], limits)
        found += [dict(m, color=color) for m in marked(series, a, b, high, low, says, look, **more)]
    return found


def side(look, highest, lowest, limits):
    """The color of a stretch by where it is: one that is on both sides of the band is where it is the
    farthest from that, and one inside of it on neither."""
    if look == "inside the band":
        return None
    if look == "outside the band":
        return UP if highest - limits[1] >= limits[0] - lowest else DOWN
    return UP if look == "above" else DOWN


def marked(series, a, b, high, low, says, look, mark, label, label_at, note, **_):
    """The marks of one stretch: itself, and a point where its label is to be."""
    time, values = series.time, series.values
    if label_at == "nowhere":
        label = ""
    label, note = fill(label, **says), fill(besides(note, label, SETTINGS), **says)
    at = {"start": a, "middle": (a + b) // 2, "end": b, "highest": high, "lowest": low}.get(label_at)
    if mark == "point":
        i = at if at is not None else (low if look == "below" else high)
        return [{"x": time[i], "y": values[i], "label": label, "note": note}]
    stretch = {"x": (time[a], time[b])}
    if mark == "box":
        stretch["y"] = (says["lowest"], says["highest"])
    if at is None or not label:
        return [dict(stretch, label=label, note=note)]
    if not np.isfinite(values[at]):
        # The middle of two stretches that are one can be where neither is.
        at = a + int(np.flatnonzero(np.isfinite(values[a : b + 1]))[0])
    return [stretch, {"x": time[at], "y": values[at], "label": label, "note": note}]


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
                    "What is marked: what is above the limit, below it, or outside or inside the "
                    "band between the two limits."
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
                    "Stretches with less than this between them are one, in the unit of the time."
                ),
            },
            "at_least": {
                "name": "Least duration",
                "description": "Stretches shorter than this are left out, in the unit of the time.",
            },
            "mark": {
                "name": "Mark as",
                "description": (
                    "A stretch over the whole height, a box around the values, or only a point."
                ),
            },
            "label": {
                "name": "Label",
                "description": (
                    "What stands beside each: any text, in which {n}, {value}, {highest}, "
                    "{lowest}, {mean}, {unit}, {duration}, {from}, {to}, {highest_at}, "
                    "{lowest_at}, {time_unit}, {limit} and {name} are filled in, as in \"{highest} "
                    "{unit}\" or \"{duration:.1f} s\"."
                ),
            },
            "label_at": {
                "name": "Label at",
                "description": (
                    "Where the label stands: at the top of the stretch, or beside a point at its "
                    "start, middle, end, highest or lowest value."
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
            "show_limit": {
                "name": "Show the limit",
                "description": "Draw the limit as a line, or both limits of a band.",
            },
            "colors": {
                "name": "Colors",
                "description": (
                    "One for all, which can be chosen in the list; one for what is above and another "
                    "for what is below, the limits too; or one for each stretch."
                ),
            },
        },
    },
    "de": {
        "name": "Grenzwertverletzung",
        "description": (
            "Wo die Zeitreihe über oder unter einem Grenzwert oder außerhalb oder innerhalb eines "
            "Bandes liegt, mit frei wählbarer Beschriftung jedes Abschnitts: Höchstwert, Dauer "
            "oder beliebiger Text."
        ),
        "notes": (
            "Zwei Abschnitte, zwischen denen weniger als die Pause liegt, gelten als einer; "
            "kürzere als die Mindestdauer entfallen. Ein Band ist der Bereich zwischen den beiden "
            "Grenzwerten. Was darüber liegt, kann eine andere Farbe haben als das, was darunter "
            "liegt, oder jeder Abschnitt eine eigene."
        ),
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
                    "Was markiert wird: Werte über oder unter dem Grenzwert oder außerhalb oder "
                    "innerhalb des Bandes zwischen beiden Grenzwerten."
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
                    "Abschnitte mit kürzerem Abstand gelten als einer, in der Einheit der Zeit."
                ),
            },
            "at_least": {
                "name": "Mindestdauer",
                "description": "Kürzere Abschnitte entfallen, in der Einheit der Zeit.",
            },
            "mark": {
                "name": "Markieren als",
                "description": (
                    "Ein Abschnitt über die ganze Höhe, ein Rahmen um die Werte oder nur ein Punkt."
                ),
                "choices": {"stretch": "Abschnitt", "box": "Rahmen", "point": "Punkt"},
            },
            "label": {
                "name": "Beschriftung",
                "description": (
                    "Beliebiger Text, in den {n}, {value}, {highest}, {lowest}, {mean}, {unit}, "
                    "{duration}, {from}, {to}, {highest_at}, {lowest_at}, {time_unit}, {limit} und "
                    "{name} eingesetzt werden, zum Beispiel „{highest} {unit}“ oder "
                    "„{duration:.1f} s“."
                ),
            },
            "label_at": {
                "name": "Beschriftung an",
                "description": (
                    "Wo die Beschriftung steht: oben am Abschnitt oder neben einem Punkt am "
                    "Anfang, in der Mitte, am Ende, am höchsten oder am niedrigsten Wert."
                ),
                "choices": {
                    "the stretch": "Abschnitt",
                    "start": "Anfang",
                    "middle": "Mitte",
                    "end": "Ende",
                    "highest": "höchster Wert",
                    "lowest": "niedrigster Wert",
                    "nowhere": "nirgends",
                },
            },
            "note": {
                "name": "Hinweis",
                "description": (
                    "Was zusätzlich angezeigt wird, wo Platz ist und unter dem Zeiger. Es wird "
                    "dasselbe eingesetzt wie in der Beschriftung. Neben einer eigenen Beschriftung "
                    "entfällt der voreingestellte Hinweis."
                ),
            },
            "show_limit": {
                "name": "Grenzwert anzeigen",
                "description": "Zeichnet den Grenzwert als Linie, oder beide Grenzen eines Bandes.",
            },
            "colors": {
                "name": "Farben",
                "description": (
                    "Eine für alle, die in der Liste gewählt werden kann; je eine für darüber und "
                    "darunter, auch für die Grenzwerte; oder eine für jeden Abschnitt."
                ),
                "choices": {
                    "one color": "eine Farbe",
                    "above and below": "darüber und darunter",
                    "each its own": "jeweils eigene",
                },
            },
        },
        "results": {"Limit {}": "Grenzwert {}", "{} long, {} to {}": "{} lang, {} bis {}"},
    },
}
