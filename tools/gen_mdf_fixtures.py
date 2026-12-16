"""MDF fixtures written by asammdf (and python-can's MF4 writer for bus logging), with what
asammdf reads back from them. The Rust tests read the same files and must agree.

Run from the repository root:  tools/.venv/bin/python tools/gen_mdf_fixtures.py

For each fixture NAME, testdata/generated/mdf/ gets NAME.mf4 (or .mdf) and NAME.json:
  {"version": ..., "groups": [{"acq_name", "comment", "channels": [
      {"name", "unit", "comment", "master" (name of its master), "len",
       "raw": [...], "phys": [...], "invalid": [indices] , "dtype", "is_master"}]}]}
Values: numbers, strings (decoded text), bytes as hex, NaN as null.

The `check_external` function compares any MDF file in testdata/external/ the same way; the
Rust side calls it through `--dump PATH` to get asammdf's view of a file on demand.
"""

import json
import math
import os
from datetime import datetime, timedelta, timezone
import sys
from pathlib import Path

import numpy as np

# asammdf writes the login name into MDF 3 files, as their author: not that of this machine.
os.environ["LOGNAME"] = "Jonas Sattler"
from asammdf import MDF, Signal
from asammdf.blocks import v4_constants as v4c

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "testdata" / "generated" / "mdf"
rng = np.random.default_rng(42)


def plain(v):
    if isinstance(v, (bytes, bytearray, np.bytes_)):
        return {"hex": bytes(v).hex()}
    if isinstance(v, np.ndarray):
        if v.dtype.kind in "SV":
            return {"hex": v.tobytes().hex()}
        return [plain(x) for x in v.tolist()] if v.ndim else plain(v.item())
    if isinstance(v, np.generic):
        v = v.item()
    if isinstance(v, float) and (math.isnan(v) or math.isinf(v)):
        return None if math.isnan(v) else ("inf" if v > 0 else "-inf")
    if isinstance(v, (bytes, bytearray)):
        return {"hex": bytes(v).hex()}
    if isinstance(v, (list, tuple)):
        return [plain(x) for x in v]
    return v


def column(samples):
    """Samples as a JSON list; byte rows (uint8 2-D) as hex strings."""
    if samples.dtype.names:
        return None  # structures are compared member by member
    if samples.dtype.kind == "u" and samples.ndim == 2 and samples.dtype.itemsize == 1:
        return [{"hex": row.tobytes().hex()} for row in samples]
    if samples.dtype.kind == "S":
        return [{"hex": bytes(x).hex()} for x in samples.tolist()]
    if samples.dtype.kind == "O":
        return [plain(x) for x in samples.tolist()]
    if samples.dtype.kind == "U":
        return samples.tolist()
    return [plain(x) for x in samples.tolist()]


def dump(path: Path) -> dict:
    """asammdf's view of a file: every channel of every group, raw and physical."""
    mdf = MDF(str(path), process_bus_logging=False)
    start = mdf.header.start_time
    if start.tzinfo is not None:
        epoch = datetime(1970, 1, 1, tzinfo=timezone.utc)
        start_ns = (start - epoch) // timedelta(microseconds=1) * 1000
    else:
        start_ns = None
    out = {"version": mdf.version, "start_time": start.isoformat(), "start_time_ns": start_ns, "groups": []}
    for gi, group in enumerate(mdf.groups):
        cg = group.channel_group
        g = {
            "acq_name": getattr(cg, "acq_name", "") or "",
            "comment": getattr(cg, "comment", "") or "",
            "cycles": int(cg.cycles_nr),
            "channels": [],
        }
        master_index = mdf.masters_db.get(gi)
        for ci, ch in enumerate(group.channels):
            entry = {"name": ch.name, "index": ci, "unit": getattr(ch, "unit", "") or "",
                     "comment": getattr(ch, "comment", "") or "",
                     "is_master": ci == master_index}
            try:
                raw = mdf.get(group=gi, index=ci, raw=True, ignore_invalidation_bits=True)
                phys = mdf.get(group=gi, index=ci, raw=False, ignore_invalidation_bits=True)
            except Exception as e:  # noqa: BLE001
                entry["error"] = f"{type(e).__name__}: {e}"
                g["channels"].append(entry)
                continue
            # The Signal's unit: for MDF 3 it comes from the conversion block.
            entry["unit"] = raw.unit or ""
            entry["len"] = int(len(raw.samples))
            entry["dtype"] = str(raw.samples.dtype)
            entry["shape"] = list(raw.samples.shape[1:])
            if raw.samples.dtype.names and len(raw.samples.dtype.names) == 1:
                # A channel array: asammdf reads the whole array from the parent record.
                entry["array"] = [plain(x) for x in raw.samples[raw.samples.dtype.names[0]].tolist()]
            elif raw.samples.ndim == 1 or raw.samples.dtype.kind == "u" and raw.samples.ndim == 2:
                entry["raw"] = column(raw.samples)
                entry["phys"] = column(phys.samples)
            elif raw.samples.dtype.kind in "biuf":
                entry["raw"] = [plain(x) for x in raw.samples.tolist()]
            elif raw.samples.dtype.names and len(raw.samples.dtype.names) == 1:
                # A channel array: asammdf reads the whole array from the parent record.
                entry["array"] = [plain(x) for x in raw.samples[raw.samples.dtype.names[0]].tolist()]
            if raw.invalidation_bits is not None:
                bits = np.asarray(raw.invalidation_bits)
                entry["invalid"] = [int(i) for i in np.flatnonzero(bits)]
            if master_index is not None and ci != master_index:
                entry["master"] = group.channels[master_index].name
                entry["time"] = [plain(x) for x in raw.timestamps.tolist()]
            g["channels"].append(entry)
        out["groups"].append(g)
    mdf.close()
    return out


