"""HDF5 fixtures written by h5py, with what h5py reads back from them. The Rust tests read
the same files and compare.

Run from the repository root:  tools/.venv/bin/python -I tools/gen_hdf5_fixtures.py
"""

import json
import os
import subprocess
import sys
from pathlib import Path

import h5py
import numpy as np

OUT = Path(__file__).resolve().parent.parent / "testdata" / "generated" / "hdf5"
rng = np.random.default_rng(11)


def plain(v):
    """A JSON-safe value: NaN and infinities as text, bytes as text, complex as a pair."""
    if isinstance(v, bytes):
        return v.decode("utf-8", "replace")
    if isinstance(v, (np.void,)):
        return bytes(v).hex()
    if isinstance(v, (complex, np.complexfloating)):
        return [float(v.real), float(v.imag)]
    if isinstance(v, np.longdouble):
        v = float(v)
    if hasattr(v, "item"):
        v = v.item()
    if isinstance(v, float) and not np.isfinite(v):
        return str(v)
    return v


def series(f):
    """Every dataset with one value for each step, by path, as h5py reads it."""
    out = {}

    def visit(group, path, above):
        if group.id in above:
            return
        for name in group:
            # What a soft link points to is listed where it is.
            if not isinstance(group.get(name, getlink=True), h5py.HardLink):
                continue
            item = group[name]
            here = f"{path}/{name}"
            if isinstance(item, h5py.Group):
                visit(item, here, above + [group.id])
                continue
            shape = item.shape
            if not shape or (len(shape) > 1 and sum(n != 1 for n in shape) != 1):
                continue
            try:
                t = item.dtype
            except TypeError:  # integers of a width numpy has none of
                v = np.empty(shape, "i8")
                item.id.read(h5py.h5s.ALL, h5py.h5s.ALL, v, h5py.h5t.NATIVE_INT64)
                out[here] = {"type": "integer", "values": v.tolist()}
                continue
            if t.names and t.names != ("r", "i"):
                continue
            if t.subdtype or h5py.check_ref_dtype(t) or h5py.check_vlen_dtype(t) not in (None, str, bytes):
                continue
            out[here] = {"type": str(t), "values": [plain(v) for v in item[()].reshape(-1)]}

    visit(f, "", [])
    return out


def write(name, fill, **kwargs):
    path = OUT / f"{name}.h5"
    with h5py.File(path, "w", **kwargs) as f:
        fill(f)
    with h5py.File(path, "r") as f:
        back = series(f)
    (OUT / f"{name}.json").write_text(json.dumps(back, ensure_ascii=False) + "\n")
    print(path.name, path.stat().st_size, "bytes", len(back), "series")


def runs(f):
    """Groups of runs: where the time and the units are looked for."""
    f.attrs["Operator"] = "tester"
    f.attrs["gains"] = np.array([0.1, 0.5], dtype="f4")
    f["TIME"] = np.arange(50) * 0.1
    f["TIME"].attrs["UNITS"] = "s"
    for run in (1, 2, 10):
        g = f.create_group(f"run_{run}")
        g.attrs["Weather"] = "dry"
        t = g.create_dataset("Time", data=np.arange(20.0) * 5)
        t.attrs["Unit"] = "ms"
        for i in (1, 2, 10):
            d = g.create_dataset(f"speed_{i}", data=rng.normal(size=20).astype("f4"))
            d.attrs["unit"] = "km/h"
            d.attrs["Description"] = f"wheel {i}"
            d.attrs["limits"] = np.array([0, 300], dtype="i2")
        # Found in the group above, as the group itself has none.
        engine = g.create_group("Engine")
        engine["temperature"] = rng.normal(size=20)
        engine["temperature"].attrs["UNITS"] = np.array([b"\xb0C"])  # Latin-1
        # As long as the time at the root, and that only.
        engine["slow"] = rng.normal(size=50)
        # As long as none.
        engine["odd"] = rng.normal(size=7)
    g = f.create_group("shapes")
    g["column"] = np.arange(20.0).reshape(20, 1)
    g["row"] = np.arange(20.0).reshape(1, 20)
    g["column"].attrs["Unit"] = "V"
    g["time"] = (np.arange(20.0) * 0.01).reshape(1, 20)
    g["grid"] = np.zeros((4, 5))
    g["cube"] = np.zeros((4, 5, 2))
    g["single"] = 3.0
    g["table"] = np.zeros(20, dtype=[("time", "f8"), ("speed", "f4")])
    g.create_dataset("pairs", shape=(20,), dtype=np.dtype(("f4", (2,))))
    # Called Time, but text; and named like one, but a temperature.
    g = f.create_group("misleading")
    g["Time"] = np.array([b"12:00"] * 9)
    g["T"] = np.arange(9.0) + 293
    g["value"] = np.arange(9.0)
    g = f.create_group("guess")
    g["timestamp_ms"] = np.arange(11) * 10
    g["value"] = np.arange(11.0)
    # Called Time, but how long each took; of the size of a date, too.
    g = f.create_group("constant")
    g["time"] = np.full(13, 1_000_000_000, dtype="u4")
    g["value"] = np.arange(13.0)
    f.create_group("nothing/in/here")


