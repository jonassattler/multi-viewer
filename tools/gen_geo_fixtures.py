"""Drives with a position, for the Geospatial tab, in every format the viewer opens. The routes
are made up, and the same ones every time; only the time of writing in the files differs. Where a
file has a speed, the position is what that speed makes of it: tests/geospatial.rs checks that.

Run from the repository root:  tools/.venv/bin/python -I tools/gen_geo_fixtures.py

testdata/generated/geo/ gets each file, and one tracks.json with what is to be found in them:
for each track its position channels, where the drive is at some times between its samples, and
how long it is. That is worked out here from the route and not read from the files, so a test
that reads a file checks the reading, the adding up, the interpolation and the distance at once.

`--long PATH` writes an MDF file of a drive of four million positions instead, to see how fast
the viewer is with it. It is not one of the fixtures.
"""

import json
import math
import os
import sys
from datetime import datetime, timezone
from pathlib import Path

import numpy as np

# asammdf writes the login name into some files: not that of this machine.
os.environ["LOGNAME"] = "Jonas Sattler"
import h5py
import pandas as pd
import pyarrow as pa
import pyarrow.parquet as pq
import rpc3
import rpc3.rpc3 as _inner
from asammdf import MDF, Signal

_inner.progressbar = False
OUT = Path(__file__).resolve().parent.parent / "testdata" / "generated" / "geo"
START = datetime(2026, 3, 1, 9, 0, tzinfo=timezone.utc)
# The mean radius of the Earth, in metres.
RADIUS = 6_371_008.8
METRES_PER_DEGREE = math.radians(1.0) * RADIUS
tracks = {}


def smooth(t, knots):
    """A curve through (time, value) knots, level at each of them."""
    at, value = np.array(knots, dtype=float).T
    i = np.clip(np.searchsorted(at, t, side="right") - 1, 0, len(at) - 2)
    u = np.clip((t - at[i]) / (at[i + 1] - at[i]), 0.0, 1.0)
    return value[i] + (value[i + 1] - value[i]) * u * u * (3.0 - 2.0 * u)


def drive(t, speed, heading):
    """Metres east and north of the start, for a speed in m/s and a heading in degrees."""
    dt = np.diff(t, prepend=t[0])
    angle = np.radians(heading)
    return np.cumsum(speed * np.sin(angle) * dt), np.cumsum(speed * np.cos(angle) * dt)


def on_earth(east, north, lat, lon):
    """Decimal degrees of a route that starts at (lat, lon). A degree of longitude is as wide as it
    is where the route has got to: over 250 km to the north that makes a difference."""
    lat = lat + north / METRES_PER_DEGREE
    east = np.diff(east, prepend=0.0) / (METRES_PER_DEGREE * np.cos(np.radians(lat)))
    return lat, lon + np.cumsum(east)


def split(degrees, reach):
    """Whole degrees and what is left of them, which is anything within `reach` of 0: the whole
    ones change only once the rest leaves that, as a logger has it that counts them up and down."""
    whole = np.empty(len(degrees))
    now = round(degrees[0])
    for i, v in enumerate(degrees):
        if abs(v - now) > reach:
            now += 1 if v > now else -1
        whole[i] = now
    return whole, degrees - whole


def length_of(x, y, scale_x, scale):
    return float(np.sum(np.hypot(np.diff(x) * scale_x, np.diff(y) * scale)))


def haversine(lat, lon):
    """Metres over the globe from each place to the next."""
    a, b = np.radians(lat), np.radians(lon)
    h = np.sin(np.diff(a) / 2) ** 2 + np.cos(a[:-1]) * np.cos(a[1:]) * np.sin(np.diff(b) / 2) ** 2
    return 2 * RADIUS * np.arcsin(np.sqrt(h))


def track(name, file, kind, channels, t, x, y, **more):
    """Say what is to be found: x and y as they are added up, in degrees or in metres."""
    t, x, y = (np.asarray(v, dtype=float) for v in (t, x, y))
    if kind == "lat_lon":
        middle = (y.min() + y.max()) / 2
        length = length_of(x, y, METRES_PER_DEGREE * math.cos(math.radians(middle)), METRES_PER_DEGREE)
        more["haversine"] = float(np.sum(haversine(y, x)))
    else:
        length = length_of(x, y, 1.0, 1.0)
    at = np.linspace(t[0], t[-1], 23)[1:-1]
    tracks[name] = {
        "file": file,
        "kind": kind,
        "channels": channels,
        "samples": len(t),
        "start": float(t[0]),
        "end": float(t[-1]),
        "length": length,
        "at": [[float(s), float(np.interp(s, t, x)), float(np.interp(s, t, y))] for s in at],
        **more,
    }


