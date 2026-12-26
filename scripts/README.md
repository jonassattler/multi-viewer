# Scripts for multi-viewer

A script is a Python file in one of these folders. It is given a series of a file, and what it
returns is shown under that series in the list. The folder says what it makes:

| Folder | What its scripts make | In the list | |
|---|---|---|---|
| [`timeseries`](timeseries/README.md) | Another time series: a filter, a derivative | blue | Plotted wherever the series can be |
| [`analysis`](analysis/README.md) | A line, a histogram or a heat map over anything: a spectrum | magenta | Plotted in the *Analysis* tab |
| [`highlights`](highlights/README.md) | Marks on what it was given: peaks, stretches beyond a limit | teal | Drawn on the plots, the timeline and the map |
| [`kpi`](kpi/README.md) | Numbers with names, of a series, a group or a whole file | purple | In tables and charts in the *KPIs* tab |

Files beside these folders are no scripts, and neither are files whose name starts with `_`: put
there what several scripts of a folder import, as `from _shared import evenly`.

Folders in these folders are yours to make, as deep as you like: `timeseries/vehicle/axles/lift.py`
is in the menus under *vehicle ▸ axles*. Two scripts of a kind with the same `NAME` are called by
their folders as well, as *axles/Lift*. What a script imports is looked for beside it, then in each
folder above it, up to this one. Folders whose name starts with `_` or `.` are left out.

## The Standard Tools

In the folder *Standard Tools* of each kind are those that come with the viewer:

