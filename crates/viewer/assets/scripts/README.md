# Post processing scripts for multi-viewer

Every Python file in this folder is a script that makes a time series out of another. It is listed
in the menu of the function icon beside each time series, and its result under that series. Choose
the Python that runs the scripts, and this folder, under Options ▸ Post Processing. That Python
needs numpy; whatever else your scripts import, install there.

```python
"""Low pass: what is slower than the cutoff."""

import numpy as np
from scipy.signal import butter, sosfiltfilt

NAME = "Low pass"
SETTINGS = {"cutoff": 10.0, "order": 4}


def process(series, cutoff, order):
    rate = 1 / np.median(np.diff(series.time))
    sos = butter(order, cutoff, fs=rate, output="sos")
    return sosfiltfilt(sos, series.values)
```

## What a script declares

| | |
|---|---|
| `NAME` | What the menu calls it. Required. |
| `process(series, ...)` | Makes the new series. Required. Each setting is an argument of it. |
| `SETTINGS` | A dict of the settings and their defaults. Optional. |
| The docstring | Its first paragraph is shown under the pointer. Optional. |

The default of a setting says what it is: a `bool` is a checkbox, an `int` or a `float` a number, a
`str` a text, and a list of strings a choice among them, the first of which is the default.

Files whose name starts with `_` are no scripts: put there what several scripts import.

## What a script gets

| | |
|---|---|
| `series.values` | The samples, a numpy array of float64. A sample without a value is NaN. |
| `series.time` | The time of each sample, a numpy array of float64. |
| `series.unit` | The unit of the values, the one assigned in the viewer if there is one, in UCUM where it is understood (`m/s2`), or `""`. |
| `series.time_unit` | The unit of the time, usually `"s"`; `""` where the file has only a sample index. |
| `series.name`, `series.comment` | What the file calls the series and says of it. |
| `series.groups` | The names of the groups it is in, the outermost first. |
| `series.file` | The name of the file. |
| `series.metadata` | Everything else the file says of the series, a dict. |
| `series.start_time` | When the recording began, in seconds since 1970 (UTC), or `None`. |

The values are the file's. What Transform Data does to the plot of a series -- shift, offset, scale,
another unit -- a script does not see. Its result has a Transform Data of its own.

## What a script returns

An array, if the result has the time and the unit of the series it was made from. Otherwise a dict:

| | |
|---|---|
| `"values"` | The samples. Required. NaN leaves a gap in the line. |
| `"time"` | The time of each sample, which may not go back. Needed if there are more or fewer samples than before. |
| `"unit"` | The unit of the values, best in UCUM: `m/s`, `N.m`. Everything after a `/` is divided by, so write `(m/s2).s`, not `m/s2.s`. Left out or `None`, it is the unit of the series it was made from: return that where `series.unit` is `""`, and the result has no unit either. |
| `"time_unit"` | The unit of the time, `"s"` or `"ms"` for example. |

A script makes a time series, and only that: a single value, or values over anything but a time (a
spectrum over Hz), is an error. An exception is shown beside the result with where it was raised, so
`raise ValueError("...")` is how to say that a setting makes no sense.

The process that runs the scripts is kept running. After a change to a script choose Reload Scripts in
the menu, or open the menu again: what changed is read, and the results are made anew.