def save(name: str, mdf: MDF, suffix: str = ".mf4", **kwargs):
    path = OUT / f"{name}{suffix}"
    mdf.save(str(path), overwrite=True, **kwargs)
    mdf.close()
    write_expectation(name, path)


def write_expectation(name, path):
    info = dump(path)
    info["file"] = path.name
    (OUT / f"{name}.json").write_text(json.dumps(info, ensure_ascii=False) + "\n")
    print(f"{path.name}: {sum(len(g['channels']) for g in info['groups'])} channels in {len(info['groups'])} groups")


def numeric_signals(n=500, dt=0.01, offset=0.0):
    t = offset + np.arange(n) * dt
    sigs = []
    for dtype in ["u1", "i1", "<u2", "<i2", ">u2", ">i2", "<u4", "<i4", ">u4", ">i4", "<u8", "<i8", "<f4", "<f8", ">f4", ">f8"]:
        dt_ = np.dtype(dtype)
        if dt_.kind == "f":
            vals = (rng.normal(0, 1000, n)).astype(dt_)
        else:
            info = np.iinfo(dt_)
            vals = rng.integers(info.min, info.max, n, dtype=dt_.newbyteorder("=")).astype(dt_)
            vals[0] = info.min
            vals[1] = info.max
        sigs.append(Signal(vals, t, name=f"sig_{dtype.replace('<', 'le_').replace('>', 'be_')}", unit="V",
                           comment=f"a {dt_} channel"))
    return sigs


