# Highlight scripts

A script in this folder makes marks on what it was given. They are listed in teal under it, and drawn
wherever it is: on its plots, on the timeline and on the map, and in pictures of them. The checkbox in
the list shows and hides them.

[How a script is written](../README.md) says what it declares and what it is given. `INPUT` says what
it is made for:

| | |
|---|---|
| `INPUT = "series"` | A time series. This is so unless the script says otherwise. |
| `INPUT = "analysis"` | What an analysis made |
| `INPUT = "any"` | Either of these |
| `INPUT = "group"` | A [group of a file](#of-a-group-or-a-file) with all that is in it, such as one run of several |
| `INPUT = "file"` | A whole file |
| `INPUT = "group or file"` | Either of these two |
| `INPUT = "series, group or file"` | Any of the three. Of a series its highlights can have a `"y"`. |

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
| `"color"` | Its [color](#colors), if that is to say something |

`x` and `y` are in the units the script was given: the time and the values of a series, and what the
axes of an analysis are. The marks follow the plot when it is shifted, scaled or shown in another unit.

Any other key is an error, and so are more than 10 000 highlights. An empty list is none.

## Colors

All highlights that a script makes of something are in one color, which the viewer picks and which
*Different Color* and *Choose Color* change, with a right click on them in the list. A script that tells
several kinds apart gives them colors itself. `"color"` is one of these:

| | |
|---|---|
| `3` | A whole number: the viewer has a color for it, the same for all that have that number. There are 20 of them, and no two numbers get the same one before all are used. |
| `"Orange"` | One of the viewer's colors by its name, in small or capital letters |
| `"#FF8800"`, `(255, 136, 0)`, `(1.0, 0.53, 0.0)` | Any other, of red, green and blue: whole numbers up to 255, or decimals up to 1 |

The first two are other shades in the light theme than in the dark one, and are seen well in both. One
of red, green and blue stays as it is.

```python
# highlights/gears.py
"""For how long each gear was in, or whatever else goes from one whole number to another."""

import numpy as np

NAME = "Gears"


def process(series):
    known = np.isfinite(series.values)
    time, gear = series.time[known], series.values[known]
    if len(gear) == 0:
        return []
    starts = np.append(0, np.flatnonzero(np.diff(gear)) + 1)
    ends = np.append(starts[1:], len(gear) - 1)
    return [
        # The number is the gear: each has its color whenever it is in, and in every file.
        {"x": (time[a], time[b]), "label": "%g" % gear[a], "color": round(gear[a])}
        for a, b in zip(starts[:5000], ends)
    ]
```

The names are Teal, Green, Purple, Magenta, Yellow, Cyan, Orange, Blue, Red and Gray, and of each
family a second tone that is darker or lighter: Dark Blue, Light Magenta, Dark Teal, Light Orange, Dark
Gray, Dark Yellow, Light Green, Dark Purple, Dark Red and Dark Cyan. `colors()` returns them all, so
that a script can pick from them, or have the user do that:

```python
# highlights/night.py
"""When it was dark: where a light sensor is below a limit."""

import numpy as np
from multi_viewer import colors

NAME = "Night"
SETTINGS = {"below": 10.0, "color": colors()}


def process(series, below, color):
    dark = np.concatenate(([False], series.values < below, [False]))
    edges = np.flatnonzero(np.diff(dark.astype(int)))
    stretches = zip(edges[::2], edges[1::2] - 1)
    return [{"x": (series.time[a], series.time[b]), "color": color} for a, b in stretches]
```

Before the name of such highlights in the list is a dot with all of their colors. These are the script's
to say: *Different Color* and *Choose Color* are not to be had for them, unless none of them has a
color. A highlight without a `"color"`, or with `None`, among others that have one is in the color that
the viewer picked.

## Of a group or a file

With `INPUT = "group"` or `"file"` a script is given a group, or the whole file, as [KPI
scripts](../kpi/README.md#what-it-takes) are, and marks what it finds in several series together. One
that only goes through what `find("*")` returns works with both, and says so with `"group or file"`. It is
offered under the row of a group or a file, and with a right click there under *Detailed Post
Processing*.

```python
# highlights/fast_bends.py
"""Where a car goes fast around a bend: by its speed, and by how hard it is pushed sideways."""

import numpy as np

NAME = "Fast bends"
INPUT = "group"
SETTINGS = {"speed": "*speed*", "sideways": "lat*acc*", "faster_than": 30.0, "harder_than": 1.0}


def process(group, speed, sideways, faster_than, harder_than):
    speeds, pushes = group.find(speed), group.find(sideways)
    if not speeds or not pushes:
        raise ValueError("%s has no such speed or acceleration" % group.name)
    time, push = speeds[0].time, pushes[0]
    # They need not be recorded at the same moments.
    push = push.at(time)
    found = []
    for bend, side in (("Left", push), ("Right", -push)):
        there = (speeds[0].values > faster_than) & (side > harder_than)
        edges = np.flatnonzero(np.diff(np.concatenate(([False], there, [False])).astype(int)))
        for a, b in zip(edges[::2], edges[1::2] - 1):
            color = "Orange" if bend == "Left" else "Cyan"
            found.append({"x": (time[a], time[b]), "label": bend, "color": color})
    return found
```

They are at times: each has an `"x"`, and a `"y"` is an error, as nobody could say of which series it
is. If all series in there have one time in common, the highlights are attached to that by themselves,
and are seen on every plot over time, on the timeline and on the map. If they have several, as groups
that were recorded one by one, they are on the plots of what is in there, and *Attach to Time* has them
on all others too.

## Attached to time

What a script finds is drawn where the series is that it was made from. With

```python
ATTACH = "time"
```

it is also drawn on every other plot over time: a gap in one series can be of interest for all of them.
Of a point there is only its time then, as its y means nothing on another plot. A line or a stretch of
the y axis stays where it is. *Attach to Time*, with a right click on the highlights in the list, sets
it for these alone.

## The Standard Tools

Where there are kinds to be told apart, *Colors* of a tool gives them a color each. *One color* leaves
that to the viewer and to you.

| | |
|---|---|
| `beyond_limit.py` | The stretches above or below a limit, or outside or inside a band, if they are long enough. Those above can have another color than those below, or each its own. |
| `events.py` | Where the series turns, crosses a value or changes, such as a gear. Up and down have a color each, and so has every value it changes to. *Mark as* stretch has each go on until the next. |
| `extremes.py` | The highest and the lowest value, the mean and the median, in one color or in one each |
| `gaps.py` | Where nothing was recorded or a value is frozen, attached to time. Of both together each kind has its color. |
| `gaps_in_all.py` | The gaps of every series in a group or a file with at least two samples, each with the name of its series beside it. Gaps that several series have at the same time are one mark with all their names, unless *At once as one* is off. *Look for* finds NaN or infinite values instead. |
| `peaks.py` | The highest or the lowest peaks, of a series or of an analysis, in one color or in one each |

What stands beside a mark is up to you. *Label* and *Note* are texts in which `{...}` is filled in:

| *Label* | What stands there |
|---|---|
| `{highest} {unit}` | 53.2 km/h |
| `{duration:.0f} s over {limit}` | 12 s over 50 |
| `{n}: {from:.1f} to {to:.1f}` | 3: 41.2 to 44.0 |
| `Peak load {value} {unit}` | Peak load 612 kW |

The hint of the setting says what there is to fill in. A number has four digits unless `:.1f` or the
like says otherwise, as Python's formats do. *Label at* of Beyond limit puts the text beside the start,
the middle, the end, the highest or the lowest value of each stretch.
