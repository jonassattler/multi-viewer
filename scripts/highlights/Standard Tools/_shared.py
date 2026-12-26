"""What several tools of this folder import: the name begins with _, so it is no script itself."""

import string

import numpy as np

# With more marks than this a plot says nothing any more, and the viewer shows no more than twice
# as many.
MOST = 5000

# What is up is in the one and what is down in the other, in every tool that tells them apart: those
# who do not see red or green tell these from each other too.
UP, DOWN = "Orange", "Cyan"


class Number(float):
    """A number as it is read in a label, unless that says how: {value:.1f}."""

    def __format__(self, how):
        if how:
            return format(float(self), how)
        return "%.0f" % self if 1000 <= abs(self) < 1e15 else "%.4g" % self


def fill(text, **known):
    """A label with what is known of a mark: "{value} {unit}" is "53 km/h"."""
    known = {k: v if isinstance(v, (str, int)) else Number(v) for k, v in known.items()}
    # Other names that somebody may think of: those of the axes, and the unit of either.
    other = {"x": "at", "y": "value", "x_unit": "time_unit", "time_unit": "x_unit"}
    other = {name: known[k] for name, k in other.items() if k in known}
    try:
        return " ".join(string.Formatter().vformat(text, (), {**other, **known}).split())
    except (AttributeError, IndexError, KeyError, TypeError, ValueError) as e:
        there = ", ".join("{%s}" % k for k in known)
        raise ValueError("%r cannot be filled in (%s): there are %s" % (text, e, there)) from None


def besides(note, label, settings):
    """The note beside a label: the usual one says too much beside a label of one's own."""
    usual = note == settings["note"] and label != settings["label"]
    return "" if usual else note


def readable(unit):
    """A unit as it is written beside a number: Cel is °C, and m/s2 is m/s²."""
    usual = {"Cel": "°C", "[degF]": "°F", "deg": "°"}
    if unit in usual:
        return usual[unit]
    if unit.startswith("/"):
        unit = "1" + unit
    return unit.replace(".", "·").replace("2", "²").replace("3", "³") if unit.isascii() else unit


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


def few(count, what, instead):
    """That there are not too many marks to be of any use."""
    if count > MOST:
        raise ValueError("%d %s are too many to be marked: %s" % (count, what, instead))
