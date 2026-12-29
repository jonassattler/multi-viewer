"""The viewer's side of the Python process that runs the user's post processing scripts.

The viewer starts Python with three arguments: the folder of the scripts, that of the drafts, which an
AI wrote and nobody saved yet, and the names of the colours that highlights can have, with commas
between them. It hands it this file on stdin and keeps it running. Messages go both ways, each a line
of JSON followed by the arrays its "arrays" lists: a length alone is one of float64, little endian,
and ["<u8", 12] is twelve of another of numpy's types, which only the viewer sends. The viewer's come
on stdin after this file, this one's go to stdout. What a script prints goes to stderr, so that it
never mixes with them.

The viewer asks, one at a time:
  {"op": "describe"}        every script there is: its key, kind, name, description and settings,
                            what it takes, and all that in the other languages it has it in, or why
                            it cannot be used. In "without" are those that this process ended with
                            before, or never came back from, each with its version and why
  {"op": "process", ...}    a script on what "source" says: a series, or what an analysis made. In
                            "settings" what its settings are set to, in "range" the times it is
                            limited to, in "epoch" what the samples of the file are known by

and the last message back is the answer, {"ok": true, ...} or {"ok": false, "error": ...}. Until
then this one may send notes, which nobody answers, of what it is at:
  {"note": "importing", "what": "scipy"}, {"note": "running"}, {"note": "progress", ...}
  {"note": "reading", "what": "kpi/peaks"}, and again with its "version" before it is imported
and questions, which the viewer answers before anything else. Nothing of a file is sent that a
script did not touch:
  {"ask": "samples", "of": "source"} or {"ask": "samples", "series": 12}: where the values are no
                            numbers the answer says in "values" what they are, for unpacked()
  {"ask": "file"}, {"ask": "find", "pattern": "eng*"}
  {"ask": "about", "series": 12} or {"ask": "about", "group": 3}

What a script is, scripts/README.md says.
"""

import sys

# The folder this starts in is not where Python's own modules are looked for: a script called
# signal.py or json.py is not to stand in for one of them.
sys.path[:] = [p for p in sys.path if p]

import ast
import collections
import contextlib
import copy
import difflib
import functools
import hashlib
import importlib.machinery
import importlib.util
import inspect
import json
import keyword
import math
import operator
import os
import re
import signal
import threading
import time
import traceback
import types

PROTOCOL = 4

# The folders of the scripts, which say what they make, and what a script of each is called.
KINDS = {
    "timeseries": "a time series script",
    "analysis": "an analysis script",
    "highlights": "a highlight script",
    "kpi": "a KPI script",
}
# What a script says of itself besides what it does.
DECLARED = ("NAME", "SETTINGS", "INPUT", "TAKES", "ATTACH", "TRANSLATIONS")
# What of a script can be said in other languages, and what of each of its settings.
TRANSLATED = ("name", "description", "notes", "settings", "results")
TRANSLATED_SETTING = ("name", "description", "choices")
LANGUAGE = re.compile(r"[A-Za-z]{2,3}(?:[-_][A-Za-z0-9]+)*")
# Before the keys of the scripts that the AI wrote and nobody saved yet: they are in another folder.
DRAFT = "draft:"
# The line that says that a script is by an AI, and by which. The viewer looks for it as well.
# With it goes the empty line after it, as it does there.
AI_LINE = re.compile(rb"^AI_GENERATED[ \t]*=[ \t]*(.*?)[ \t]*(?:\r?\n(?:\r?\n)?|\Z)", re.MULTILINE)
# What a script can be of, and what of an analysis besides, if it is one of those that can.
INPUTS = ("series", "group", "file", "group or file", "series, group or file")
OF_ANALYSES = ("analysis", "any")
# What the values of the series can be that a script takes; and one word for any of them.
TAKES = ("numbers", "complex", "text", "records", "bytes")
ANYTHING = "anything"
# What the viewer calls the colours that highlights can have: main() is told.
COLORS = ()

# Samples kept for the next run, in bytes: a setting that is dragged runs a script on the same ones
# again and again.
HELD = 256 << 20
# More highlights than this are taken for a mistake.
MOST_HIGHLIGHTS = 10_000
# Larger heat maps than this are not drawn.
MOST_CELLS = 16_000_000


class Mistake(Exception):
    """What is wrong with a script or with what it returned, said without a traceback."""


class Unclear(Exception):
    """What a script declares cannot be told from its text alone."""


# --- messages --------------------------------------------------------------------------------


def read_exactly(stream, size):
    buffer = bytearray(size)
    view = memoryview(buffer)
    done = 0
    while done < size:
        n = stream.readinto(view[done:])
        if not n:
            raise EOFError("the viewer closed the pipe")
        done += n
    return buffer


def read_message(stream, np):
    line = stream.readline()
    if not line:
        return None, []
    header = json.loads(line)
    arrays = []
    for given in header.get("arrays", []):
        kind, n = given if isinstance(given, list) else ("<f8", given)
        kind = np.dtype(kind)
        arrays.append(np.frombuffer(read_exactly(stream, kind.itemsize * int(n)), dtype=kind))
    return header, arrays


def record_type(np, layout, at, left_out):
    """The type numpy has for the fields of a compound type, as the viewer describes them, or None
    where nothing of it is read. What is not read goes into `left_out`, by the way to it."""
    if isinstance(layout, str):
        return np.dtype(layout)
    if "elsewhere" in layout:
        left_out[at] = layout["elsewhere"]
        return None
    if "array" in layout:
        inner = record_type(np, layout["of"], at, left_out)
        return None if inner is None else np.dtype((inner, tuple(layout["array"])))
    there = []
    for name, start, of in layout["fields"]:
        kind = record_type(np, of, at + (name,), left_out)
        if kind is not None:
            there.append((name, kind, start))
    if not there:
        return None
    names, formats, offsets = zip(*there)
    return np.dtype(
        {
            "names": list(names),
            "formats": list(formats),
            "offsets": list(offsets),
            "itemsize": layout["size"],
        }
    )


def unpacked(np, what, arrays):
    """The values of a series that are no numbers, and what of them is not read. They are the first of
    `arrays`, from which they are taken: complex numbers, records of fields, or texts and bytes, which
    are Python's own, None where there is no value."""
    left_out = {}
    kind = what["type"]
    if kind == "records":
        return arrays.pop(0).view(record_type(np, what["layout"], (), left_out)), left_out
    if kind == "complex":
        values = arrays.pop(0)
        if what["gaps"]:
            values = np.where(arrays.pop(0), values, complex(math.nan, math.nan))
        return values, left_out
    ends, data = arrays.pop(0).tolist(), arrays.pop(0).tobytes()
    there = arrays.pop(0) if what["gaps"] else None
    values = np.empty(len(ends), dtype=object)
    begin = 0
    # The same one is there many times over, as a state is that seldom changes.
    texts = {}
    for i, end in enumerate(ends):
        if there is None or there[i]:
            value = data[begin:end]
            if kind == "text":
                text = texts.get(value)
                if text is None:
                    text = texts[value] = value.decode("utf-8", "replace")
                value = text
            values[i] = value
        begin = end
    return values, left_out


def as_json(header):
    """A line of JSON. What a script says may have halves of characters in it, which no text of the
    viewer's can have."""
    text = json.dumps(header, allow_nan=False, ensure_ascii=False)
    return text.encode("utf-8", "replace") + b"\n"


def write_message(stream, header, arrays=()):
    # Whatever is wrong with them is so before anything is written.
    line = as_json(dict(header, arrays=[len(a) for a in arrays]))
    views = [memoryview(a) for a in arrays]
    stream.write(line)
    for view in views:
        stream.write(view)
    stream.flush()


def of_scripts(told):
    """A traceback without the frames of this host and of the import machinery."""
    while told is not None:
        frames = [f for f in told.stack if not f.filename.startswith("<")]
        told.stack = traceback.StackSummary.from_list(frames)
        if told.__cause__ is not None:
            of_scripts(told.__cause__)
        told = told.__context__


def failure(e):
    """An exception as the viewer shows it: in a line, and where in the user's script it was."""
    if isinstance(e, Mistake):
        return {"ok": False, "error": str(e)}
    told = traceback.TracebackException.from_exception(e)
    of_scripts(told)
    last = traceback.format_exception_only(type(e), e)[-1].strip()
    return {
        "ok": False,
        "error": " ".join(last.split()),
        "traceback": "".join(told.format()).rstrip(),
    }


