"""The moments at which something happens: the series turns from rising to falling or back, crosses
a value, or changes, such as a gear or a switch. Each with a label of your own.

A turn counts only if the series goes back by more than the least change, which keeps noise out.
"""

import numpy as np

from _shared import few, fill, readable

NAME = "Events"
SETTINGS = {
    "when": [
        "turns",
        "starts to fall",
        "starts to rise",
        "crosses the value",
        "rises above the value",
        "falls below the value",
        "changes",
    ],
    "value": 0.0,
    "least_change": 0.0,
    "apart": 0.0,
    "mark": ["point", "line"],
    "label": "{value} {unit}",
    "note": "",
}


def process(series, when, value, least_change, apart, mark, label, note):
    known = np.isfinite(series.values)
    time, values = series.time[known], series.values[known]
    if len(values) < 2:
        return []
    if least_change < 0:
        raise ValueError("the least change cannot be below 0")
    if when in ("turns", "starts to fall", "starts to rise"):
        # Of a hundredth of the range nobody would say that it turned.
        back = least_change or 0.01 * (values.max() - values.min())
        high, low = turns(values, back)
        found = {"turns": np.sort(high + low), "starts to fall": high, "starts to rise": low}[when]
    elif when == "changes":
        found = np.flatnonzero(np.abs(np.diff(values)) > least_change) + 1
    else:
        above = values > value
        up, down = above[1:] & ~above[:-1], above[:-1] & ~above[1:]
        found = {"rises above the value": up, "falls below the value": down}.get(when, up | down)
        found = np.flatnonzero(found) + 1
    found = np.asarray(found, dtype=int)
    if apart > 0 and len(found):
        kept = [found[0]]
        for i in found[1:]:
            if time[i] - time[kept[-1]] >= apart:
                kept.append(i)
        found = np.array(kept)
    few(len(found), "events", "set a least change, or how far apart they are")

    out = []
    for n, i in enumerate(found, 1):
        says = {
            "n": n,
            "value": values[i],
            "before": values[max(i - 1, 0)],
            "unit": readable(series.unit),
            "at": time[i],
            "time_unit": series.time_unit,
            "since_last": time[i] - (time[found[n - 2]] if n > 1 else time[0]),
            "name": series.name,
        }
        one = {"x": time[i], "label": fill(label, **says), "note": fill(note, **says)}
        out.append(dict(one, y=values[i]) if mark == "point" else one)
    return out


def turns(values, back):
    """Where the values are highest and lowest before they go back by more than `back`."""
    slope = np.sign(np.diff(values))
    moves = np.flatnonzero(slope)
    # Only where the slope changes can they turn.
    corners = moves[1:][slope[moves[1:]] != slope[moves[:-1]]]
    high, low = [], []
    top = bottom = 0
    rising = None
    for i in np.append(corners, len(values) - 1):
        v = values[i]
        if v > values[top]:
            top = i
        if v < values[bottom]:
            bottom = i
        if rising is not False and values[top] - v > back:
            # What it began with is no turn.
            if top > 0:
                high.append(top)
            rising, bottom = False, i
        elif rising is not True and v - values[bottom] > back:
            if bottom > 0:
                low.append(bottom)
            rising, top = True, i
    return high, low


TRANSLATIONS = {
    "en": {
        "settings": {
            "when": {
                "name": "When it",
                "description": (
                    "Starts to fall is at each maximum and starts to rise at each minimum; turns "
                    "is both. The three with a value look at Value. Changes is each sample that is "
                    "another than the one before, for gears, states and switches."
                ),
            },
            "value": {
                "name": "Value",
                "description": "What is crossed, in the unit of the series.",
            },
            "least_change": {
                "name": "Least change",
                "description": (
                    "How far it has to go back after a turn, or change from one sample to the "
                    "next, in the unit of the series. For turns 0 is a hundredth of the range."
                ),
            },
            "apart": {
                "name": "Apart",
                "description": (
                    "What comes sooner after another event than this is left out, in the unit of "
                    "the time."
                ),
            },
            "mark": {"name": "Mark as", "description": "A point, or a line over the whole height."},
            "label": {
                "name": "Label",
                "description": (
                    "What stands beside each: any text, in which {n}, {value}, {before} (the value "
                    "of the sample before), {unit}, {at}, {since_last}, {time_unit} and {name} are "
                    "filled in, as in \"{before} to {value}\"."
                ),
            },
            "note": {
                "name": "Note",
                "description": (
                    "What is said besides, where there is room for it and under the pointer. The "
                    "same is filled in as in the label."
                ),
            },
        },
    },
    "de": {
        "name": "Ereignisse",
        "description": (
            "Die Zeitpunkte, an denen etwas geschieht: Die Zeitreihe wechselt zwischen Steigen und "
            "Fallen, kreuzt einen Wert oder ändert sich, etwa ein Gang oder ein Schalter. Mit frei "
            "wählbarer Beschriftung."
        ),
        "notes": (
            "Ein Wendepunkt zählt nur, wenn die Zeitreihe danach um mehr als die Mindeständerung "
            "zurückgeht. So bleibt Rauschen außen vor."
        ),
        "settings": {
            "when": {
                "name": "Wenn sie",
                "description": (
                    "„Zu fallen beginnt“ ist an jedem Maximum, „zu steigen beginnt“ an jedem "
                    "Minimum, „umkehrt“ ist beides. „Sich ändert“ ist jeder Abtastwert, der anders "
                    "ist als der vorherige, für Gänge, Zustände und Schalter."
                ),
                "choices": {
                    "turns": "umkehrt",
                    "starts to fall": "zu fallen beginnt",
                    "starts to rise": "zu steigen beginnt",
                    "crosses the value": "den Wert kreuzt",
                    "rises above the value": "den Wert überschreitet",
                    "falls below the value": "den Wert unterschreitet",
                    "changes": "sich ändert",
                },
            },
            "value": {
                "name": "Wert",
                "description": "Der Wert, der gekreuzt wird, in der Einheit der Zeitreihe.",
            },
            "least_change": {
                "name": "Mindeständerung",
                "description": (
                    "Wie weit sie nach einem Wendepunkt zurückgehen oder sich von einem Abtastwert "
                    "zum nächsten ändern muss. Bei Wendepunkten steht 0 für ein Hundertstel der "
                    "Spanne."
                ),
            },
            "apart": {
                "name": "Mindestabstand",
                "description": (
                    "Was früher auf ein anderes Ereignis folgt, entfällt, in der Einheit der Zeit."
                ),
            },
            "mark": {
                "name": "Markieren als",
                "description": "Ein Punkt oder eine Linie über die ganze Höhe.",
                "choices": {"point": "Punkt", "line": "Linie"},
            },
            "label": {
                "name": "Beschriftung",
                "description": (
                    "Beliebiger Text, in den {n}, {value}, {before} (der Wert davor), {unit}, "
                    "{at}, {since_last}, {time_unit} und {name} eingesetzt werden, zum Beispiel "
                    "„{before} auf {value}“."
                ),
            },
            "note": {
                "name": "Hinweis",
                "description": (
                    "Was zusätzlich angezeigt wird, wo Platz ist und unter dem Zeiger. Es wird "
                    "dasselbe eingesetzt wie in der Beschriftung."
                ),
            },
        },
    },
}
