"""A map for the tests of the Geospatial tab: a town that does not exist, around the drive in
testdata/generated/geo/decimal_degrees.mf4, whose main road is where that drive was. A path that
is drawn over the map has to be on that road.

Run from the repository root:  python3 -I tools/gen_map_fixture.py

It needs numpy. testdata/generated/geo/made_up.mbtiles is an MBTiles 1.3 file with PNG tiles.
Where a place is on a tile is worked out here, and not by the viewer's own code. Nothing in it
comes from OpenStreetMap or any other map: that data has a licence of its own.
"""

import math
import sqlite3
import struct
import zlib
from pathlib import Path

import numpy as np

OUT = Path(__file__).resolve().parent.parent / "testdata" / "generated" / "geo" / "made_up.mbtiles"
# West, south, east, north: what the streets are in, and what there are tiles of.
TOWN = (11.5700, 48.1345, 11.5880, 48.1450)
AREA = (11.5600, 48.1300, 11.5980, 48.1490)
ZOOMS = range(11, 17)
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
    return 11.5755 + east / (metres * math.cos(math.radians(48.1374))), 48.1374 + north / metres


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


def draw(zoom):
    sheet = Sheet(zoom)
    west, south, east, north = TOWN
    for i, lon in enumerate(np.arange(west, east - 1e-9, 0.0015)):
        for k, lat in enumerate(np.arange(south, north - 1e-9, 0.00105)):
            kind = PARK if (i * 7 + k * 3) % 11 == 0 else BLOCK
            sheet.box(lon + 0.0002, lat + 0.00013, lon + 0.0013, lat + 0.00092, kind)
    lon = np.linspace(AREA[0], AREA[2], 60)
    sheet.line(lon, 48.1337 + 0.0008 * np.sin((lon - AREA[0]) * 400), 60, WATER, 2)
    for lon in np.arange(west, east + 1e-9, 0.0015):
        sheet.line([lon, lon], [south, north], 8, STREET, 1)
    for lat in np.arange(south, north + 1e-9, 0.00105):
        sheet.line([west, east], [lat, lat], 8, STREET, 1)
    for metres, colour, least in [(22, CASING, 4), (16, ROAD, 2)]:
        sheet.line(*drive(), metres, colour, least)
    return sheet


def main():
    OUT.unlink(missing_ok=True)
    db = sqlite3.connect(OUT)
    db.executescript(
        """CREATE TABLE metadata (name TEXT, value TEXT);
           CREATE TABLE tiles (zoom_level INTEGER, tile_column INTEGER, tile_row INTEGER, tile_data BLOB);
           CREATE UNIQUE INDEX tile_index ON tiles (zoom_level, tile_column, tile_row);"""
    )
    said = {"name": "Made up", "format": "png", "type": "baselayer", "version": "1",
            "description": "A town that does not exist, for tests",
            "bounds": ",".join(str(v) for v in AREA), "minzoom": ZOOMS[0], "maxzoom": ZOOMS[-1],
            "attribution": '<a href="https://github.com/jonassattler/multi-viewer">&copy; Nobody: a made-up town</a>',
            "license": "BSD-3-Clause"}
    db.executemany("INSERT INTO metadata VALUES (?, ?)", [(k, str(v)) for k, v in said.items()])
    count = 0
    for zoom in ZOOMS:
        sheet = draw(zoom)
        for row in range(sheet.rows):
            for column in range(sheet.columns):
                part = sheet.pixels[row * SIDE : (row + 1) * SIDE, column * SIDE : (column + 1) * SIDE]
                south_up = 2**zoom - 1 - (sheet.y0 + row)
                db.execute("INSERT INTO tiles VALUES (?, ?, ?, ?)", (zoom, sheet.x0 + column, south_up, png(part)))
                count += 1
    db.commit()
    db.execute("VACUUM")
    db.close()
    print(OUT.name, count, "tiles,", OUT.stat().st_size, "bytes")


if __name__ == "__main__":
    main()