class Viewer:
    """The other end of the pipes, while a script runs."""

    def __init__(self, np, requests, answers):
        self.np = np
        self.requests = requests
        self.answers = answers
        self.lock = threading.Lock()
        self.running = False
        self.said = 0.0
        # Samples by what they are known by, and those the run at work has used.
        self.held = {}
        self.used = set()

    def reading(self, key, **more):
        """Say which script is read next: if it never ends, the viewer goes on without it."""
        with self.lock:
            write_message(self.answers, dict(more, note="reading", what=key))

    def note(self, note, **more):
        with self.lock:
            if self.running:
                write_message(self.answers, dict(more, note=note))

    def progress(self, fraction, text):
        now = time.monotonic()
        # More often nobody can read it.
        if now - self.said >= 0.05:
            self.said = now
            self.note("progress", fraction=fraction, text=text)

    def ask(self, question, **more):
        # A script may have threads of its own.
        with self.lock:
            if not self.running:
                raise RuntimeError("the file can be read only while process() runs")
            write_message(self.answers, dict(more, ask=question))
            header, arrays = read_message(self.requests, self.np)
        if header is None:
            raise EOFError("the viewer closed the pipe")
        if not header.get("ok"):
            raise RuntimeError(header.get("error", "the viewer did not answer"))
        return header, arrays

    def samples(self, known, **which):
        """Arrays of the script's own, to do with what it likes. `known` is what they are held by
        until the next run."""
        held = self.held.get(known)
        if held is None:
            header, arrays = self.ask("samples", **which)
            size, left_out = sum(a.nbytes for a in arrays), {}
            if "values" in header:
                values, left_out = unpacked(self.np, header["values"], arrays)
                arrays.insert(0, values)
            held = (dict(even=header.get("time"), left_out=left_out, size=size), arrays)
            if size > HELD:
                return held
            self.held[known] = held
        self.used.add(known)
        told, arrays = held
        return told, [a.copy() for a in arrays]

    @contextlib.contextmanager
    def run(self):
        self.running, self.used = True, set()
        try:
            yield
        finally:
            with self.lock:
                self.running = False
            self.held = {k: v for k, v in self.held.items() if k in self.used}
            if sum(told["size"] for told, _ in self.held.values()) > HELD:
                self.held = {}


# --- what a script gets ----------------------------------------------------------------------


def at_times(np, time, values, times, between):
    """What Series.at() says, for the samples of a series."""
    if between not in ("linear", "previous", "nearest"):
        raise ValueError('between is "linear", "previous" or "nearest", not %r' % (between,))
    times = np.asarray(times, dtype=np.float64)
    kind = values.dtype.kind
    if kind == "V":
        raise Mistake("a record is no value at another time: take one of its fields, as values['a']")
    if kind == "O":
        if between == "linear":
            raise Mistake('there is nothing between two texts: between is "previous" or "nearest"')
        known, none = np.array([v is not None for v in values], dtype=bool), None
    else:
        known, none = np.isfinite(values), np.nan
    known &= np.isfinite(time)
    time, values = time[known], values[known]
    if len(time) == 0:
        return np.full(times.shape, none)
    if between == "linear":
        return np.interp(times, time, values, left=np.nan, right=np.nan)
    last = len(time) - 1
    before = np.clip(np.searchsorted(time, times, side="right") - 1, 0, last)
    if between == "nearest":
        after = np.minimum(before + 1, last)
        before = np.where(time[after] - times < times - time[before], after, before)
    return np.where((times >= time[0]) & (times <= time[-1]), values[before], none)


class Series:
    """A time series, as scripts/README.md describes it. Its samples, and what else the file
    says of it, are asked for once the script wants them."""

    kind = "series"

    def __init__(self, viewer, which, known, told=None, window=None, empty=False):
        self._viewer = viewer
        self._which = which
        self._known = known
        self._window = window
        # Whether there may be nothing of it in the window.
        self._empty = empty
        self._asked = "metadata" in (told or {})
        self.__dict__.update(told or {})

    def __getattr__(self, name):
        # What is not there yet.
        if name in ("values", "time", "left_out"):
            self._load()
        elif not name.startswith("_") and not self._asked:
            self._asked = True
            header, _ = self._viewer.ask("about", **self._which)
            for k, v in header["told"].items():
                self.__dict__.setdefault(k, v)
        if name in self.__dict__:
            return self.__dict__[name]
        raise AttributeError("a series has no %r" % name)

    def _load(self):
        np = self._viewer.np
        told, arrays = self._viewer.samples(self._known, **self._which)
        values, even = arrays[0], told["even"]
        if even is None:
            times = arrays[1]
        else:
            times = even["start"] + even["step"] * np.arange(len(values), dtype=np.float64)
        if self._window is not None:
            inside = (times >= self._window[0]) & (times <= self._window[1])
            if not inside.all():
                values, times = values[inside], times[inside]
                if len(values) == 0 and not self._empty:
                    raise Mistake("the series has no samples in this range of time")
        self.__dict__.setdefault("values", values)
        self.__dict__.setdefault("time", times)
        self.__dict__.setdefault("left_out", {".".join(k): v for k, v in told["left_out"].items()})

    @property
    def x(self):
        return self.time

    @property
    def y(self):
        return self.values

    @property
    def x_unit(self):
        return self.time_unit

    def at(self, times, between="linear"):
        """The values at other times: on the line between the samples, or those of the "previous" or
        the "nearest" one. NaN before the first and after the last, and None for a text."""
        return at_times(self._viewer.np, self.time, self.values, times, between)

    def __len__(self):
        return len(self.values)

    def __repr__(self):
        unit = self.unit
        return "<Series %r%s>" % (self.name, " in " + unit if unit else "")


class Analysis:
    """What an analysis script made: a line, a histogram or a heat map."""

    # What the arrays of each are, the first being the values.
    SHAPES = {"line": ("y", "x"), "histogram": ("counts", "edges"), "heat map": ("z", "x", "y")}

    def __init__(self, viewer, which, known, told):
        self._viewer = viewer
        self._which = which
        self._known = known
        self.__dict__.update(told)

    def __getattr__(self, name):
        if not name.startswith("_") and name in ("x", "y", "z", "edges", "counts"):
            _, arrays = self._viewer.samples(self._known, **self._which)
            found = dict(zip(self.SHAPES[self.kind], arrays))
            if self.kind == "histogram":
                # As a line: each count at the middle of its bin.
                found["x"] = (found["edges"][1:] + found["edges"][:-1]) / 2
                found["y"] = found["counts"]
            elif self.kind == "heat map":
                found["z"] = found["z"].reshape(len(found["y"]), len(found["x"]))
            for k, v in found.items():
                self.__dict__.setdefault(k, v)
        if name in self.__dict__:
            return self.__dict__[name]
        raise AttributeError("a %s has no %r" % (self.__dict__.get("kind", "result"), name))

    def __repr__(self):
        return "<%s %r>" % (self.kind.capitalize(), self.name)


class Group:
    """A group of a file, and in `series` and `groups` those directly in it."""

    kind = "group"

    def __init__(self, dataset, number, told):
        self._dataset = dataset
        self._viewer = dataset._viewer
        self._number = number
        self.series = []
        self.groups = []
        self.__dict__.update(told)

    def __getattr__(self, name):
        if name == "metadata":
            header, _ = self._viewer.ask("about", group=self._number)
            self.metadata = header["metadata"]
            return self.metadata
        raise AttributeError("a group has no %r" % name)

    def find(self, pattern):
        """The series that the viewer's own search finds in it and in the groups within it."""
        return self._dataset._find(pattern, group=self._number)

    def _all(self):
        yield from self.series
        for group in self.groups:
            yield from group._all()

    def __getitem__(self, name):
        found = next((s for s in self._all() if s.name == name), None)
        if found is None:
            raise KeyError("the group has no series called %r" % (name,))
        return found

    def __contains__(self, name):
        return any(s.name == name for s in self._all())

    def __repr__(self):
        return "<Group %r with %d series>" % (self.name, len(self.series))


class Dataset:
    """The file a series is from, of which nothing is read before it is looked at."""

    kind = "file"

    def __init__(self, viewer, epoch, window=None, shifts=None):
        self._viewer = viewer
        self._epoch = epoch
        # The times its series are cut to, and by how much some of them are moved.
        self._window = window
        self._shifts = shifts or {}

    def __getattr__(self, name):
        if not name.startswith("_") and "series" not in self.__dict__:
            header, _ = self._viewer.ask("file")
            groups = [Group(self, i, told) for i, told in enumerate(header.pop("groups"))]
            for g in groups:
                if g.parent is not None:
                    g.parent = groups[g.parent]
                    g.parent.groups.append(g)
            series = []
            for number, (told, group) in enumerate(zip(header.pop("series"), header.pop("within"))):
                series.append(self._one(number, told))
                if group is not None:
                    groups[group].series.append(series[-1])
            header = {k: v for k, v in header.items() if k not in ("ok", "arrays")}
            self.__dict__.update(header, groups=groups, series=series)
        if name in self.__dict__:
            return self.__dict__[name]
        raise AttributeError("a dataset has no %r" % name)

    def _one(self, number, told=None):
        known = "%s/%d" % (self._epoch, number)
        window = self._window
        if window is not None:
            shift = self._shifts.get(str(number), 0.0)
            window = [t - shift for t in window]
        return Series(self._viewer, {"series": number}, known, told, window, empty=True)

    def _find(self, pattern, **within):
        header, _ = self._viewer.ask("find", pattern=str(pattern), **within)
        return [self.series[number] for number in header["found"]]

    def find(self, pattern):
        """The series the viewer's own search finds: `*` is anything, and words may be apart."""
        return self._find(pattern)

    def __getitem__(self, name):
        found = next((s for s in self.series if s.name == name), None)
        if found is None:
            raise KeyError("the file has no series called %r" % (name,))
        return found

    def __contains__(self, name):
        return any(s.name == name for s in self.series)

    def __iter__(self):
        return iter(self.series)

    def __len__(self):
        return len(self.series)

    def __repr__(self):
        return "<Dataset %r with %d series>" % (self.name, len(self.series))


class Channels:
    """A setting whose value is a list of series of the same file, which the user puts together. The
    script gets them as Chosen."""


