# Test data

## `generated/` (committed)

Every file here is written by a script in `tools/` with a widely used Python library. Next to
each file is what that library reads back from it (`.json`, plus `.f32` for RPC III samples).
The Rust tests read the same files and must agree, so `cargo test` needs no Python.

| Folder | Script | Written and read back with |
|---|---|---|
| `mdf/` | `tools/gen_mdf_fixtures.py` | asammdf 8.8 (LGPL-3.0+), python-can 4.6 (LGPL-3.0) for `can_bus_logging.mf4`, cantools 45 (MIT) for `can_bus_logging.decoded.json` |
| `rpc3/` | `tools/gen_rpc3_fixtures.py` | rpc3-file 1.0.0rc6 (BSD-2-Clause) |
| `parquet/` | `tools/gen_parquet_fixtures.py` | pandas 3.1 (BSD-3-Clause), pyarrow 26 (Apache-2.0) |
| `hdf5/` | `tools/gen_hdf5_fixtures.py` | h5py 3.16 (BSD-3-Clause) with HDF5 2.0 (BSD-3-Clause) |
| `geo/` | `tools/gen_geo_fixtures.py` | the libraries above, to write files with positions in them; numpy for what they must come out as, in `tracks.json` |
| `geo/made_up*.mbtiles` | `tools/gen_map_fixture.py` | numpy, and SQLite and zlib as Python has them |
| `dbc/` | `tools/gen_dbc_fixtures.py` | cantools 45 (MIT): random signal layouts, and 1000 frames decoded raw and physical |

`mdf/vehicle.dbc` is hand-written for these tests. `hdf5/parts/` holds the files that the
virtual datasets of `hdf5/virtual.h5` are put together from.

The files in `geo/` say where something was in every way there is: in decimal degrees
(`decimal_degrees.mf4`, with channels of another rate beside the GPS), in whole degrees in one
channel and the rest of them, between -1 and 1, in another (`split_degrees*`, the second over the
meridian of Greenwich), and as an x and a y in metres and in millimetres (`displacement.rsp`).
`two_drives.h5` has two drives, `stops_and_gaps.mf4` one that stands for a while and one whose
GPS is lost, and `no_position.parquet` none. `bremen.h5` is a way through Bremen, to be looked at
over a map of it; it is a curve through a few points and follows no street. Where one of them has a
position and a speed, the drive gets as far on the map as that speed takes it, and a test checks it.

`geo/made_up.mbtiles` is a map of a town that does not exist, whose main road is where the drive in
`decimal_degrees.mf4` was: a path over it is on that road. `geo/made_up_vector.mbtiles` is the same
town in vector tiles, with names. No map data of anybody else is in them.

Maps of real places are not committed, and git ignores them here: they are large, and
OpenStreetMap's data has a licence of its own (ODbL 1.0). No test needs one. The map for
`bremen.h5` is Geofabrik's, 27 MB of vector tiles that are made anew often. To get it, from the
repository root:

```sh
curl -fL -o testdata/generated/geo/bremen.mbtiles \
  https://download.geofabrik.de/europe/germany/bremen/bremen-shortbread-1.0.mbtiles
```

The data in these files is synthetic. The libraries' licences cover the libraries themselves,
not the files they write.

To regenerate, from the repository root, with the reference tools installed in `tools/.venv`:

```sh
cd tools && .venv/bin/python -I gen_mdf_fixtures.py
.venv/bin/python -I gen_rpc3_fixtures.py
.venv/bin/python -I gen_parquet_fixtures.py
.venv/bin/python -I gen_hdf5_fixtures.py
.venv/bin/python -I gen_dbc_fixtures.py
.venv/bin/python -I gen_geo_fixtures.py
.venv/bin/python -I gen_map_fixture.py
```

Regenerating changes the files, because the scripts draw random data and stamp the time of
writing; those in `geo/` hold the same samples every time.

`tools/gen_geo_fixtures.py --long PATH` writes a drive of four million positions instead, to see
how the map bears that.

## `external/` (downloaded, not committed)

`tools/fetch_testdata.sh` downloads public sample files, pinned to a commit. On the first run it
records their SHA-256 sums in `external.sha256`; later runs check them against those sums.

| Files | Source | Licence |
|---|---|---|
| `css/LOG/*/*.MF4`: CANedge logs (MDF 4.11, unfinalised, CAN/CAN FD with VLSD data bytes, J1939, NMEA 2000, UDS) | [CSS-Electronics/api-examples](https://github.com/CSS-Electronics/api-examples) `examples/data-processing/LOG` | MIT |
| `css/fw-01-09/00000001.MF4` + `sample.dbc`: CANedge firmware 01.09 log with synthetic IDs, one group per frame type | same repository, `examples/other/sample-data/fw-01-09` | MIT |
| `css/dbc/*.dbc`: J1939 demo and transport-protocol DBC files | same repository, `examples/data-processing/dbc_files` | MIT |

Cross-check the downloaded files against the reference tools with:

```sh
cargo test --workspace -- --ignored --nocapture
```

This compares the following with what asammdf and cantools read from the same files:

- every channel of every MDF file;
- every DBC definition;
- the CAN signals decoded from the logs.

Treat downloaded files as untrusted. The cross-check runs Python with `-I` and keeps the
scripts outside `external/`.
