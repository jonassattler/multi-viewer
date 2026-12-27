"""Whether the Standard Tools reckon right, on series whose answer is known: `standard_tools.rs` runs
this with the Python that runs the scripts. What a tool returns is checked by the host itself.

It can be run alone, too: python tests/standard_tools.py
"""

import importlib.util
import pathlib
import re
import sys
import types

import numpy as np

HERE = pathlib.Path(__file__).resolve().parent
SCRIPTS = HERE.parents[2] / "scripts"
NAN = float("nan")


def load(path, name):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def host_without_its_loop():
    """What host.py defines: its last line, which waits for the viewer, is left out."""
    text = (HERE.parent / "src/post/host.py").read_text(encoding="utf-8")
    module = types.ModuleType("host")
    exec(compile(text[: text.rindex("\nmain()")], "host.py", "exec"), module.__dict__)
    return module


host = host_without_its_loop()
# What the viewer tells it: the names that the tools use have to be among these.
names = (HERE.parent / "src/carbon.rs").read_text(encoding="utf-8")
names = names.split("HIGHLIGHT_NAMES: [&str; MARKS] = [")[1].split("];")[0]
host.COLORS = tuple(re.findall('"(.*?)"', names))
sys.modules["multi_viewer"] = types.SimpleNamespace(
    Channel=host.Channel,
    Channels=host.Channels,
    evaluate=lambda text, names: host.Expression(np, str(text), names).value(),
    progress=lambda *_: None,
)


class Series:
    """What a script is given, without a viewer."""

    kind = "series"
    is_number, is_time, groups, left_out = True, False, (), {}
    at = host.Series.at

    def __init__(self, values, time=None, unit="V", name="Signal", time_unit="s", rate=1.0):
        self.values = np.asarray(values)
        if self.values.dtype.kind in "biuf":
            self.values = self.values.astype(float)
        self.time = np.arange(len(self.values)) / rate if time is None else np.asarray(time, float)
        self.unit, self.name, self.time_unit = unit, name, time_unit
        self._viewer = types.SimpleNamespace(np=np)

    x = property(lambda self: self.time)
    y = property(lambda self: self.values)
    x_unit = property(lambda self: self.time_unit)

    def __len__(self):
        return len(self.values)


def chosen(*series, aliases=None, paths=None):
    """Series as a setting that lists some has them, each by its name or under a path of its own."""
    names = paths or [s.name for s in series]
    aliases = aliases or [""] * len(series)
    return host.Chosen("series", list(series), names, aliases, ["/" + name for name in names])


class File:
    """A file, or a group of it."""

    kind = "file"

    def __init__(self, *series):
        self.series = series

    def find(self, pattern):
        like = re.compile(pattern.replace("*", ".*"), re.IGNORECASE)
        return [s for s in self.series if like.search(s.name)]

    def __contains__(self, name):
        return any(s.name == name for s in self.series)

    def __getitem__(self, name):
        return next(s for s in self.series if s.name == name)


def run(key, given, dataset=None, **settings):
    """What a tool makes of something, as the host takes it."""
    kind, name = key.split("/")
    folder = SCRIPTS / kind / "Standard Tools"
    for shared in ("_shared", "_times"):
        sys.modules.pop(shared, None)
    sys.path.insert(0, str(folder))
    try:
        script = load(folder / (name + ".py"), name)
        there = getattr(script, "SETTINGS", {})
        assert set(settings) <= set(there), "%s has no %s" % (key, set(settings) - set(there))
        firsts = {k: v[0] if isinstance(v, list) else v for k, v in there.items()}
        for k, v in settings.items():
            assert not isinstance(there[k], list) or v in there[k], "%s: no %r" % (key, v)
        more = {"dataset": dataset} if key.endswith("/formula") else {}
        for name, first in firsts.items():
            if isinstance(first, host.Channels):
                firsts[name] = chosen(*[given] if isinstance(given, Series) else given.series)
        out = script.process(given, **dict(firsts, **settings), **more)
    finally:
        sys.path.remove(str(folder))
    checked = {
        "timeseries": lambda: host.a_series(np, out, lambda: None if type(given) is File else len(given)),
        "analysis": lambda: host.an_analysis(np, out),
        "highlights": lambda: host.the_highlights(np, out),
        "kpi": lambda: host.the_kpis(np, out),
    }[kind]()
    if kind == "timeseries":
        return out if isinstance(out, dict) else {"values": out}
    if kind == "highlights":
        return checked[0]["highlights"]
    return {name: value for name, value, _ in checked[0]["kpis"]} if kind == "kpi" else out


def same(a, b, within=1e-9):
    np.testing.assert_allclose(np.asarray(a, float), np.asarray(b, float), atol=within, rtol=within)


def wrong(says, key, *given, **settings):
    try:
        run(key, *given, **settings)
    except (ValueError, host.Mistake) as e:
        assert says in str(e), e
    else:
        raise AssertionError("%s took %s" % (key, settings))


def labels(marks):
    return [m.get("label", "") for m in marks if "x" in m]


def sines(*parts, seconds=10, rate=1000, **more):
    t = np.arange(int(seconds * rate)) / rate
    return Series(sum(a * np.sin(2 * np.pi * f * t) for a, f in parts), rate=rate, **more)


# --- highlights ----------------------------------------------------------------------------------


STEPS = Series([0, 0, 5, 7, 6, 0, 0, 9, 0, 0, 0, 5.5, 5.5, 5.5, 5.5, 0], unit="km/h", name="Speed")