def types(f):
    n = 40
    for t in ("f2", "f4", "f8", ">f2", ">f4", ">f8", "i1", "i2", "i4", "i8", "u1", "u2", "u4", "u8",
              ">i2", ">i4", ">i8", ">u2", ">u4", ">u8"):
        v = np.arange(n) - (0 if "u" in t else 20)
        if "f" in t:
            v = v * 0.1
        f[t.replace(">", "be_")] = v.astype(t)
    f["f2_edges"] = np.array([0, -0.0, 6e-8, 6.1e-5, 65504, np.inf, -np.inf, np.nan, 1], dtype="f2")
    f["i8_edges"] = np.array([-(2**63), 2**63 - 1, 2**53 + 1], dtype="i8")
    f["u8_edges"] = np.array([0, 2**64 - 1, 2**53 + 1], dtype="u8")
    f["longdouble"] = np.array([0, 1, -1.5, 1e300, 1e-300, np.inf, np.nan, np.pi], dtype="longdouble")
    f["bool"] = np.arange(n) % 3 == 0
    gear = h5py.enum_dtype({"P": -1, "N": 0, "D": 4}, basetype="i2")
    f["enum"] = np.array([-1, 0, 4, 4, 0] * 8, dtype=gear)
    f["vlen_text"] = np.array(["a", "", "größer"] * 5, dtype=h5py.string_dtype())
    f["fixed_text"] = np.array([b"ab", b"c", b""] * 5)
    f["complex64"] = (np.arange(n) * (1 + 2j)).astype("c8")
    f["complex128"] = np.arange(n) * (1 - 0.5j)
    f["opaque"] = np.arange(n).astype("V8")
    f["reference"] = np.array([f.ref] * 3, dtype=h5py.ref_dtype)
    f["ragged"] = np.array([np.arange(i) for i in range(4)], dtype=h5py.vlen_dtype("i4"))
    # 12 of 16 bits, and 3 bytes.
    for name, size, precision, offset, sign in (("bits12", 2, 12, 2, 1), ("bits24", 3, 24, 0, 0)):
        t = h5py.h5t.STD_I32LE.copy()
        t.set_precision(precision)
        t.set_offset(offset)
        t.set_size(size)
        t.set_sign(h5py.h5t.SGN_2 if sign else h5py.h5t.SGN_NONE)
        space = h5py.h5s.create_simple((n,))
        d = h5py.h5d.create(f.id, name.encode(), t, space)
        v = (np.arange(n) * 50 - (1000 if sign else 0)).astype("i4")
        d.write(h5py.h5s.ALL, h5py.h5s.ALL, v, h5py.h5t.NATIVE_INT32)


