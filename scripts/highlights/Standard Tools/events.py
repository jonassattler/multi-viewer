"""The moments at which something happens: the series turns from rising to falling or back, crosses
a value, or changes, such as a gear or a switch. Each with a label of your own.

A turn counts only if the series goes back by more than the least change, which keeps noise out.
Marked as stretches, each goes on until the next one: so a gear or a state is in the color of its
value for as long as it is on.
"""

import numpy as np

from _shared import DOWN, UP, few, fill, readable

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
    "mark": ["point", "line", "stretch"],
    "label": "{value} {unit}",
    "note": "",
    "colors": ["by kind", "one color"],
}


def process(series, when, value, least_change, apart, mark, label, note, colors):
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
        is_up = np.isin(np.arange(len(values)), high)
        found = {"turns": np.sort(high + low), "starts to fall": high, "starts to rise": low}[when]
    elif when == "changes":
        found = np.flatnonzero(np.abs(np.diff(values)) > least_change) + 1
    else:
        above = values > value
        is_up = above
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
    if mark == "stretch" and when == "changes" and 0 not in found:
        # What it was before its first change is a state as well.
        found = np.append(0, found)
    few(len(found), "events", "set a least change, or how far apart they are")

    color = [None] * len(found)
    if colors == "by kind" and when == "changes":
        color = numbered(values[found])
    elif colors == "by kind" and when in ("turns", "crosses the value"):
        color = [UP if is_up[i] else DOWN for i in found]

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
        one["color"] = color[n - 1]
        if mark == "point":
            one["y"] = values[i]
        elif mark == "stretch":
            end = time[found[n]] if n < len(found) else time[-1]
            one["x"] = (time[i], end) if end > time[i] else time[i]
        out.append(one)
    return out


def numbered(values):
    """A whole number for each value, the same for the same one. Those that are whole are their own, for
    a gear to have the same color wherever it is."""
    if np.all((values == np.round(values)) & (np.abs(values) < 2**53)):
        return [int(v) for v in values]
    return [int(n) for n in np.unique(values, return_inverse=True)[1]]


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
            "mark": {
                "name": "Mark as",
                "description": (
                    "A point, a line over the whole height, or a stretch that goes on until the next "
                    "one."
                ),
            },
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
            "colors": {
                "name": "Colors",
                "description": (
                    "By kind: one for each maximum and for where it goes above the value, another for "
                    "each minimum and for where it goes below, and for changes one for each value. Or "
                    "one for all, which can be chosen in the list."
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
            "zurückgeht. So bleibt Rauschen außen vor. Als Abschnitte markiert reicht jedes "
            "Ereignis bis zum nächsten: So hat ein Gang oder ein Zustand die Farbe seines Werts, "
            "solange er anliegt."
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
                "description": (
                    "Ein Punkt, eine Linie über die ganze Höhe oder ein Abschnitt bis zum nächsten "
                    "Ereignis."
                ),
                "choices": {"point": "Punkt", "line": "Linie", "stretch": "Abschnitt"},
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
            "colors": {
                "name": "Farben",
                "description": (
                    "Nach Art: eine für Maxima und dort, wo sie den Wert überschreitet, eine andere "
                    "für Minima und dort, wo sie ihn unterschreitet, und bei Änderungen eine für "
                    "jeden Wert. Oder eine für alle, die in der Liste gewählt werden kann."
                ),
                "choices": {"by kind": "nach Art", "one color": "eine Farbe"},
            },
        },
    },
}