class Chosen:
    """Some series in an order, each with an alias if it was given one. They are found by their number,
    by their alias, or by their name with the groups it is in, which can be left out where no other one
    is called so."""

    def __init__(self, setting, series, names, aliases, paths):
        self._setting = setting
        self._series = series
        self.names = names
        self.aliases = aliases
        # Their names with all the groups of the file, after a /.
        self._paths = paths

    def _find(self, key):
        """The number of the one that is meant."""
        if not isinstance(key, str):
            try:
                number = operator.index(key)
            except TypeError:
                raise TypeError("a series is found by its number or its name, not by %r" % (key,)) from None
            if not -len(self) <= number < len(self):
                raise IndexError("there is no series [%d]: there are %s" % (number, self._there()))
            return number % len(self)
        wanted = [
            [i for i, alias in enumerate(self.aliases) if alias == key],
            [i for i, name in enumerate(self.names) if name == key],
            [i for i, path in enumerate(self._paths) if path == key or path.endswith("/" + key)],
        ]
        found = next((some for some in wanted if some), [])
        if len(found) == 1:
            return found[0]
        if not found:
            raise KeyError("no series here is called %r: there are %s" % (key, self._there()))
        many = " and ".join("[%d] %s" % (i, self.names[i]) for i in found)
        raise KeyError("%r can be %s: use the number, or give one an alias of its own" % (key, many))

    def _there(self):
        def called(i):
            alias = self.aliases[i]
            return "[%d] %s%s" % (i, alias + " : " if alias else "", self.names[i])

        return ", ".join(map(called, range(len(self)))) or "none"

    def __getitem__(self, key):
        if isinstance(key, slice):
            return self._series[key]
        return self._series[self._find(key)]

    def __contains__(self, key):
        try:
            self._find(key)
        except LookupError:
            return False
        return True

    def __iter__(self):
        return iter(self._series)

    def __len__(self):
        return len(self._series)

    def __repr__(self):
        return "<Chosen %s>" % self._there()

    def together(self, how="same", of=0, tolerance=0.0):
        """The values of all of them at the same times, as Together."""
        if not self._series:
            raise Mistake("choose at least one series for %s" % self._setting)
        if how not in WAYS:
            raise ValueError("how is one of %s, not %r" % (", ".join(map(repr, WAYS)), how))
        if not float(tolerance) >= 0.0:
            raise ValueError("the tolerance must be 0 or more")
        np = self._series[0]._viewer.np
        units = [s.time_unit for s in self._series]
        other = next((i for i, unit in enumerate(units) if unit != units[0]), None)
        if other is not None:
            raise Mistake(
                "[0] %s is over %s and [%d] %s over %s: they have no time in common"
                % (self.names[0], units[0] or "no unit", other, self.names[other], units[other] or "no unit")
            )
        first = self._series[0].time
        if all(self._alike(np, first, s.time, tolerance) for s in self._series[1:]):
            time, values = first, [s.values for s in self._series]
        elif how == "same":
            raise Mistake(self._differ(np, tolerance))
        elif how == "shared":
            time, values = self._shared(np, float(tolerance))
        else:
            if how == "all":
                time = self._every(np)
            else:
                time = self[of].time
            between = "linear" if how in ("all", "linear") else how
            values = []
            for name, s in zip(self.names, self._series):
                try:
                    values.append(s.values if s.time is time else s.at(time, between))
                except Mistake as e:
                    raise Mistake("%s: %s" % (name, e)) from None
        return Together(self, time, values, units[0])

    def _every(self, np):
        """All points in time that any of them has, but once where two differ by a rounding alone."""
        time = np.unique(np.concatenate([s.time[np.isfinite(s.time)] for s in self._series]))
        if len(time) < 2:
            return time
        near = 1e-9 * max(abs(time[0]), abs(time[-1]))
        return time[np.concatenate((np.diff(time) > near, [True]))]

    def _alike(self, np, a, b, tolerance):
        """Whether two series have the same times, but for what is lost when they are reckoned."""
        if a is b:
            return True
        if len(a) != len(b):
            return False
        step = abs(a[-1] - a[0]) / (len(a) - 1) if len(a) > 1 else 0.0
        return bool((np.abs(a - b) <= max(float(tolerance), 1e-6 * step)).all())

    def _differ(self, np, tolerance):
        first = self._series[0].time
        i = next(i for i, s in enumerate(self._series) if not self._alike(np, first, s.time, tolerance))
        other = self._series[i].time

        def said(time):
            if len(time) == 0:
                return "no samples"
            return "%d samples from %g to %g" % (len(time), time[0], time[-1])

        return (
            "the series have different times: [0] %s has %s, and [%d] %s has %s. Say how they are to be "
            "brought together: only at the times they share, interpolated, or at the previous or the "
            "nearest value" % (self.names[0], said(first), i, self.names[i], said(other))
        )

    def _shared(self, np, tolerance):
        """The times of the first at which all the others have one as well, each only once."""
        first = self._series[0].time
        there = np.isfinite(first)
        which = []

        def nearest(times, among):
            after = np.clip(np.searchsorted(among, times), 1, max(len(among) - 1, 1))
            if len(among) < 2:
                return np.zeros(len(times), dtype=int)
            before = after - 1
            return np.where(times - among[before] <= among[after] - times, before, after)

        for s in self._series[1:]:
            if len(s.time) == 0 or len(first) == 0:
                there[:] = False
                which.append(np.zeros(len(first), dtype=int))
                continue
            at = nearest(first, s.time)
            step = abs(first[-1] - first[0]) / max(len(first) - 1, 1)
            there &= np.abs(s.time[at] - first) <= max(tolerance, 1e-6 * step)
            there &= nearest(s.time[at], first) == np.arange(len(first))
            which.append(at)
        if not there.any():
            raise Mistake("the series have no point in time in common")
        values = [s.values[at[there]] for s, at in zip(self._series[1:], which)]
        return first[there], [self._series[0].values[there]] + values


# How series of different times are brought together.
WAYS = ("same", "shared", "linear", "previous", "nearest", "all")


class Together:
    """The values of some series at the same times, found as the series are."""

    def __init__(self, chosen, time, values, time_unit):
        self._chosen = chosen
        self._values = values
        self.time = time
        self.time_unit = time_unit

    def __getitem__(self, key):
        if isinstance(key, slice):
            return self._values[key]
        return self._values[self._chosen._find(key)]

    def __array__(self, dtype=None, copy=None):
        # All of them at once, as np.sum(series, axis=0) has them: a row for each.
        return self._chosen._series[0]._viewer.np.array(self._values, dtype=dtype)

    def __contains__(self, key):
        return key in self._chosen

    def __iter__(self):
        return iter(self._values)

    def __len__(self):
        return len(self._values)

    def __repr__(self):
        return "<Together %s>" % self._chosen._there()

    def variables(self):
        """What an expression has: `series`, `t`, and each alias that is a Python name and that no other
        one has."""
        out = {}
        for i, alias in enumerate(self._chosen.aliases):
            if not alias.isidentifier() or keyword.iskeyword(alias):
                continue
            if self._chosen.aliases.count(alias) == 1:
                out[alias] = self._values[i]
        return dict(out, series=self, t=self.time)


# --- expressions -----------------------------------------------------------------------------

# What an expression can use of numpy. Nothing of it reads or writes a file, or runs what it is given.
OF_NUMPY = set(
    """
    abs absolute add all allclose amax amin angle any append arange arccos arccosh arcsin arcsinh
    arctan arctan2 arctanh argmax argmin argsort argwhere around array array_equal atleast_1d average
    bartlett bincount bitwise_and bitwise_or bitwise_xor blackman broadcast_to cbrt ceil clip column_stack
    concatenate conj conjugate convolve copysign corrcoef correlate cos cosh count_nonzero cov cross
    cumprod cumsum deg2rad degrees diff digitize divide divmod dot ediff1d einsum equal exp exp2 expand_dims
    expm1 fabs flatnonzero flip float_power floor floor_divide fmax fmin fmod full full_like gradient
    greater greater_equal hamming hanning heaviside histogram histogram_bin_edges hstack hypot imag inner
    interp intersect1d invert isclose isfinite isin isinf isnan kaiser left_shift less less_equal linspace
    log log10 log1p log2 logaddexp logaddexp2 logical_and logical_not logical_or logical_xor logspace
    matmul max maximum mean median min minimum mod moveaxis multiply nan_to_num nanargmax nanargmin
    nancumprod nancumsum nanmax nanmean nanmedian nanmin nanpercentile nanprod nanquantile nanstd nansum
    nanvar negative nonzero not_equal ones ones_like outer pad percentile polyder polyfit polyint polyval
    positive power prod ptp quantile rad2deg radians ravel real real_if_close reciprocal remainder repeat
    reshape right_shift rint roll rot90 round searchsorted select sign signbit sin sinc sinh sort sqrt
    square squeeze stack std subtract sum swapaxes take tan tanh tile transpose trapezoid trapz tril triu
    true_divide trunc unique unwrap vander var vdot vstack where zeros zeros_like
    fft.fft fft.fft2 fft.fftfreq fft.fftshift fft.hfft fft.ifft fft.ifftshift fft.ihfft fft.irfft fft.rfft
    fft.rfftfreq
    linalg.cond linalg.det linalg.eigh linalg.eigvals linalg.eigvalsh linalg.inv linalg.lstsq linalg.norm
    linalg.pinv linalg.solve linalg.svd
    """.split()
)
NUMPY_VALUES = {"pi", "e", "nan", "inf", "newaxis", "euler_gamma"}
# Of a ufunc, such as np.maximum.accumulate.
OF_UFUNCS = {"accumulate", "reduce", "outer"}
# What an array has that an expression can use, and which of that is called.
OF_ARRAYS = {"T", "real", "imag", "size", "shape", "ndim"}
METHODS = set(
    """
    all any argmax argmin argsort astype clip conj conjugate copy cumprod cumsum diagonal dot max mean min
    nonzero prod ravel repeat reshape round searchsorted squeeze std sum swapaxes take transpose var
    """.split()
)
# These can be written without np.
BARE = {"abs": "abs", "min": "min", "max": "max", "sum": "sum", "round": "round", "len": None}
BETWEEN = {
    ast.Add: operator.add,
    ast.Sub: operator.sub,
    ast.Mult: operator.mul,
    ast.Div: operator.truediv,
    ast.FloorDiv: operator.floordiv,
    ast.Mod: operator.mod,
    ast.Pow: operator.pow,
    ast.MatMult: operator.matmul,
    ast.BitAnd: operator.and_,
    ast.BitOr: operator.or_,
    ast.BitXor: operator.xor,
    ast.LShift: operator.lshift,
    ast.RShift: operator.rshift,
    ast.Lt: operator.lt,
    ast.LtE: operator.le,
    ast.Gt: operator.gt,
    ast.GtE: operator.ge,
    ast.Eq: operator.eq,
    ast.NotEq: operator.ne,
}
BEFORE = {ast.USub: operator.neg, ast.UAdd: operator.pos, ast.Invert: operator.invert}


