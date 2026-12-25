"""The series over another one of the same file, instead of over time, as torque over speed: every
sample as a line, the mean of each bin, or a heat map of how often or for how long they were
where."""

import numpy as np
from multi_viewer import Channel

from _shared import bins_of, held

NAME = "Over another series"
SETTINGS = {
    "over": Channel("speed"),
    "show": ["line", "mean of each bin", "heat map of samples", "heat map of time"],
    "bins": 40,
    "bin_width": 0.0,
    "own_bin_width": 0.0,
}


def process(series, over, show, bins, bin_width, own_bin_width):
    # Where the other one was at the times of this one: they need not be recorded together.
    x, y = over.at(series.time), series.values
    axes = {"x_label": over.name, "x_unit": over.unit}
    if show == "line":
        return dict(axes, x=x, y=y, label=series.name, unit=series.unit)
    known = np.isfinite(x) & np.isfinite(y)
    if not known.any():
        raise ValueError("the two have no values at the same time")
    weights = held(series.time)[known]
    x, y = x[known], y[known]
    across = bins_of(x, bins, bin_width)
    middles = (across[1:] + across[:-1]) / 2
    if show == "mean of each bin":
        counts, _ = np.histogram(x, bins=across)
        sums, _ = np.histogram(x, bins=across, weights=y)
        with np.errstate(invalid="ignore"):
            mean = sums / counts
        return dict(axes, x=middles, y=mean, label="Mean " + series.name, unit=series.unit)
    up = bins_of(y, bins, own_bin_width)
    if (len(across) - 1) * (len(up) - 1) > 4_000_000:
        raise ValueError("the bins are too narrow: there would be millions of them")
    timed = show == "heat map of time"
    counts, _, _ = np.histogram2d(x, y, bins=(across, up), weights=weights if timed else None)
    return dict(
        axes,
        x=middles,
        y=(up[1:] + up[:-1]) / 2,
        y_label=series.name,
        y_unit=series.unit,
        # A row for each y, and none is drawn where there was nothing.
        z=np.where(counts.T > 0, counts.T, np.nan),
        label="Time" if timed else "Samples",
        unit=series.time_unit if timed else None,
    )


TRANSLATIONS = {
    "en": {
        "settings": {
            "over": {"name": "Over", "description": "The series that is on the x axis."},
            "show": {
                "name": "Show",
                "description": (
                    "Every sample, joined by a line; one point for each bin of the other series, "
                    "at the mean of this one; or how many samples there are, or for how long it "
                    "was so, for each pair of values."
                ),
            },
            "bins": {
                "name": "Bins",
                "description": (
                    "How many there are on each axis, unless a width is set. Not for the line."
                ),
            },
            "bin_width": {
                "name": "Bin width",
                "description": (
                    "How wide the bins of the other series are, on the x axis, in its unit. 0 goes "
                    "by the number of bins."
                ),
            },
            "own_bin_width": {
                "name": "Own bin width",
                "description": (
                    "How wide those of this series are, on the y axis of a heat map, in its unit. "
                    "0 goes by the number of bins."
                ),
            },
        },
    },
    "de": {
        "name": "Über anderer Zeitreihe",
        "description": (
            "Die Zeitreihe über einer anderen aus derselben Datei statt über der Zeit, etwa "
            "Drehmoment über Drehzahl: jeder Abtastwert als Linie, der Mittelwert je Klasse oder "
            "als Heatmap, wie oft oder wie lange welche Werte zusammen vorkamen."
        ),
        "settings": {
            "over": {"name": "Über", "description": "Die Zeitreihe auf der x-Achse."},
            "show": {
                "name": "Anzeigen",
                "description": (
                    "Jeder Abtastwert, verbunden durch eine Linie; ein Punkt je Klasse der anderen "
                    "Zeitreihe beim Mittelwert dieser; oder für jedes Wertepaar die Anzahl der "
                    "Abtastwerte oder die Dauer."
                ),
                "choices": {
                    "line": "Linie",
                    "mean of each bin": "Mittelwert je Klasse",
                    "heat map of samples": "Heatmap der Abtastwerte",
                    "heat map of time": "Heatmap der Zeit",
                },
            },
            "bins": {
                "name": "Klassen",
                "description": (
                    "Wie viele es je Achse gibt, sofern keine Breite festgelegt ist. Nicht für die "
                    "Linie."
                ),
            },
            "bin_width": {
                "name": "Klassenbreite",
                "description": (
                    "Breite der Klassen der anderen Zeitreihe, auf der x-Achse, in deren Einheit. "
                    "Bei 0 gilt die Anzahl."
                ),
            },
            "own_bin_width": {
                "name": "Eigene Klassenbreite",
                "description": (
                    "Breite der Klassen dieser Zeitreihe, auf der y-Achse einer Heatmap, in ihrer "
                    "Einheit. Bei 0 gilt die Anzahl."
                ),
            },
        },
        "results": {"Mean {}": "Mittelwert {}", "Time": "Zeit", "Samples": "Abtastwerte"},
    },
}
