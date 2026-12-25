"""Low pass, high pass, band pass or band stop: takes out what is faster or slower than a frequency,
without moving anything in time.

It is a Butterworth filter run forwards and backwards, so that at the frequency itself half of the
amplitude is left.
"""

import numpy as np

from _shared import evenly, frequency as unit_of

NAME = "Frequency filter"
SETTINGS = {
    "filter": ["low pass", "high pass", "band pass", "band stop"],
    "frequency": 0.0,
    "other_frequency": 0.0,
    "order": 4,
}


def process(series, frequency, other_frequency, order, **more):
    kind = more["filter"]
    values, rate, start = evenly(series)
    highest, unit = rate / 2, unit_of(series.time_unit) or ""
    band = kind.startswith("band")
    if band:
        low, high = sorted([frequency, other_frequency])
        if low <= 0:
            raise ValueError("a band is from one frequency to another, and both are above 0")
    else:
        low = high = frequency or highest / 10
    # A little less, as the rate is rounded.
    if low <= 0 or high >= highest * (1 - 1e-9):
        raise ValueError(
            "a frequency must be above 0 and below half the rate, which is %g %s" % (highest, unit)
        )
    if not 1 <= order <= 20:
        raise ValueError("the order is from 1 to 20")

    # The series is turned over at both ends, so that it goes on there as it was.
    more = min(len(values) - 1, int(5 * rate / low) + 1)
    before = 2 * values[0] - values[more:0:-1]
    after = 2 * values[-1] - values[-2 : -more - 2 : -1]
    longer = np.concatenate((before, values, after))
    f = np.fft.rfftfreq(len(longer), 1 / rate)
    share = below(f, high, order)
    if kind == "high pass":
        share = 1 - below(f, low, order)
    elif band:
        share = share * (1 - below(f, low, order))
        if kind == "band stop":
            share = 1 - share
    kept = np.fft.irfft(np.fft.rfft(longer) * share, len(longer))[more : more + len(values)]
    if len(kept) == len(series.values) and np.isfinite(series.values).all():
        return kept
    # Back to the times of the series, which are not evenly spaced or have gaps.
    out = np.interp(series.time, start + np.arange(len(kept)) / rate, kept)
    return np.where(np.isfinite(series.values), out, np.nan)


def below(f, limit, order):
    """How much of each frequency a low pass leaves."""
    return 1 / (1 + (f / limit) ** (2 * order))


TRANSLATIONS = {
    "en": {
        "settings": {
            "filter": {
                "name": "Filter",
                "description": (
                    "A low pass keeps what is slower than the frequency, a high pass what is "
                    "faster, a band pass what is between two frequencies, and a band stop all but "
                    "that."
                ),
            },
            "frequency": {
                "name": "Frequency",
                "description": (
                    "Where the filter begins, in Hz if the time is in seconds, else in 1 by the "
                    "unit of the time. 0 is a twentieth of the sample rate."
                ),
            },
            "other_frequency": {
                "name": "Other frequency",
                "description": "The other end of the band. Only for band pass and band stop.",
            },
            "order": {
                "name": "Order",
                "description": "How steep the filter is: 1 is gentle, 8 is steep.",
            },
        },
    },
    "de": {
        "name": "Frequenzfilter",
        "description": (
            "Tiefpass, Hochpass, Bandpass oder Bandsperre: Entfernt, was schneller oder langsamer "
            "als eine Frequenz ist, ohne zeitliche Verschiebung."
        ),
        "notes": (
            "Ein vorwärts und rückwärts angewandtes Butterworth-Filter: Bei der Grenzfrequenz "
            "bleibt die halbe Amplitude."
        ),
        "settings": {
            "filter": {
                "name": "Filter",
                "description": (
                    "Ein Tiefpass behält, was langsamer als die Frequenz ist, ein Hochpass, was "
                    "schneller ist, ein Bandpass, was zwischen zwei Frequenzen liegt, und eine "
                    "Bandsperre alles andere."
                ),
                "choices": {
                    "low pass": "Tiefpass",
                    "high pass": "Hochpass",
                    "band pass": "Bandpass",
                    "band stop": "Bandsperre",
                },
            },
            "frequency": {
                "name": "Grenzfrequenz",
                "description": (
                    "In Hz, wenn die Zeit in Sekunden ist, sonst in 1 durch die Einheit der Zeit. "
                    "0 steht für ein Zwanzigstel der Abtastrate."
                ),
            },
            "other_frequency": {
                "name": "Zweite Grenzfrequenz",
                "description": "Das andere Ende des Bandes. Nur für Bandpass und Bandsperre.",
            },
            "order": {
                "name": "Ordnung",
                "description": "Wie steil das Filter ist: 1 ist flach, 8 ist steil.",
            },
        },
    },
}
