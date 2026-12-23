# KPI scripts

A KPI script returns numbers with names. They are a row of a table in the *KPIs* tab, in the columns
of those names. Results with the same names are put into one table, one row below the other, and so are
those that have only some of the names of the others: what a row has no value for stays empty there.

[How a script is written](../README.md) says what a script is given and what it declares.

```python
# kpi/swing.py
"""How far the values reach, and how long that took."""

import numpy as np

NAME = "Swing"


def process(series):
    low, high = np.nanargmin(series.values), np.nanargmax(series.values)
    return {
        "Swing": (series.values[high] - series.values[low], series.unit),
        "Took": (abs(series.time[high] - series.time[low]), series.time_unit),
    }
```

## What it takes

`INPUT` says what a KPI script is made for, and `process()` is given that:

| | |
|---|---|
| `INPUT = "series"` | A series, as every other script. This is so unless the script says otherwise. |
| `INPUT = "group"` | A group of a file with all that is in it, such as one run of several |
| `INPUT = "file"` | The whole file, the `dataset` of the other scripts |

Such a script is offered under the row of a series, of a group or of a file. In the *KPIs* tab rest the
pointer there; everywhere else a right click has *Open Derived Menu*.

Of a group there is what `dataset.groups` has of it, and this:

| | |
|---|---|
| `group.name`, `group.path` | What it is called, and the names of the groups it is in with its own |
| `group.series`, `group.groups` | The series and the groups directly in it |
| `group["heartrate"]` | The first series called exactly that, in it or in a group within it |
| `group.find("heart*")` | Those that the viewer's own search finds there. `"*"` finds all of them. |

```python
# kpi/beats.py
"""How often the heart beat in a run, and how often for each kilometer or mile of it."""

import numpy as np

NAME = "Beats"
INPUT = "group"
SETTINGS = {"rate": "heart*", "distance": "dist*"}


def process(group, rate, distance):
    found = {"Beats": None, "Beats over distance": None}
    rates, distances = group.find(rate), group.find(distance)
    if not rates:
        return found
    rate = rates[0]
    minutes = np.diff(rate.time) / 60
    beats = np.nansum(rate.values[:-1] * minutes)
    found["Beats"] = beats
    if distances:
        way, unit = np.nanmax(distances[0].values), distances[0].unit
        found["Beats over distance"] = (beats / way, "1/" + unit) if way > 0 and unit else None
    return found
```

And of a file:

```python
# kpi/longest.py
"""How long a file goes on, and how many series of numbers it has."""

import numpy as np

NAME = "Longest"
INPUT = "file"


def process(dataset):
    lasts = [np.ptp(s.time) for s in dataset.find("*speed*") if s.time_unit == "s" and len(s)]
    return {"Lasts": (max(lasts), "s") if lasts else None, "Series": len(dataset.series)}
```

*Range* limits all of these to the times that the plots of the *Time Series* tab show. Of a group and of
a file every series is cut to them, and one that has no samples there is empty.

## What it returns

A dict. Its keys are the names of the KPIs, and each value is one of

| | |
|---|---|
| `42.0` | A number, which must be finite |
| `(42.0, "km/h")` | A number and its unit |
| `None` | Nothing: there is such a KPI, and it has no value here |

Return a KPI that has no value as `None`, and do not leave it out: the row is known by its names then,
and goes into the table it belongs to. Values in units that convert into one another can share a
column, and are shown in the unit of its first row.

## The examples

| | |
|---|---|
| [`statistics.py`](statistics.py) | Of a series: minimum, maximum, mean, standard deviation and RMS |
| [`time_in_zones.py`](time_in_zones.py) | Of a series: for how long it was in each of some zones |
| [`overview.py`](overview.py) | Of a group: how long it was recorded, and the mean of each series in it |
| [`most.py`](most.py) | Of a file: the highest value of every series that a search finds |
