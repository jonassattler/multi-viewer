"""A formula of the series and of others of the same file, such as x * [Torque] or sqrt(x**2 +
[AccY]**2).

x is the series, t its time, and [Name] another series, which is read at the times of this one.
There are + - * / // % **, comparisons with and, or and not, pi and e, and the functions abs, sqrt,
exp, log, log10, sin, cos, tan, asin, acos, atan, atan2, hypot, sign, floor, ceil, round, clip(x,
low, high) and where(condition, then, else); and first, last, sum, mean, median, std, min and max of
a series, the last two also of several.
"""

import ast
import operator
import re

import numpy as np

NAME = "Formula"
SETTINGS = {
    "formula": "x",
    "unit": "",
}


def either(of_one, of_several):
    """What is taken of a whole series, or sample by sample of several."""
    return lambda *given: of_one(given[0]) if len(given) == 1 else of_several(given)


def known(series):
    values = np.atleast_1d(np.asarray(series, dtype=float))
    values = values[np.isfinite(values)]
    if len(values) == 0:
        raise ValueError("a series in the formula has no values")
    return values


def every(both):
    """What takes two, for as many as there are."""
    return lambda given: both.reduce(np.broadcast_arrays(*given))


CONSTANTS = {"pi": np.pi, "e": np.e}
FUNCTIONS = {
    "abs": np.abs, "sqrt": np.sqrt, "exp": np.exp, "log": np.log, "log10": np.log10,
    "sin": np.sin, "cos": np.cos, "tan": np.tan, "asin": np.arcsin, "acos": np.arccos,
    "atan": np.arctan, "atan2": np.arctan2, "hypot": np.hypot, "sign": np.sign,
    "floor": np.floor, "ceil": np.ceil, "round": np.round, "clip": np.clip, "where": np.where,
    "first": lambda a: known(a)[0], "last": lambda a: known(a)[-1], "sum": lambda a: known(a).sum(),
    "mean": lambda a: known(a).mean(), "median": lambda a: np.median(known(a)),
    "std": lambda a: known(a).std(),
    "min": either(lambda a: known(a).min(), every(np.minimum)),
    "max": either(lambda a: known(a).max(), every(np.maximum)),
}
BETWEEN = {
    ast.Add: operator.add, ast.Sub: operator.sub, ast.Mult: operator.mul,
    ast.Div: operator.truediv, ast.FloorDiv: operator.floordiv, ast.Mod: operator.mod,
    ast.Pow: operator.pow, ast.Lt: operator.lt, ast.LtE: operator.le, ast.Gt: operator.gt,
    ast.GtE: operator.ge, ast.Eq: operator.eq, ast.NotEq: operator.ne,
}


def process(series, formula, unit, dataset):
    others = []

    def other(found):
        name = found.group(1).strip()
        if name not in others:
            others.append(name)
        return " _%d " % others.index(name)

    text = re.sub(r"\[([^\[\]]+)\]", other, formula)
    names = dict(CONSTANTS, x=series.values.astype(float), t=series.time)
    for i, name in enumerate(others):
        names["_%d" % i] = one(dataset, name).at(series.time)
    try:
        tree = ast.parse(text.strip(), mode="eval")
    except SyntaxError:
        raise ValueError("%r is no formula" % formula) from None
    with np.errstate(all="ignore"):
        values = np.asarray(reckon(tree.body, names), dtype=float)
    # What came to a single number is that all the time.
    values = np.broadcast_to(values, series.values.shape)
    return {"values": np.where(np.isfinite(values), values, np.nan), "unit": unit.strip() or "1"}


def one(dataset, name):
    """The series that is called so, or the only one that a search for it finds."""
    if name in dataset:
        return dataset[name]
    found = [series for series in dataset.find(name) if series.is_number]
    if len(found) == 1:
        return found[0]
    if not found:
        raise ValueError("no series is called %s" % name)
    raise ValueError("%s can be %s" % (name, ", ".join(series.name for series in found[:5])))


