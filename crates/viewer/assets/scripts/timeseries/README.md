# Time series scripts

A script in this folder makes a time series out of another. It is listed in blue, and can be plotted,
drawn on the map and processed again like any other series.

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
| `"time"` | The time of each sample, which may not go back. Needed if there are more or fewer samples than before. |
| `"unit"` | The unit of the values. Left out or `None`, it is the unit of the series it was made from: return that where `series.unit` is `""`, and the result has no unit either. |
| `"time_unit"` | The unit of the time, `"s"` or `"ms"` for example. Left out, it is that of the series. Only with a `"time"`. |
| `"alias"` | Another name for the result, shown in italics before its own. An alias typed in the viewer is used instead. |

Any other key is an error. Values over anything but a time belong in [`analysis`](../analysis/README.md).

## The examples

| | |
|---|---|
| `moving_average.py` | The mean of the samples around each one |
| `derivative.py`, `integral.py` | With the unit that follows |
| `resample.py` | Samples at other times, evenly apart |
| `clip.py` | Values between two limits only |
