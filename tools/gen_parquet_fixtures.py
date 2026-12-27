"""Parquet fixtures written by pandas/pyarrow, the way most real files are made, with what
pyarrow reads back from them. The Rust tests read the same files and compare.

Run from the repository root:  tools/.venv/bin/python tools/gen_parquet_fixtures.py
"""

import json
from decimal import Decimal
import math
from pathlib import Path

import numpy as np
import pandas as pd
import pyarrow as pa
import pyarrow.parquet as pq

OUT = Path(__file__).resolve().parent.parent / "testdata" / "generated" / "parquet"
rng = np.random.default_rng(7)


def plain(v):
    """A JSON-safe value: NaN and None as null, timestamps as ns since the epoch."""
    if v is None:
        return None
    if isinstance(v, float) and math.isnan(v):
        return None
    if isinstance(v, pd.Timestamp):
        return int(v.value)
    if hasattr(v, "item"):
        v = v.item()
    if isinstance(v, Decimal):
        return float(v)
    if isinstance(v, bytes):
        return v.hex()
    if isinstance(v, float) and math.isnan(v):
        return None
    return v


def dump(name, table: pa.Table, **kwargs):
    path = OUT / f"{name}.parquet"
    pq.write_table(table, path, **kwargs)
    back = pq.read_table(path)
    columns = {}
    for field in back.schema:
        col = back.column(field.name)
        if pa.types.is_timestamp(field.type):
            vals = [None if x is None else int(x) for x in col.cast(pa.int64()).to_pylist()]
            unit = field.type.unit
            mult = {"s": 10**9, "ms": 10**6, "us": 10**3, "ns": 1}[unit]
            vals = [None if x is None else x * mult for x in vals]
        else:
            vals = [plain(x) for x in col.to_pylist()]
        columns[field.name] = {"type": str(field.type), "values": vals}
    meta = {"file": path.name, "rows": back.num_rows, "columns": columns}
    (OUT / f"{name}.json").write_text(json.dumps(meta, ensure_ascii=False) + "\n")
    print(name, back.num_rows, "rows", list(columns))


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    n = 2000
    idx = pd.date_range("2024-03-01 12:00:00", periods=n, freq="5ms", tz="UTC", name="time")
    df = pd.DataFrame(
        {
            "speed_kmh": rng.normal(80, 5, n).astype("float32"),
            "rpm": rng.integers(800, 6000, n).astype("int32"),
            "gear": pd.array([None if i % 50 == 7 else (i // 400) + 1 for i in range(n)], dtype="Int64"),
            "mode": pd.Categorical([["eco", "normal", "sport"][i % 3] for i in range(n)]),
            "note": [f"n{i}" if i % 10 else None for i in range(n)],
            "brake": [i % 5 == 0 for i in range(n)],
        },
        index=idx,
    )
    # pandas keeps a named DatetimeIndex as an ordinary timestamp column.
    dump("pandas_wide_snappy", pa.Table.from_pandas(df), compression="snappy", row_group_size=700)
    dump("pandas_wide_zstd", pa.Table.from_pandas(df.reset_index(drop=True)), compression="zstd")

    rows = []
    for i in range(300):
        rows.append(("Engine.Speed", 1_000_000_000 * i // 100, 800.0 + i, "rpm"))
        if i % 3 == 0:
            rows.append(("Coolant.Temp", 1_000_000_000 * i // 100 + 1, 85.0 + i / 30, "°C"))
    long = pd.DataFrame(rows, columns=["signal", "t_ns", "value", "unit"])
    long["timestamp"] = pd.to_datetime(long.pop("t_ns"), unit="ns", utc=True)
    long["signal"] = long["signal"].astype("category")
    dump("pandas_long", pa.Table.from_pandas(long, preserve_index=False), compression="gzip")

    t = pa.table(
        {
            "Time [s]": pa.array(np.arange(500) * 0.01),
            "dec": pa.array([None if i % 9 == 0 else Decimal(i) / 4 for i in range(500)], pa.decimal128(10, 2)),
            "half": pa.array(np.linspace(-1, 1, 500).astype("float16")),
            "u16": pa.array(np.arange(500, dtype="uint16")),
            "bin": pa.array([bytes([i % 256, 255 - i % 256]) for i in range(500)], pa.binary()),
        }
    )
    dump("pyarrow_types", t, compression="lz4", use_dictionary=False)
    skipped()


def skipped():
    """Samples that were left out: with an empty row each, and with an index that goes on."""
    n = 200
    # Every channel has a value only now and then, never two rows after one another.
    every = lambda k, off: [i % k == off for i in range(n)]
    slow, fast = every(10, 3), every(2, 0)
    t = pa.table(
        {
            "slow": pa.array([i / 10 if there else None for i, there in enumerate(slow)], pa.float64()),
            "fast": pa.array([i * i if there else None for i, there in enumerate(fast)], pa.int32()),
            "text": pa.array([f"row {i}" if i % 3 == 0 else None for i in range(n)]),
        }
    )
    dump("empty_rows", t, compression="snappy")
    # What is empty in all channels is not in the file at all.
    index = [i for i in range(n) if slow[i] or fast[i]]
    kept = t.take(index).append_column("index", pa.array(index, pa.int64()))
    broken = pa.array([None if i == 6 else i for i in index], pa.int32())
    back = pa.array([1 if i == 6 else i for i in index], pa.int32())
    dump("index_with_gaps", kept.append_column("broken", broken).append_column("back", back))


if __name__ == "__main__":
    main()
