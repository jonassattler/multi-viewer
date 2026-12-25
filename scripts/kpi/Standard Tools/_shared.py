"""What several tools of this folder import: the name begins with _, so it is no script itself."""

import re

import numpy as np

# What each figure is called in the table.
FIGURES = {
    "min": "Minimum",
    "max": "Maximum",
    "mean": "Mean",
    "median": "Median",
    "std": "Standard deviation",
    "rms": "RMS",
    "range": "Range",
    "sum": "Sum",
    "first": "First",
    "last": "Last",
    "change": "Change",
    "integral": "Integral",
    "min_at": "Time of minimum",
    "max_at": "Time of maximum",
    "duration": "Duration",
    "samples": "Samples",
}


def figures_of(series, wanted):
    """The figures of a series by their names, each with its unit. One that has no values has all of
    them all the same, empty: its row goes into the table with the others."""
    names = [name.strip().lower() for name in re.split(r"[,;\s]+", wanted) if name.strip()]
    if not names:
        raise ValueError("no figure is chosen: there are %s, and p95" % ", ".join(FIGURES))
    known = np.isfinite(series.values)
    time, values = series.time[known], series.values[known]
    found = {}
    for name in names:
        share = re.fullmatch(r"p(\d+(?:\.\d+)?)", name)
        if share and float(share[1]) <= 100:
            called = "%s %% percentile" % share[1]
            found[called] = None
            if len(values):
                found[called] = (np.percentile(values, float(share[1])), series.unit)
        elif name in FIGURES:
            found[FIGURES[name]] = figure(name, series, time, values)
        else:
            there = ", ".join(FIGURES)
            raise ValueError("%s is no figure here: there are %s, and p95" % (name, there))
    return found


def figure(name, series, time, values):
    if name == "samples":
        return (len(values), None)
    if len(values) == 0:
        return None
    if name == "duration":
        return (time[-1] - time[0], series.time_unit)
    if name in ("min_at", "max_at"):
        at = np.argmin(values) if name == "min_at" else np.argmax(values)
        return (time[at], series.time_unit)
    if name == "integral":
        area = np.sum(np.diff(time) * (values[1:] + values[:-1]) / 2)
        return (area, times(series.unit, series.time_unit))
    of = {
        "min": np.min,
        "max": np.max,
        "mean": np.mean,
        "median": np.median,
        "std": np.std,
        "rms": lambda v: np.sqrt(np.mean(v**2)),
        "range": np.ptp,
        "sum": np.sum,
        "first": lambda v: v[0],
        "last": lambda v: v[-1],
        "change": lambda v: v[-1] - v[0],
    }
    return (of[name](values), series.unit)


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


def beyond(values, look, limit, other_limit, limits_are):
    """Which values are where one looks for them, and the limits as values, the lower one first."""
    known = values[np.isfinite(values)]
    if len(known) == 0:
        raise ValueError("the series has no values")
    band = look.endswith("the band")
    limits = np.array(sorted([limit, other_limit]) if band else [limit])
    if limits_are == "% of the range":
        limits = known.min() + limits / 100 * (known.max() - known.min())
    elif limits_are == "percentiles":
        if limits.min() < 0 or limits.max() > 100:
            raise ValueError("a percentile is from 0 to 100")
        limits = np.percentile(known, limits)
    # A sample without a value is not beyond anything.
    if look == "above":
        return values > limits[0], limits
    if look == "below":
        return values < limits[0], limits
    if look == "outside the band":
        return (values < limits[0]) | (values > limits[1]), limits
    return (values >= limits[0]) & (values <= limits[1]), limits


def stretches(there, time, pause=0.0, at_least=0.0):
    """The first and the last sample of each stretch in which something is there: two with less than
    the pause between them are one, and what is shorter than `at_least` is none."""
    edges = np.flatnonzero(np.diff(np.concatenate(([False], there, [False])).astype(int)))
    first, last = edges[::2], edges[1::2] - 1
    if len(first) and pause > 0:
        new = np.concatenate(([True], time[first[1:]] - time[last[:-1]] >= pause))
        first, last = first[new], last[np.append(new[1:], True)]
    long = time[last] - time[first] >= at_least
    return first[long], last[long]


def lasting(time, longest_gap):
    """For how long each sample is what there is: until the next one, unless that is so late that
    nothing was recorded between. A longest gap of 0 is ten times as long as usual."""
    steps = np.diff(time)
    if not longest_gap > 0:
        longest_gap = 10 * np.median(steps[steps > 0]) if (steps > 0).any() else 0.0
    return np.append(np.where((steps > 0) & (steps <= longest_gap), steps, 0.0), 0.0)


def search(where, called):
    """The series of numbers that a search finds, without the times that others are over."""
    found = [s for s in where.find(called) if s.is_number and not s.is_time and len(s)]
    if not found:
        raise ValueError("no series of numbers is called %s" % called)
    return found