class Expression:
    """A Python expression, worked out step by step: only what is listed above can be in one."""

    def __init__(self, np, text, names):
        self.np = np
        self.text = text
        self.names = names

    def value(self):
        # It may be written on several lines.
        text = " ".join(self.text.split())
        if not text:
            raise ValueError("the expression is empty")
        try:
            tree = ast.parse(text, mode="eval")
        except SyntaxError as e:
            at = " at %r" % text[max(e.offset - 1, 0) :][:20] if e.offset else ""
            raise ValueError("this is no expression%s: %s" % (at, e.msg)) from None
        with self.np.errstate(all="ignore"):
            return self.of(tree.body)

    def of(self, node):
        return getattr(self, "of_" + type(node).__name__, self.of_other)(node)

    def of_other(self, node):
        raise ValueError("%s cannot be in an expression" % ast.unparse(node))

    def of_Constant(self, node):
        if type(node.value) not in (int, float, complex, bool, str, type(None)):
            return self.of_other(node)
        return node.value

    def of_Name(self, node):
        if node.id in self.names:
            return self.names[node.id]
        if node.id in ("np", "numpy"):
            raise ValueError("%s is not a value: write what is to be used of it, as np.sqrt" % node.id)
        if node.id in ("True", "False", "None"):
            return {"True": True, "False": False}.get(node.id)
        near = "np." + node.id
        hint = ": it is %s" % near if node.id in OF_NUMPY | NUMPY_VALUES else self.known()
        raise ValueError("%s is not known%s" % (node.id, hint))

    def known(self):
        there = [name for name in self.names if name != "series"]
        return ": there are series[0] and so on, %s, and np for numpy" % ", ".join(sorted(there))

    def of_Tuple(self, node):
        return tuple(self.of(part) for part in node.elts)

    def of_List(self, node):
        return [self.of(part) for part in node.elts]

    def of_Slice(self, node):
        parts = (node.lower, node.upper, node.step)
        return slice(*[None if part is None else self.of(part) for part in parts])

    # What Python before 3.9 has around an index.
    def of_Index(self, node):
        return self.of(node.value)

    def of_Subscript(self, node):
        of, at = self.of(node.value), self.of(node.slice)
        try:
            return of[at]
        except KeyError as e:
            raise ValueError(e.args[0] if e.args else str(e)) from None
        except (IndexError, TypeError, ValueError) as e:
            raise ValueError("%s: %s" % (ast.unparse(node), e)) from None

    def of_BinOp(self, node):
        a, b = self.of(node.left), self.of(node.right)
        if type(node.op) not in BETWEEN or isinstance(a, (str, list, tuple)) or isinstance(b, (str, list, tuple)):
            return self.of_other(node)
        if isinstance(node.op, (ast.Pow, ast.LShift)) and type(a) is int and type(b) is int:
            # As numbers of Python's these could be so large that nothing ever comes of them.
            a = self.np.float64(a) if isinstance(node.op, ast.Pow) else self.np.int64(a)
        return self.reckoned(node, BETWEEN[type(node.op)], a, b)

    def reckoned(self, node, how, *given):
        try:
            return how(*given)
        except (TypeError, ValueError, ZeroDivisionError, OverflowError, IndexError) as e:
            raise ValueError("%s: %s" % (ast.unparse(node), " ".join(str(e).split()))) from None

    def of_UnaryOp(self, node):
        value = self.of(node.operand)
        if isinstance(node.op, ast.Not):
            return self.reckoned(node, self.np.logical_not, value)
        return self.reckoned(node, BEFORE[type(node.op)], value)

    def of_BoolOp(self, node):
        both = self.np.logical_and if isinstance(node.op, ast.And) else self.np.logical_or
        out = self.of(node.values[0])
        for part in node.values[1:]:
            out = self.reckoned(node, both, out, self.of(part))
        return out

    def of_Compare(self, node):
        if not all(type(op) in BETWEEN for op in node.ops):
            return self.of_other(node)
        values = [self.of(part) for part in [node.left] + node.comparators]
        out = None
        for op, a, b in zip(node.ops, values, values[1:]):
            one = self.reckoned(node, BETWEEN[type(op)], a, b)
            out = one if out is None else self.np.logical_and(out, one)
        return out

    def of_IfExp(self, node):
        raise ValueError("write np.where(condition, this, that) for this if that is so, sample by sample")

    def of_Attribute(self, node):
        name = self.numpy_name(node)
        if name is not None:
            if name in NUMPY_VALUES:
                return getattr(self.np, name)
            return self.function(node, name)
        of = self.of(node.value)
        if node.attr in OF_ARRAYS and isinstance(of, (self.np.ndarray, self.np.generic)):
            return getattr(of, node.attr)
        return self.of_other(node)

    def numpy_name(self, node):
        """What of numpy is named: "fft.rfft" for np.fft.rfft; None if it is of something else."""
        parts = []
        while isinstance(node, ast.Attribute):
            parts.append(node.attr)
            node = node.value
        if not isinstance(node, ast.Name) or node.id not in ("np", "numpy") or node.id in self.names:
            return None
        return ".".join(reversed(parts))

    def function(self, node, name):
        whole, _, last = name.rpartition(".")
        if whole in OF_NUMPY and last in OF_UFUNCS:
            of = getattr(self.np, whole, None)
            if isinstance(of, self.np.ufunc):
                return getattr(of, last)
        found = self.np
        for part in name.split(".") if name in OF_NUMPY else ():
            found = getattr(found, part, None)
        if found is self.np or found is None:
            near = difflib.get_close_matches(name, OF_NUMPY, 3)
            hint = ": is it np.%s?" % " or np.".join(near) if near else ""
            raise ValueError("np.%s cannot be used in an expression%s" % (name, hint))
        return found

    def of_Call(self, node):
        how = node.func
        if isinstance(how, ast.Name) and how.id in BARE and how.id not in self.names:
            called = len if BARE[how.id] is None else getattr(self.np, BARE[how.id])
            if how.id in ("min", "max") and len(node.args) > 1:
                both = self.np.minimum if how.id == "min" else self.np.maximum
                called = lambda *given: functools.reduce(both, given)
        elif isinstance(how, ast.Attribute) and self.numpy_name(how) is not None:
            called = self.function(how, self.numpy_name(how))
        elif isinstance(how, ast.Attribute):
            of = self.of(how.value)
            if how.attr not in METHODS or not isinstance(of, (self.np.ndarray, self.np.generic)):
                return self.of_other(node)
            called = getattr(of, how.attr)
        elif isinstance(how, ast.Name) and how.id not in self.names:
            hint = ": it is np.%s" % how.id if how.id in OF_NUMPY else ""
            raise ValueError("%s is no function here%s" % (how.id, hint))
        else:
            return self.of_other(node)
        given = [self.of(part) for part in node.args]
        named = {part.arg: self.of(part.value) for part in node.keywords}
        if None in named or "out" in named:
            return self.of_other(node)
        return self.reckoned(node, functools.partial(called, **named), *given)

    def of_Starred(self, node):
        return self.of_other(node)


class Channel:
    """A setting whose value is another series of the same file: at first the one that a search of
    the viewer finds first."""

    def __init__(self, find=""):
        if not isinstance(find, str):
            raise Mistake("Channel(...) takes what to search for, as Channel(\"speed*\")")
        self.find = find


# --- scripts ---------------------------------------------------------------------------------


