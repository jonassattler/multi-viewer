"""Where nothing was recorded: samples further apart than usual, or without a value.

A gap is a matter of the time, not of the values: it is shown in everything that is plotted over the
same time.
"""

import numpy as np

NAME = "Gaps"
# Seen in the other plots too, and not only where this series is.
ATTACH = "time"
SETTINGS = {
    "times_the_usual_step": 5.0,
}


def process(series, times_the_usual_step):
    known = np.isfinite(series.values)
    time = series.time[known]
    if len(time) < 2:
        return []
    steps = np.diff(time)
    usual = np.median(steps[steps > 0]) if (steps > 0).any() else 0.0
    return [
        {
            "x": (time[i], time[i + 1]),
            "label": "Gap",
            "note": "Nothing for %.4g %s" % (steps[i], series.time_unit),
        }
        for i in np.flatnonzero(steps > usual * max(times_the_usual_step, 1.0))
    ]