| | |
|---|---|
| [`timeseries`](timeseries/README.md#the-standard-tools) | Clean, Derivative, Formula, Frequency filter, Integral, Moving window, Resample |
| [`analysis`](analysis/README.md#the-standard-tools) | Correlation, Histogram, Over another series, Spectrogram, Spectrum |
| [`highlights`](highlights/README.md#the-standard-tools) | Beyond limit, Events, Extremes, Gaps, Gaps in all series, Peaks |
| [`kpi`](kpi/README.md#the-standard-tools) | Beyond limit, Comparison, File overview, Group overview, Statistics, Time in zones |

They are few, and made to be set: what stands beside a mark and where, a limit in values or in
percentiles, a window in samples or in seconds. They go together, too: Extremes of a Derivative is where
a series rises the fastest, and Peaks of a Spectrum are its strongest frequencies.

When the viewer starts and there is no scripts folder, it makes one with these in it. A folder that is
there it leaves alone, whatever is in it: *Add Standard Tools*, in the menus that open under a series
you click, puts in those that are missing and never writes over a file. So they are also not changed by
a newer version of the viewer. To have those of the new one, delete the four *Standard Tools* folders
and click *Add Standard Tools*. If you want to change one, make a copy of it beside the folder, with
another `NAME`; it finds the `_shared.py` that it imports if you copy that as well.

## Setting it up

Choose the Python that runs the scripts, and this folder, under *Options ▸ Post Processing Settings*.
That Python needs numpy; whatever else your scripts import, install there. The Standard Tools need
numpy only.

## A first script

```python
# timeseries/zeroed.py
"""Less its mean over the first seconds, for a sensor that does not start at 0."""

import numpy as np

NAME = "Zeroed"
SETTINGS = {"seconds": 2.0}


def process(series, seconds):
    first = series.time < series.time[0] + seconds
    return series.values - np.nanmean(series.values[first])
```

Save it and click a series: under it is what can be made of it in the tab that is open, and the new
script is in the menu of *Time Series*. *Detailed Post Processing*, in the same menu and with a right
click on a series, shows all scripts that take it, and has their settings and an alias set before anything
is made. It finds them by what is said in them, too, so a good description is worth its while.

## What a script declares

| | |
|---|---|
| `NAME` | What the menus call it. Required. |
| `process(series, ...)` | What makes the result. Required. Each setting is an argument of it. |
| `SETTINGS` | A dict of the settings and their defaults. |
| `INPUT` | What it takes: `"series"`, a time series, unless it says otherwise; `"analysis"`, what an analysis made; or `"any"`. For analyses and highlights. [KPI scripts](kpi/README.md) take a `"series"`, a `"group"` or a `"file"`, and [highlights](highlights/README.md#of-a-group-or-a-file) can be of the last two as well. What works for both of these takes a `"group or file"`. |
| `ATTACH` | `"time"`: its highlights are shown on every plot over time. For [highlights](highlights/README.md). |
| `TRANSLATIONS` | What all of this is called [in other languages](#in-other-languages). |
| `AI_GENERATED` | That an AI wrote it, and which: `"<model>, <date>"`. The viewer writes this line itself. |
| The docstring | Its first paragraph says in the menus what the script does. |

What a script with `AI_GENERATED` makes has an AI label wherever it is shown, and so has what is made
of that. Once you have checked the script, switch *AI-Generated* off under *Options ▸ Post
Processing Settings*, or delete the line. Its results stay as they are.

Write `NAME`, `INPUT`, `ATTACH`, `SETTINGS` and `TRANSLATIONS` as plain values. Where they are calculated the script has
to be imported before it can be listed, and with it everything that it imports.

### Settings

The default of a setting says what it is:

| Default | What the viewer shows |
|---|---|
| `True` | A checkbox |
| `21` or `0.5` | A number: whole, or with decimals |
| `"text"` | A text |
| `["shrink", "cut"]` | A choice among these, at first the first |
| `Channel("speed*")` | Another series of the same file, at first the one that this search finds first |

`Channel` is imported from `multi_viewer`, which is there for every script:

```python
# timeseries/product.py
"""The series times another one, such as a torque and a speed."""

from multi_viewer import Channel

NAME = "Product"
SETTINGS = {"times": Channel("speed*")}


def process(series, times):
    both = [s.unit for s in (series, times) if s.unit]
    return {
        # Where the other one was at the times of this one: they need not be recorded together.
        "values": series.values * times.at(series.time),
        "unit": ".".join("(%s)" % unit for unit in both) or None,
    }
```

### In other languages

A script is shown as it is written, in whatever language that is. With `TRANSLATIONS` it says what its
texts are in others, and the viewer shows those of the language it is set to:

```python
# highlights/hot.py
"""Where it is hotter than it should be."""

import numpy as np

NAME = "Too hot"
SETTINGS = {"limit": 90.0, "mark": ["highest", "all"]}


def process(series, limit, mark):
    hot = np.flatnonzero(series.values > limit)
    if mark == "highest" and len(hot):
        hot = [hot[np.argmax(series.values[hot])]]
    marks = [{"x": series.time[i], "y": series.values[i], "label": "Hot"} for i in hot[:100]]
    return [{"y": limit, "label": "Limit %g" % limit}] + marks


TRANSLATIONS = {
    "de": {
        "name": "Zu heiß",
        "description": "Wo die Temperatur höher ist, als sie sein sollte.",
        "settings": {
            "limit": "Grenzwert",
            "mark": {
                "name": "Markieren",
                "description": "Ob nur der höchste Wert oder jeder darüber markiert wird.",
                "choices": {"highest": "höchster Wert", "all": "alle"},
            },
        },
        "results": {"Hot": "Heiß", "Limit {}": "Grenzwert {}"},
    },
}
```

| | |
|---|---|
| `"name"` | Of `NAME` |
| `"description"`, `"notes"` | Of the docstring: of its first paragraph, and of the rest |
| `"settings"` | Of each setting its name, or a dict with a `"name"`, a `"description"`, which is shown under the pointer, and its `"choices"` |
| `"results"` | Of the texts that `process` returns: labels, notes, an alias and the names of KPIs. `{}` stands for any text, such as a number, and is as often in the translation. |

The languages are called as `"de"` or `"fr"` are. `"de"` is for `de-AT` and `de-CH`, too. All of it can be
left out: what is not translated is shown as it was written. `"en"` gives better words than the names of
the arguments are, as in `{"en": {"settings": {"longest_gap": "Longest gap in s"}}}`.

Only what is shown is translated. `process` is given the settings as they are in `SETTINGS`, a choice in
the words it has there, and KPIs are compared by the names that `process` gives them.

## What a script gets

### A series

| | |
|---|---|
| `series.values` | The samples, a numpy array of float64. A sample without a value is NaN. |
| `series.time` | The time of each sample, a numpy array of float64. |
| `series.unit` | The unit of the values, the one assigned in the viewer if there is one, in UCUM where it is understood (`m/s2`), or `""`. |
| `series.time_unit` | The unit of the time, usually `"s"`; `""` where the file has only a sample index. |
| `series.name`, `series.comment` | What the file calls the series and says of it. |
| `series.alias` | The alias it has in the viewer, or `""`. |
| `series.groups` | The names of the groups it is in, the outermost first. |
| `series.file` | The name of the file. |
| `series.metadata` | Everything else the file says of the series, a dict. |
| `series.is_number` | Whether its values are numbers. Reading those of one that has none, but texts, is an error. |
| `series.is_time` | Whether it is the time that others are over |
| `series.start_time` | When the recording began, in seconds since 1970 (UTC), or `None`. |
| `series.at(times)` | Its values at other times, on the line between two samples. `between="previous"` holds each value until the next one, and `between="nearest"` takes the nearest. NaN before the first sample and after the last. |
| `series.kind` | `"series"`. For `INPUT = "any"` it also has `x`, `y` and `x_unit`, which are its time, its values and the unit of the time. |

The values are the file's. What *Transform Data* does to the plot of a series -- shift, offset,
scale, another unit -- a script does not see. A result has a *Transform Data* of its own.

An analysis, the highlights or the KPIs of a time series can be limited to some of its times. With *Range* set to
*Time Window* those are the times that the plots of the *Time Series* tab show, and the script runs
again whenever other times are shown. With *Fixed Range* they are those that are set there. The
script is given these samples only. Other series that it reads, through a `Channel` or the
`dataset`, it has whole.

### What an analysis made

With `INPUT = "analysis"` or `"any"` a script can go on with a line, a histogram or a heat map:

| | |
|---|---|
| `given.kind` | `"line"`, `"histogram"` or `"heat map"` |
| `given.x`, `given.y` | The line. Of a histogram the middles of its bins and the counts; of a heat map its two axes. |
| `given.edges`, `given.counts` | Of a histogram |
| `given.z` | Of a heat map, with a row for each `y` and a column for each `x` |
| `given.unit`, `given.label` | Of the values: `y`, the counts, or `z` |
| `given.x_unit`, `given.x_label` | Of the x axis; and of a heat map `y_unit` and `y_label` |
| `given.x_scale`, `given.y_scale` | `"linear"` or `"log"` |
| `given.name`, `given.alias`, `given.file` | As those of a series |

### The file

A script with an argument called `dataset` is given the file that the series is from:

| | |
|---|---|
| `dataset.series` | All its series, each as above. `for series in dataset` goes through them, too. |
| `dataset["VehicleSpeed"]` | The first one called exactly that, and `"VehicleSpeed" in dataset` whether there is one |
| `dataset.find("eng*temp")` | Those that the viewer's own search finds, by their names and their aliases |
| `dataset.groups` | The groups, each with `name`, `path`, `comment`, `metadata`, `parent` and the `series` and `groups` directly in it |
| `dataset.name`, `dataset.format` | The name of the file, and what it is |
| `dataset.metadata`, `dataset.start_time` | What the file says of itself, and when the recording began |

```python
# timeseries/less_the_others.py
"""What a series has beyond the mean of others with a similar name, such as those of four wheels."""

import numpy as np

NAME = "Less the others"
SETTINGS = {"called": "*speed*"}


def process(series, called, dataset):
    others = [s for s in dataset.find(called) if s.name != series.name]
    if not others:
        raise ValueError("no other series is called %s" % called)
    return series.values - np.mean([s.at(series.time) for s in others], axis=0)
```

Nothing of the file is read before the script looks at it. The samples of a series are read when it
asks for `values`, `time` or `at(...)`: going through the names of ten thousand series is quick,
going through their values is not.

## Units

Units are best given in [UCUM](https://ucum.org): `m/s`, `N.m`, `Cel`. The viewer can then convert
them. Everything after a `/` is divided by, so write `(m/s2).s`, not `m/s2.s`.

## When something is wrong

An exception is shown beside the result, with the line it was raised in and what the script printed
last. So `raise ValueError("...")` is how to say that a setting makes no sense. What a script returns
is checked, and what is wrong with it is said the same way.

## Long calculations

The status bar says what is being made and what it is at: which module is being imported, which script
is running, and for how long. A script can say how far it is:

```python
# analysis/slowly.py
"""The spread of the values in one piece of the series after another."""

import numpy as np
from multi_viewer import progress

NAME = "Spread over time"
SETTINGS = {"pieces": 100}


def process(series, pieces):
    pieces = np.array_split(np.arange(len(series.values)), max(1, min(pieces, len(series.values))))
    spread = np.empty(len(pieces))
    for i, piece in enumerate(pieces):
        progress(i / len(pieces), "piece %d" % (i + 1))
        spread[i] = np.nanstd(series.values[piece])
    return {
        "x": [series.time[piece[0]] for piece in pieces],
        "x_label": "Time",
        "x_unit": series.time_unit,
        "y": spread,
        "label": "Standard deviation",
        "unit": series.unit,
    }
```

- Results are made one after the other, and only those that are shown.
- Python is kept running, so what is imported is imported once. Some modules take seconds the first
  time, scipy among them.
- numpy on whole arrays is far quicker than a loop over the samples.

## After a change

*Reload Scripts*, under *Options ▸ Post Processing Settings*, reads the folders again, as opening a menu
of scripts does. Only the results of scripts that changed are made anew, or whose `_helper.py` did.

*Restart Python*, in the same place, is for what was installed or changed outside of these folders. It
imports everything again and makes every result anew.