def setting(name, default):
    """A setting as the viewer lists it, its kind and choices told by its default."""
    if not isinstance(name, str) or not name.isidentifier() or keyword.iskeyword(name):
        raise Mistake("SETTINGS: %r cannot be the name of an argument" % (name,))
    if name == "dataset":
        raise Mistake("SETTINGS: 'dataset' is the file, and cannot be a setting")
    out = {"name": name}
    if isinstance(default, bool):
        out.update(kind="bool", default=default)
    elif isinstance(default, int):
        if abs(default) > 2**53:
            raise Mistake("SETTINGS[%r]: %r is too large" % (name, default))
        out.update(kind="int", default=default)
    elif isinstance(default, float):
        if not math.isfinite(default):
            raise Mistake("SETTINGS[%r]: a number must be finite" % name)
        out.update(kind="float", default=float(default))
    elif isinstance(default, str):
        out.update(kind="text", default=default)
    elif isinstance(default, Channel):
        out.update(kind="channel", default=None, find=default.find)
    elif isinstance(default, Channels):
        out.update(kind="channels", default=[])
    elif isinstance(default, (list, tuple)):
        if not default or not all(isinstance(c, str) for c in default):
            raise Mistake("SETTINGS[%r]: a list of choices must be of strings, at least one" % name)
        out.update(kind="choice", default=default[0], choices=list(default))
    else:
        raise Mistake(
            "SETTINGS[%r] must be a bool, a number, a string, a list of strings, a Channel or "
            "Channels(), not %r" % (name, default)
        )
    return out


def translated_text(at, text):
    if not isinstance(text, str) or not text.strip():
        raise Mistake("%s must be a string, not %r" % (at, text))
    return " ".join(text.split())


def translated_dict(at, given, keys, what):
    """That something in TRANSLATIONS is a dict, with keys that there are."""
    if not isinstance(given, dict):
        raise Mistake("%s must be a dict, not %r" % (at, given))
    for key in given:
        if key not in keys:
            there = ", ".join(map(repr, keys)) or "none"
            raise Mistake("%s: there is no %s %r: there is %s" % (at, what, key, there))
    return given


def translated_setting(at, given, its):
    """The name of a setting in another language, or that with what it is for and its choices."""
    if isinstance(given, str):
        given = {"name": given}
    out = {}
    for key, value in translated_dict(at, given, TRANSLATED_SETTING, "entry").items():
        here = "%s[%r]" % (at, key)
        if key == "choices":
            value = translated_dict(here, value, its.get("choices", ()), "choice")
            out[key] = {k: translated_text("%s[%r]" % (here, k), v) for k, v in value.items()}
        else:
            out[key] = translated_text(here, value)
    return out


def translations(given, settings):
    """What a script says of itself in other languages, checked: by language, of what it has."""
    if not isinstance(given, dict):
        raise Mistake('TRANSLATIONS must be a dict of languages, as {"de": {"name": "..."}}')
    out = {}
    for language, says in given.items():
        if not isinstance(language, str) or not LANGUAGE.fullmatch(language):
            raise Mistake('TRANSLATIONS: %r is no language, as "de" is' % (language,))
        at = "TRANSLATIONS[%r]" % language
        told = out[language] = {}
        for key, value in translated_dict(at, says, TRANSLATED, "entry").items():
            here = "%s[%r]" % (at, key)
            if key == "settings":
                its = {s["name"]: s for s in settings}
                value = translated_dict(here, value, its, "setting")
                told[key] = {
                    k: translated_setting("%s[%r]" % (here, k), v, its[k]) for k, v in value.items()
                }
            elif key == "results":
                if not isinstance(value, dict) or not all(isinstance(k, str) for k in value):
                    raise Mistake("%s must be a dict of texts, not %r" % (here, value))
                told[key] = {k: translated_text("%s[%r]" % (here, k), v) for k, v in value.items()}
                for k, v in told[key].items():
                    if k.count("{}") != v.count("{}"):
                        raise Mistake("%s[%r]: %r has not as many {} in it" % (here, k, v))
            else:
                told[key] = translated_text(here, value)
    return out


def declared(kind, given, signature, doc):
    """What a script declares, checked: `given` by its names, and the signature of process()."""
    name = given.get("NAME")
    if not isinstance(name, str) or not name.strip():
        raise Mistake('a script needs a NAME, such as NAME = "Moving average"')
    if signature is None:
        raise Mistake("a script needs a function process(series, ...)")
    settings = given.get("SETTINGS", {})
    if not isinstance(settings, dict):
        raise Mistake("SETTINGS must be a dict of names and defaults")
    settings = [setting(k, v) for k, v in settings.items()]
    takes = given.get("INPUT", "series")
    if takes in OF_ANALYSES and kind not in ("analysis", "highlights"):
        raise Mistake("%s cannot be of what an analysis made: INPUT is another one" % KINDS[kind])
    inputs = INPUTS + (OF_ANALYSES if kind in ("analysis", "highlights") else ())
    if takes not in inputs:
        raise Mistake("INPUT must be one of %s" % ", ".join(map(repr, inputs)))
    values = given.get("TAKES", "numbers")
    values = TAKES if values == ANYTHING else (values,) if isinstance(values, str) else values
    if not isinstance(values, (list, tuple)) or not values or not all(v in TAKES for v in values):
        raise Mistake(
            "TAKES must be one of %s, a list of some of these, or %r"
            % (", ".join(map(repr, TAKES)), ANYTHING)
        )
    attach = given.get("ATTACH")
    if attach is not None and (attach != "time" or kind != "highlights"):
        raise Mistake('ATTACH = "time" is all there is, and only for highlights')
    names = list(signature.parameters)
    dataset = "dataset" in names
    if names[:1] == ["dataset"]:
        # It is what the script is given, and not what it wants besides.
        if takes != "file":
            raise Mistake('%s that is given the whole file needs INPUT = "file"' % KINDS[kind])
        dataset = False
    try:
        more = {"dataset": None} if dataset else {}
        signature.bind(None, **{s["name"]: None for s in settings}, **more)
    except TypeError as e:
        raise Mistake("process%s does not fit SETTINGS: %s" % (signature, e)) from None
    return {
        "name": name,
        # The first paragraph of the docstring, on one line.
        "description": " ".join((doc or "").strip().split("\n\n")[0].split()),
        # What it says after that, such as what its settings mean: each paragraph on one line.
        "notes": "\n\n".join(" ".join(p.split()) for p in (doc or "").strip().split("\n\n")[1:]),
        "settings": settings,
        "input": takes,
        "takes": list(values),
        "attach": attach == "time",
        "dataset": dataset,
        "translations": translations(given.get("TRANSLATIONS", {}), settings),
    }


def literal(node):
    try:
        return ast.literal_eval(node)
    except (ValueError, TypeError, SyntaxError, MemoryError, RecursionError):
        raise Unclear from None


def settings_in(node):
    """SETTINGS as it is written: of literals and Channel(...)."""
    if not isinstance(node, ast.Dict):
        return literal(node)
    out = {}
    for key, value in zip(node.keys, node.values):
        if key is None:
            raise Unclear
        called = isinstance(value, ast.Call) and value.func
        made = {"Channel": Channel, "Channels": Channels}.get(
            getattr(called, "id", getattr(called, "attr", None))
        )
        if made is not None:
            if any(k.arg is None for k in value.keywords):
                raise Unclear
            named = {k.arg: literal(k.value) for k in value.keywords}
            try:
                out[literal(key)] = made(*[literal(a) for a in value.args], **named)
            except TypeError as e:
                raise Mistake("SETTINGS[%r]: %s" % (literal(key), e)) from None
        else:
            out[literal(key)] = literal(value)
    return out


def signature_in(node):
    """That of a function as it is written, without what its defaults and annotations are."""
    stub = ast.parse("def process(): pass")
    args = stub.body[0].args = copy.deepcopy(node.args)
    every = getattr(args, "posonlyargs", []) + args.args + args.kwonlyargs
    for a in every + [args.vararg, args.kwarg]:
        if a is not None:
            a.annotation = None
    nothing = ast.Constant(value=None)
    args.defaults = [nothing for _ in args.defaults]
    args.kw_defaults = [None if d is None else nothing for d in args.kw_defaults]
    scope = {}
    exec(compile(ast.fix_missing_locations(stub), "<signature>", "exec"), scope)
    return inspect.signature(scope["process"])


def bound_in(tree):
    """How often each name is given something, anywhere in a script."""
    out = collections.Counter()
    for node in ast.walk(tree):
        if isinstance(node, ast.Name) and not isinstance(node.ctx, ast.Load):
            out[node.id] += 1
        elif isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
            out[node.name] += 1
        elif isinstance(node, (ast.Import, ast.ImportFrom)):
            for a in node.names:
                if a.name == "*":
                    raise Unclear
                out[a.asname or a.name.split(".")[0]] += 1
    return out


def declared_in(kind, tree):
    """What a script declares, from its text: importing it would import all that it needs, which
    can take seconds. Raises Unclear where the text does not say it."""
    bound = bound_in(tree)
    given, signature = {}, None
    for node in tree.body:
        if isinstance(node, ast.Assign) and len(node.targets) == 1:
            name = getattr(node.targets[0], "id", None)
            if name in DECLARED and bound[name] == 1:
                given[name] = (settings_in if name == "SETTINGS" else literal)(node.value)
        elif isinstance(node, ast.FunctionDef) and node.name == "process":
            if bound["process"] == 1 and not node.decorator_list:
                signature = signature_in(node)
    if any(bound[name] and name not in given for name in DECLARED):
        raise Unclear
    if bound["process"] and signature is None:
        raise Unclear
    return declared(kind, given, signature, ast.get_docstring(tree))


def imports_of(nodes):
    """The modules some statements import, by their whole names, and in which line."""
    out = {}
    for node in nodes:
        if isinstance(node, ast.Import):
            for a in node.names:
                out.setdefault(a.name, node.lineno)
        elif isinstance(node, ast.ImportFrom) and node.level == 0 and node.module:
            out.setdefault(node.module, node.lineno)
    return out