def test_beyond_limit():
    limit = "highlights/beyond_limit"
    marks = run(limit, STEPS, limit=4.0)
    assert marks[0] == {"y": 4.0, "label": "Limit 4 km/h"}
    assert [m["x"] for m in marks[1:]] == [[2, 4], [7, 7], [11, 14]]
    assert labels(marks) == ["1", "2", "3"]
    assert marks[1]["note"] == "2 s long, 5 to 7 km/h"
    # What stands beside them, and where: the point is at the value.
    more = {"limit": 4.0, "show_limit": False}
    marks = run(limit, STEPS, label="{highest} {unit}", label_at="highest", **more)
    points = [m for m in marks if "y" in m]
    assert [(m["x"], m["y"], m["label"]) for m in points][:2] == [(3, 7, "7 km/h"), (7, 9, "9 km/h")]
    assert len(marks) == 6 and "label" not in marks[0]
    for at, x in {"start": 2, "middle": 3, "end": 4, "lowest": 2}.items():
        assert run(limit, STEPS, label="here", label_at=at, **more)[1]["x"] == x, at
    assert labels(run(limit, STEPS, label="over {limit}", label_at="nowhere", **more)) == [""] * 3
    # The usual note is beside the usual label only, one of the user's own beside any.
    note = "2 s long, 5 to 7 km/h"
    assert [m.get("note", "") for m in run(limit, STEPS, label_at="end", **more)][:2] == ["", note]
    for how in {"label": "{mean:.0f}"}, {"mark": "point", "label": "x"}, {"label_at": "nowhere"}:
        first = run(limit, STEPS, **how, **more)[0]
        assert not first.get("note"), first
        assert run(limit, STEPS, note="No. {n}", **how, **more)[0]["note"] == "No. 1"
    marks = run(limit, Series([0, 5, 0], unit="/min"), label="{value} {unit}", **more)
    assert labels(marks) == ["5 1/min"]
    marks = run(limit, STEPS, label="{duration:.1f} {time_unit}", at_least=1.0, **more)
    assert labels(marks) == ["2.0 s", "3.0 s"]
    assert labels(run(limit, STEPS, pause=4.0, label="{from}-{to}", **more)) == ["2-7", "11-14"]
    box = run(limit, STEPS, mark="box", **more)[0]
    assert (box["x"], box["y"]) == ([2, 4], [5, 7])
    point = run(limit, STEPS, mark="point", label="{value}", **more)[0]
    assert (point["x"], point["y"], point["label"]) == (3, 7, "7")
    # Bands, whichever of the two limits is the lower one.
    band = {"other_limit": 1.0, "limit": 6.0, "show_limit": False}
    out = run(limit, STEPS, look="outside the band", **band)
    assert [m["x"] for m in out] == [[0, 1], [3, 3], [5, 10], [15, 15]]
    assert len(run(limit, STEPS, look="inside the band", other_limit=1.0, limit=6.0)) == 5
    below = run(limit, STEPS, look="below", label="{value}", **more)
    assert labels(below) == ["0"] * 4
    # Limits that go by the values: the highest is 9.
    assert run(limit, STEPS, limit=50.0, limits_are="% of the range")[0]["y"] == 4.5
    assert run(limit, STEPS, limit=100.0, limits_are="percentiles")[0]["y"] == 9
    wrong("percentile", limit, STEPS, limit=101.0, limits_are="percentiles")
    wrong("{highest}", limit, STEPS, limit=4.0, label="{hihgest}")
    wrong("cannot be filled in", limit, STEPS, limit=4.0, label="{value")
    wrong("cannot be filled in", limit, STEPS, limit=4.0, label="{unit:.1f}")
    # A sample without a value parts two stretches, and a pause joins them.
    holes = Series([5, 5, NAN, 5, 5])
    assert len(run(limit, holes, show_limit=False)) == 2
    joined = run(limit, holes, show_limit=False, pause=3.0, label_at="middle")
    assert joined[0]["x"] == [0, 4] and np.isfinite(joined[1]["y"])
    # Above in one color and below in another, the limits too; or each stretch in its own.
    assert not any("color" in m for m in run(limit, STEPS, limit=4.0))
    sides = {"colors": "above and below"}
    out = run(limit, STEPS, look="outside the band", limit=6.0, other_limit=1.0, **sides)
    assert [(m["y"], m["color"]) for m in out[:2]] == [(1, "Cyan"), (6, "Orange")]
    assert [m["color"] for m in out[2:]] == ["Cyan", "Orange", "Orange", "Cyan"]
    for look, color in {"above": "Orange", "below": "Cyan"}.items():
        out = run(limit, STEPS, look=look, limit=4.0, label="x", label_at="end", **sides)
        assert {m["color"] for m in out} == {color}, look
    inside = run(limit, STEPS, look="inside the band", limit=6.0, other_limit=1.0, **sides)
    assert ["color" in m for m in inside] == [True] * 2 + [False] * 3
    own = run(limit, STEPS, limit=4.0, colors="each its own")
    assert [m.get("color") for m in own] == [None, 1, 2, 3]
    wrong("no values", limit, Series([NAN, NAN]))
    noise = Series(np.tile([0.0, 2.0], 6000))
    wrong("too many", limit, noise)


def test_peaks():
    peaks = "highlights/peaks"
    wave = sines((3, 1), seconds=4, unit="bar")
    marks = run(peaks, wave, count=2)
    assert [round(m["x"], 3) for m in marks] == [0.25, 1.25]
    assert labels(marks) == ["3 bar"] * 2 and marks[0]["note"] == "Peak 1: 3 bar at 0.25 s"
    low = run(peaks, wave, look_for="lowest", mark="line", label="{at:.2f}")
    assert labels(low) == ["0.75", "1.75", "2.75", "3.75"] and "y" not in low[0]
    assert len(run(peaks, wave, apart=1.5, apart_in="units of the x axis")) == 2
    line = types.SimpleNamespace(
        kind="line", x=np.arange(9.0), y=np.array([0, 1, 0, 5, 0, 3, 0, 0, 0.0]), unit="V",
        x_unit="Hz", name="Spectrum",
    )
    assert labels(run(peaks, line, count=2)) == ["3 Hz", "5 Hz"]
    own = run(peaks, line, count=1, label="{at:.0f} Hz: {value} V")
    assert labels(own) == ["3 Hz: 5 V"] and not own[0].get("note")
    assert labels(run(peaks, line, count=1, label="{x} {x_unit}, {y} {unit}")) == ["3 Hz, 5 V"]
    wrong("{at}", peaks, line, label="{z}")
    assert len(run(peaks, line, least_height=30.0)) == 2
    assert [m["color"] for m in run(peaks, line, count=2, colors="each its own")] == [1, 2]
    assert "color" not in run(peaks, line)[0]
    assert run(peaks, Series([1, 2])) == []


def test_extremes():
    extremes = "highlights/extremes"
    assert labels(run(extremes, STEPS)) == ["Max 9 km/h", "Min 0 km/h"]
    marks = run(extremes, STEPS, look_for="highest", label="Peak {value} {unit}", mean=True, median=True)
    assert labels(marks) == ["Peak 9 km/h"] and [m["y"] for m in marks] == [9, 49 / 16, 2.5]
    assert marks[1]["label"] == "Mean 3.062 km/h"
    assert "y" not in run(extremes, STEPS, mark="line")[0]
    assert not any("color" in m for m in marks)
    own = run(extremes, STEPS, colors="each its own", mean=True, median=True)
    assert [m["color"] for m in own] == ["Orange", "Cyan", "Purple", "Green"]
    wrong("no values", extremes, Series([NAN]))


