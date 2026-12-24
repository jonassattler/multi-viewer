"""Values held between a lower and an upper limit, or left out beyond them."""

import numpy as np

NAME = "Clip"
SETTINGS = {
    "lower": -1.0,
    "upper": 1.0,
    "beyond": ["hold the limit", "leave a gap"],
}


def process(series, lower, upper, beyond):
    if lower > upper:
        raise ValueError("the lower limit is above the upper one")
    if beyond == "leave a gap":
        inside = (series.values >= lower) & (series.values <= upper)
        return np.where(inside, series.values, np.nan)
    return np.clip(series.values, lower, upper)


TRANSLATIONS = {
    "de": {
        "name": "Begrenzen",
        "description": (
            "Hält die Werte zwischen einer Unter- und einer Obergrenze oder lässt sie außerhalb "
            "davon weg."
        ),
        "settings": {
            "lower": "Untergrenze",
            "upper": "Obergrenze",
            "beyond": {
                "name": "Außerhalb",
                "choices": {"hold the limit": "Grenzwert halten", "leave a gap": "Lücke lassen"},
            },
        },
    },
}