class Plain(importlib.machinery.SourceFileLoader):
    """Loads a file of the scripts folder as it is now: no bytecode of it is kept, which a change
    within a second could pass by."""

    def get_code(self, name):
        path = self.get_filename(name)
        return compile(self.get_data(path), path, "exec", dont_inherit=True)


def bare(key):
    """A key without what says that it is a draft's."""
    return key[len(DRAFT) :] if key.startswith(DRAFT) else key


def kind_of(key):
    """What the script of a key makes: the first folder it is in."""
    return bare(key).split("/")[0]


def by_ai(text):
    """What a script says of the AI it is by; None if it is by none."""
    said = AI_LINE.search(text)
    if said is None:
        return None
    try:
        value = ast.literal_eval(said.group(1).decode("utf-8", "replace"))
    except (ValueError, TypeError, SyntaxError, MemoryError, RecursionError):
        return ""
    if isinstance(value, str):
        return value or None
    return "" if value else None


class Beside:
    """Finds what a script imports out of the scripts folder: beside the script, or else in one of
    the folders that is in, up to the scripts folder itself. A draft finds what it would once it is
    saved, too. It is asked last, for the reason the folder this starts in is not searched."""

    def __init__(self, folder, drafts):
        self.folder = folder
        self.drafts = drafts
        # The folder of the script at work, and the names of the modules found.
        self.at = None
        self.found = set()

    def file_of(self, name):
        if self.at is None or "." in name:
            return None
        for folder in self.folders():
            alone, package = os.path.join(folder, name + ".py"), os.path.join(folder, name)
            for file in (alone, os.path.join(package, "__init__.py")):
                if os.path.isfile(file):
                    return file
        return None

    def folders(self):
        """Those of the script at work, the innermost first."""
        for root in (self.drafts, self.folder):
            try:
                inside = os.path.relpath(self.at, root) if root else os.pardir
            except ValueError:
                continue  # on another drive
            if inside.split(os.sep)[0] == os.pardir:
                continue
            parts = [] if inside == os.curdir else inside.split(os.sep)
            for n in range(len(parts), -1, -1):
                yield os.path.join(root, *parts[:n])
            if root == self.drafts and parts:
                yield os.path.join(self.folder, parts[0])
                yield self.folder
            return

    def find_spec(self, name, path=None, target=None):
        file = None if path is not None else self.file_of(name)
        if file is None:
            return None
        self.found.add(name)
        inside = [os.path.dirname(file)] if file.endswith("__init__.py") else None
        return importlib.util.spec_from_file_location(
            name, file, loader=Plain(name, file), submodule_search_locations=inside
        )


class Noticed:
    """Asked first of everything that is imported, to say when a script waits for it."""

    def __init__(self, viewer):
        self.viewer = viewer
        self.names = set()

    def find_spec(self, name, path=None, target=None):
        if name in self.names:
            self.names.discard(name)
            self.viewer.note("importing", what=name)
        return None


class Script:
    """A script that was imported, and what it declares."""

    def __init__(self, scripts, key, version=None):
        kind, name = kind_of(key), key.split("/")[-1]
        self.path = scripts.path_of(key)
        self.version = version
        # What it imported out of the scripts folder: its own, so that it is read afresh with it
        # and that two scripts may have a _helper.py each.
        self.modules = {}
        called = "multi_viewer_script_" + name
        loader = Plain(called, self.path)
        spec = importlib.util.spec_from_file_location(called, self.path, loader=loader)
        module = importlib.util.module_from_spec(spec)
        self.modules[called] = module
        with scripts.at_work(self):
            spec.loader.exec_module(module)
        self.process = getattr(module, "process", None)
        signature = None
        if callable(self.process):
            try:
                signature = inspect.signature(self.process)
            except (TypeError, ValueError):
                signature = inspect.signature(lambda series, **settings: None)
        given = {n: getattr(module, n) for n in DECLARED if hasattr(module, n)}
        self.kind = kind
        self.declared = declared(kind, given, signature, module.__doc__)

    def arguments(self, given, dataset, source, beside):
        """What process() is called with: what is set, as its default's type, else the default.
        `source` is what it is of, and `beside` has the series of the file at the same times."""
        out = {}
        for s in self.declared["settings"]:
            value = given.get(s["name"], s["default"])
            if s["kind"] == "channel":
                if not isinstance(value, dict):
                    looked = "; no series is called %r" % s["find"] if s["find"] else ""
                    name = s["name"].replace("_", " ")
                    raise Mistake("choose a series for %s%s" % (name, looked))
                value = dataset._one(value["series"])
            elif s["kind"] == "channels":
                value = chosen(s["name"].replace("_", " "), value, source, beside)
            elif s["kind"] == "bool":
                value = bool(value)
            elif s["kind"] == "int":
                value = int(round(value))
            elif s["kind"] == "float":
                value = float(value)
            elif s["kind"] == "choice" and value not in s["choices"]:
                value = s["default"]
            out[s["name"]] = value
        if self.declared["dataset"]:
            out["dataset"] = dataset
        return out


def chosen(setting, value, source, dataset):
    """The series that a setting lists. One that is the source, and none of the file, says so."""
    series = [source if v.get("source") else dataset._one(v["series"]) for v in value]
    names = [v["name"] for v in value]
    paths = [v.get("path") or v["name"] for v in value]
    return Chosen(setting, series, names, [v.get("alias") or "" for v in value], paths)


class Scripts:
    """The scripts folder and that of the drafts: what is in them, and those of their scripts that
    were imported."""

    def __init__(self, folder, drafts, viewer):
        self.folder = folder
        self.drafts = drafts
        self.viewer = viewer
        self.beside = Beside(folder, drafts)
        self.noticed = Noticed(viewer)
        sys.meta_path.insert(0, self.noticed)
        sys.meta_path.append(self.beside)
        self.imported = {}

    def path_of(self, key):
        folder = self.drafts if key.startswith(DRAFT) else self.folder
        return os.path.join(folder, *bare(key).split("/")) + ".py"

    @contextlib.contextmanager
    def at_work(self, script):
        """While a script is imported or runs, its own modules are there, and only then."""
        self.beside.at = os.path.dirname(script.path)
        self.beside.found = {n.split(".")[0] for n in script.modules}
        sys.modules.update(script.modules)
        try:
            yield
        finally:
            for name in list(sys.modules):
                if name.split(".")[0] in self.beside.found:
                    script.modules[name] = sys.modules.pop(name)
            self.beside.at = None

    def read(self, path):
        with open(path, "rb") as f:
            return f.read()

    def look(self, key, broken=None):
        """What a script declares, and its version: another one once its text is another, or that of
        what it imports out of the folder. Whether it says that it is by an AI makes no other.
        `broken` is what is known of it if it is one that cannot be read, unless it is another by
        now."""
        path = self.path_of(key)
        self.beside.at = os.path.dirname(path)
        try:
            text = self.read(path)
            tree = compile(text, path, "exec", ast.PyCF_ONLY_AST, dont_inherit=True)
            files, trees = {path: text}, [tree]
            while trees:
                for name in imports_of(ast.walk(trees.pop())):
                    for file in self.own(name.split(".")[0]):
                        if file not in files:
                            files[file] = self.read(file)
                            with contextlib.suppress(SyntaxError, ValueError):
                                trees.append(ast.parse(files[file]))
            files[path] = AI_LINE.sub(b"", text, count=1)
            digest = hashlib.sha256()
            for file in sorted(files):
                digest.update(b"%d\n" % len(files[file]) + files[file])
            version = digest.hexdigest()[:16]
            for name, line in imports_of(tree.body).items():
                self.check(name.split(".")[0], line)
        finally:
            self.beside.at = None
        script = self.imported.get(key)
        if script is not None and script.version != version:
            del self.imported[key]
        try:
            return dict(declared_in(kind_of(key), tree), version=version)
        except Unclear:
            if broken and broken["version"] == version:
                return dict(broken)
            self.viewer.reading(key, version=version)
            return dict(self.script(key, version).declared, version=version)

    def own(self, name):
        """The files of the scripts folder that make a module."""
        file = None if name in sys.modules else self.beside.file_of(name)
        if file is None:
            return []
        if not file.endswith("__init__.py"):
            return [file]
        found = []
        for folder, _, files in os.walk(os.path.dirname(file)):
            found += [os.path.join(folder, f) for f in files if f.endswith(".py")]
        return found

    def check(self, name, line):
        """That a module is there, without importing it."""
        if name in sys.modules or importlib.util.find_spec(name) is not None:
            return
        raise Mistake(
            "line %d: No module named %r: install it for %s" % (line, name, sys.executable)
        )

    def script(self, key, version=None):
        """A script, imported unless it is already."""
        if key not in self.imported:
            path = self.path_of(key)
            if not os.path.isfile(path):
                raise Mistake("there is no script %s" % path)
            with contextlib.suppress(SyntaxError, ValueError):
                names = imports_of(ast.walk(ast.parse(self.read(path))))
                self.noticed.names = {n for n in names if n not in sys.modules}
            try:
                self.imported[key] = Script(self, key, version)
            finally:
                self.noticed.names = set()
        return self.imported[key]

    def keys(self, root, kind):
        """Those of the scripts in a folder and in the folders in it: of each folder its own first."""
        top, seen = os.path.join(root, kind), set()
        for folder, folders, files in os.walk(top, followlinks=True):
            real = os.path.realpath(folder)
            # A link may lead back to where it is.
            folders[:] = sorted(f for f in folders if real not in seen and f[:1] not in "_.")
            if real in seen:
                continue
            seen.add(real)
            inside = os.path.relpath(folder, root).replace(os.sep, "/")
            for file in sorted(files):
                name, suffix = os.path.splitext(file)
                if suffix.lower() == ".py" and not name.startswith(("_", ".")):
                    key = inside + "/" + name
                    # The viewer has no name for one that is no text, nor does it list it.
                    with contextlib.suppress(UnicodeEncodeError):
                        key.encode("utf-8")
                        yield key

    def describe(self, without):
        """Every script of the folders. None is imported that says in plain text what it is, and none
        read of those in `without` that have no version."""
        importlib.invalidate_caches()
        found = []
        for kind in KINDS:
            keys = list(self.keys(self.folder, kind))
            if self.drafts:
                keys += [DRAFT + key for key in self.keys(self.drafts, kind)]
            for key in keys:
                entry = {"key": key, "name": key.split("/")[-1], "kind": kind}
                broken = without.get(key)
                if broken and broken["version"] is None:
                    found.append(dict(broken, **entry))
                    continue
                self.viewer.reading(key)
                with contextlib.suppress(OSError):
                    entry["ai"] = by_ai(self.read(self.path_of(key)))
                try:
                    told = self.look(key, broken)
                    as_json(told)
                    entry.update(told)
                except BaseException as e:
                    self.imported.pop(key, None)
                    failed = failure(e)
                    entry.update(error=failed["error"], traceback=failed.get("traceback", ""))
                found.append(entry)
        there = {entry["key"] for entry in found}
        self.imported = {k: v for k, v in self.imported.items() if k in there}
        return {"ok": True, "scripts": found}


