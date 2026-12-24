"""Python for the AI of multi-viewer, in a process that ends with what it was started for:

  code   runs what the AI wrote, with the series it asked for
  tool   calls one of the user's own tools
  tools  says what those are, without running them

What it is to do comes as a line of JSON on stdin. The viewer keeps the other end of that open for as
long as it waits: nothing of this goes on without it.
"""

import ast
import json
import os
import sys
import threading
import traceback

TYPES = {
    "str": "string",
    "int": "integer",
    "float": "number",
    "bool": "boolean",
    "list": "array",
    "tuple": "array",
    "dict": "object",
}


def asked():
    line = b""
    while not line.endswith(b"\n"):
        more = os.read(0, 1 << 16)
        if not more:
            sys.exit(1)
        line += more
    # What runs here reads nothing from the viewer.
    kept, nothing = os.dup(0), os.open(os.devnull, os.O_RDONLY)
    os.dup2(nothing, 0)
    os.close(nothing)
    threading.Thread(target=watch, args=(kept,), daemon=True).start()
    return json.loads(line.decode("utf-8"))


def watch(kept):
    while os.read(kept, 1):
        pass
    # With what it started: they are a group of their own.
    if hasattr(os, "killpg") and os.getpgrp() == os.getpid():
        os.killpg(0, 9)
    os._exit(1)


def failed(e):
    """What went wrong, from where the code of the AI or the user begins to where it ends."""
    at = e.__traceback__
    while at is not None and is_here(at):
        at = at.tb_next
    last, tb = at, at
    while tb is not None:
        last, tb = (last if is_here(tb) else tb), tb.tb_next
    if last is not None:
        last.tb_next = None
    sys.stdout.flush()
    traceback.print_exception(type(e), e, at)
    sys.stderr.flush()


def is_here(tb):
    return tb.tb_frame.f_code.co_filename == __file__


# --- what the AI wrote -----------------------------------------------------------------------------


class Series:
    """A series of the viewer: its samples are read when they are looked at."""

    def __init__(self, given):
        self._files = given.pop("files")
        self.__dict__.update(given)

    def _read(self, what):
        import numpy as np

        values = np.load(self._files[what])
        self.__dict__[what] = values
        return values

    def __getattr__(self, name):
        if name in ("time", "values"):
            return self._read(name)
        raise AttributeError("a series has no %s: it has %s" % (name, ", ".join(self._has())))

    def __getitem__(self, name):
        # What is looked up in a file by its name is looked up in the series itself as well.
        if name in (self.id, self.name, self.alias):
            return self
        if name in ("time", "values"):
            return getattr(self, name)
        raise TypeError("%r is one series: take .values or .time of it" % self)

    def _has(self):
        return ["time", "values"] + [n for n in self.__dict__ if n[:1] != "_"]

    def __len__(self):
        return len(self.values)

    def __repr__(self):
        return "<series %s: %s>" % (self.id, self.name)


class AllSeries(dict):
    """Series by their ids, by their names, or first by the id or the name of their file."""

    def __missing__(self, name):
        name = str(name)
        named = [s for s in self.values() if name in (s.name, s.alias)]
        if len(named) == 1:
            return named[0]
        if named:
            ids = " or ".join('series["%s"]' % s.id for s in named)
            raise KeyError("%s is the name of several. Take %s" % (name, ids))
        inside = [s for s in self.values() if name in (s.id.split(":")[0], s.file)]
        if inside:
            return AllSeries((s.id, s) for s in inside)
        there = ["%s (%s)" % (s.id, s.name) for s in self.values()]
        more = ["and %d more" % (len(there) - 40)] if len(there) > 40 else []
        there = ", ".join(there[:40] + more) or "none"
        raise KeyError("%s is not among those given in \"series\": %s" % (name, there))


def run_code(given):
    path = given["file"]
    with open(path, encoding="utf-8") as f:
        text = f.read()
    main = type(sys)("__main__")
    names = main.__dict__
    names["__file__"] = path
    names["series"] = AllSeries((s["id"], Series(s)) for s in given["series"])
    try:
        import numpy

        names["np"] = names["numpy"] = numpy
    except ImportError:
        pass
    sys.modules["__main__"] = main
    sys.path[0:1] = [os.getcwd()]
    sys.argv = [path]
    tree = compile(text, path, "exec", ast.PyCF_ONLY_AST, dont_inherit=True)
    # What is written last is shown, as in a notebook.
    last = tree.body.pop() if tree.body and isinstance(tree.body[-1], ast.Expr) else None
    exec(compile(tree, path, "exec", dont_inherit=True), names)
    if last is not None:
        value = eval(compile(ast.Expression(last.value), path, "eval", dont_inherit=True), names)
        if value is not None:
            print(repr(value))


