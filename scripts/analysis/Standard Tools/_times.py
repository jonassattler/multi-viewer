"""Series that were recorded at other times than one another, brought to the same ones."""

# How it is done: as that is called in the settings, and as Channels has it.
HOW = {
    "must be the same": "same",
    "shared points only": "shared",
    "interpolate": "linear",
    "previous value": "previous",
    "nearest value": "nearest",
    "interpolate at all points": "all",
}


def brought_together(series, times, times_of, tolerance):
    """The series at the same times: those of the series `times_of` where the others are read between
    their samples."""
    of = times_of.strip()
    number = of.lstrip("+-").isdigit()
    return series.together(HOW[times], of=int(of) if number else of, tolerance=tolerance)
