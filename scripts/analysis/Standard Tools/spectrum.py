"""What frequencies there are in the series, and how strong: the amplitude of a sine is its own. As
amplitudes, in decibels or as a power density.

With a segment longer than 0 the series is cut into pieces of that length, and their spectra are
averaged: fewer frequencies, and less noise. Smoothing takes the mean of what is within a part of an
octave around each frequency.
"""

import numpy as np

from _shared import evenly, frequency, segments, squared, window

NAME = "Spectrum"
SETTINGS = {
    "show": ["amplitude", "decibels", "power density"],
    "segment": 0.0,
    "window": ["Hann", "flat top", "none"],
    "smooth": ["not", "1/24 octave", "1/12 octave", "1/6 octave", "1/3 octave", "1 octave"],
    "highest_frequency": 0.0,
    "remove_mean": True,
}


def process(series, show, segment, smooth, highest_frequency, remove_mean, **more):
    values, rate, _ = evenly(series)
    if remove_mean:
        values = values - np.mean(values)
    length = int(round(segment * rate)) if segment > 0 else len(values)
    length = min(max(length, 2), len(values))
    shape = window(more["window"], length)
    power = np.zeros(length // 2 + 1)
    pieces = segments(values, length, max(length // 2, 1))
    for piece in pieces:
        power += np.abs(np.fft.rfft(piece * shape)) ** 2
    power /= len(pieces)
    # What is above half the rate is the mirror of what is below: its share is added to it.
    share = np.full(len(power), 2.0)
    share[0] = 1.0
    if length % 2 == 0:
        share[-1] = 1.0
    x, per = np.fft.rfftfreq(length, 1 / rate), frequency(series.time_unit)
    unit = series.unit
    if show == "power density":
        y, label = share * power / (rate * np.sum(shape**2)), "Power density"
        unit = "%s/%s" % (squared(unit), per) if unit and per else None
    else:
        y, label = share * np.sqrt(power) / length, "Amplitude"
    if smooth != "not":
        y = over_octaves(x, y, smooth.split()[0])
    if show == "decibels":
        # The strongest one is at 0 dB, and what is not there at all is not infinitely far down.
        y, label, unit = 20 * np.log10(np.maximum(y / (y.max() or 1.0), 1e-10)), "Level", "dB"
    # A little more, as the frequencies are rounded.
    shown = x <= highest_frequency * (1 + 1e-9) if highest_frequency > 0 else slice(None)
    result = {"x": x[shown], "x_unit": per, "x_label": "Frequency", "y": y[shown], "label": label}
    scale = {"y_scale": "log"} if show == "power density" else {}
    return dict(result, unit=unit, **scale)


def over_octaves(x, y, part):
    """The mean of what is within this part of an octave around each frequency."""
    over, _, under = part.partition("/")
    half = 2 ** (float(over) / float(under or 1) / 2)
    first = np.searchsorted(x, x / half, side="left")
    last = np.searchsorted(x, x * half, side="right")
    sums = np.concatenate(([0.0], np.cumsum(y)))
    return (sums[last] - sums[first]) / np.maximum(last - first, 1)


TRANSLATIONS = {
    "en": {
        "settings": {
            "show": {
                "name": "Show",
                "description": (
                    "Amplitudes in the unit of the series; decibels below the strongest one; or "
                    "the power density, for noise."
                ),
            },
            "segment": {
                "name": "Segment",
                "description": (
                    "How long the pieces are whose spectra are averaged, in the unit of the time. "
                    "0 takes the whole series at once, for the finest frequencies."
                ),
            },
            "window": {
                "name": "Window",
                "description": (
                    "Hann is right for most; flat top for exact amplitudes; none for a series that "
                    "holds whole periods."
                ),
            },
            "smooth": {
                "name": "Smooth",
                "description": "Over which part of an octave the mean is taken.",
            },
            "highest_frequency": {
                "name": "Highest frequency",
                "description": (
                    "Up to which one it is shown. 0 is all, up to half the sample rate. What is "
                    "above it is cut off, and is not there for other scripts either."
                ),
            },
            "remove_mean": {
                "name": "Remove the mean",
                "description": "Otherwise that is there as the frequency 0.",
            },
        },
    },
    "de": {
        "name": "Spektrum",
        "description": (
            "Welche Frequenzen in der Zeitreihe enthalten sind und wie stark: Ein Sinus behält "
            "seine Amplitude. Als Amplituden, in Dezibel oder als Leistungsdichte."
        ),
        "notes": (
            "Bei einer Segmentlänge über 0 wird die Zeitreihe in Abschnitte dieser Dauer zerlegt, "
            "deren Spektren gemittelt werden: weniger Frequenzen und weniger Rauschen. Die "
            "Glättung mittelt über einen Teil einer Oktave um jede Frequenz."
        ),
        "settings": {
            "show": {
                "name": "Anzeigen",
                "description": (
                    "Amplituden in der Einheit der Zeitreihe, Dezibel unter der stärksten oder, "
                    "für Rauschen, die Leistungsdichte."
                ),
                "choices": {
                    "amplitude": "Amplitude",
                    "decibels": "Dezibel",
                    "power density": "Leistungsdichte",
                },
            },
            "segment": {
                "name": "Segmentlänge",
                "description": (
                    "Dauer der Abschnitte, deren Spektren gemittelt werden, in der Einheit der "
                    "Zeit. 0 nimmt die ganze Zeitreihe auf einmal, für die feinsten Frequenzen."
                ),
            },
            "window": {
                "name": "Fenster",
                "description": (
                    "Hann passt meistens, Flat-Top für genaue Amplituden, keines für eine "
                    "Zeitreihe aus ganzen Perioden."
                ),
                "choices": {"Hann": "Hann", "flat top": "Flat-Top", "none": "keines"},
            },
            "smooth": {
                "name": "Glättung",
                "description": "Über welchen Teil einer Oktave gemittelt wird.",
                "choices": {
                    "not": "keine",
                    "1/24 octave": "1/24 Oktave",
                    "1/12 octave": "1/12 Oktave",
                    "1/6 octave": "1/6 Oktave",
                    "1/3 octave": "1/3 Oktave",
                    "1 octave": "1 Oktave",
                },
            },
            "highest_frequency": {
                "name": "Höchste Frequenz",
                "description": (
                    "Bis zu welcher es angezeigt wird. 0 steht für alle bis zur halben Abtastrate. "
                    "Was darüber liegt, wird abgeschnitten und fehlt auch anderen Skripten."
                ),
            },
            "remove_mean": {
                "name": "Mittelwert abziehen",
                "description": "Sonst erscheint er als Frequenz 0.",
            },
        },
        "results": {
            "Frequency": "Frequenz",
            "Amplitude": "Amplitude",
            "Level": "Pegel",
            "Power density": "Leistungsdichte",
        },
    },
}