def test_events():
    events = "highlights/events"
    wave = sines((3, 1), seconds=3, unit="m")
    tops = run(events, wave, when="starts to fall", label="{value:.2f} {unit}")
    assert [round(m["x"], 3) for m in tops] == [0.25, 1.25, 2.25]
    assert labels(tops) == ["3.00 m"] * 3
    assert [round(m["x"], 3) for m in run(events, wave, when="starts to rise")] == [0.75, 1.75, 2.75]
    assert len(run(events, wave)) == 6
    # Noise is no turn, unless it is as large as what counts.
    noisy = Series(wave.values + 0.01 * np.sin(np.arange(3000) * 2.0), rate=1000)
    assert len(run(events, noisy, least_change=0.5)) == 6
    # One that is flat begins to fall at its end, and what the series began with is none.
    assert [m["x"] for m in run(events, Series([5, 3, 4, 6, 6, 6, 2, 3]))] == [1, 5, 6]
    gears = Series([1, 1, 2, 2, 2, 3, 1], name="Gear", unit="")
    marks = run(events, gears, when="changes", label="{before} to {value}", mark="line")
    assert labels(marks) == ["1 to 2", "2 to 3", "3 to 1"] and [m["x"] for m in marks] == [2, 5, 6]
    assert len(run(events, gears, when="changes", least_change=1.0)) == 1
    assert len(run(events, gears, when="changes", apart=2.0)) == 2
    up = run(events, STEPS, when="rises above the value", value=4.0, label="{n}: {since_last}")
    assert [m["x"] for m in up] == [2, 7, 11] and labels(up) == ["1: 2", "2: 5", "3: 4"]
    assert [m["x"] for m in run(events, STEPS, when="falls below the value", value=4.0)] == [5, 8, 15]
    assert len(run(events, STEPS, when="crosses the value", value=4.0)) == 6
    for nothing in (Series([]), Series([NAN, NAN]), Series([1.0]), Series([2.0] * 50)):
        assert run(events, nothing) == []
    # Up and down are two kinds, and so is each value it changes to: a gear is its own number.
    colors = lambda marks: [m.get("color") for m in marks]
    assert colors(run(events, wave)) == ["Orange", "Cyan"] * 3
    both = run(events, STEPS, when="crosses the value", value=4.0)
    assert colors(both) == ["Orange", "Cyan"] * 3
    assert colors(run(events, gears, when="changes")) == [2, 3, 1]
    halves = Series([0.5, 1.5, 0.5, 2.5, 1.5])
    assert colors(run(events, halves, when="changes")) == [1, 0, 2, 1]
    # Where only one kind is looked for, or none are to be told apart, the viewer has one for them.
    assert set(colors(run(events, wave, when="starts to fall"))) == {None}
    assert set(colors(run(events, gears, when="changes", colors="one color"))) == {None}
    # Each goes on until the next, and the first gear is there from the start.
    marks = run(events, gears, when="changes", mark="stretch")
    assert [m["x"] for m in marks] == [[0, 2], [2, 5], [5, 6], 6] and colors(marks) == [1, 2, 3, 1]
    assert labels(marks) == ["1", "2", "3", "1"] and not any("y" in m for m in marks)
    down = run(events, wave, when="starts to fall", mark="stretch")
    assert [round(m["x"][1], 3) for m in down] == [1.25, 2.25, 2.999]
    assert [m["x"] for m in run(events, Series([2.0] * 5), when="changes", mark="stretch")] == [[0, 4]]


def test_labels_of_the_prompt():
    """What the AI is shown as labels can be filled in by each tool it is said of."""
    prompt = (HERE.parent / "src/ai/prompt.md").read_text(encoding="utf-8")
    point, stretch = "{at} {x_unit}: {value} {unit}", "{highest} {unit}, {duration} {time_unit}"
    assert point in prompt and stretch in prompt
    assert labels(run("highlights/peaks", STEPS, label=point, count=1)) == ["7 s: 9 km/h"]
    assert labels(run("highlights/extremes", STEPS, label=point))[0] == "7 s: 9 km/h"
    crossed = {"when": "rises above the value", "value": 4.0}
    assert labels(run("highlights/events", STEPS, label=point, **crossed))[0].startswith("2 s: ")
    assert labels(run("highlights/beyond_limit", STEPS, label=stretch, limit=4.0))[0] == "7 km/h, 2 s"


def test_gaps():
    gaps = "highlights/gaps"
    time = np.concatenate((np.arange(10.0), np.arange(40.0, 50.0), np.arange(57.0, 60.0)))
    holes = Series(np.arange(23.0), time)
    marks = run(gaps, holes, label="{duration:.0f} {time_unit}")
    assert [m["x"] for m in marks] == [[9, 40], [49, 57]] and labels(marks) == ["31 s", "8 s"]
    assert labels(run(gaps, holes, at_least=10.0)) == ["Gap"]
    stuck = Series(np.concatenate((np.arange(20.0), np.full(30, 7.0), np.arange(5.0))))
    marks = run(gaps, stuck, look_for="both", label="{which} at {value}")
    assert marks[0]["x"] == [20, 49] and labels(marks) == ["Frozen at 7"]
    assert run(gaps, stuck, look_for="frozen values", frozen_for=40.0) == []
    # Two kinds have two colors, and one has that of the viewer.
    values = np.concatenate((np.full(12, 7.0), np.arange(5.0)))
    two = Series(values, np.concatenate((np.arange(12.0), 60 + np.arange(5.0))))
    assert [m["color"] for m in run(gaps, two, look_for="both")] == ["Cyan", "Orange"]
    for one in {"look_for": "both", "colors": "one color"}, {"look_for": "gaps"}:
        assert not any("color" in m for m in run(gaps, two, **one)), one
    assert run(gaps, Series([NAN])) == []


# --- time series ---------------------------------------------------------------------------------


