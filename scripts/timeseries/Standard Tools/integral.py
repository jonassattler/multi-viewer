"""Integral over time from the first sample on, by the trapezoidal rule: the distance of a speed,
the energy of a power, the volume of a flow."""

import numpy as np

from _shared import in_unit, times

NAME = "Integral"
SETTINGS = {
    "start": 0.0,
    "of": ["all values", "their size", "only positive", "only negative"],
    "time_in": ["unit of the time", "second", "minute", "hour", "day"],
    "remove_mean": False,
}


def process(series, start, time_in, remove_mean, **more):
    of = more["of"]
    values = np.nan_to_num(series.values, posinf=0.0, neginf=0.0)
    if remove_mean and len(values):
        values = values - np.mean(values)
    if of == "their size":
        values = np.abs(values)
    elif of != "all values":
        values = np.maximum(values, 0) if of == "only positive" else np.minimum(values, 0)
    factor, unit = in_unit(series.time_unit, time_in)
    areas = np.diff(series.time) * (values[1:] + values[:-1]) / 2 * factor
    total = np.concatenate(([start], start + np.cumsum(areas)))[: len(values)]
    return {"values": total, "unit": times(series.unit, unit)}


TRANSLATIONS = {
    "en": {
        "settings": {
            "start": {
                "name": "Start",
                "description": "What it begins with, in the unit of the result.",
            },
            "of": {
                "name": "Of",
                "description": (
                    "Their size counts what is below 0 as if it were above. The last two leave out "
                    "what is on the other side of 0, as for energy taken and given back."
                ),
            },
            "time_in": {
                "name": "Time in",
                "description": (
                    "What the time is counted in: a power in kW over hours is an energy in kWh, "
                    "and a speed in km/h over hours a distance in km."
                ),
            },
            "remove_mean": {
                "name": "Remove the mean",
                "description": "Take the mean off first, so that it does not drift away.",
            },
        },
    },
    "de": {
        "name": "Integral",
        "description": (
            "Integral über die Zeit ab dem ersten Abtastwert, nach der Trapezregel: die Strecke "
            "aus einer Geschwindigkeit, die Energie aus einer Leistung, das Volumen aus einem "
            "Durchfluss."
        ),
        "settings": {
            "start": {
                "name": "Startwert",
                "description": "Womit es beginnt, in der Einheit des Ergebnisses.",
            },
            "of": {
                "name": "Aus",
                "description": (
                    "Beim Betrag zählen Werte unter 0 wie solche darüber. „Nur positive“ und „nur "
                    "negative“ lassen die jeweils anderen weg, etwa für bezogene und abgegebene "
                    "Energie."
                ),
                "choices": {
                    "all values": "allen Werten",
                    "their size": "ihrem Betrag",
                    "only positive": "nur positiven",
                    "only negative": "nur negativen",
                },
            },
            "time_in": {
                "name": "Zeit in",
                "description": (
                    "Worin die Zeit gezählt wird: Eine Leistung in kW über Stunden ergibt eine "
                    "Energie in kWh."
                ),
                "choices": {
                    "unit of the time": "Einheit der Zeit",
                    "second": "Sekunden",
                    "minute": "Minuten",
                    "hour": "Stunden",
                    "day": "Tagen",
                },
            },
            "remove_mean": {
                "name": "Mittelwert abziehen",
                "description": (
                    "Zieht zuerst den Mittelwert ab, damit das Integral nicht wegdriftet."
                ),
            },
        },
    },
}
