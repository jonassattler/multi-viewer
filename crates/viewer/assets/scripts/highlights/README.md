# Highlight scripts

A script in this folder makes marks on what it was given. They are listed in teal under it, and drawn
wherever it is: on its plots, on the timeline and on the map, and in pictures of them. The checkbox in
the list shows and hides them.

[How a script is written](../README.md) says what it declares and what it is given. With
`INPUT = "analysis"` it takes what an analysis made, and with `INPUT = "any"` that and time series.

```python
# highlights/standstill.py
"""Where the series stays at a value for a while, such as a speed at 0."""

import numpy as np

NAME = "Standstill"
SETTINGS = {
    "value": 0.0,
    "within": 0.1,
    "at_least": 1.0,
}


def process(series, value, within, at_least):
    still = np.abs(series.values - value) <= within
    edges = np.flatnonzero(np.diff(np.concatenate(([False], still, [False])).astype(int)))
    found = []
    for first, last in zip(edges[::2], edges[1::2] - 1):
        long = series.time[last] - series.time[first]
        if long >= at_least:
            found.append(
                {
                    "x": (series.time[first], series.time[last]),
                    "label": "%.3g %s" % (long, series.time_unit),
                    "note": "From %.6g to %.6g" % (series.time[first], series.time[last]),
                }
            )
    return found
```

## What it returns

A list of dicts, one for each highlight. What `"x"` and `"y"` are says what is drawn:

| | |
|---|---|
| `{"x": 3.2, "y": 71}` | A point |
| `{"x": 3.2}` | An upright line |
| `{"y": 80}` | A level line |
| `{"x": (3.2, 4.8)}` | A stretch of the x axis |
| `{"y": (70, 80)}` | A stretch of the y axis |
| `{"x": (3.2, 4.8), "y": (70, 80)}` | A box |

and each can have

| | |
|---|---|
| `"label"` | A few words beside it. Where there is no room for them, the mark is there without. |
| `"note"` | More of them, in the label as far as there is room, and all of it under the pointer |

`x` and `y` are in the units the script was given: the time and the values of a series, and what the
axes of an analysis are. The marks follow the plot when it is shifted, scaled or shown in another unit.

Any other key is an error, and so are more than 10 000 highlights. An empty list is none.

## Attached to time

What a script finds is drawn where the series is that it was made from. With

```python
ATTACH = "time"
```

it is also drawn on every other plot over time: a gap in one series can be of interest for all of them.
Of a point there is only its time then, as its y means nothing on another plot. A line or a stretch of
the y axis stays where it is. *Attach to Time*, with a right click on the highlights in the list, sets
it for these alone.

## The examples

| | |
|---|---|
| `peaks.py` | The highest or the lowest peaks, of a series or of an analysis |
| `extremes.py` | The most, the least and the mean |
| `beyond_limit.py` | The stretches where a series is above or below a limit |
| `gaps.py` | Where nothing was recorded, attached to time |