def save(name, mdf):
    mdf.header.start_time = START
    path = OUT / f"{name}.mf4"
    mdf.save(str(path), overwrite=True, compression=2)
    mdf.close()
    print(path.name, path.stat().st_size, "bytes")


def town(t):
    """A drive through a town: speed, then turns, and a loop that crosses its own way."""
    speed = smooth(t, [(0, 0), (8, 13), (25, 14), (32, 6), (40, 12), (70, 13), (80, 5), (90, 11), (120, 0)])
    heading = smooth(t, [(0, 20), (14, 20), (20, 95), (30, 95), (38, 60), (48, 60), (74, 420), (84, 400), (95, 310), (120, 310)])
    return speed, heading


def decimal_degrees():
    """GPS at 10 Hz in a group of its own, beside channels at 1 kHz: one position for both."""
    t = np.arange(1201) / 10
    speed, heading = town(t)
    lat, lon = on_earth(*drive(t, speed, heading), 48.1374, 11.5755)
    mdf = MDF(version="4.10")
    mdf.append(
        [
            Signal(lat, t, name="GPS_Latitude", unit="deg"),
            Signal(lon, t, name="GPS_Longitude", unit="deg"),
            Signal((speed * 3.6).astype("f4"), t, name="GPS_Speed", unit="km/h"),
        ],
        acq_name="GPS",
        common_timebase=True,
    )
    fast = np.arange(60_001) / 1000
    v, _ = town(fast)
    mdf.append(
        [
            Signal((v * 3.6).round(2).astype("f4"), fast, name="VehicleSpeed", unit="km/h"),
            # Not a latitude, whatever its name begins with.
            Signal((np.sin(fast / 3) * 2).round(2).astype("f4"), fast, name="Lat_Acceleration", unit="m/s²"),
        ],
        acq_name="Vehicle",
        common_timebase=True,
    )
    save("decimal_degrees", mdf)
    track("decimal_degrees", "decimal_degrees.mf4", "lat_lon",
          {"x": ["GPS_Longitude"], "y": ["GPS_Latitude"]}, t, lon, lat)


def motorway(t):
    speed = smooth(t, [(0, 20), (200, 36), (3600, 33), (7200, 38)])
    heading = smooth(t, [(0, 15), (2000, -10), (4000, 35), (6000, 5), (7200, 20)])
    return speed, heading


def split_degrees():
    """Whole degrees in one channel and the rest, between -1 and 1, in another: added up they
    are the decimal degrees. Over whole degrees, where the two channels jump and the sum is
    smooth, and over the meridian of Greenwich, where the longitude changes its sign."""
    t = np.arange(7201, dtype=float)
    speed, heading = motorway(t)
    lat, lon = on_earth(*drive(t, speed, heading), 58.83, 10.12)
    lat_whole, lat_rest = split(lat, 0.8)
    lon_whole, lon_rest = split(lon, 0.8)
    mdf = MDF(version="4.10")
    mdf.append(
        [
            Signal(lat_whole.astype("i2"), t, name="Latitude_Degrees", unit="deg"),
            Signal(lat_rest, t, name="Latitude_Decimals", unit="deg"),
            Signal(lon_whole.astype("i2"), t, name="Longitude_Degrees", unit="deg"),
            Signal(lon_rest, t, name="Longitude_Decimals", unit="deg"),
            Signal((speed * 3.6).round(1).astype("f4"), t, name="Speed", unit="km/h"),
        ],
        acq_name="Logger",
        common_timebase=True,
    )
    save("split_degrees", mdf)
    channels = {"x": ["Longitude_Degrees", "Longitude_Decimals"], "y": ["Latitude_Degrees", "Latitude_Decimals"]}
    track("split_degrees", "split_degrees.mf4", "lat_lon", channels, t, lon_whole + lon_rest, lat_whole + lat_rest)

    # West of Greenwich to east of it, from below 0 to above.
    lat, lon = on_earth(*drive(t, speed, heading + 85), 51.02, -1.31)
    lat_whole, lat_rest = split(lat, 0.95)
    lon_whole, lon_rest = split(lon, 0.95)
    table = pa.table(
        {
            "time [s]": pa.array(t),
            "lat_deg": pa.array(lat_whole.astype("int32")),
            "lat_frac": pa.array(lat_rest),
            "lon_deg": pa.array(lon_whole.astype("int32")),
            "lon_frac": pa.array(lon_rest),
            "altitude_m": pa.array((60 + 40 * np.sin(t / 900)).round(1).astype("float32")),
        }
    )
    path = OUT / "split_degrees_greenwich.parquet"
    pq.write_table(table, path, compression="zstd")
    print(path.name, path.stat().st_size, "bytes")
    track("split_degrees_greenwich", path.name, "lat_lon",
          {"x": ["lon_deg", "lon_frac"], "y": ["lat_deg", "lat_frac"]}, t, lon_whole + lon_rest, lat_whole + lat_rest)