# --- results ---------------------------------------------------------------------------------


def samples(np, given, what, wants="a script returns a time series", dimensions=1):
    """What a script returned as float64, NaN where a masked array has none."""
    array = np.ma.asarray(given) if isinstance(given, np.ma.MaskedArray) else np.asarray(given)
    if array.dtype.kind == "c":
        raise Mistake("%s are complex: return np.abs(...) or np.real(...) of them" % what)
    if array.dtype.names:
        fields = ", ".join(array.dtype.names)
        raise Mistake("%s are records: return one of their fields, of %s" % (what, fields))
    if array.dtype.kind == "O":
        # Python's own numbers that are no float, such as a Fraction, and None for no value.
        try:
            array = array.astype(np.float64)
        except (TypeError, ValueError):
            pass
    if array.dtype.kind not in "biuf":
        raise Mistake("%s are not numbers but of the type %s" % (what, array.dtype))
    if array.ndim == 0:
        raise Mistake("%s are a single value: %s" % (what, wants))
    if array.ndim != dimensions:
        many = "one dimension" if dimensions == 1 else "two dimensions"
        raise Mistake("%s must have %s, not the shape %s" % (what, many, array.shape))
    if isinstance(array, np.ma.MaskedArray):
        array = array.astype(np.float64).filled(np.nan)
    return np.ascontiguousarray(array, dtype="<f8")


def known(result, keys):
    unknown = [repr(k) for k in result if k not in keys]
    if unknown:
        raise Mistake(
            "process() returned %s, which is not one of %s"
            % (", ".join(unknown), ", ".join(map(repr, keys)))
        )


def texts(result, keys):
    """Those of `keys` that are given, which are strings."""
    out = {}
    for key in keys:
        text = result.get(key)
        if text is None:
            continue
        if not isinstance(text, str):
            raise Mistake("%r must be a string, not %r" % (key, text))
        out[key] = text
    return out


def rising(np, array, what):
    if not np.isfinite(array).all():
        raise Mistake("%s are not all finite" % what)
    if (array[1:] <= array[:-1]).any():
        at = int(np.argmax(array[1:] <= array[:-1]))
        raise Mistake(
            "%s must rise, and do not from %g to %g at %d"
            % (what, array[at], array[at + 1], at + 1)
        )
    return array


def a_series(np, result, n):
    """What a time series script returned for `n` samples."""
    if result is None:
        raise Mistake("process() returned nothing: it returns the values of a time series")
    if not isinstance(result, dict):
        result = {"values": result}
    if any(k in result for k in ("x", "y", "edges", "counts", "z")):
        raise Mistake(
            "process() returned an analysis: a script that makes one belongs in the folder analysis"
        )
    known(result, ("values", "time", "unit", "time_unit", "alias"))
    if result.get("values") is None:
        raise Mistake("process() returned no 'values'")
    values = samples(np, result["values"], "the values")
    reply = texts(result, ("unit", "time_unit", "alias"))
    if result.get("time") is None:
        if "time_unit" in reply:
            raise Mistake("process() returned a 'time_unit' and no 'time'")
        if n() is None:
            raise Mistake(
                "a group and a file have no time of their own: return {'values': ..., 'time': ...}"
            )
        if len(values) != n():
            raise Mistake(
                "process() returned %d values for a series of %d samples: values on another "
                "time need it, as {'values': ..., 'time': ...}" % (len(values), n())
            )
        return reply, [values]
    time = samples(np, result["time"], "the times")
    if len(time) != len(values):
        raise Mistake("process() returned %d values and %d times" % (len(values), len(time)))
    if not np.isfinite(time).all():
        raise Mistake("the times process() returned are not all finite")
    if (time[1:] < time[:-1]).any():
        at = int(np.argmax(time[1:] < time[:-1]))
        raise Mistake(
            "the times process() returned go back, from %g to %g at sample %d"
            % (time[at], time[at + 1], at + 1)
        )
    return reply, [values, time]


EVERY = ("unit", "label", "x_unit", "x_label", "x_scale", "y_scale", "alias")
LINE = ("x", "y", "style") + EVERY
BINS = ("edges", "counts") + EVERY
GRID = ("x", "y", "z", "y_unit", "y_label") + EVERY


def an_analysis(np, result):
    """What an analysis script returned: a line, a histogram or a heat map."""
    wants = "an analysis returns {'x', 'y'}, {'edges', 'counts'} or {'x', 'y', 'z'}"
    if not isinstance(result, dict):
        raise Mistake("process() returned %s: %s" % (type(result).__name__, wants))

    def array(key, dimensions=1):
        if result.get(key) is None:
            raise Mistake("process() returned no %r: %s" % (key, wants))
        return samples(np, result[key], "the values of %r" % key, wants, dimensions)

    if "z" in result:
        known(result, GRID)
        x = rising(np, array("x"), "the values of 'x'")
        y = rising(np, array("y"), "the values of 'y'")
        z = array("z", 2)
        if z.shape != (len(y), len(x)):
            turned = ": return z.T" if z.shape == (len(x), len(y)) else ""
            raise Mistake(
                "'z' has the shape %s, and must have a row for each 'y' and a column for each 'x', "
                "%s%s" % (z.shape, (len(y), len(x)), turned)
            )
        if z.size == 0:
            raise Mistake("the heat map has no cells")
        if z.size > MOST_CELLS:
            raise Mistake(
                "the heat map has %d cells, and more than %d are not drawn" % (z.size, MOST_CELLS)
            )
        shape, arrays = "heat map", [z.reshape(-1), x, y]
    elif "edges" in result or "counts" in result:
        known(result, BINS)
        counts, edges = array("counts"), rising(np, array("edges"), "the values of 'edges'")
        if len(edges) != len(counts) + 1:
            raise Mistake(
                "process() returned %d counts and %d edges: a histogram has one edge more than "
                "counts" % (len(counts), len(edges))
            )
        shape, arrays = "histogram", [counts, edges]
    else:
        known(result, LINE)
        x, y = array("x"), array("y")
        if len(x) != len(y):
            raise Mistake("process() returned %d values of 'x' and %d of 'y'" % (len(x), len(y)))
        there = np.isfinite(x)
        if not there.all():
            # A gap, as a y without a value is, at the x before.
            if not there.any():
                raise Mistake("none of the values of 'x' is finite")
            last = np.maximum.accumulate(np.where(there, np.arange(len(x)), -1))
            x, y = x[np.where(last < 0, np.argmax(there), last)], np.where(there, y, np.nan)
        shape, arrays = "line", [y, x]
        if result.get("style") not in (None, "line", "points"):
            raise Mistake("'style' must be 'line' or 'points', not %r" % (result["style"],))
    reply = texts(result, ("unit", "label", "x_unit", "x_label", "y_unit", "y_label", "alias"))
    for key in ("x_scale", "y_scale"):
        scale = result.get(key)
        if scale not in (None, "linear", "log"):
            raise Mistake("%r must be 'linear' or 'log', not %r" % (key, scale))
        reply[key] = scale or "linear"
    if result.get("style") == "points":
        shape = "points"
    return dict(reply, shape=shape), arrays


def number(given, what):
    try:
        out = float(given)
    except (TypeError, ValueError):
        raise Mistake("%s must be a number, not %r" % (what, given)) from None
    if not math.isfinite(out):
        raise Mistake("%s must be finite, not %r" % (what, given))
    return out


