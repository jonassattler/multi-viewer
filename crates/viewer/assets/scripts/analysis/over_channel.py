"""The series over another one of the same file, instead of over time: torque over speed."""

from multi_viewer import Channel

NAME = "Over channel"
SETTINGS = {
    "over": Channel("speed"),
}


def process(series, over):
    return {
        # Where the other one was at the times of this one: they need not be recorded together.
        "x": over.at(series.time),
        "x_label": over.name,
        "x_unit": over.unit,
        "y": series.values,
        "label": series.name,
        "unit": series.unit,
    }


TRANSLATIONS = {
    "de": {
        "name": "Über Kanal",
        "description": (
            "Die Zeitreihe über einer anderen aus derselben Datei statt über der Zeit: Drehmoment "
            "über Drehzahl."
        ),
        "settings": {"over": "Kanal"},
    },
}
