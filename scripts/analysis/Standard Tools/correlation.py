"""How alike the series and another one are when one of them is shifted in time: 1 is the same but
for size and offset, -1 the same upside down, 0 nothing in common. The highest point is the delay
between them.

At a shift above 0 the other one comes later, by so much.
"""

import numpy as np
from multi_viewer import Channel

from _shared import MOST

NAME = "Correlation"
SETTINGS = {
    "other": Channel(""),
    "longest_shift": 0.0,
}


def process(series, other, longest_shift):
    known = np.isfinite(series.values)
    theirs = np.isfinite(other.values)
    if known.sum() < 3 or theirs.sum() < 3:
        raise ValueError("both need at least three samples with a value")
    time, times = series.time[known], other.time[theirs]
    start, end = max(time[0], times[0]), min(time[-1], times[-1])
    # As fine as the finer of the two.
    step = min(np.median(np.diff(time)), np.median(np.diff(times)))
    if end <= start or step <= 0:
        raise ValueError("the two were not recorded at the same time")
    count = int((end - start) / step * (1 + 1e-9)) + 1
    if count > MOST:
        raise ValueError("%d samples: resample the series first" % count)
    even = start + step * np.arange(count)
    a = np.interp(even, time, series.values[known])
    b = np.interp(even, times, other.values[theirs])
    longest = longest_shift if longest_shift > 0 else (end - start) / 4
    # What is left of the two when they are shifted has to be enough to compare.
    shifts = min(int(round(longest / step)), count - 3)
    if shifts < 1:
        raise ValueError("the longest shift is shorter than a sample")
    x, y = np.arange(-shifts, shifts + 1) * step, alike(a, b, shifts)
    alias = None
    if np.isfinite(y).any():
        best = x[np.nanargmax(np.abs(y))]
        alias = "%s later by %.4g %s" % (other.name, best, series.time_unit)
    return {
        "x": x,
        "x_label": "Shift",
        "x_unit": series.time_unit,
        "y": y,
        "label": "Correlation",
        "alias": alias,
    }


def alike(a, b, shifts):
    """The correlation of a with b, of what both have at each shift."""
    a, b = a - np.mean(a), b - np.mean(b)
    n, long = len(a), 2 ** int(np.ceil(np.log2(2 * len(a))))
    both = np.fft.irfft(np.conj(np.fft.rfft(a, long)) * np.fft.rfft(b, long), long)
    by = np.arange(-shifts, shifts + 1)

    def total(of, first, last):
        sums = np.concatenate(([0.0], np.cumsum(of)))
        return sums[last] - sums[first]

    in_a = np.maximum(-by, 0), n - np.maximum(by, 0)
    in_b = np.maximum(by, 0), n - np.maximum(-by, 0)
    left = n - np.abs(by)
    sa, sb = total(a, *in_a), total(b, *in_b)
    spread = (total(a * a, *in_a) - sa**2 / left) * (total(b * b, *in_b) - sb**2 / left)
    # One that is the same all the time is like nothing.
    least = 1e-20 * max(np.sum(a * a) * np.sum(b * b), 1e-300)
    with np.errstate(invalid="ignore", divide="ignore"):
        out = (both[by] - sa * sb / left) / np.sqrt(spread)
    return np.where(spread > least, np.clip(out, -1, 1), np.nan)


TRANSLATIONS = {
    "en": {
        "settings": {
            "other": {"name": "Other", "description": "The series that this one is compared with."},
            "longest_shift": {
                "name": "Longest shift",
                "description": (
                    "How far they are shifted to both sides, in the unit of the time. 0 is a "
                    "quarter of the time that both have."
                ),
            },
        },
    },
    "de": {
        "name": "Korrelation",
        "description": (
            "Wie ähnlich sich die Zeitreihe und eine andere sind, wenn eine davon zeitlich "
            "verschoben wird: 1 ist gleich bis auf Größe und Versatz, -1 gespiegelt, 0 ohne "
            "Gemeinsamkeit. Der höchste Punkt ist die Verzögerung zwischen ihnen."
        ),
        "notes": "Bei einer Verschiebung über 0 kommt die andere um so viel später.",
        "settings": {
            "other": {
                "name": "Andere",
                "description": "Die Zeitreihe, mit der diese verglichen wird.",
            },
            "longest_shift": {
                "name": "Längste Verschiebung",
                "description": (
                    "Wie weit nach beiden Seiten verschoben wird, in der Einheit der Zeit. 0 steht "
                    "für ein Viertel der gemeinsamen Zeit."
                ),
            },
        },
        "results": {
            "Shift": "Verschiebung",
            "Correlation": "Korrelation",
            "{} later by {}": "{} später um {}",
        },
    },
}