def displacement():
    """A rig's table: no latitude, but x in metres and y in millimetres. An eight, driven twice."""
    dt = 0.005
    t = np.arange(8000) * dt
    a = 2 * math.pi * t / 20
    x, y = 1.5 * np.sin(a), 0.6 * np.sin(2 * a)
    path = OUT / "displacement.rsp"
    path.unlink(missing_ok=True)
    channels = [
        rpc3.Channel("Pos_X", "m", dt=dt, data=x),
        rpc3.Channel("Pos_Y", "mm", dt=dt, data=y * 1000),
        rpc3.Channel("Force_Z", "kN", dt=dt, data=8 + 2 * np.sin(5 * a)),
    ]
    rpc3.write(str(path), channels, overwrite=True, datatype=float)
    print(path.name, path.stat().st_size, "bytes")
    # As 32 bit floats, which is what the file has.
    x, y = x.astype("f4").astype(float), (y * 1000).astype("f4").astype(float) / 1000
    track("displacement", path.name, "xy", {"x": ["Pos_X"], "y": ["Pos_Y"]}, t, x, y)


def two_drives():
    """The same way driven twice, the second time slower: a group for each, with a time and a
    position of its own. And a group that has only a time."""
    path = OUT / "two_drives.h5"
    with h5py.File(path, "w") as f:
        for name, slower, lat0 in (("drive_1", 1.0, 47.3769), ("drive_2", 1.4, 47.37692)):
            t = np.arange(int(1201 * slower)) / 10
            speed, heading = town(t / slower)
            lat, lon = on_earth(*drive(t, speed / slower, heading), lat0, 8.5417)
            g = f.create_group(name)
            for channel, values, unit in (
                ("Time", t, "s"),
                ("latitude", lat, "deg"),
                ("longitude", lon, "deg"),
                ("speed", (speed / slower * 3.6).astype("f4"), "km/h"),
            ):
                g[channel] = values
                g[channel].attrs["unit"] = unit
            track(name, path.name, "lat_lon",
                  {"group": name, "x": ["longitude"], "y": ["latitude"]}, t, lon, lat)
        g = f.create_group("climate")
        t = np.arange(121.0)
        g["Time"], g["temperature"] = t, (20 + t / 60).astype("f4")
        g["temperature"].attrs["unit"] = "K"
    print(path.name, path.stat().st_size, "bytes")


def stops_and_gaps():
    """What goes wrong with a GPS: it says 0, 0 until it knows where it is, twelve seconds after
    the car's own channels began; it stands for a while; and it loses its way twice, once saying
    so in the file and once by saying nothing sensible."""
    t = np.arange(120, 2001) / 10
    speed = smooth(t, [(0, 0), (20, 0), (30, 12), (60, 12), (70, 0), (110, 0), (120, 10), (190, 12), (200, 0)])
    heading = smooth(t, [(0, 80), (40, 80), (55, 170), (120, 170), (150, 250), (200, 250)])
    lat, lon = on_earth(*drive(t, speed, heading), -33.8568, 151.2153)
    known = np.ones(len(t), dtype=bool)
    known[:15] = False
    lost = (t >= 130) & (t < 136)
    wild = (t >= 160) & (t < 162)
    said_lat, said_lon = lat.copy(), lon.copy()
    said_lat[:15] = said_lon[:15] = 0.0
    said_lat[wild], said_lon[wild] = 91.0, 181.0
    good = known & ~lost & ~wild
    mdf = MDF(version="4.10")
    mdf.append(
        [
            Signal(said_lat, t, name="Latitude", unit="°", invalidation_bits=lost),
            Signal(said_lon, t, name="Longitude", unit="°", invalidation_bits=lost),
        ],
        acq_name="GPS",
        common_timebase=True,
    )
    car = np.arange(10_501) / 50
    v = smooth(np.clip(car, 0, 200), [(0, 0), (20, 0), (30, 12), (60, 12), (70, 0), (110, 0), (120, 10), (190, 12), (200, 0)])
    mdf.append([Signal((v * 3.6).round(2).astype("f4"), car, name="WheelSpeed", unit="km/h")], acq_name="Car")
    save("stops_and_gaps", mdf)
    track("stops_and_gaps", "stops_and_gaps.mf4", "lat_lon", {"x": ["Longitude"], "y": ["Latitude"]},
          t[good], lon[good], lat[good],
          stands=[70.0, 110.0], unknown=[[12.0, 13.4], [130.0, 135.9], [160.0, 161.9]])


