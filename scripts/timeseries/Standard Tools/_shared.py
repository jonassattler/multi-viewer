"""What several tools of this folder import: the name begins with _, so it is no script itself."""

import numpy as np
from multi_viewer import progress

# More samples than this are taken for a mistake in the time.
MOST = 50_000_000

SECONDS = {"ns": 1e-9, "us": 1e-6, "ms": 1e-3, "s": 1.0, "min": 60.0, "h": 3600.0, "d": 86400.0}


def evenly(series):
    """The values at evenly spaced times, which a Fourier transform needs, how many of them there
    are in a unit of time, and the first of those times. What is not evenly spaced is read on the
    line between the samples."""
    known = np.isfinite(series.values) & np.isfinite(series.time)
    time, values = series.time[known], series.values[known]
    steps = np.diff(time)
    if not (steps > 0).any():
        raise ValueError("the series needs at least two samples at different times")
    step = np.median(steps[steps > 0])
    if known.all() and np.allclose(steps, step, rtol=1e-3, atol=0):
        return values, 1 / step, time[0]
    count = int(round((time[-1] - time[0]) / step)) + 1
    if count > MOST:
        raise ValueError("%d evenly spaced samples: resample the series first" % count)
    return np.interp(time[0] + step * np.arange(count), time, values), 1 / step, time[0]


def frequency(time_unit):
    """The unit of a frequency, for a time in this one."""
    usual = {"s": "Hz", "ms": "kHz", "us": "MHz"}
    return usual.get(time_unit, "1/" + time_unit if time_unit else None)


def in_unit(time_unit, wanted):
    """How many of the wanted unit of time one of the series' is, and what that unit is."""
    unit = {"second": "s", "minute": "min", "hour": "h", "day": "d"}.get(wanted, time_unit)
    if unit == time_unit:
        return 1.0, unit
    if time_unit not in SECONDS:
        raise ValueError("a time in %r cannot be told in %ss" % (time_unit, wanted))
    return SECONDS[time_unit] / SECONDS[unit], unit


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


def windows(time, length, in_time):
    """Where the window around each sample begins, and where it ends: that sample is the first one
    behind it. The length is in samples, or in the unit of the time."""
    index = np.arange(len(time))
    if not in_time:
        length = max(1, min(int(round(length)), len(time)))
        first = np.maximum(index - (length - 1) // 2, 0)
        return first, np.minimum(index + length // 2 + 1, len(time))
    # A little more than half of it, so that it does not hang on how the times are rounded.
    half = length / 2 * (1 + 1e-9)
    first = np.searchsorted(time, time - half, side="left")
    last = np.searchsorted(time, time + half, side="right")
    return np.minimum(first, index), np.maximum(last, index + 1)


def moving(values, first, last, what):
    """The mean, median, RMS, deviation, highest or lowest of the values in each window. What has no
    value is left out, and a window without any has none."""
    known = np.isfinite(values)
    if what in ("highest", "lowest"):
        return most(values, known, first, last, what == "highest")
    if what == "median":
        return medians(values, first, last)
    counts = np.concatenate(([0], np.cumsum(known)))
    counts = counts[last] - counts[first]

    def mean(of):
        sums = np.concatenate(([0.0], np.cumsum(np.where(known, of, 0.0))))
        with np.errstate(invalid="ignore", divide="ignore"):
            return (sums[last] - sums[first]) / counts

    if what == "RMS":
        return np.sqrt(np.maximum(mean(values**2), 0))
    # Sums of numbers that are all far from 0 lose what they differ by.
    about = np.mean(values[known]) if known.any() else 0.0
    middle = mean(values - about)
    if what == "standard deviation":
        return np.sqrt(np.maximum(mean((values - about) ** 2) - middle**2, 0))
    return middle + about


def most(values, known, first, last, highest):
    """The highest or the lowest of each window: of two stretches that cover it, whose highest values
    are known from those of stretches half as long."""
    pick, none = (np.maximum, -np.inf) if highest else (np.minimum, np.inf)
    table = np.where(known, values, none)
    out = np.empty(len(values))
    levels = np.floor(np.log2(last - first)).astype(int)
    for level in range(levels.max(initial=0) + 1):
        long = 2**level
        here = levels == level
        out[here] = pick(table[first[here]], table[last[here] - long])
        if len(table) > long:
            table = pick(table[:-long], table[long:])
    return np.where(np.isfinite(out), out, np.nan)


def medians(values, first, last):
    """The median of each window, some at a time."""
    longest = int((last - first).max(initial=1))
    if len(values) * longest > 2e10:
        raise ValueError("a median of so many samples takes too long: resample the series first")
    # Windows that are all as long as the longest one, with nothing in what they have too much.
    more = np.concatenate((values, np.full(longest, np.nan)))
    more[~np.isfinite(more)] = np.nan
    pieces = np.lib.stride_tricks.sliding_window_view(more, longest)
    whole = last - first == longest
    holes = np.concatenate(([0], np.cumsum(np.isnan(more[: len(values)]))))
    whole &= holes[last] == holes[first]
    out = np.empty(len(values))
    at_once = max(2_000_000 // longest, 1)
    low, high = (longest - 1) // 2, longest // 2
    index = np.flatnonzero(whole)
    for i in range(0, len(index), at_once):
        some = index[i : i + at_once]
        block = np.partition(pieces[first[some]], (low, high), axis=1)
        out[some] = (block[:, low] + block[:, high]) / 2
        progress(i / len(values))
    # At the ends, and where samples have no value: that is sorted behind all the others.
    index = np.flatnonzero(~whole)
    for i in range(0, len(index), at_once):
        some = index[i : i + at_once]
        inside = np.arange(longest) < (last - first)[some, None]
        block = np.sort(np.where(inside, pieces[first[some]], np.nan), axis=1)
        there = np.isfinite(block).sum(axis=1)
        rows = np.arange(len(some))
        both = block[rows, np.maximum(there - 1, 0) // 2] + block[rows, there // 2]
        out[some] = np.where(there > 0, both / 2, np.nan)
        progress((len(values) - len(index) + i) / len(values))
    return out
