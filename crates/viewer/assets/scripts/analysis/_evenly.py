"""What several scripts of this folder import: the name begins with _, so it is no script itself."""

import numpy as np

# More samples than this are taken for a mistake in the time.
MOST = 50_000_000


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


def squared(unit):
    """The unit times itself."""
    return unit + "2" if unit.isalpha() else "(%s).(%s)" % (unit, unit)


def window(name, length):
    """A window of this many samples, whose mean is 1: a sine keeps its amplitude."""
    turn = 2 * np.pi * np.arange(length) / length
    if name == "Hann":
        return 1 - np.cos(turn)
    if name == "flat top":
        parts = (1, -1.93, 1.29, -0.388, 0.028)
        return sum(a * np.cos(i * turn) for i, a in enumerate(parts))
    return np.ones(length)


def segments(values, length, step):
    """The values cut into pieces of a length, each a step after the one before, one in a row."""
    if len(values) < length:
        raise ValueError("a segment of %d samples is longer than the series" % length)
    return np.lib.stride_tricks.sliding_window_view(values, length)[::step]
