"""Decode the CAN frames of an MDF file with a DBC using asammdf's extract_bus_logging, for the
cross-check in crates/tsio/tests/dbc_overlay.rs.

Usage: .venv/bin/python -I asammdf_bus_decode.py FILE.mf4 FILE.dbc  > decoded.json
Prints a list of {group, signal, t, v}; NaN as null.
"""

import json
import math
import sys

from asammdf import MDF


def main():
    mdf = MDF(sys.argv[1])
    out = mdf.extract_bus_logging({"CAN": [(sys.argv[2], 0)]}, ignore_value2text_conversion=True)
    result = []
    for g, grp in enumerate(out.groups):
        for c, ch in enumerate(grp.channels):
            if c == 0:  # the time master of each extracted group
                continue
            s = out.get(group=g, index=c, raw=False)
            if s.samples.dtype.kind not in "iuf":
                continue
            v = [None if not math.isfinite(float(x)) else float(x) for x in s.samples]
            result.append({"group": grp.channel_group.acq_name, "signal": ch.name, "t": [float(x) for x in s.timestamps], "v": v})
    json.dump(result, sys.stdout)


if __name__ == "__main__":
    sys.exit(main())
