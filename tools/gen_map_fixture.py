"""A map for the tests of the Geospatial tab: a town that does not exist, around the drive in
testdata/generated/geo/decimal_degrees.mf4, whose main road is where that drive was. A path that
is drawn over the map has to be on that road.

Run from the repository root:  python3 -I tools/gen_map_fixture.py

It needs numpy. testdata/generated/geo/made_up.mbtiles is an MBTiles 1.3 file with PNG tiles, and
made_up_vector.mbtiles one of the same town with vector tiles (MVT 2) in the Shortbread schema.
Where a place is on a tile is worked out here, and not by the viewer's own code. Nothing in it
comes from OpenStreetMap or any other map: that data has a licence of its own.
"""

import gzip
import json
import math
import sqlite3
import struct
import zlib
from pathlib import Path

import numpy as np

OUT = Path(__file__).resolve().parent.parent / "testdata" / "generated" / "geo"
# West, south, east, north: what the streets are in, and what there are tiles of.
TOWN = (11.5700, 48.1345, 11.5880, 48.1450)
AREA = (11.5600, 48.1300, 11.5980, 48.1490)
ZOOMS = range(11, 17)
VECTOR_ZOOMS = range(11, 15)
SIDE = 256
GROUND, PARK, WATER, STREET, CASING, ROAD, BLOCK = range(7)
COLOURS = [(238, 236, 228), (190, 220, 170), (165, 200, 225), (255, 255, 255), (150, 120, 60),
           (250, 205, 100), (222, 214, 202)]


def smooth(t, knots):
    at, value = np.array(knots, dtype=float).T
    i = np.clip(np.searchsorted(at, t, side="right") - 1, 0, len(at) - 2)
    u = np.clip((t - at[i]) / (at[i + 1] - at[i]), 0.0, 1.0)
    return value[i] + (value[i + 1] - value[i]) * u * u * (3.0 - 2.0 * u)


def drive():
    """The drive of decimal_degrees.mf4, as tools/gen_geo_fixtures.py makes it."""
    t = np.arange(1201) / 10
    speed = smooth(t, [(0, 0), (8, 13), (25, 14), (32, 6), (40, 12), (70, 13), (80, 5), (90, 11), (120, 0)])
    heading = np.radians(smooth(t, [(0, 20), (14, 20), (20, 95), (30, 95), (38, 60), (48, 60), (74, 420),
                                    (84, 400), (95, 310), (120, 310)]))
    dt = np.diff(t, prepend=t[0])
    east, north = np.cumsum(speed * np.sin(heading) * dt), np.cumsum(speed * np.cos(heading) * dt)
    metres = math.radians(1.0) * 6_371_008.8
    lat = 48.1374 + north / metres
    return 11.5755 + np.cumsum(np.diff(east, prepend=0.0) / (metres * np.cos(np.radians(lat)))), lat


def on_tiles(lon, lat, zoom):
    """Where a place is, counted in tiles from the north west of the world."""
    phi = np.radians(lat)
    n = 2.0**zoom
    return (np.asarray(lon) + 180.0) / 360.0 * n, (1.0 - np.log(np.tan(phi) + 1.0 / np.cos(phi)) / math.pi) / 2.0 * n


class Sheet:
    """The whole area at one zoom, as the numbers of colours."""

    def __init__(self, zoom):
        west, south, east, north = AREA
        (x0, x1), (y0, y1) = on_tiles([west, east], [north, south], zoom)
        self.zoom, self.x0, self.y0 = zoom, math.floor(x0), math.floor(y0)
        self.columns, self.rows = math.ceil(x1) - self.x0, math.ceil(y1) - self.y0
        self.pixels = np.full((self.rows * SIDE, self.columns * SIDE), GROUND, np.uint8)
        # How many pixels a metre is.
        self.metre = SIDE * 2.0**zoom / (2 * math.pi * 6_378_137 * math.cos(math.radians(48.14)))

    def at(self, lon, lat):
        x, y = on_tiles(lon, lat, self.zoom)
        return (x - self.x0) * SIDE, (y - self.y0) * SIDE

    def box(self, west, south, east, north, colour):
        (x0, x1), (y0, y1) = self.at(np.array([west, east]), np.array([north, south]))
        self.pixels[round(y0) : round(y1), round(x0) : round(x1)] = colour

    def line(self, lon, lat, metres, colour, least):
        half = max(metres * self.metre, least) / 2
        x, y = self.at(np.asarray(lon, float), np.asarray(lat, float))
        for a, b, c, d in zip(x[:-1], y[:-1], x[1:], y[1:]):
            left, right = (int(max(v, 0)) for v in (min(a, c) - half - 1, max(a, c) + half + 2))
            top, low = (int(max(v, 0)) for v in (min(b, d) - half - 1, max(b, d) + half + 2))
            part = self.pixels[top:low, left:right]
            py, px = np.mgrid[top : top + part.shape[0], left : left + part.shape[1]] + 0.5
            long = (c - a) ** 2 + (d - b) ** 2
            u = np.clip(((px - a) * (c - a) + (py - b) * (d - b)) / long, 0, 1) if long else 0.0
            part[np.hypot(px - a - u * (c - a), py - b - u * (d - b)) <= half] = colour


def chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))


def png(pixels):
    """Four bits a pixel, and the colours they stand for."""
    rows = (pixels[:, ::2] << 4) | pixels[:, 1::2]
    raw = b"".join(b"\0" + row.tobytes() for row in rows)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", SIDE, SIDE, 4, 3, 0, 0, 0))
            + chunk(b"PLTE", bytes(v for colour in COLOURS for v in colour))
            + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b""))


def blocks():
    """The blocks between the streets: where each is, and whether it is a park."""
    west, south, east, north = TOWN
    for i, lon in enumerate(np.arange(west, east - 1e-9, 0.0015)):
        for k, lat in enumerate(np.arange(south, north - 1e-9, 0.00105)):
            yield (lon + 0.0002, lat + 0.00013, lon + 0.0013, lat + 0.00092), (i * 7 + k * 3) % 11 == 0


def streets():
    """The lines of the streets, without the main road."""
    west, south, east, north = TOWN
    yield from (([lon, lon], [south, north]) for lon in np.arange(west, east + 1e-9, 0.0015))
    yield from (([west, east], [lat, lat]) for lat in np.arange(south, north + 1e-9, 0.00105))


def river():
    lon = np.linspace(AREA[0], AREA[2], 60)
    return lon, 48.1337 + 0.0008 * np.sin((lon - AREA[0]) * 400)


def draw(zoom):
    sheet = Sheet(zoom)
    for box, park in blocks():
        sheet.box(*box, PARK if park else BLOCK)
    sheet.line(*river(), 60, WATER, 2)
    for lon, lat in streets():
        sheet.line(lon, lat, 8, STREET, 1)
    for metres, colour, least in [(22, CASING, 4), (16, ROAD, 2)]:
        sheet.line(*drive(), metres, colour, least)
    return sheet


# --- vector tiles --------------------------------------------------------------------------


def varint(n):
    out = bytearray()
    while n > 127:
        out.append(n & 127 | 128)
        n >>= 7
    return bytes(out + bytes([n]))


def field(number, value):
    """A field of a protobuf message: a number, or bytes."""
    if isinstance(value, int):
        return varint(number << 3) + varint(value)
    return varint(number << 3 | 2) + varint(len(value)) + value


def vector_layer(name, things, zoom, x, y):
    """Those of some things that are on a tile. Each is whether it is an area, where it is and what
    is said of it. One that is in one place only is no line, but that place."""
    keys, values, features = [], [], b""
    for area, (lon, lat), said in things:
        tx, ty = on_tiles(lon, lat, zoom)
        px, py = np.rint((tx - x) * 4096).astype(int), np.rint((ty - y) * 4096).astype(int)
        if px.max() < -64 or px.min() > 4160 or py.max() < -64 or py.min() > 4160:
            continue
        # An area is written without its last place, which is its first.
        places = [(int(a), int(b)) for a, b in zip(px, py)][: -1 if area else None]
        steps, at = [1 << 3 | 1], (0, 0)
        for i, place in enumerate(places):
            if i == 1:
                steps.append(len(places) - 1 << 3 | 2)
            steps += [v * 2 if v >= 0 else -v * 2 - 1 for v in (place[0] - at[0], place[1] - at[1])]
            at = place
        steps += [1 << 3 | 7] if area else []
        tags = []
        for key, value in said.items():
            keys += [key] if key not in keys else []
            values += [value] if value not in values else []
            tags += [keys.index(key), values.index(value)]
        features += field(2, field(2, b"".join(map(varint, tags))) + field(3, 3 if area else min(len(places), 2))
                          + field(4, b"".join(map(varint, steps))))
    if not features:
        return b""
    return field(3, field(1, name.encode()) + features + b"".join(field(3, k.encode()) for k in keys)
                 + b"".join(field(4, field(5, v) if isinstance(v, int) else field(1, v.encode())) for v in values) + field(5, 4096) + field(15, 2))


def box_of(west, south, east, north):
    """Around it as it is seen on a map: to the east along the north, and back along the south."""
    return np.array([west, east, east, west, west]), np.array([north, north, south, south, north])


