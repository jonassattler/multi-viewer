"""One field of a compound type of HDF5: of every sample the number that is there at a path, such as
["a", "b"] for sample.a.b.

The path is a list of names, the outermost first, or the same with dots, a.b. A number takes one value
out of a field that is an array: ["wheels", 0, "speed"]. A complex number has the fields r and i. What
is not found is answered with all the fields there are. Texts, references and what is of a variable
length are no numbers, and cannot be plotted.
"""

import ast

import numpy as np

NAME = "HDF5 extract compound"
TAKES = ["records", "complex"]
SETTINGS = {
    "path": "",
    "unit": "",
}

PARTS = {"r": "real", "real": "real", "i": "imag", "imag": "imag"}
# More fields than this are not listed where one is not found.
MOST = 30


def process(series, path, unit):
    values, way = series.values, []
    steps = steps_of(path)
    if not steps:
        raise ValueError("the path is empty: say which field is meant. " + there_are(series))
    for step in steps:
        inside = inner(values, step)
        if inside is None:
            at = ".".join(way) or "the compound"
            raise ValueError("%s has no %r. %s" % (at, step, there_are(series)))
        values = inside
        way.append(str(step))
    name = ".".join(way)
    if values.ndim > 1:
        last = values.shape[1] - 1
        raise ValueError("%s is an array: add a number from 0 to %d to the path" % (name, last))
    if values.dtype.kind not in "biuf":
        raise ValueError("%s is %s, and no number. %s" % (name, kind(values.dtype), there_are(series)))
    return {"values": values, "unit": unit.strip() or None}


def steps_of(path):
    """The names and numbers of a path that is written as a list, with or without its brackets and
    quotes, or with dots."""
    text = path.strip()
    try:
        given = ast.literal_eval(text)
    except (ValueError, SyntaxError):
        given = None
    if isinstance(given, (list, tuple)):
        if not all(isinstance(step, (str, int)) for step in given):
            raise ValueError('a path is of names and whole numbers, such as ["a", "b", 0], not %s' % text)
        return list(given)
    if isinstance(given, str):
        return [given]
    if text.startswith("[") and text.endswith("]"):
        text = text[1:-1].strip()
    # Between commas a name can have dots in it.
    return [step.strip() for step in text.split("," if "," in text else ".")] if text else []


def inner(values, step):
    """What is at a step of the path within some values, one of them for each sample; None if there is
    nothing."""
    if step in (values.dtype.names or ()):
        return values[step]
    if values.ndim > 1:
        try:
            return values[:, int(step)]
        except (ValueError, IndexError):
            return None
    if values.dtype.kind == "c" and step in PARTS:
        return getattr(values, PARTS[step])
    return None


def kind(dtype):
    if dtype.names:
        return "a compound of its own"
    return {"S": "a text", "V": "bytes", "c": "a complex number, with the fields r and i"}[dtype.kind]


def fields(dtype, way=""):
    """All the fields of a type, those within others as well, and what each is."""
    if dtype.subdtype is not None:
        inner_type, shape = dtype.subdtype
        size = "".join("[%d]" % n for n in shape)
        for name, what in fields(inner_type, way):
            yield name, what + size
    elif dtype.names:
        for name in dtype.names:
            yield from fields(dtype[name], (way + "." if way else "") + name)
    elif dtype.kind == "c":
        part = "float%d" % (dtype.itemsize * 4)
        yield (way + "." if way else "") + "r", part
        yield (way + "." if way else "") + "i", part
    else:
        yield way, {"S": "text", "V": "bytes"}.get(dtype.kind) or dtype.newbyteorder("=").name


def there_are(series):
    found = ["%s (%s)" % each for each in fields(series.values.dtype)]
    found += ["%s (%s, which is not read)" % each for each in series.left_out.items()]
    more = len(found) - MOST
    if more > 0:
        found[MOST:] = ["and %d more" % more]
    return "There are: " + ", ".join(found)


TRANSLATIONS = {
    "en": {
        "settings": {
            "path": {
                "name": "Path",
                "description": (
                    'The way to the field, as ["a", "b"] or a.b for sample.a.b. A number takes one '
                    'value out of an array, as ["wheels", 0].'
                ),
            },
            "unit": {
                "name": "Unit",
                "description": "The unit of the field, such as km/h. Empty is that of the series.",
            },
        },
    },
    "de": {
        "name": "HDF5: Feld eines Verbunds",
        "description": (
            "Ein Feld eines Verbundtyps von HDF5: aus jedem Messwert die Zahl, die unter einem Pfad "
            'steht, etwa ["a", "b"] für messwert.a.b.'
        ),
        "notes": (
            "Der Pfad ist eine Liste von Namen, der äußerste zuerst, oder dasselbe mit Punkten, a.b. "
            'Eine Zahl nimmt einen Wert aus einem Feld, das selbst eine Liste ist: ["wheels", 0, '
            '"speed"]. Eine komplexe Zahl hat die Felder r und i. Wird etwas nicht gefunden, so nennt '
            "die Meldung alle Felder. Texte, Verweise und Werte variabler Länge sind keine Zahlen und "
            "können nicht dargestellt werden."
        ),
        "settings": {
            "path": {
                "name": "Pfad",
                "description": (
                    'Der Weg zum Feld, als ["a", "b"] oder a.b für messwert.a.b. Eine Zahl nimmt '
                    'einen Wert aus einer Liste, wie in ["wheels", 0].'
                ),
            },
            "unit": {
                "name": "Einheit",
                "description": "Die Einheit des Felds, etwa km/h. Leer steht für die der Zeitreihe.",
            },
        },
    },
}
