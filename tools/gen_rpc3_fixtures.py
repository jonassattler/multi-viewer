"""Write RPC III fixtures with the reference implementation (rpc3-file) and record what the
reference reader returns for them. The Rust tests read the same files and must agree.

Run from the repository root:  tools/.venv/bin/python tools/gen_rpc3_fixtures.py

For each fixture NAME this writes into testdata/generated/rpc3/:
  NAME.rsp              the file, written by rpc3.write
  NAME.json             the header (as the reference parsed it) and per-channel facts
  NAME.f32              every channel's samples as the reference read them, float32 LE,
                        channel after channel
"""

import json
import sys
from pathlib import Path

import numpy as np
import rpc3

import rpc3.rpc3 as _inner

_inner.progressbar = False
OUT = Path(__file__).resolve().parent.parent / "testdata" / "generated" / "rpc3"
rng = np.random.default_rng(20261211)


def fixture(name, channels, *, strip=True, **write_kwargs):
    path = OUT / f"{name}.rsp"
    if path.exists():
        path.unlink()
    rpc3.write(str(path), channels, overwrite=True, **write_kwargs)
    read, params = rpc3.read(str(path), strip=strip)
    meta = {
        "file": path.name,
        "strip": strip,
        # DATE is the time of writing; everything else is deterministic.
        "params": {k: str(v) for k, v in params.items() if k != "DATE"},
        "channels": [
            {
                "name": ch.name,
                "unit": ch.unit,
                "dt": ch.dt,
                "len": int(ch.data.size),
                "resolution": float(ch.resolution),
                "min": float(ch.data.min()) if ch.data.size else None,
                "max": float(ch.data.max()) if ch.data.size else None,
            }
            for ch in read
        ],
    }
    (OUT / f"{name}.json").write_text(json.dumps(meta, indent=1, ensure_ascii=False) + "\n")
    blob = b"".join(np.asarray(ch.data, dtype="<f4").tobytes() for ch in read)
    (OUT / f"{name}.f32").write_bytes(blob)
    print(f"{name}: {len(read)} channels x {meta['channels'][0]['len'] if read else 0} samples")


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    fs = 500.0
    t = np.arange(20_000) / fs

    fixture(
        "int16_sine_ramp",
        [
            rpc3.Channel("Sinus", "m/s²", dt=1 / fs, data=np.sin(t * 3) * 3 + 1.2),
            rpc3.Channel("Ramp", "N", dt=1 / fs, data=np.arange(t.size) - 7000.0),
            rpc3.Channel("Noise", "kN", dt=1 / fs, data=rng.normal(-33.3, 1000, t.size)),
        ],
    )
    fixture(
        "float32_lognormal",
        [
            rpc3.Channel("Random äüöß", "m/s²", dt=1 / fs, data=rng.lognormal(33.3, 0.377, 7_777)),
            rpc3.Channel("Tiny", "mm", dt=1 / fs, data=rng.lognormal(-33.3, 1.377, 7_777)),
        ],
        datatype=float,
    )
    # No SAMPLES key: the reader has to find the padding itself.
    fixture(
        "strip_padding_57",
        [rpc3.Channel("Accel", "m/s²", dt=1 / fs, data=np.linspace(0, 1, 57)) for _ in range(4)],
        pts_per_group=1024,
        omit_samples_param=True,
    )
    fixture(
        "unstripped_57",
        [rpc3.Channel("Accel", "m/s²", dt=1 / fs, data=np.linspace(0, 1, 57))],
        pts_per_group=1024,
        omit_samples_param=True,
        strip=False,
    )
    # One real sample in the last group: the reference keeps one padding value here.
    fixture(
        "strip_edge_1025",
        [rpc3.Channel("Count", "1", dt=0.01, data=np.arange(1025, dtype=float))],
        pts_per_group=1024,
        omit_samples_param=True,
    )
    fixture(
        "different_lengths",
        [
            rpc3.Channel("long", "V", dt=1 / fs, data=np.arange(5000, dtype=float)),
            rpc3.Channel("short", "V", dt=1 / fs, data=-np.arange(1234, dtype=float)),
        ],
        pts_per_group=512,
    )
    fixture(
        "duplicate_names_extra_params",
        [
            rpc3.Channel("First", "unit", dt=0.002, data=[1, 2, 3]),
            rpc3.Channel("Second", "unit", dt=0.002, data=[4, 5, 6]),
            rpc3.Channel("Second", "unit", dt=0.002, data=[7, 8, 9]),
        ],
        extra_params={"MY_STR": "Text", "MY_INT": 123456, "MY_FLOAT": 3.1415},
    )
    fixture(
        "many_channels",
        [
            rpc3.Channel(f"CH_{i:03d}", ["N", "Nm", "mm", "g"][i % 4], dt=1e-3,
                         data=rng.normal(i, 1 + i, 1000))
            for i in range(130)
        ],
        pts_per_group=256,
    )
    fixture("empty", [])
    return 0


if __name__ == "__main__":
    sys.exit(main())
