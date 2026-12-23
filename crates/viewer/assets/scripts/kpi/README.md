# KPI scripts

**These are not shown in the viewer yet.** Scripts in this folder are read, and what is wrong with them
is said under *Options ▸ Post Processing*, but no menu offers them. What is written here is the format
they will have.

A KPI script is given a file and returns numbers with names. It takes the `dataset` instead of a
series; [How a script is written](../README.md) says what it is, and what a script declares.

```python
# kpi/most.py
"""The most of each series that a search finds."""

import numpy as np

NAME = "Most"
SETTINGS = {"called": "*speed*"}


def process(dataset, called):
    found = {}
    for series in dataset.find(called):
        known = series.values[np.isfinite(series.values)]
        most = known.max() if len(known) else None
        found["Most " + series.name] = (most, series.unit)
    return found
```

## What it returns

A dict. Its keys are the names of the KPIs, and each value is one of

| | |
|---|---|
| `42.0` | A number, which must be finite |
| `(42.0, "km/h")` | A number and its unit |
| `None` | Nothing: there is such a KPI, and it has no value here |
