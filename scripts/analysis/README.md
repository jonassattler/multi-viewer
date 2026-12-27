# Analysis scripts

A script in this folder makes something whose x axis is not that of the plots over time: a line, a
histogram or a heat map. It is listed in magenta and plotted in the *Analysis* tab.

[How a script is written](../README.md) says what it declares and what it is given. With
`INPUT = "analysis"` or `"any"` it can go on with what another analysis made, and with `"group"` or
`"file"` look at all that is in there.

## A line

```python
# analysis/share_below.py
"""How much of the series is below each of its values."""

import numpy as np

NAME = "Share below"
SETTINGS = {"points": 200}


def process(series, points):
    known = series.values[np.isfinite(series.values)]
    if len(known) == 0:
        raise ValueError("the series has no values")
    share = np.linspace(0, 100, max(points, 2))
    return {
        "x": np.percentile(known, share),
        "x_label": series.name,
        "x_unit": series.unit,
        "y": share,
        "label": "Share below",
        "unit": "%",
    }
```

| | |
|---|---|
| `"x"`, `"y"` | As many of one as of the other. Required. The x may go back: a line of one series over another does. NaN leaves a gap. |
| `"style"` | `"points"` for the points alone, with no line from one to the next. It is `"line"` unless it says so. |

## A histogram

```python
# analysis/steps.py
"""How far apart in time the samples are."""

import numpy as np

NAME = "Time steps"
SETTINGS = {"bins": 30}


def process(series, bins):
    counts, edges = np.histogram(np.diff(series.time), bins=max(bins, 1))
    return {
        "edges": edges,
        "x_label": "Step",
        "x_unit": series.time_unit,
        "counts": counts,
        "label": "Steps",
    }
```

| | |
|---|---|
| `"edges"` | Where the bins begin and end, rising: one more than there are counts. Required. They need not be evenly apart. |
| `"counts"` | How high each bin is. Required. It can be any number, such as a share. |

## A heat map

```python
# analysis/together.py
"""How often the series and another one have which values together."""

import numpy as np
from multi_viewer import Channel

NAME = "Together"
SETTINGS = {"other": Channel("speed*"), "bins": 40}


def process(series, other, bins):
    x, y = other.at(series.time), series.values
    known = np.isfinite(x) & np.isfinite(y)
    counts, across, up = np.histogram2d(x[known], y[known], bins=max(bins, 1))
    return {
        "x": (across[1:] + across[:-1]) / 2,
        "x_label": other.name,
        "x_unit": other.unit,
        "y": (up[1:] + up[:-1]) / 2,
        "y_label": series.name,
        "y_unit": series.unit,
        # A row for each y, and none is drawn where there was nothing.
        "z": np.where(counts.T > 0, counts.T, np.nan),
        "label": "Samples",
    }
```

| | |
|---|---|
| `"x"`, `"y"` | The middles of the columns and of the rows, both rising. Required. |
| `"z"` | The values, with a row for each `y` and a column for each `x`. Required. NaN leaves a cell empty. At most 16 million cells. |
| `"y_label"`, `"y_unit"` | What the y axis is, and its unit |

## With each of them

| | |
|---|---|
| `"label"`, `"unit"` | What the values are, and their unit: `y`, the counts, or `z`, which are the colours |
| `"x_label"`, `"x_unit"` | What the x axis is, and its unit. Plots whose x is the same are moved together by *Linked Zoom*. |
| `"x_scale"`, `"y_scale"` | `"log"` for an axis that is logarithmic at first. The settings of the plot can change it. |
| `"alias"` | Another name for the result. An alias typed in the viewer is used instead. |

All of these can be left out, and what has no unit has none: it is not that of the series. Any other
key is an error.

## The Standard Tools

| | |
|---|---|
| `correlation.py` | How alike two series are when one is shifted in time, which says how late it is |
| `expression.py` | [An expression over another](../EXPRESSIONS.md), both in Python and of several series of a group or a file: as a line or as points |
| `histogram.py` | How often there are which values: as samples, as a share or as time, summed up if one wants |
| `over_another.py` | The series over another one: as a line, as the mean of each bin, or as a heat map |
| `spectrogram.py` | How the frequencies change over time, as a heat map |
| `spectrum.py` | The frequencies in a series: amplitudes, decibels or a power density, smoothed if one wants |