# --- the tools of the user ---------------------------------------------------------------------------


def plain(value):
    """What JSON has no word for: numbers and arrays of numpy, and whatever else as a text."""
    for as_plain in ("tolist", "isoformat"):
        if hasattr(value, as_plain):
            return getattr(value, as_plain)()
    return sorted(value, key=str) if isinstance(value, (set, frozenset)) else str(value)


def run_tool(given):
    # What it prints is no part of what it returns.
    out = os.dup(1)
    os.dup2(2, 1)
    import importlib.util

    path = given["file"]
    sys.path[0:1] = [os.path.dirname(path)]
    name = os.path.splitext(os.path.basename(path))[0]
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    value = module.run(**given["input"])
    text = value if isinstance(value, str) else json.dumps(value, default=plain, ensure_ascii=False)
    sys.stdout.flush()
    with open(out, "w", encoding="utf-8") as f:
        f.write(text)


def schema_of(hint, default):
    """What an argument takes, by what is written after its colon, or else by its default."""
    if isinstance(hint, ast.Constant) and isinstance(hint.value, str):
        hint = ast.parse(hint.value, mode="eval").body
    if isinstance(hint, ast.BinOp) and isinstance(hint.op, ast.BitOr):
        both = [side for side in (hint.left, hint.right) if not is_none(side)]
        return schema_of(both[0], default) if len(both) == 1 else {}
    if isinstance(hint, ast.Subscript):
        outer, inner = name_of(hint.value), hint.slice
        inner = getattr(inner, "value", inner) if type(inner).__name__ == "Index" else inner
        if outer == "Optional":
            return schema_of(inner, default)
        if outer == "Literal":
            of = inner.elts if isinstance(inner, ast.Tuple) else [inner]
            return {"enum": [ast.literal_eval(one) for one in of]}
        if outer in ("list", "List", "Sequence") and not isinstance(inner, ast.Tuple):
            return {"type": "array", "items": schema_of(inner, None)}
        return {"type": TYPES[outer.lower()]} if outer.lower() in TYPES else {}
    called = name_of(hint)
    if called is None and default is not None:
        called = type(default).__name__
    return {"type": TYPES[called.lower()]} if called and called.lower() in TYPES else {}


def is_none(node):
    return isinstance(node, ast.Constant) and node.value is None


def name_of(node):
    return getattr(node, "id", None) or getattr(node, "attr", None)


def told(path):
    """What a file says of the tool in it."""
    with open(path, "rb") as f:
        tree = ast.parse(f.read(), path)
    name, run = os.path.splitext(os.path.basename(path))[0], None
    for node in tree.body:
        if isinstance(node, ast.Assign) and any(name_of(t) == "NAME" for t in node.targets):
            name = str(ast.literal_eval(node.value))
        elif isinstance(node, ast.FunctionDef) and node.name == "run":
            run = node
    if run is None:
        raise ValueError("it has no function run()")
    args = run.args
    if getattr(args, "posonlyargs", None):
        raise ValueError("run() can only take arguments by their names")
    late = args.args[len(args.args) - len(args.defaults) :]
    defaults = dict(zip((a.arg for a in late), args.defaults))
    defaults.update((a.arg, d) for a, d in zip(args.kwonlyargs, args.kw_defaults) if d is not None)
    fields, needed = {}, []
    for arg in args.args + args.kwonlyargs:
        default = None
        if arg.arg in defaults:
            try:
                default = ast.literal_eval(defaults[arg.arg])
            except ValueError:
                pass
        else:
            needed.append(arg.arg)
        fields[arg.arg] = schema_of(arg.annotation, default)
        if default is not None:
            fields[arg.arg]["description"] = "%s unless given" % json.dumps(default, default=str)
    about = ast.get_docstring(tree) or ast.get_docstring(run) or ""
    return {"name": name, "about": about, "fields": fields, "needed": needed}


def list_tools(given):
    folder, found = given["folder"], []
    for file in sorted(os.listdir(folder)):
        if not file.lower().endswith(".py") or file[:1] in "_.":
            continue
        path = os.path.join(folder, file)
        try:
            found.append(dict(told(path), file=path))
        except (SyntaxError, ValueError, OSError) as e:
            found.append({"file": path, "wrong": "%s: %s" % (type(e).__name__, e)})
    print(json.dumps(found))


if __name__ == "__main__":
    __file__ = "<string>"
    does = {"code": run_code, "tool": run_tool, "tools": list_tools}[sys.argv[1]]
    given = asked()
    try:
        does(given)
        sys.stdout.flush()
    except Exception as e:
        failed(e)
        sys.exit(1)
