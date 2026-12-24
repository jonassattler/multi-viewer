"""Integral over time from the first sample on, by the trapezoidal rule."""

import numpy as np

NAME = "Integral"
SETTINGS = {
    "start": 0.0,
    "remove_mean": False,
}


def process(series, start, remove_mean):
    values = np.nan_to_num(series.values, posinf=0.0, neginf=0.0)
    if remove_mean and len(values):
        values = values - np.mean(values)
    areas = np.diff(series.time) * (values[1:] + values[:-1]) / 2
    total = np.concatenate(([start], start + np.cumsum(areas)))[: len(values)]
    return {"values": total, "unit": times(series.unit, series.time_unit)}


def times(unit, per):
    """The unit times the one of the time: m/s and s are m, m/s2 and s are (m/s2).s. None for
    values in no unit: their integral is in none either."""
    if not unit:
        return None
    if not per:
        return unit
    if unit.endswith("/" + per):
        return unit[: -len(per) - 1]
    return f"({unit}).{per}" if "/" in unit else f"{unit}.{per}"


TRANSLATIONS = {
    "de": {
        "name": "Integral",
        "description": "Integral über die Zeit ab dem ersten Abtastwert, nach der Trapezregel.",
        "settings": {"start": "Startwert", "remove_mean": "Mittelwert abziehen"},
    },
}