def bremen():
    """A way through Bremen, to be looked at over a map of it. It is a curve through a few points
    and keeps to no street: nothing in it comes from a map."""
    way = np.array([(8.778, 53.0665), (8.790, 53.0725), (8.7985, 53.0745), (8.8065, 53.0775),
                    (8.8125, 53.0832), (8.822, 53.0812), (8.8345, 53.0835)])
    # Places on it, a few centimetres from one another, and how far along it each of them is.
    u = np.linspace(0, len(way) - 1, 100_001)
    k = np.minimum(u.astype(int), len(way) - 2)
    u = (u - k)[:, None]
    # Catmull and Rom's curve, which goes through every one of them.
    a, b, c, d = (way[np.clip(k + by, 0, len(way) - 1)] for by in (-1, 0, 1, 2))
    at = b + 0.5 * u * (c - a + u * (2 * a - 5 * b + 4 * c - d + u * (3 * (b - c) + d - a)))
    far = np.concatenate([[0.0], np.cumsum(haversine(at[:, 1], at[:, 0]))])
    # Now faster and now slower, and on the whole as fast as it takes to get to the end in time.
    i = np.arange(1501)
    t, swing = i / 4, 11 / 3.6 * np.sin(i / 90)
    gone = np.concatenate([[0.0], np.cumsum((swing[1:] + swing[:-1]) / 2 * np.diff(t))])
    mean = (far[-1] - gone[-1]) / t[-1]
    # Where it is comes from how fast it was until then, as in the other drives.
    lon, lat = (np.interp(mean * t + gone, far, v) for v in at.T)
    path = OUT / "bremen.h5"
    with h5py.File(path, "w") as f:
        g = f.create_group("drive")
        for channel, values, unit in (
            ("Time", t, "s"),
            ("latitude", lat, "deg"),
            ("longitude", lon, "deg"),
            ("speed", (mean + swing) * 3.6, "km/h"),
        ):
            g[channel] = values
            g[channel].attrs["unit"] = unit
    print(path.name, path.stat().st_size, "bytes")
    track("bremen", path.name, "lat_lon",
          {"group": "drive", "x": ["longitude"], "y": ["latitude"]}, t, lon, lat)


def no_position():
    """A drive, and nothing that says where."""
    n = 2000
    t = np.arange(n) / 50
    frame = pd.DataFrame(
        {"time [s]": t, "speed_kmh": (50 + 10 * np.sin(t)).round(2).astype("float32"),
         "lateral_acc": np.cos(t).round(3).astype("float32")}
    )
    path = OUT / "no_position.parquet"
    pq.write_table(pa.Table.from_pandas(frame, preserve_index=False), path, compression="zstd")
    print(path.name, path.stat().st_size, "bytes")


def long_drive(path):
    n = 4_000_000
    t = np.arange(n) / 100
    rng = np.random.default_rng(3)
    heading = np.cumsum(rng.normal(0, 0.12, n))
    speed = 20 + 10 * np.sin(t / 400)
    lat, lon = on_earth(*drive(t, speed, heading), 50.0, 8.0)
    mdf = MDF(version="4.10")
    mdf.append([Signal(lat, t, name="Latitude", unit="deg"), Signal(lon, t, name="Longitude", unit="deg"),
                Signal((speed * 3.6).astype("f4"), t, name="Speed", unit="km/h")], acq_name="GPS", common_timebase=True)
    mdf.save(str(path), overwrite=True)
    print(path, Path(path).stat().st_size, "bytes")


def main():
    if sys.argv[1:2] == ["--long"]:
        long_drive(sys.argv[2])
        return
    OUT.mkdir(parents=True, exist_ok=True)
    decimal_degrees()
    split_degrees()
    displacement()
    two_drives()
    stops_and_gaps()
    bremen()
    no_position()
    (OUT / "tracks.json").write_text(json.dumps(tracks, indent=1) + "\n")


if __name__ == "__main__":
    main()