def storage(f):
    v = np.cumsum(rng.normal(size=1000))
    f["contiguous"] = v
    f.create_dataset("chunked", data=v, chunks=(64,))
    f.create_dataset("unlimited", data=v, chunks=(64,), maxshape=(None,))
    f.create_dataset("gzip", data=v, chunks=(64,), compression="gzip")
    f.create_dataset("gzip_shuffle", data=v, chunks=(300,), compression="gzip", shuffle=True)
    f.create_dataset("one_chunk", data=v, chunks=(1000,), compression="gzip")
    f.create_dataset("lzf", data=v, chunks=(64,), compression="lzf", fletcher32=True)
    f.create_dataset("scaled", data=np.arange(1000), chunks=(100,), scaleoffset=0)
    f.create_dataset("column", data=v.reshape(-1, 1), chunks=(64, 1), compression="gzip")
    f.create_dataset("row", data=v.reshape(1, -1), chunks=(1, 64), compression="gzip")
    f.create_dataset("empty", data=np.zeros(0))
    f.create_dataset("grown", shape=(0,), chunks=(64,), maxshape=(None,), dtype="f4")
    # Never written, or only in part: what is missing reads as the fill value.
    f.create_dataset("unwritten", shape=(100,), dtype="f4", fillvalue=7)
    part = f.create_dataset("partly", shape=(300,), dtype="i4", chunks=(50,), fillvalue=-1)
    part[100:150] = np.arange(50)
    plist = h5py.h5p.create(h5py.h5p.DATASET_CREATE)
    plist.set_layout(h5py.h5d.COMPACT)
    h5py.h5d.create(f.id, b"compact", h5py.h5t.IEEE_F64LE, h5py.h5s.create_simple((20,)), plist).write(
        h5py.h5s.ALL, h5py.h5s.ALL, np.arange(20.0)
    )


def unreadable(f):
    """What the reader cannot read, and must say so of."""
    n = 20
    f["Time"] = np.arange(n) * 0.5
    f["fine"] = np.arange(n) * 2.0
    layout = h5py.VirtualLayout((n,), "f8")
    layout[:] = h5py.VirtualSource(f["fine"])
    f.create_virtual_dataset("virtual", layout)
    f.create_dataset("szip", data=np.arange(n), chunks=(n,), compression="szip")
    f.create_dataset(
        "external", shape=(n,), dtype="f8", external=[("elsewhere.bin", 0, h5py.h5f.UNLIMITED)]
    )


def links(f):
    a = f.create_group("a")
    a["Time"] = np.arange(10.0)
    a["y"] = np.arange(10.0) * 2
    a["same"] = a["y"]
    a["soft"] = h5py.SoftLink("/a/y")
    a["to_nothing"] = h5py.SoftLink("/nope")
    a["elsewhere"] = h5py.ExternalLink("other.h5", "/x")
    a["up"] = h5py.SoftLink("/")
    a["root"] = f["/"]
    a["self"] = a
    b = f.create_group("b")
    b["back"] = a
    b["soft_back"] = h5py.SoftLink("/a")
    b["z"] = np.arange(10.0)


def dates(f):
    n = 10
    day = 86400.0
    g = f.create_group("epoch")
    g["time"] = 1.7e9 + np.arange(n) * 0.5
    g["time"].attrs["units"] = "s"
    g["x"] = np.arange(n)
    g = f.create_group("nanoseconds")
    g["time"] = 1_700_000_100_000_000_000 + np.arange(n) * 1_000_001
    g["x"] = np.arange(n)
    g = f.create_group("climate")
    g["time"] = np.arange(n) / 24 + 19675.0  # 2023-11-14, as are the others
    g["time"].attrs["units"] = "days since 1970-01-01 00:00:00"
    g["x"] = np.arange(n)
    g = f.create_group("relative")
    g["time"] = np.arange(n) * 1.0
    g["time"].attrs["units"] = "min"
    g["x"] = np.arange(n)
    assert 19675 * day < 1.7e9


def left_open():
    """A file whose writer stopped without closing it."""
    path = OUT / "left_open.h5"
    code = (
        "import h5py, numpy, os\n"
        f"f = h5py.File({str(path)!r}, 'w', libver='latest')\n"
        "f['x'] = numpy.arange(10.0)\n"
        "f.flush()\n"
        "os._exit(0)\n"
    )
    subprocess.run([sys.executable, "-I", "-c", code], check=True)
    print(path.name, path.stat().st_size, "bytes")


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    os.chdir(OUT)
    write("runs", runs)
    write("runs_latest", runs, libver="latest")
    write("types", types)
    write("storage", storage)
    write("storage_v114", storage, libver=("earliest", "v114"))
    write("user_block", lambda f: f.create_dataset("x", data=np.arange(5.0)), userblock_size=1024)
    write("links", links)
    write("dates", dates)
    with h5py.File(OUT / "unreadable.h5", "w") as f:
        unreadable(f)
    # Compressed in the layout HDF5 2.0 brought.
    with h5py.File(OUT / "newest.h5", "w", libver="latest") as f:
        f.create_dataset("x", data=np.arange(100.0), chunks=(50,), compression="gzip")
        f["plain"] = np.arange(100.0)
    left_open()


if __name__ == "__main__":
    main()
