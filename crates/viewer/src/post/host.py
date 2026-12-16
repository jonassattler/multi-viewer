"""The viewer's side of the Python process that runs the user's post processing scripts.

The viewer starts it as `python -c <this file> <scripts folder>` and keeps it running. Requests
come on stdin and answers go to stdout, each a line of JSON followed by arrays of float64, little
endian, of the lengths its "arrays" lists. What a script prints goes to stderr, so that it never
mixes with the answers.

Requests:
  {"op": "describe"}        every script of the folder: its key, name, description and settings, or
                            why it cannot be used
  {"op": "process", ...}    a script on one series: its values, and its time unless that is evenly
                            spaced, when "time" has its start and step; in "series" what the script
                            is told of it, and in "settings" what its settings are set to

What a script is, assets/scripts/README.md says.
"""

import sys

# The folder this starts in is not where Python's own modules are looked for: a script called
# signal.py or json.py is not to stand in for one of them.
sys.path[:] = [p for p in sys.path if p]

import importlib.util
import inspect
import json
import keyword
import math
import os
import traceback
import types

PROTOCOL = 1
RESULT_KEYS = ("values", "time", "unit", "time_unit")


class Mistake(Exception):
    """What is wrong with a script or with what it returned, said without a traceback."""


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
    for n in header.get("arrays", []):
        arrays.append(np.frombuffer(read_exactly(stream, 8 * int(n)), dtype="<f8"))
    return header, arrays


def write_message(stream, header, arrays=()):
    header = dict(header, arrays=[len(a) for a in arrays])
    stream.write(json.dumps(header, allow_nan=False).encode("utf-8") + b"\n")
    for a in arrays:
        stream.write(memoryview(a))
    stream.flush()


def failure(e):
    """An exception as the viewer shows it: in a line, and where in the user's script it was."""
    if isinstance(e, Mistake):
        return {"ok": False, "error": str(e)}
    tb = e.__traceback__
    # Without the frames of this host and of the import machinery.
    while tb is not None and tb.tb_frame.f_code.co_filename.startswith("<"):
        tb = tb.tb_next
    last = traceback.format_exception_only(type(e), e)[-1].strip()
    return {
        "ok": False,
        "error": " ".join(last.split()),
        "traceback": "".join(traceback.format_exception(type(e), e, tb)).rstrip(),
    }


# --- scripts ---------------------------------------------------------------------------------


def setting(name, default):
    """A setting as the viewer lists it, its kind and choices told by its default."""
    if not isinstance(name, str) or not name.isidentifier() or keyword.iskeyword(name):
        raise Mistake("SETTINGS: %r cannot be the name of an argument" % (name,))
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
    elif isinstance(default, (list, tuple)):
        if not default or not all(isinstance(c, str) for c in default):
            raise Mistake("SETTINGS[%r]: a list of choices must be of strings, at least one" % name)
        out.update(kind="choice", default=default[0], choices=list(default))
    else:
        raise Mistake(
            "SETTINGS[%r] must be a bool, a number, a string or a list of strings, not %r"
            % (name, default)
        )
    return out


class Script:
    """A script's module, read afresh, and what it declares; raises what is wrong with it."""

    def __init__(self, folder, key):
        path = os.path.join(folder, key + ".py")
        spec = importlib.util.spec_from_file_location("multi_viewer_script_" + key, path)
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        self.name = getattr(module, "NAME", None)
        if not isinstance(self.name, str) or not self.name.strip():
            raise Mistake('a script needs a NAME, such as NAME = "Moving average"')
        self.process = getattr(module, "process", None)
        if not callable(self.process):
            raise Mistake("a script needs a function process(series, ...)")
        settings = getattr(module, "SETTINGS", {})
        if not isinstance(settings, dict):
            raise Mistake("SETTINGS must be a dict of names and defaults")
        self.settings = [setting(k, v) for k, v in settings.items()]
        try:
            signature = inspect.signature(self.process)
        except (TypeError, ValueError):
            signature = None
        if signature is not None:
            try:
                signature.bind(None, **{s["name"]: None for s in self.settings})
            except TypeError as e:
                raise Mistake("process%s does not fit SETTINGS: %s" % (signature, e)) from None
        # The first paragraph of the docstring, on one line.
        text = (module.__doc__ or "").strip()
        self.description = " ".join(text.split("\n\n")[0].split())

    def arguments(self, given):
        """What process() is called with: what is set, as its default's type, else the default."""
        out = {}
        for s in self.settings:
            value = given.get(s["name"], s["default"])
            if s["kind"] == "bool":
                value = bool(value)
            elif s["kind"] == "int":
                value = int(round(value))
            elif s["kind"] == "float":
                value = float(value)
            elif s["kind"] == "choice" and value not in s["choices"]:
                value = s["default"]
            out[s["name"]] = value
        return out