def names(zoom):
    """What is called something, by layer. One place is called what not every font has letters for."""
    place = lambda lon, lat: (np.array([lon]), np.array([lat]))
    west, south, east, north = TOWN
    of = lambda lon, lat, kind, people, name, english=None: (
        False, place(lon, lat), {"kind": kind, "name": name, "name_en": english or name, "population": people})
    places = [of(11.5790, 48.1400, "town", 12000, "Made-up Town"),
              of(11.5762, 48.1408, "suburb", 4000, "Old Side"),
              of(11.5832, 48.1392, "suburb", 3000, "\u6771\u753a", "East Side")]
    road = [(False, drive(), {"kind": "primary", "name": "Main Road", "ref": "B 1"})]
    # A street is in pieces, from one corner to the next.
    ways = []
    for lat, name in [(south + 4 * 0.00105, "Fourth Street"), (south + 7 * 0.00105, "Seventh Street")]:
        lon = np.arange(west, east + 1e-9, 0.0015)
        ways += [(False, (lon[i : i + 2], np.array([lat, lat])), {"kind": "residential", "name": name}) for i in range(len(lon) - 1)]
    return {
        "place_labels": places,
        "street_labels": road + (ways if zoom >= 14 else []),
        "water_lines_labels": [(False, river(), {"kind": "river", "name": "Blue River"})] if zoom >= 13 else [],
    }


def vector_tile(zoom, x, y):
    lon, lat = river()
    water = np.concatenate([lon, lon[::-1], lon[:1]]), np.concatenate([lat + 0.00027, lat[::-1] - 0.00027, lat[:1] + 0.00027])
    land = [(True, box_of(*TOWN), {"kind": "residential"})]
    land += [(True, box_of(*box), {"kind": "park"}) for box, park in blocks() if park]
    houses = [box for box, park in blocks() if not park]
    half = lambda box: ((box[0], box[1], box[0] + 0.0005, box[3]), (box[0] + 0.0006, box[1], box[2], box[3]))
    ways = [(False, (np.array(a), np.array(b)), {"kind": "residential"}) for a, b in streets()] if zoom >= 12 else []
    layers = {
        "land": land,
        "water_polygons": [(True, water, {"kind": "river"})],
        "streets": ways + [(False, drive(), {"kind": "primary"})],
        "buildings": [(True, box_of(*part), {}) for box in houses for part in half(box)] if zoom >= 14 else [],
    } | names(zoom)
    tile = b"".join(vector_layer(name, things, zoom, x, y) for name, things in layers.items())
    return gzip.compress(tile, 9, mtime=0)


# --- the files -----------------------------------------------------------------------------


def write(name, zooms, said, tiles):
    path = OUT / name
    path.unlink(missing_ok=True)
    db = sqlite3.connect(path)
    db.executescript(
        """CREATE TABLE metadata (name TEXT, value TEXT);
           CREATE TABLE tiles (zoom_level INTEGER, tile_column INTEGER, tile_row INTEGER, tile_data BLOB);
           CREATE UNIQUE INDEX tile_index ON tiles (zoom_level, tile_column, tile_row);"""
    )
    said = {"name": "Made up", "format": said["format"], "type": "baselayer", "version": "1",
            "description": "A town that does not exist, for tests",
            "bounds": ",".join(str(v) for v in AREA), "minzoom": zooms[0], "maxzoom": zooms[-1],
            "attribution": '<a href="https://github.com/jonassattler/multi-viewer">&copy; Nobody: a made-up town</a>',
            "license": "BSD-3-Clause"} | said
    db.executemany("INSERT INTO metadata VALUES (?, ?)", [(k, str(v)) for k, v in said.items()])
    count = 0
    for zoom, x, y, data in tiles:
        db.execute("INSERT INTO tiles VALUES (?, ?, ?, ?)", (zoom, x, 2**zoom - 1 - y, data))
        count += 1
    db.commit()
    db.execute("VACUUM")
    db.close()
    print(name, count, "tiles,", path.stat().st_size, "bytes")


def pictures():
    for zoom in ZOOMS:
        sheet = draw(zoom)
        for row in range(sheet.rows):
            for column in range(sheet.columns):
                part = sheet.pixels[row * SIDE : (row + 1) * SIDE, column * SIDE : (column + 1) * SIDE]
                yield zoom, sheet.x0 + column, sheet.y0 + row, png(part)


def vectors():
    west, south, east, north = AREA
    for zoom in VECTOR_ZOOMS:
        (x0, x1), (y0, y1) = on_tiles([west, east], [north, south], zoom)
        for y in range(math.floor(y0), math.ceil(y1)):
            for x in range(math.floor(x0), math.ceil(x1)):
                yield zoom, x, y, vector_tile(zoom, x, y)


def main():
    write("made_up.mbtiles", ZOOMS, {"format": "png"}, pictures())
    layers = ["land", "water_polygons", "streets", "buildings", *names(VECTOR_ZOOMS[-1])]
    said = {"format": "pbf", "json": json.dumps({"vector_layers": [{"id": name, "fields": {}} for name in layers]})}
    write("made_up_vector.mbtiles", VECTOR_ZOOMS, said, vectors())


if __name__ == "__main__":
    main()