def fixtures_v4(version: str):
    tag = version.replace(".", "")
    mdf = MDF(version=version)
    mdf.append(numeric_signals(), comment="numbers", acq_name="Numbers")
    t2 = np.arange(77) * 0.13 + 1.5
    mdf.append([Signal(np.sin(t2), t2, name="slow", unit="km/h", comment="slower group")], acq_name="Slow")
    save(f"v{tag}_numeric", mdf)

    # Conversions of every kind.
    n = 200
    t = np.arange(n) * 0.005
    raw_i = (np.arange(n) % 20).astype("<i4")
    convs = [
        ("linear", {"a": 0.5, "b": -3.0}),
        ("rational", {"P1": 0.0, "P2": 2.0, "P3": 1.0, "P4": 0.0, "P5": 0.0, "P6": 4.0}),
        ("rational_full", {"P1": 1.0, "P2": -2.0, "P3": 3.0, "P4": 0.5, "P5": 1.0, "P6": 7.0}),
        ("algebraic", {"formula": "X * 2 + sin(X) - 1"}),
        ("tab_interp", {"raw_0": 0, "phys_0": 10.0, "raw_1": 10, "phys_1": 20.0, "raw_2": 15, "phys_2": -5.0, "interpolation": True}),
        ("tab_nearest", {"raw_0": 0, "phys_0": 10.0, "raw_1": 10, "phys_1": 20.0, "raw_2": 15, "phys_2": -5.0}),
        ("rtab", {"lower_0": 0, "upper_0": 4, "phys_0": 1.5, "lower_1": 5, "upper_1": 9, "phys_1": 2.5,
                  "lower_2": 15, "upper_2": 18, "phys_2": 3.5, "default": -1.0}),
        ("value_to_text", {"val_0": 0, "text_0": "zero", "val_1": 1, "text_1": "one", "val_2": 7, "text_2": "seven",
                           "default_addr": "other"}),
        ("range_to_text", {"lower_0": 0, "upper_0": 4, "text_0": "low", "lower_1": 5, "upper_1": 12, "text_1": "mid",
                           "default_addr": "high"}),
        ("value_to_text_partial", {"val_0": 3, "text_0": "three", "default_addr": {"a": 10.0, "b": 1.0}}),
    ]
    sigs = [Signal(raw_i, t, name=f"conv_{name}", unit="u", conversion=c) for name, c in convs]
    raw_f = (np.arange(n) * 0.25 - 10).astype("<f8")
    sigs.append(Signal(raw_f, t, name="conv_rtab_float", conversion={
        "lower_0": -10.0, "upper_0": 0.0, "phys_0": -1.0, "lower_1": 0.0, "upper_1": 5.0, "phys_1": 1.0, "default": 0.0}))
    mdf = MDF(version=version)
    mdf.append(sigs, acq_name="Conversions")
    save(f"v{tag}_conversions", mdf)

    # Text and bytes, fixed and variable length; invalidation bits.
    n = 60
    t = np.arange(n) * 0.1
    fixed = np.array([f"txt{i:03d}".encode() for i in range(n)], dtype="S6")
    # asammdf writes every string channel as VLSD; fixed-length strings come from our own writer.
    var = np.array([(("x" * (i % 7)) + f"ä{i}").encode("utf-8") for i in range(n)])
    latin = np.array([f"°{i}é".encode("latin-1") for i in range(n)])
    utf16 = np.array([f"Ω{i}x".encode("utf-16-le") for i in range(n)])
    fixed_bytes = np.resize(np.arange(n * 4, dtype="u1"), (n, 4))
    inval = np.zeros(n, dtype=bool)
    inval[::7] = True
    mdf = MDF(version=version)
    mdf.append([
        Signal(fixed, t, name="short_text", encoding="latin-1"),
        Signal(var, t, name="vlsd_text", encoding="utf-8"),
        Signal(latin, t, name="vlsd_latin1", encoding="latin-1"),
        Signal(utf16, t, name="vlsd_utf16", encoding="utf-16-le"),
        Signal(fixed_bytes, t, name="fixed_bytes"),
        Signal(np.arange(n, dtype="<f8"), t, name="with_invalid", invalidation_bits=inval),
    ], acq_name="TextAndBytes")
    save(f"v{tag}_text_bytes", mdf)

    # Arrays (CA blocks) and structures (compositions).
    n = 40
    t = np.arange(n) * 0.02
    arr = np.rec.fromarrays([np.arange(n * 6, dtype="<f8").reshape(n, 2, 3)], dtype=[("matrix", "<f8", (2, 3))])
    struct = np.zeros(n, dtype=[("a", "<u2"), ("b", "<f4"), ("c", "u1")])
    struct["a"] = np.arange(n)
    struct["b"] = np.arange(n) * 1.5
    struct["c"] = np.arange(n) % 3
    mdf = MDF(version=version)
    mdf.append([Signal(arr, t, name="matrix"), Signal(struct, t, name="record")], acq_name="Arrays")
    save(f"v{tag}_arrays_structs", mdf)

    # Compression (DZ blocks are new in 4.10).
    for level, label in [(1, "deflate"), (2, "transposed")]:
        if version == "4.00":
            continue
        mdf = MDF(version=version)
        mdf.append(numeric_signals(n=1000), acq_name="Compressed")
        save(f"v{tag}_{label}", mdf, compression=level)


def fixtures_v430():
    """zstd and lz4 data blocks (zip types 2-5), which asammdf writes from MDF 4.30 on."""
    for level, label in [(3, "zstd"), (4, "transposed_zstd"), (5, "lz4"), (6, "transposed_lz4")]:
        mdf = MDF(version="4.30")
        mdf.append(numeric_signals(n=300), acq_name="Compressed")
        save(f"v430_{label}", mdf, compression=level)


def fixtures_v3(version: str):
    tag = version.replace(".", "")
    mdf = MDF(version=version)
    mdf.append([s for s in numeric_signals() if "u8" not in s.name and "i8" not in s.name], comment="numbers")
    t2 = np.arange(77) * 0.13 + 1.5
    mdf.append([Signal(np.cos(t2), t2, name="slow", unit="km/h")])
    save(f"v{tag}_numeric", mdf, suffix=".mdf")

    n = 100
    t = np.arange(n) * 0.01
    raw_i = (np.arange(n) % 20).astype("<i2")
    convs = [
        ("linear", {"a": 0.5, "b": -3.0}),
        ("rational", {"P1": 1.0, "P2": -2.0, "P3": 3.0, "P4": 0.5, "P5": 1.0, "P6": 7.0}),
        ("algebraic", {"formula": "X * 2 + 1"}),
        ("tab_interp", {"raw_0": 0, "phys_0": 10.0, "raw_1": 10, "phys_1": 20.0, "raw_2": 15, "phys_2": -5.0, "interpolation": True}),
        ("tab_nearest", {"raw_0": 0, "phys_0": 10.0, "raw_1": 10, "phys_1": 20.0, "raw_2": 15, "phys_2": -5.0}),
        ("value_to_text", {"val_0": 0, "text_0": "zero", "val_1": 1, "text_1": "one", "val_2": 7, "text_2": "seven", "default_addr": ""}),
        ("range_to_text", {"lower_0": 0, "upper_0": 4, "text_0": "low", "lower_1": 5, "upper_1": 12, "text_1": "mid",
                           "default_addr": "high"}),
    ]
    mdf = MDF(version=version)
    mdf.append([Signal(raw_i, t, name=f"conv_{name}", unit="u", conversion=c) for name, c in convs])
    fixed = np.array([f"s{i:04d}".encode() for i in range(n)], dtype="S5")
    mdf.append([Signal(fixed, t, name="fixed_text", encoding="latin-1")])
    save(f"v{tag}_conversions_text", mdf, suffix=".mdf")