def describe(folder, scripts):
    """Read every script. The viewer asks this of a process it just started: nothing the
    scripts import is left from before they were changed."""
    found = []
    try:
        files = sorted(os.listdir(folder))
    except FileNotFoundError:
        files = []
    for file in files:
        key, suffix = os.path.splitext(file)
        if suffix.lower() != ".py" or key.startswith(("_", ".")):
            continue
        entry = {"key": key, "name": key}
        try:
            script = scripts[key] = Script(folder, key)
            entry.update(
                name=script.name, description=script.description, settings=script.settings
            )
        except (Exception, SystemExit) as e:
            failed = failure(e)
            entry.update(error=failed["error"], traceback=failed.get("traceback", ""))
        found.append(entry)
    return {"ok": True, "scripts": found}


# --- results ---------------------------------------------------------------------------------


def samples(np, given, what):
    """What a script returned as float64 in one dimension, NaN where a masked array has none."""
    array = np.ma.asarray(given) if isinstance(given, np.ma.MaskedArray) else np.asarray(given)
    if array.dtype.kind == "c":
        raise Mistake("%s are complex: return np.abs(...) or np.real(...) of them" % what)
    if array.dtype.kind == "O":
        # Python's own numbers that are no float, such as a Fraction, and None for no value.
        try:
            array = array.astype(np.float64)
        except (TypeError, ValueError):
            pass
    if array.dtype.kind not in "biuf":
        raise Mistake("%s are not numbers but of the type %s" % (what, array.dtype))
    if array.ndim == 0:
        raise Mistake("%s are a single value: a script returns a time series" % what)
    if array.ndim != 1:
        raise Mistake("%s must have one dimension, not the shape %s" % (what, array.shape))
    if isinstance(array, np.ma.MaskedArray):
        array = array.astype(np.float64).filled(np.nan)
    return np.ascontiguousarray(array, dtype="<f8")


def answer(np, result, n):
    """The reply to a "process" request, for what the script returned for `n` samples."""
    if result is None:
        raise Mistake("process() returned nothing: it returns the values of a time series")
    if not isinstance(result, dict):
        result = {"values": result}
    unknown = [repr(k) for k in result if k not in RESULT_KEYS]
    if unknown:
        raise Mistake(
            "process() returned %s, which is not one of %s"
            % (", ".join(unknown), ", ".join(map(repr, RESULT_KEYS)))
        )
    if result.get("values") is None:
        raise Mistake("process() returned no 'values'")
    values = samples(np, result["values"], "the values")
    reply = {"ok": True}
    for key in ("unit", "time_unit"):
        text = result.get(key)
        if text is None:
            continue
        if not isinstance(text, str):
            raise Mistake("%r must be a string, not %r" % (key, text))
        reply[key] = text
    if result.get("time") is None:
        if "time_unit" in reply:
            raise Mistake("process() returned a 'time_unit' and no 'time'")
        if len(values) != n:
            raise Mistake(
                "process() returned %d values for a series of %d samples: values on another "
                "time need it, as {'values': ..., 'time': ...}" % (len(values), n)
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


def process(np, folder, scripts, header, arrays):
    key = header["script"]
    if key not in scripts:
        # Not read yet by this process, as after the one before was stopped.
        if not os.path.isfile(os.path.join(folder, key + ".py")):
            raise Mistake("there is no script %s.py in %s" % (key, folder))
        scripts[key] = Script(folder, key)
    script = scripts[key]
    values = arrays[0]
    even = header.get("time")
    if even is None:
        time = arrays[1]
    else:
        time = even["start"] + even["step"] * np.arange(len(values), dtype=np.float64)
    series = types.SimpleNamespace(values=values, time=time, **header["series"])
    result = script.process(series, **script.arguments(header.get("settings", {})))
    return answer(np, result, len(values))


# --- the process -----------------------------------------------------------------------------


def main():
    folder = sys.argv[1]
    # The pipes to the viewer are kept from everything else: what a script or a library of C
    # prints goes to stderr, and a script that reads its input finds it empty.
    requests = os.fdopen(os.dup(0), "rb")
    answers = os.fdopen(os.dup(1), "wb")
    os.dup2(2, 1)
    nothing = os.open(os.devnull, os.O_RDONLY)
    os.dup2(nothing, 0)
    os.close(nothing)
    sys.stdout = sys.stderr
    # Last, for the same reason the folder this starts in is not searched at all.
    sys.path.append(folder)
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
    scripts = {}
    while True:
        header, arrays = read_message(requests, np)
        if header is None:
            return
        out = []
        try:
            if header.get("op") == "describe":
                reply = describe(folder, scripts)
            elif header.get("op") == "process":
                reply, out = process(np, folder, scripts, header, arrays)
            else:
                reply = {"ok": False, "error": "unknown request %r" % header.get("op")}
        except (Exception, SystemExit) as e:
            reply = failure(e)
        write_message(answers, reply, out)


main()
