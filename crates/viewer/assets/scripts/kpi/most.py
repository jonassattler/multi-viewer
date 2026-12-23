"""The most of each series of a file that a search finds."""

import numpy as np

NAME = "Most"
INPUT = "file"
SETTINGS = {"called": "*speed*"}


def process(dataset, called):
    found = {}
    for series in dataset.find(called):
        known = series.values[np.isfinite(series.values)]
        found["Most " + series.name] = (known.max() if len(known) else None, series.unit)
    if not found:
        raise ValueError("no series is called %s" % called)
    return found