def fixture_can():
    """ASAM bus logging: CAN and CAN FD frames from python-can's MF4Writer, a DBC embedded."""
    import can
    import cantools

    dbc_path = OUT / "vehicle.dbc"
    db = cantools.database.load_file(str(dbc_path))
    path = OUT / "can_bus_logging.mf4"
    msgs = []
    t0 = 1_700_000_000.0  # 2023-11-14T22:13:20Z; the writer's own clock is replaced for a stable file
    for i in range(400):
        engine = db.get_message_by_name("EngineData")
        data = engine.encode({"EngineSpeed": 800 + (i * 13) % 5000, "CoolantTemp": -10 + i % 120,
                              "ThrottlePos": (i % 101) * 1.0, "GearMode": i % 4})
        msgs.append(can.Message(timestamp=t0 + i * 0.01, arbitration_id=engine.frame_id, data=data,
                                is_extended_id=False, channel=0))
        if i % 5 == 0:
            body = db.get_message_by_name("BodyStatus")
            data = body.encode({"DoorOpen": i % 2, "Mux": 0, "LightLevel": i % 256})
            msgs.append(can.Message(timestamp=t0 + i * 0.01 + 0.002, arbitration_id=body.frame_id, data=data,
                                    is_extended_id=True, channel=1))
        if i % 10 == 0:
            body = db.get_message_by_name("BodyStatus")
            data = body.encode({"DoorOpen": 0, "Mux": 1, "WiperSpeed": (i // 10) % 4 - 2})
            msgs.append(can.Message(timestamp=t0 + i * 0.01 + 0.003, arbitration_id=body.frame_id, data=data,
                                    is_extended_id=True, channel=1))
        if i % 20 == 0:
            fd = db.get_message_by_name("BatteryFD")
            data = fd.encode({f"Cell{k}": 3.0 + ((i + k) % 100) * 0.01 for k in range(12)} | {"PackCurrent": -50.0 + i * 0.25})
            msgs.append(can.Message(timestamp=t0 + i * 0.01 + 0.004, arbitration_id=fd.frame_id, data=data,
                                    is_extended_id=False, is_fd=True, bitrate_switch=True, channel=0))
    msgs.append(can.Message(timestamp=t0 + 4.5, arbitration_id=0x7FF, data=b"\x01\x02", channel=0))
    writer = can.io.MF4Writer(str(path), database=str(dbc_path), compression_level=0)
    writer._mdf.header.start_time = datetime.fromtimestamp(t0, tz=timezone.utc)
    writer.last_timestamp = writer._start_time = t0
    for m in msgs:
        writer.on_message_received(m)
    writer.stop()
    write_expectation("can_bus_logging", path)

    # The reference decode: every signal of every frame, by cantools.
    decoded = {}
    for m in msgs:
        try:
            msg = db.get_message_by_frame_id(m.arbitration_id)
        except KeyError:
            continue
        vals = msg.decode(m.data, decode_choices=False, scaling=True)
        for k, v in vals.items():
            decoded.setdefault(f"{msg.name}.{k}", []).append([m.timestamp - t0, float(v)])
    (OUT / "can_bus_logging.decoded.json").write_text(json.dumps(decoded) + "\n")
    print("can_bus_logging.decoded.json:", len(decoded), "signals")


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    if len(sys.argv) == 3 and sys.argv[1] == "--dump":
        json.dump(dump(Path(sys.argv[2])), sys.stdout, ensure_ascii=False)
        return 0
    if sys.argv[1:] == ["--only-v430"]:
        fixtures_v430()
        return 0
    for v in ["4.00", "4.10", "4.20"]:
        fixtures_v4(v)
    for v in ["3.30", "3.10"]:
        fixtures_v3(v)
    fixtures_v430()
    fixture_can()
    return 0


if __name__ == "__main__":
    sys.exit(main())