def a_color(np, given, what):
    """What a highlight is to be drawn in: a whole number, for which the viewer chooses, the name of
    one of its colours, or red, green and blue."""
    if isinstance(given, str):
        text = given.strip()
        if re.fullmatch("#[0-9A-Fa-f]{6}", text):
            return [int(text[i : i + 2], 16) for i in (1, 3, 5)]
        name = next((c for c in COLORS if c.lower() == text.lower()), None)
        if name is None:
            raise Mistake(
                "%s: there is no color %r. There are %s, and any other as '#RRGGBB'"
                % (what, given, ", ".join(COLORS))
            )
        return name
    if isinstance(given, (tuple, list)) or getattr(given, "ndim", 0) == 1:
        parts = [p.item() if isinstance(p, np.generic) else p for p in given]
        if len(parts) == 3 and all(type(p) in (int, float) for p in parts):
            if all(type(p) is int for p in parts):
                if all(0 <= p <= 255 for p in parts):
                    return parts
            elif all(0.0 <= p <= 1.0 for p in parts):
                return [int(round(255 * p)) for p in parts]
        raise Mistake(
            "%s: a color of red, green and blue is three whole numbers from 0 to 255, or three "
            "decimals from 0.0 to 1.0, and not %r" % (what, given)
        )
    number = given.item() if isinstance(given, np.generic) else given
    if type(number) is float and number.is_integer():
        # The values of a series are decimals, also where they are the number of a gear.
        number = int(number)
    if type(number) is not int or abs(number) > 2**53:
        raise Mistake(
            "%s: 'color' is a whole number, the name of a color, or its red, green and blue, and not "
            "%r" % (what, given)
        )
    return number


def the_highlights(np, result, only_times=None):
    """What a highlight script returned: a list of points, lines and regions. Those of what has no plot
    of its own have to be at some time: `only_times` is what that is called."""
    wants = "a highlight script returns a list, of {'x': ...}, {'y': ...} or both"
    if result is None:
        raise Mistake("process() returned nothing: %s" % wants)
    if isinstance(result, (dict, str)):
        raise Mistake("process() returned a %s: %s" % (type(result).__name__, wants))
    try:
        result = list(result)
    except TypeError:
        raise Mistake("process() returned %r: %s" % (result, wants)) from None
    if len(result) > MOST_HIGHLIGHTS:
        raise Mistake(
            "process() returned %d highlights, and more than %d help nobody: return the ones that "
            "matter" % (len(result), MOST_HIGHLIGHTS)
        )
    out = []
    for i, given in enumerate(result):
        what = "highlight %d" % i
        if not isinstance(given, dict):
            raise Mistake("%s is %r: %s" % (what, given, wants))
        known(given, ("x", "y", "label", "note", "color"))
        entry = texts(given, ("label", "note"))
        if given.get("color") is not None:
            entry["color"] = a_color(np, given["color"], what)
        for axis in ("x", "y"):
            at = given.get(axis)
            if at is None:
                continue
            if isinstance(at, (tuple, list)) or getattr(at, "ndim", 0) == 1:
                if len(at) != 2:
                    raise Mistake("%s: %r is a number, or two from which to which" % (what, axis))
                ends = [number(v, "%s: an end of %r" % (what, axis)) for v in at]
                entry[axis] = sorted(ends)
            else:
                entry[axis] = number(at, "%s: %r" % (what, axis))
        if "x" not in entry and "y" not in entry:
            raise Mistake("%s has neither 'x' nor 'y'" % what)
        if only_times and "x" not in entry:
            raise Mistake("%s has no 'x': in %s it needs a time" % (what, only_times))
        if only_times and "y" in entry:
            raise Mistake("%s has a 'y': %s has only times to mark" % (what, only_times))
        if isinstance(entry.get("x"), list) != isinstance(entry.get("y"), list) and len(
            {"x", "y"} & set(entry)
        ) == 2:
            raise Mistake("%s: 'x' and 'y' are both numbers, or both two" % what)
        out.append(entry)
    return {"highlights": out}, []


def the_kpis(np, result):
    """What a KPI script returned: numbers by their names, each with a unit if it has one."""
    if not isinstance(result, dict):
        raise Mistake(
            "process() returned %s: a KPI script returns {name: number} or {name: (number, unit)}"
            % type(result).__name__
        )
    out = []
    for name, given in result.items():
        if not isinstance(name, str) or not name.strip():
            raise Mistake("%r cannot be the name of a KPI" % (name,))
        value, unit = given if isinstance(given, tuple) and len(given) == 2 else (given, None)
        if unit is not None and not isinstance(unit, str):
            raise Mistake("the unit of %r must be a string, not %r" % (name, unit))
        if value is not None:
            value = number(value, "the KPI %r" % name)
        out.append([name, value, unit])
    return {"kpis": out}, []


def process(np, viewer, scripts, header):
    script = scripts.script(header["script"])
    told = header["source"]
    token = told.pop("token")
    window = header.get("range")
    kind = told.get("kind", "series")
    dataset = Dataset(viewer, header["epoch"])
    if kind == "series":
        given = Series(viewer, {"of": "source"}, token, told, window)
    elif kind in ("group", "file"):
        # All there is in it is of these times.
        given = dataset = Dataset(viewer, header["epoch"], window, header.get("shifts"))
        if kind == "group":
            given = dataset.groups[told["group"]]
    else:
        given = Analysis(viewer, {"of": "source"}, token, told)
    beside = dataset
    if kind == "series" and window is not None:
        # In the times of the file, which each of its series may be moved against.
        moved = [t + header["shift"] for t in window]
        beside = Dataset(viewer, header["epoch"], moved, header["shifts"])
    arguments = script.arguments(header.get("settings", {}), dataset, given, beside)
    viewer.note("running")
    with scripts.at_work(script):
        result = script.process(given, **arguments)
    if kind == "series" and isinstance(result, dict) and result.get("time") is not None:
        # The time it has already, which it goes on with as the file has it.
        if result["time"] is given.__dict__.get("time"):
            result = {k: v for k, v in result.items() if k != "time"}
    if script.kind == "timeseries":
        many = kind in ("group", "file")
        reply, out = a_series(np, result, lambda: None if many else header["length"])
    elif script.kind == "analysis":
        reply, out = an_analysis(np, result)
    elif script.kind == "highlights":
        only_times = "a group or a file" if kind in ("group", "file") else None
        if kind == "series" and not told["is_number"]:
            only_times = "a series that is not of numbers"
        reply, out = the_highlights(np, result, only_times)
    else:
        reply, out = the_kpis(np, result)
    return dict(reply, ok=True), out


# --- the process -----------------------------------------------------------------------------


def built_in(viewer):
    """The module `multi_viewer` that scripts import from."""
    module = types.ModuleType("multi_viewer", "What a script can use of the viewer.")

    def progress(fraction, text=""):
        """Say how far a script is, from 0 to 1, and what it is at."""
        viewer.progress(min(max(float(fraction), 0.0), 1.0), str(text))

    def colors():
        """The names of the colours that highlights can have, in the viewer's order."""
        return list(COLORS)

    def evaluate(expression, names):
        """What a Python expression comes to that is written with these names and with np."""
        return Expression(viewer.np, str(expression), names).value()

    module.Channel = Channel
    module.Channels = Channels
    module.evaluate = evaluate
    module.colors = colors
    module.progress = progress
    sys.modules["multi_viewer"] = module


def end_with(parent):
    """End this process, and what it started, once the viewer is gone: a script that never ends would
    run on without it. A thread of its own does, as nothing else gets to do anything then."""
    if os.name == "nt":
        import _winapi

        try:
            handle = _winapi.OpenProcess(0x00100000, False, parent)  # SYNCHRONIZE
        except OSError:
            return
        _winapi.WaitForSingleObject(handle, _winapi.INFINITE)
        os._exit(1)
    while os.getppid() == parent:
        time.sleep(1.0)
    if os.getpgrp() == os.getpid():
        os.killpg(os.getpid(), signal.SIGKILL)
    os._exit(1)


def main():
    global COLORS
    folder, drafts, names = sys.argv[1:4]
    COLORS = tuple(names.split(","))
    # The pipes to the viewer are kept from everything else: what a script or a library of C
    # prints goes to stderr, and a script that reads its input finds it empty.
    requests = os.fdopen(os.dup(0), "rb")
    answers = os.fdopen(os.dup(1), "wb")
    os.dup2(2, 1)
    nothing = os.open(os.devnull, os.O_RDONLY)
    os.dup2(nothing, 0)
    os.close(nothing)
    sys.stdout = sys.stderr
    try:
        import numpy as np
    except ImportError as e:
        error = "the scripts need numpy, which %s cannot import: %s" % (sys.executable, e)
        write_message(answers, {"ok": False, "error": error})
        return
    if sys.byteorder != "little":
        write_message(answers, {"ok": False, "error": "a big-endian machine is not supported"})
        return
    write_message(
        answers,
        {
            "ok": True,
            "protocol": PROTOCOL,
            "python": sys.version.split()[0],
            "executable": sys.executable,
            "numpy": np.__version__,
        },
    )
    threading.Thread(target=end_with, args=(os.getppid(),), daemon=True).start()
    viewer = Viewer(np, requests, answers)
    built_in(viewer)
    scripts = Scripts(folder, drafts, viewer)
    while True:
        header, _ = read_message(requests, np)
        if header is None:
            return
        out = []
        try:
            if header.get("op") == "describe":
                reply = scripts.describe(header.get("without", {}))
            elif header.get("op") == "process":
                with viewer.run():
                    reply, out = process(np, viewer, scripts, header)
            else:
                reply = {"ok": False, "error": "unknown request %r" % header.get("op")}
        # Whatever a script raises, this goes on: also what is no Exception, as KeyboardInterrupt.
        except BaseException as e:
            reply, out = failure(e), []
        try:
            write_message(answers, reply, out)
        except (TypeError, ValueError, BufferError) as e:
            # What the script says is nothing that can be written.
            write_message(answers, failure(e))


main()
