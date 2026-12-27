# Time series scripts

A script in this folder makes a time series out of another, or out of several of a group or a file. It is
listed in blue, and can be plotted, drawn on the map and processed again like any other series.

[How a script is written](../README.md) says what it declares and what it is given.

```python
# timeseries/every_second.py
"""Means of the series, one for each piece of time."""

import numpy as np

NAME = "Means"
SETTINGS = {"every": 1.0}


def process(series, every):
    if every <= 0:
        raise ValueError("a piece of time must be longer than 0")
    known = np.isfinite(series.values)
    piece = np.floor((series.time[known] - series.time[0]) / every).astype(int)
    which, piece = np.unique(piece, return_inverse=True)
    means = np.bincount(piece, series.values[known]) / np.bincount(piece)
    return {
        "values": means,
        "time": series.time[0] + (which + 0.5) * every,
        "unit": series.unit,
        "alias": "Every %g %s" % (every, series.time_unit),
    }
```

## What it returns

An array, if the result has the time and the unit of the series it was made from. Otherwise a dict:

| | |
|---|---|
| `"values"` | The samples. Required. NaN leaves a gap in the line. |
| `"time"` | The time of each sample, which may not go back. Needed if there are more or fewer samples than before, and always if the script is run on a group or a file: these have no time of their own. |
| `"unit"` | The unit of the values. Left out or `None`, it is the unit of the series it was made from: return that where `series.unit` is `""`, and the result has no unit either. Of a group or a file it is none. |
| `"time_unit"` | The unit of the time, `"s"` or `"ms"` for example. Left out, it is that of the series. Only with a `"time"`. |
| `"alias"` | Another name for the result, shown in italics before its own. An alias typed in the viewer is used instead. |

Any other key is an error. Values over anything but a time belong in [`analysis`](../analysis/README.md).

## The Standard Tools

| | |
|---|---|
| `clean.py` | Takes out outliers or what is beyond two limits, and fills the holes: from the samples around them, with the limit, or not at all |
| `derivative.py` | How fast the series rises or falls, smoothed if one wants, per second, minute or hour |
| `expression.py` | [Python over several series](../EXPRESSIONS.md) of a group or a file: `np.hypot(ax, ay)`, `series[0] * series["Engine/Torque"]` |
| `formula.py` | `x * [Torque] * 2 * pi / 60 / 1000`: reckons with one series, and with others of the file by their names |
| `frequency_filter.py` | Low pass, high pass, band pass and band stop, which move nothing in time |
| `hdf5_extract_compound.py` | One field of a [compound](../README.md#values-that-are-no-numbers) as a series: `["a", "b"]` or `a.b`, with a number for a place in an array, and `r` and `i` of a complex number. Without a path it says which fields there are. |
| `integral.py` | With the unit that follows; of all values, of their size, or of those above or below 0 |
| `moving_window.py` | The mean, median, RMS, standard deviation, highest or lowest value around each sample |
| `resample.py` | Samples evenly apart: values at these times, or the mean, highest or lowest of each interval |