def test_gaps_in_all():
    tool = "highlights/gaps_in_all"
    # A fast one with a hole, and one ten times as slow, for which that is no gap.
    fast = Series(np.zeros(9), [0, 1, 2, 3, 13, 14, 15, 16, 17], name="Fast")
    slow = Series(np.zeros(4), [0, 10, 20, 30], name="Slow")
    marks = run(tool, File(fast, slow))
    assert marks == [{"x": [3, 13], "label": "Fast: Gap", "note": "10 s in Fast"}], marks
    # What was recorded together has its gaps together, unless each is to have its own.
    more = [Series(np.ones(9), fast.time, name=name) for name in ("A", "B", "C")]
    marks = run(tool, File(fast, *more, slow))
    assert labels(marks) == ["Fast, A, B +1: Gap"], marks
    assert marks[0]["note"] == "10 s in Fast, A, B, C"
    each = run(tool, File(fast, *more, slow), at_once_as_one=False)
    assert labels(each) == ["Fast: Gap", "A: Gap", "B: Gap", "C: Gap"], each
    # A sample without a value is none; and with less than two there is nothing to have a gap.
    holes = Series([1, NAN, NAN, NAN, NAN, NAN, 1, 1, 1, 1, 1], name="Holes")
    assert [m["x"] for m in run(tool, File(holes))] == [[0, 6]]
    assert run(tool, File(Series([]), Series([1.0]), Series([NAN, NAN, 1]))) == []
    assert run(tool, File(fast), at_least=11.0) == run(tool, File(fast), times_the_usual_step=20.0) == []
    # What is no number, instead: those of one kind, or both, a single one at its time.
    inf = float("inf")
    odd = Series([1, NAN, NAN, 1, inf, 1, -inf, -inf], name="Odd")
    alone = File(odd, slow, Series([NAN], name="One"))
    of = lambda what: [(m["x"], m["label"]) for m in run(tool, alone, look_for=what)]
    nan = [([1, 2], "Odd: NaN")]
    endless = [(4, "Odd: Infinite"), ([6, 7], "Odd: Infinite")]
    assert of("NaN") == nan and of("infinite values") == endless
    assert of("NaN and infinite values") == nan + endless
    assert run(tool, alone, look_for="infinite values", at_least=1.0)[0]["x"] == [6, 7]
    # Those of one name in several groups are told apart by these, and only by what differs.
    runs = [Series(fast.values, fast.time + n, name="Fast") for n in (0, 100)]
    for n, one in enumerate(runs, 1):
        one.groups = ["All", "run_%d" % n, "Engine"]
    marks = labels(run(tool, File(*runs, slow)))
    assert marks == ["run_1 › Engine › Fast: Gap", "run_2 › Engine › Fast: Gap"], marks
    # Neither times nor texts are looked at, and only what is asked for is.
    time = Series(fast.values, fast.time, name="Time")
    time.is_time = True
    text = Series(fast.values, fast.time, name="Text")
    text.is_number = False
    assert run(tool, File(time, text, slow)) == []
    assert run(tool, File(fast, slow), called="Slow") == []
    wrong("no series of numbers is called", tool, File(time, text))
    # Too many of them are no help: it says where most of them are.
    many = Series(np.zeros(16000), np.arange(16000) + 100 * (np.arange(16000) // 3), name="Many")
    wrong("most are in Many", tool, File(fast, many))


def test_moving_window():
    window = "timeseries/moving_window"
    some = np.random.default_rng(1).normal(100, 5, 300)
    some[[7, 8, 150]] = NAN
    series = Series(some, rate=10)
    reckon = {"mean": np.nanmean, "median": np.nanmedian, "standard deviation": np.nanstd,
              "highest": np.nanmax, "lowest": np.nanmin,
              "RMS": lambda v: np.sqrt(np.nanmean(v**2))}
    for take, of in reckon.items():
        for length in (1, 2, 5, 40, 1000):
            out = run(window, series, take=take, window=float(length))["values"]
            n = min(length, 300)
            right = [some[max(i - (n - 1) // 2, 0) : i + n // 2 + 1] for i in range(300)]
            right = [of(r) if np.isfinite(r).any() else NAN for r in right]
            same(out, right, 1e-6)
    # In time: half a second is five samples, and those a quarter of it away.
    timed = run(window, series, window=0.4, window_in="unit of the time")["values"]
    same(timed, run(window, series, window=5.0)["values"], 1e-9)
    cut = run(window, Series(np.arange(10.0)), window=5.0, ends="cut")["values"]
    same(cut, [NAN, NAN, 2, 3, 4, 5, 6, 7, NAN, NAN])
    timed = {"window": 4.0, "window_in": "unit of the time"}
    same(run(window, Series(np.arange(10.0)), ends="cut", **timed)["values"], cut)
    assert len(run(window, Series([]))["values"]) == 0
    wrong("longer than 0", window, series, window=0.0)


def test_frequency_filter():
    key = "timeseries/frequency_filter"
    both = sines((2, 5), (1, 100), seconds=4)
    slow, fast = sines((2, 5), seconds=4).values, sines((1, 100), seconds=4).values
    band = {"frequency": 150.0, "other_frequency": 60.0}
    # At the ends it has only one side to go by.
    for kind, more, left in (("low pass", {"frequency": 25.0}, slow), ("band stop", band, slow),
                             ("high pass", {"frequency": 25.0}, fast), ("band pass", band, fast)):
        same(run(key, both, **more, **{"filter": kind})["values"][500:-500], left[500:-500], 0.06)
    # What is at the frequency itself is half of what it was, and nothing is moved.
    half = run(key, sines((1, 20), seconds=4), frequency=20.0)["values"]
    same(half[500:-500], sines((0.5, 20), seconds=4).values[500:-500], 1e-3)
    # A ramp and an offset go through a low pass as they are, up to both ends.
    ramp = Series(5 + 0.1 * np.arange(500), rate=100)
    same(run(key, ramp)["values"], ramp.values, 1e-4)
    holes = Series(np.where(np.arange(4000) % 700 == 3, NAN, both.values), rate=1000)
    out = run(key, holes, frequency=25.0)["values"]
    assert (np.isnan(out) == np.isnan(holes.values)).all()
    there = np.isfinite(out) & (np.abs(np.arange(4000) - 2000) < 1500)
    same(out[there], slow[there], 0.05)
    wrong("half the rate, which is 500 Hz", key, both, frequency=500.0)
    wrong("a band", key, both, frequency=5.0, **{"filter": "band pass"})


def test_clean():
    clean = "timeseries/clean"
    rng = np.random.default_rng(2)
    right = np.sin(np.arange(2000) / 100)
    dirty = right + rng.normal(0, 0.01, 2000)
    noisy = dirty.copy()
    dirty[[100, 700, 701, 1500]] += [4, -3, -3, 9]
    out = run(clean, Series(dirty))["values"]
    same(out, right, 0.08)
    assert (out != noisy).sum() < 10, "hardly anything else is touched"
    gaps = run(clean, Series(dirty), instead="a gap")["values"]
    assert np.isnan(gaps[[100, 700, 701, 1500]]).all() and np.isnan(gaps).sum() < 10
    held = run(clean, Series(dirty), instead="the limit")["values"]
    same(held, right, 0.4)
    # Steps, and whole numbers that go up and down by one, are no outliers; one on a flat line is.
    steps = np.repeat([0.0, 5.0, 2.0], 50)
    same(run(clean, Series(steps))["values"], steps)
    counts = 70 + np.round(np.sin(np.arange(500) / 9) + rng.normal(0, 0.4, 500))
    same(run(clean, Series(counts))["values"], counts)
    flat = np.full(100, 5.0)
    flat[40] = 25
    same(run(clean, Series(flat))["values"], np.full(100, 5.0))
    limits = {"take_out": "beyond the limits", "lower": 0.0, "upper": 3.0}
    some = Series([1, 5, 3, NAN, -2, 0])
    same(run(clean, some, instead="the limit", **limits)["values"], [1, 3, 3, NAN, 0, 0])
    same(run(clean, some, instead="a gap", **limits)["values"], [1, NAN, 3, NAN, NAN, 0])
    same(run(clean, some, **limits)["values"], [1, 2, 3, NAN, 1, 0])
    same(run(clean, some, fill_gaps=True, **limits)["values"], [1, 2, 3, 2, 1, 0])
    same(run(clean, some, instead="the value before", **limits)["values"], [1, 1, 3, NAN, 3, 0])
    same(run(clean, some, take_out="nothing", fill_gaps=True)["values"], [1, 5, 3, 0.5, -2, 0])
    same(run(clean, some, instead="a gap", fill_gaps=True, **limits)["values"], [1, NAN, 3, 2, NAN, 0])
    wrong("above the upper", clean, some, take_out="both", lower=2.0, upper=1.0)
    assert np.isnan(run(clean, Series([NAN] * 5))["values"]).all()


def test_resample():
    key = "timeseries/resample"
    some = Series([0, 10, 20, 0], [0, 1, 2, 3])
    out = run(key, some, rate=2.0)
    same(out["time"], np.arange(7) / 2)
    same(out["values"], [0, 5, 10, 15, 20, 10, 0])
    same(run(key, some, rate=2.0, take="previous")["values"], [0, 0, 10, 10, 20, 20, 0])
    day = Series(np.arange(3601.0), unit="W")
    out = run(key, day, every=600.0, take="mean")
    same(out["values"][:6], np.arange(6) * 600 + 299.5)
    same(out["time"][:2], [300, 900])
    same(run(key, day, every=600.0, take="highest")["values"][:2], [599, 1199])
    same(run(key, day, every=600.0, take="lowest")["values"][:2], [0, 600])
    gap = run(key, Series([1, 2, 3], [0, 1, 9]), every=3.0, take="mean")["values"]
    same(gap, [1.5, NAN, NAN, 3])
    wrong("above 0", key, some, rate=0.0)
    wrong("lower rate", key, some, rate=1e12)


def test_derivative_and_integral():
    slope, area = "timeseries/derivative", "timeseries/integral"
    t = np.arange(500) / 100
    fall = Series(5 * t**2, rate=100, unit="m")
    out = run(slope, fall)
    same(out["values"][1:-1], 10 * t[1:-1], 1e-6)
    assert out["unit"] == "m/s"
    twice = run(slope, fall, order=2)
    same(twice["values"][5:-5], np.full(490, 10), 1e-6)
    assert twice["unit"] == "m/s/s"
    noisy = Series(fall.values + np.random.default_rng(3).normal(0, 0.01, 500), rate=100, unit="m")
    same(run(slope, noisy, smooth_over=0.5)["values"][30:-30], 10 * t[30:-30], 0.2)
    hourly = run(slope, Series([0, 1, 2], [0, 60, 120], unit="Cel"), per="hour")
    same(hourly["values"], [60, 60, 60])
    assert hourly["unit"] == "Cel/h"
    assert run(slope, Series([1, 2], unit=""))["unit"] is None
    wrong("cannot be told", slope, Series([1, 2], time_unit="1"), per="hour")
    wrong("two samples", slope, Series([1.0]))
    power = Series([2, 2, -4, -4], [0, 1800, 1800, 3600], unit="kW")
    out = run(area, power, time_in="hour")
    same(out["values"], [0, 1, 1, -1])
    assert out["unit"] == "kW.h"
    same(run(area, power, of="only positive", time_in="hour")["values"][-1], 1)
    same(run(area, power, of="only negative", time_in="hour")["values"][-1], -2)
    same(run(area, power, of="their size", time_in="hour", start=1.0)["values"][-1], 4)
    assert run(area, Series([1, 1], unit="m/s"))["unit"] == "m"
    same(run(area, Series([1, 3, 2]), remove_mean=True)["values"][-1], 0.5)
    assert len(run(area, Series([]))["values"]) == 0


def test_formula():
    key = "timeseries/formula"
    x = Series([1, 2, -3, 4], name="x1", unit="1/min")
    file = File(x, Series([10, 20], [0, 3], name="Torque", unit="N.m"), Series([0, 1], name="Speed A"),
                Series([0, 1], name="Speed B"))

    def of(formula):
        return run(key, x, file, formula=formula)["values"]

    same(of("x * 2 + 1"), [3, 5, -5, 9])
    same(of("x * [Torque] / 10"), [1, 8 / 3, -5, 8])
    same(of("sqrt(x**2 + [torq*]**2)")[0], np.hypot(1, 10))
    same(of("where(x > 0 and x < 4, x, 0)"), [1, 2, 0, 0])
    same(of("where(not (x > 0) or x == 4, 1, 0)"), [0, 0, 1, 1])
    same(of("1 < x <= 4"), [0, 1, 0, 1])
    same(of("max(x, 2)"), [2, 2, 2, 4])
    same(of("x - max(x)"), [-3, -2, -7, 0])
    same(of("x - first(x) + t"), [0, 2, -2, 6])
    same(of("clip(-x, -2, 2)"), [-1, -2, 2, -2])
    same(of("mean(x)"), [1] * 4)
    same(of("sqrt(x)"), [1, np.sqrt(2), NAN, 2])
    same(of("[Torque] - [Torque]"), [0] * 4)
    same(of("sin(pi / 2) + log(e)"), [2] * 4)
    assert run(key, x, file, formula="x", unit="kW")["unit"] == "kW"
    assert run(key, x, file)["unit"] == "1"
    for formula, says in {
        "x +": "is no formula",
        "Torque * x": "written as [Torque]",
        "[Nothing] * x": "no series is called Nothing",
        "[Speed] * x": "Speed A, Speed B",
        "open('/etc/passwd')": "no function here",
        "x.__class__": "no place in a formula",
        "(lambda: 1)()": "no place in a formula",
        "__import__('os')": "no function here",
        "[y for y in x]": "no series is called",
        "sqrt()": "not given what it needs",
        "'a' * 3": "no place in a formula",
    }.items():
        wrong(says, key, x, file, formula=formula)


# --- analyses ------------------------------------------------------------------------------------


def test_hdf5_extract_compound():
    key = "timeseries/hdf5_extract_compound"
    inner = np.dtype([("c", "<f8"), ("d", "<i2", (2, 3)), ("name", "S8")])
    some = np.zeros(5, dtype=[("a", inner), ("on", bool)])
    some["a"]["c"], some["on"] = np.arange(5) / 4, [1, 0, 1, 1, 0]
    some["a"]["d"][:, 1, 2] = [5, 4, 3, 2, 1]
    series = Series(some)
    same(run(key, series, path='["a", "c"]')["values"], np.arange(5) / 4)
    for path in ("a.d.1.2", "a, d, 1, 2", "[a, d, 1, 2]", '"a", "d", 1, 2'):
        same(run(key, series, path=path)["values"], [5, 4, 3, 2, 1])
    dotted = Series(np.array([(1.5,), (2.5,)], dtype=[("a.b", [("c", "<f4")])]))
    for path in ('["a.b", "c"]', "a.b, c"):
        same(run(key, dotted, path=path)["values"], [1.5, 2.5])
    same(run(key, series, path="on")["values"], [1, 0, 1, 1, 0])
    wrong("There are: a.c (float64), a.d (int16[2][3]), a.name (text), on (bool)", key, series)
    wrong("a.name is a text, and no number", key, series, path="a.name")
    wrong("add a number from 0 to 2", key, series, path="a.d.1")
    turned = Series([1 + 2j, 3 - 4j])
    for name in ("r", "real"):
        same(run(key, turned, path=name)["values"], [1, 3])
    for name in ("i", "imag"):
        same(run(key, turned, path=name)["values"], [2, -4])


def test_expression():
    key = "timeseries/expression"
    speed = Series([1.0, 2, 3, 4], name="Speed")
    torque = Series([10.0, 20, NAN, 40], name="Torque")
    some = chosen(speed, torque, aliases=["", "m"], paths=["Engine/Speed", "Engine/Torque"])
    # By its number, its alias, its name with the groups and without, and with all of them.
    for of in ("series[1]", 'series["m"]', "m", 'series["Engine/Torque"]', "series['Torque']",
               'series["/Engine/Torque"]', "series[-1]", "(np.sum(series, axis=0) - series[0])"):
        out = run(key, File(speed), series=some, expression="series[0] * %s" % of)
        same(out["values"], [10, 40, NAN, 160])
        same(out["time"], speed.time)
    out = run(key, speed, series=some, expression="np.where(\n  m > 15 and t < 3, m, 0)", unit=" kW ")
    same(out["values"], [0, 20, 0, 0])
    assert out["unit"] == "kW"
    # Without a unit it is said that there is none, unless it is of what has none anyway.
    assert run(key, speed, series=some)["unit"] == "1"
    assert run(key, File(speed), series=some)["unit"] is None
    same(run(key, speed, series=some, expression="np.nanmax(m)")["values"], [40] * 4)
    wrong("complex numbers: take np.abs", key, speed, series=some, expression="1j * m")
    wrong("gives 3 values for 4 points in time", key, speed, series=some, expression="np.diff(m)")
    wrong("an array of 2 by 4 values", key, speed, series=some, expression="np.array(series)")
    wrong("choose at least one series", key, speed, series=chosen())
    # Two of the same name in two groups.
    other = Series([5.0, 6, 7, 8], name="Speed")
    both = chosen(speed, other, paths=["Front/Speed", "Rear/Speed"])
    same(run(key, speed, series=both, expression='series["Rear/Speed"]')["values"], other.values)
    wrong("'Speed' can be [0] Front/Speed and [1] Rear/Speed: use the number", key, speed,
          series=both, expression='series["Speed"]')
    wrong("no series here is called 'Middle': there are [0] Front/Speed, [1] Rear/Speed", key, speed,
          series=both, expression='series["Middle"]')
    wrong("there is no series [2]", key, speed, series=both, expression="series[2]")
    # What is no number can be compared, and a field of a compound be taken.
    state = Series(np.array(["idle", "drive", None, "drive"], dtype=object), name="State")
    pair = np.zeros(4, dtype=[("a", [("b", "<f4")]), ("n", "<i4")])
    pair["a"]["b"] = [4, 3, 2, 1]
    odd = chosen(speed, state, Series(pair, name="Pair"), aliases=["v", "state", "p"])
    same(run(key, speed, series=odd, expression='np.where(state == "drive", v, np.nan)')["values"],
         [NAN, 2, NAN, 4])
    same(run(key, speed, series=odd, expression='p["a"]["b"] + v')["values"], [5] * 4)
    wrong("this gives no numbers", key, speed, series=odd, expression="state")
    wrong('p["c"]'.replace('"', "'"), key, speed, series=odd, expression='p["c"]')


def test_series_of_other_times():
    key = "timeseries/expression"
    a = Series([0.0, 10, 20, 30], [0, 1, 2, 3], name="a")
    b = Series([1.0, 3, 5], [1, 2, 4], name="b")
    two = {"series": chosen(a, b), "expression": "series[0] + series[1]"}
    wrong("[0] a has 4 samples from 0 to 3, and [1] b has 3 samples from 1 to 4", key, a, **two)
    ways = {
        "shared points only": ([1, 2], [11, 23]),
        "interpolate": ([0, 1, 2, 3], [NAN, 11, 23, 34]),
        "previous value": ([0, 1, 2, 3], [NAN, 11, 23, 33]),
        "nearest value": ([0, 1, 2, 3], [NAN, 11, 23, 33]),
        "interpolate at all points": ([0, 1, 2, 3, 4], [NAN, 11, 23, 34, NAN]),
    }
    for times, (time, values) in ways.items():
        out = run(key, a, times=times, **two)
        same(out["time"], time)
        same(out["values"], values)
    for of in ("1", "b", "-1"):
        out = run(key, a, times="interpolate", times_of=of, **two)
        same(out["time"], [1, 2, 4])
        same(out["values"], [11, 23, NAN])
    # Clocks that are a little apart, and those that differ by a rounding alone.
    c = Series([1.0, 2, 3, 4], [0.02, 1.01, 2.4, 2.98], name="c")
    near = {"series": chosen(a, c), "expression": "series[0] + series[1]"}
    wrong("different times", key, a, tolerance=0.01, **near)
    out = run(key, a, times="shared points only", tolerance=0.05, **near)
    same(out["time"], [0, 1, 3])
    same(out["values"], [1, 12, 34])
    d = Series(a.values, a.time + 1e-10, name="d")
    same(run(key, a, series=chosen(a, d), expression="series[1]")["time"], a.time)
    out = run(key, a, series=chosen(a, d, b), times="interpolate at all points")
    assert len(out["time"]) == 5
    far = {"series": chosen(a, Series([1.0], [99], name="f"))}
    wrong("no point in time in common", key, a, times="shared points only", **far)
    ms = {"series": chosen(a, Series([1.0], [99], name="f", time_unit="ms"))}
    wrong("[0] a is over s and [1] f over ms", key, a, times="interpolate", **ms)
    word = {"series": chosen(a, Series(np.array(["x", "y"], dtype=object), [0, 2], name="w")),
            "expression": 'np.where(series[1] == "x", series[0], -1)'}
    wrong("w: there is nothing between two texts", key, a, times="interpolate", **word)
    same(run(key, a, times="previous value", **word)["values"], [0, 10, -1, -1])


def test_an_expression_runs_nothing_but_numbers():
    key = "timeseries/expression"
    given = Series([1.0, 2, 3])
    for text, says in {
        "": "the expression is empty",
        "series[0] +": "this is no expression",
        "np.load('/etc/passwd')": "np.load cannot be used in an expression",
        "np.lib.format.open_memmap('x')": "np.lib.format.open_memmap cannot be used",
        "np.fromfile('x')": "np.fromfile cannot be used",
        "series[0].tofile('x')": "cannot be in an expression",
        "series[0].dump('x')": "cannot be in an expression",
        "series[0].__class__": "cannot be in an expression",
        "series.together('same')": "cannot be in an expression",
        "series._chosen": "cannot be in an expression",
        "np.__loader__": "np.__loader__ cannot be used",
        "np.sum.__self__": "np.sum.__self__ cannot be used",
        "np.sum(series[0], out=series[0])": "cannot be in an expression",
        "np.sum(*[series[0]])": "cannot be in an expression",
        "np.sum(**{})": "cannot be in an expression",
        "__import__('os')": "__import__ is no function here",
        "open('x')": "open is no function here",
        "(lambda: 1)()": "cannot be in an expression",
        "[x for x in series]": "cannot be in an expression",
        "f'{series}'": "cannot be in an expression",
        "'a' * 10 ** 9": "cannot be in an expression",
        "1 if t[0] else 2": "write np.where",
        "sqrt(series[0])": "sqrt is no function here: it is np.sqrt",
        "speed * 2": "speed is not known: there are series[0] and so on, t, and np for numpy",
        "np": "np is not a value",
        "np.squrt(t)": "is it np.sqrt",
        "t + np.zeros(2)": "t + np.zeros(2): operands could not be broadcast",
    }.items():
        wrong(says, key, given, expression=text)
    # As large as it gets, it is a number at once.
    assert np.isnan(run(key, given, expression="9 ** 9 ** 9 ** 9")["values"]).all()
    for text, value in {
        "max(t, 1)": [1, 1, 2],
        "abs(-series[0])": [1, 2, 3],
        "max(series[0]) - len(t)": [0, 0, 0],
        "not series[0] > 2": [1, 1, 0],
        "~(series[0] > 2) | (t == 2)": [1, 1, 1],
        "1 < series[0] <= 2": [0, 1, 0],
        "series[0].astype('int') % 2 == 0": [0, 1, 0],
        "np.maximum.accumulate(-series[0])": [-1, -1, -1],
        "series[0][::-1]": [3, 2, 1],
        "np.linalg.norm([series[0], t], axis=0) ** 2": [1, 5, 13],
        "np.abs(np.fft.fft(series[0]))[0]": [6, 6, 6],
        "np.interp(t, [0, 2], [0, 1])": [0, 0.5, 1],
        "np.polyval(np.polyfit(t, series[0], 1), t)": [1, 2, 3],
        "0": [0, 0, 0],
    }.items():
        same(run(key, given, expression=text)["values"], value)


def test_expression_over_another():
    key = "analysis/expression"
    speed = Series([3.0, 1, 2, NAN], name="Speed", unit="m/s")
    force = Series([1.0, 2, 3, 4], name="Force", unit="N")
    two = {"series": chosen(speed, force, aliases=["v", "f"])}
    out = run(key, speed, **two)
    same(out["x"], speed.time)
    assert (out["x_label"], out["x_unit"], out["label"], out["unit"]) == ("Time", "s", "series[0]", None)
    out = run(key, File(speed), x="v", y="v * f", show="points", x_unit="m/s", unit="W", **two)
    same(out["y"], [3, 2, 6, NAN])
    assert (out["x_label"], out["x_unit"], out["label"], out["unit"]) == ("v", "m/s", "v * f", "W")
    assert host.an_analysis(np, out)[0]["shape"] == "points"
    tone = {"series": chosen(sines((2, 50), rate=1000)), "x": "np.fft.rfftfreq(len(t), t[1] - t[0])",
            "y": "np.abs(np.fft.rfft(series[0])) * 2 / len(t)", "x_unit": "Hz"}
    out = run(key, speed, **tone)
    top = np.argmax(out["y"])
    same([out["x"][top], out["y"][top]], [50, 2], 1e-6)
    same(run(key, speed, y="2.5", **two)["y"], [2.5] * 4)
    wrong("x gives 4 values and y 3", key, speed, y="np.diff(f)", **two)
    wrong("y gives complex numbers", key, speed, y="np.fft.fft(f)", **two)
    wrong("y gives an array of 2 by 4 values", key, speed, y="np.array(series)", **two)


def test_spectrum():
    key = "analysis/spectrum"
    tones = sines((3, 50), (1, 120), unit="m/s2")
    out = run(key, tones)
    at = {f: out["y"][np.argmin(np.abs(out["x"] - f))] for f in (50, 120, 200)}
    same([at[50], at[120], at[200]], [3, 1, 0], 1e-6)
    assert (out["x_unit"], out["unit"], out["label"]) == ("Hz", "m/s2", "Amplitude")
    out = run(key, tones, show="decibels", highest_frequency=130.0)
    same(out["x"][-1], 130)
    assert out["y"].max() == 0 and out["unit"] == "dB"
    same(out["y"][np.argmin(np.abs(out["x"] - 120))], 20 * np.log10(1 / 3), 1e-6)
    # The density of noise comes to its variance.
    noise = Series(np.random.default_rng(4).normal(0, 2, 100_000), rate=1000)
    out = run(key, noise, show="power density", segment=1.0)
    same(np.sum(out["y"]) * out["x"][1], 4, 0.1)
    assert out["unit"] == "V2/Hz" and len(out["x"]) == 501
    smooth = run(key, noise, smooth="1/3 octave")["y"]
    assert np.std(smooth[5000:]) < 0.1 * np.std(run(key, noise)["y"][5000:])
    wrong("two samples", key, Series([1.0]))


def test_spectrogram():
    key = "analysis/spectrogram"
    t = np.arange(4000) / 1000
    turns = Series(np.where(t < 2, np.sin(2 * np.pi * 50 * t), np.sin(2 * np.pi * 200 * t)), rate=1000)
    out = run(key, turns, segment=0.2, in_decibels=False)
    loudest = out["y"][np.argmax(out["z"], axis=0)]
    same([loudest[2], loudest[-3]], [50, 200], 1e-9)
    out = run(key, turns, segment=0.2, highest_frequency=100.0)
    same(out["y"][-1], 100)
    assert out["z"].shape[0] == len(out["y"]) and out["z"].max() == 0
    wrong("below 100", key, turns, overlap=100.0)


def test_histogram():
    key = "analysis/histogram"
    some = Series([1, 1, 2, 7, NAN], [0, 1, 2, 5, 10], unit="bar")
    out = run(key, some, bin_width=5.0)
    same(out["edges"], [0, 5, 10])
    same(out["counts"], [3, 1])
    same(run(key, some, bin_width=5.0, show="share")["counts"], [75, 25])
    same(run(key, some, bin_width=5.0, show="time")["counts"], [5, 5])
    out = run(key, some, bin_width=5.0, show="share", summed_up=True)
    same(out["counts"], [75, 100])
    assert out["label"] == "Share up to here"
    assert len(run(key, some, bins=7)["counts"]) == 7
    # One that is at the edge of a bin is in the one it begins.
    same(run(key, Series([0.3, 0.6, 0.9]), bin_width=0.3)["counts"].sum(), 3)
    assert run(key, Series([4.0, 4.0]))["counts"].sum() == 2
    wrong("at least one", key, some, bins=0)
    wrong("not more than", key, some, bin_width=1e-9)


def test_over_another():
    key = "analysis/over_another"
    speed = Series(np.repeat([100, 250, 380], 10), unit="1/min", name="Speed")
    torque = Series(np.repeat([5.0, 7.0, 9.0], 10) + np.tile([-1, 1], 15), unit="N.m", name="Torque")
    line = run(key, torque, over=speed)
    same(line["x"], speed.values)
    out = run(key, torque, over=speed, show="mean of each bin", bin_width=100.0)
    same(out["x"], [150, 250, 350])
    same(out["y"], [5, 7, 9])
    assert out["label"] == "Mean Torque" and out["unit"] == "N.m"
    out = run(key, torque, over=speed, show="heat map of time", bin_width=100.0, own_bin_width=5.0)
    same(np.nansum(out["z"]), 29)
    assert out["unit"] == "s" and out["z"].shape == (len(out["y"]), len(out["x"]))
    out = run(key, torque, over=speed, show="heat map of samples", bins=4)
    assert np.nansum(out["z"]) == 30 and out["z"].shape == (4, 4) and out["unit"] is None
    apart = Series([1, 2], [500, 501])
    wrong("at the same time", key, torque, over=apart, show="mean of each bin")


def test_correlation():
    key = "analysis/correlation"
    rng = np.random.default_rng(5)
    walk = np.convolve(rng.normal(size=3000), np.ones(20) / 20, "same")
    first = Series(walk[300:2700], rate=10)
    for by in (40, 0, -25):
        later = Series(3 - 2 * walk[300 - by : 2700 - by], rate=10, name="Later")
        out = run(key, first, other=later)
        at = np.argmin(out["y"])
        same([out["x"][at], out["y"][at]], [by / 10, -1], 1e-6)
        assert out["alias"] == "Later later by %.4g s" % (by / 10)
    # Not recorded at the same times, nor as often.
    later = Series(walk[260:2660:3], np.arange(800) * 0.3 + 0.01, name="Later")
    out = run(key, first, other=later, longest_shift=10.0)
    same(out["x"][np.argmax(out["y"])], 4, 0.11)
    same(out["x"][-1], 10, 0.1)
    assert np.isnan(run(key, first, other=Series(np.ones(2400), rate=10))["y"]).all()
    wrong("not recorded at the same time", key, first, other=Series([1, 2, 3], [900, 901, 902]))


# --- key figures ---------------------------------------------------------------------------------


def test_statistics():
    key = "kpi/statistics"
    out = run(key, STEPS)
    assert list(out) == ["Minimum", "Maximum", "Mean", "Standard deviation", "RMS"]
    same([out["Maximum"], out["Mean"]], [9, 49 / 16])
    wanted = "p95; median, range,sum first last change max_at duration samples integral"
    out = run(key, STEPS, figures=wanted)
    same(out["95 % percentile"], np.percentile(STEPS.values, 95))
    assert [out[k] for k in ("Median", "Range", "Sum", "Time of maximum", "Duration", "Samples")] == [
        2.5, 9, 49, 7, 15, 16
    ]
    same(out["Integral"], 49)
    empty = run(key, Series([NAN]), figures="mean, p5, samples")
    assert empty == {"Mean": None, "5 % percentile": None, "Samples": 0}
    wrong("there are min, max", key, STEPS, figures="average")
    wrong("no figure is chosen", key, STEPS, figures=" ")


def test_overviews():
    clock = Series([0, 1, 2], name="Time")
    clock.is_time = True
    file = File(STEPS, Series([1, 2, 3], name="Brake"), clock)
    out = run("kpi/group_overview", file)
    assert out["Duration"] == 15 and list(out) == ["Duration", "Mean Speed", "Mean Brake"]
    assert run("kpi/file_overview", file, called="*speed*", figures="max") == {"Maximum Speed": 9}
    wrong("no series of numbers", "kpi/file_overview", file, called="nothing")


def test_beyond_limit_in_numbers():
    key = "kpi/beyond_limit"
    out = run(key, STEPS, limit=4.0)
    assert out == {"Time above 4": 8, "Share above 4": 100 * 8 / 15, "Times above 4": 3,
                   "Longest above 4": 4}
    out = run(key, STEPS, limit=4.0, at_least=1.0)
    assert out["Times above 4"] == 2 and out["Time above 4"] == 7
    out = run(key, STEPS, look="outside the band", limit=6.0, other_limit=1.0)
    assert out["Times outside 1 to 6"] == 4
    assert run(key, STEPS, limit=100.0)["Longest above 100"] is None
    # What was not recorded does not count.
    holes = Series([5, 5, 5, 5, 5, 5], [0, 1, 2, 100, 101, 102])
    assert run(key, holes)["Time above 1"] == 4
    assert run(key, holes, longest_gap=200.0)["Time above 1"] == 102


def test_time_in_zones():
    key = "kpi/time_in_zones"
    out = run(key, STEPS, limits="4, 6")
    assert out == {"Below 4": 7, "4 to 6": 5, "From 6": 3}
    assert run(key, STEPS, limits="4; 6", show="visits")["From 6 (visits)"] == 2
    same(sum(run(key, STEPS, limits="4", show="share").values()), 100)
    wrong("numbers with commas", key, STEPS, limits="low, high")


def test_comparison():
    key = "kpi/comparison"
    a, b = Series([1, 2, 3, 4]), Series([1, 4, 3, 4], name="Other")
    out = run(key, a, other=b)
    same(list(out.values())[:4], [-0.5, 0.5, 1, 2])
    same(run(key, a, other=a)["Correlation"], 1)
    assert run(key, a, other=Series(np.ones(4)))["Correlation"] is None
    assert run(key, a, other=Series([1.0], [99]))["Mean difference"] is None
    wrong("one unit first", key, a, other=Series([1, 2], unit="mV"))


# --- all of them ---------------------------------------------------------------------------------


def test_what_folders_share_is_the_same():
    """Each folder has a _shared.py of its own, so that it is whole without the others, and so with
    what came later: a _shared.py that is there already is never written over."""
    texts = {}
    for path in SCRIPTS.glob("*/Standard Tools/_[a-z]*.py"):
        for part in re.split(r"\n\n\n", path.read_text(encoding="utf-8")):
            name = re.match(r"(?:def|class) (\w+)", part)
            if name:
                texts.setdefault(name[1], set()).add(part.strip())
    assert len(texts) > 15
    assert not [name for name, there in texts.items() if len(there) > 1]


def test_none_changes_what_it_is_given():
    """The host hands out the samples it keeps for the next run."""
    for path in sorted(SCRIPTS.glob("*/Standard Tools/[a-z]*.py")):
        kind, name = path.parts[-3], path.stem
        given = Series(np.concatenate((np.sin(np.arange(200.0)), [NAN, 9])), unit="V")
        other = Series(np.cos(np.arange(202.0)), name="Other")
        given.values.setflags(write=False)
        given.time.setflags(write=False)
        settings = {"over": other} if name == "over_another" else {}
        if name in ("comparison", "correlation"):
            settings = {"other": other}
        if name == "hdf5_extract_compound":
            given, settings = Series(given.values + 1j), {"path": "r"}
            given.values.setflags(write=False)
        text = path.read_text(encoding="utf-8")
        of_many = re.search(r'^INPUT = "(series, )?(group|file)', text, re.MULTILINE)
        run("%s/%s" % (kind, name), File(given) if of_many else given, File(given), **settings)



def test_the_guide_says_what_can_be_in_an_expression():
    guide = (SCRIPTS / "EXPRESSIONS.md").read_text(encoding="utf-8")
    examples, listed = guide.split("What there is:")
    # Every function is in its table, and nothing else is.
    called = set(re.findall(r"`np\.([a-z0-9_.]+)`", listed))
    assert called == host.OF_NUMPY | host.NUMPY_VALUES, called ^ (host.OF_NUMPY | host.NUMPY_VALUES)
    of_an_array = next(line for line in listed.splitlines() if line.startswith("| Of an array"))
    methods = set(re.findall(r"`([a-z]+)`", of_an_array.split("methods")[1]))
    assert methods == host.METHODS, methods ^ host.METHODS
    assert set(re.findall(r"`a\.([A-Za-z]+)`", of_an_array)) == host.OF_ARRAYS
    without = next(line for line in listed.splitlines() if line.startswith("| Without"))
    assert set(re.findall(r"`([a-z]+)`", without)) == set(host.BARE)

    # And its examples are worked out as they are written there.
    t = np.arange(100.0) / 10
    record = np.zeros(100, dtype=[("errors", [("count", "<i4")])])
    names = {
        "speed": t * 3,
        "torque": t + 1,
        "gear": np.round(t),
        "ax": t,
        "ay": -t,
        "flow": t,
        "Oil temp": t,
        "Engine/Water": t,
        "state": np.array(["Drive", None] * 50, dtype=object),
        "status": record,
        "z": t + 1j,
    }
    written = re.findall(r"^\| (`.+`) \| ", examples, re.MULTILINE)
    written = [text for cell in written for text in re.findall(r"`([^`]+)`", cell)]
    prose = ["np.diff(speed, prepend=speed[0])", "np.abs(np.fft.rfft(series[0]))"]
    prose += ["np.fft.rfftfreq(len(t), t[1] - t[0])"]
    assert all(text in examples for text in prose) and len(written) > 14, written
    for text in written + prose + ['series[0].astype("int") & 4']:
        numbers = "series[1:]" in text or "(series," in text
        over = {k: v for k, v in names.items() if v.dtype.kind == "f"} if numbers else names
        all_of_it = [Series(v, time=t) for v in over.values()]
        both = chosen(*all_of_it, aliases=list(over), paths=list(over)).together()
        value = np.asarray(host.Expression(np, text, both.variables()).value())
        assert value.size >= 1 and value.dtype.kind in "bif", (text, value.dtype)


if __name__ == "__main__":
    failed = 0
    for name, test in list(globals().items()):
        if name.startswith("test_"):
            try:
                test()
                print("ok  ", name)
            except Exception:
                import traceback

                failed += 1
                print("FAIL", name)
                traceback.print_exc()
    sys.exit(failed > 0)