def reckon(node, names):
    """What a part of the formula comes to. Nothing is run that is not in the lists above."""
    if isinstance(node, ast.Constant) and type(node.value) in (int, float):
        return float(node.value)
    if isinstance(node, ast.Name):
        if node.id in names:
            return names[node.id]
        raise ValueError(
            "%s is not known: there are x, t, pi and e, and another series is written as [%s]"
            % (node.id, node.id)
        )
    if isinstance(node, ast.BinOp) and type(node.op) in BETWEEN:
        return BETWEEN[type(node.op)](reckon(node.left, names), reckon(node.right, names))
    if isinstance(node, ast.UnaryOp):
        value = reckon(node.operand, names)
        if isinstance(node.op, ast.Not):
            return ~np.asarray(value, dtype=bool)
        if isinstance(node.op, (ast.USub, ast.UAdd)):
            return -value if isinstance(node.op, ast.USub) else value
    if isinstance(node, ast.BoolOp):
        values = [np.asarray(reckon(value, names), dtype=bool) for value in node.values]
        both = np.logical_and if isinstance(node.op, ast.And) else np.logical_or
        return every(both)(values)
    if isinstance(node, ast.Compare) and all(type(op) in BETWEEN for op in node.ops):
        values = [reckon(value, names) for value in [node.left, *node.comparators]]
        out = True
        for op, a, b in zip(node.ops, values, values[1:]):
            out = np.logical_and(out, BETWEEN[type(op)](a, b))
        return out
    if isinstance(node, ast.Call) and isinstance(node.func, ast.Name) and not node.keywords:
        if node.func.id not in FUNCTIONS:
            there = ", ".join(sorted(FUNCTIONS))
            raise ValueError("%s is no function here: there are %s" % (node.func.id, there))
        given = [reckon(value, names) for value in node.args]
        try:
            return FUNCTIONS[node.func.id](*given)
        except (IndexError, TypeError):
            raise ValueError("%s is not given what it needs" % node.func.id) from None
    raise ValueError("%s has no place in a formula" % ast.unparse(node))


TRANSLATIONS = {
    "en": {
        "settings": {
            "formula": {
                "name": "Formula",
                "description": (
                    "x is this series, t its time and [Name] another series of the file, as in x * "
                    "[Torque] * 2 * pi / 60 / 1000. It is reckoned with the numbers as they are in "
                    "the file: units are not converted."
                ),
            },
            "unit": {
                "name": "Unit",
                "description": (
                    "The unit of what comes out, such as kW. Empty is none, also for x - 5."
                ),
            },
        },
    },
    "de": {
        "name": "Formel",
        "description": (
            "Eine Formel aus der Zeitreihe und anderen derselben Datei, etwa x * [Torque] oder "
            "sqrt(x**2 + [AccY]**2)."
        ),
        "notes": (
            "x ist die Zeitreihe, t ihre Zeit und [Name] eine andere Zeitreihe, gelesen zu den "
            "Zeitpunkten dieser. Es gibt + - * / // % **, Vergleiche mit and, or und not, pi und e "
            "sowie die Funktionen abs, sqrt, exp, log, log10, sin, cos, tan, asin, acos, atan, "
            "atan2, hypot, sign, floor, ceil, round, clip(x, unten, oben) und where(Bedingung, "
            "dann, sonst); außerdem first, last, sum, mean, median, std, min und max einer "
            "Zeitreihe, die letzten beiden auch von mehreren."
        ),
        "settings": {
            "formula": {
                "name": "Formel",
                "description": (
                    "x ist diese Zeitreihe, t ihre Zeit und [Name] eine andere der Datei, wie in x "
                    "* [Torque] * 2 * pi / 60 / 1000. Gerechnet wird mit den Zahlen der Datei: "
                    "Einheiten werden nicht umgerechnet."
                ),
            },
            "unit": {
                "name": "Einheit",
                "description": (
                    "Die Einheit des Ergebnisses, etwa kW. Leer steht für keine, auch bei x - 5."
                ),
            },
        },
    },
}
