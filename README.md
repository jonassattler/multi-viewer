# multi-viewer

A viewer for the time series in measurement files. It opens MDF, RPC III, Parquet and
HDF5 files side by side and plots their series over one time axis, whatever time each
of them was sampled at.

![Series from an MDF and an RPC III file, plotted below one another over one time axis, with the list of every open file beside them](docs/screenshot.png)

## Features

- **Files of several formats at once.** What a file is, is told from its first bytes, not
  from its name.

  | Format | What is read |
  |---|---|
  | MDF 3.x and 4.x (`.mf4`, `.mdf`, `.dat`) | See [crates/mdf/SPEC_COVERAGE.md](crates/mdf/SPEC_COVERAGE.md) for the parts of the standard that are covered |
  | RPC III (`.rsp`, `.tim`, `.drv`, `.rpc`) | Time histories |
  | Parquet (`.parquet`) | Numeric columns; the time is found or chosen |
  | HDF5 (`.h5`, `.hdf5`) | 1D datasets, with the time found in their group or one above; virtual datasets too, out of the files they are put together from |

- **CAN logs, decoded** with a DBC file, for one log or for all that are open.
- **Large files.** Series are read when they are looked at, and kept. Lists of hundreds of
  thousands of series can be searched, with wildcards, and filtered by unit, quantity
  and file.
- **No spike is thinned away.** Plots are drawn by
  [plotcore](https://github.com/jonassattler/plotcore), which keeps every extreme at any zoom.
- **Plots in groups:** below one another, on one y axis, or with a y axis each in one plot.
  Plots are ordered and grouped by dragging them.
- **Units.** They are read as [UCUM](https://ucum.org) where possible and converted to the
  ones you choose, for each quantity or for a single series.
- **Shift, offset and scale** of a series, typed or by dragging its plot.
- **Post processing in Python.** A script in a folder of yours makes one series out of
  another, with settings the viewer shows. See
  [how a script is written](crates/viewer/assets/scripts/README.md).
- **Aliases.** A file or a series can be given another name, which is shown in italics
  before its own. Legends say the names or the aliases, as *Options ▸ Plot settings* has it.
- **Colour maps.** A plot can be drawn in the colours of its values, with a bar beside its axis
  that says which is which.
- **A map of where it was recorded,** over the plots, from a latitude and a longitude or an x
  and a y that the file has. What the plots show is highlighted on it, and time series can be
  drawn beside the path in the colours of their values.
- **Cursors** in one plot or all of them, which can be pinned.
- **Plots as pictures:** copied to the clipboard, or saved as PNG, JPG, SVG or PDF.

Files are opened read-only.

## Installing

Download a file from the [releases](https://github.com/jonassattler/multi-viewer/releases).
Both are for x86-64 and need nothing installed but a graphics driver with OpenGL.

**Linux:** the AppImage, for RHEL 8 (glibc 2.28) and anything newer.

```sh
chmod +x multi-viewer-<version>-x86_64.AppImage
./multi-viewer-<version>-x86_64.AppImage
```

Where there is no FUSE, start it with `APPIMAGE_EXTRACT_AND_RUN=1` set. Under Wayland it
runs through XWayland if it can, because only there can files be dropped onto its window;
`MULTI_VIEWER_BACKEND=wayland` runs it natively.

**Windows:** `multi-viewer-<version>.exe`, which runs as it is. It is not code-signed, so
SmartScreen warns the first time: *More info*, then *Run anyway*.

Post processing needs a Python with numpy, chosen under *Options ▸ Post Processing*.

## Using it

Open files with *Open…*, by dropping them onto the window, or on the command line:

```sh
multi-viewer drive.mf4 rig.rsp
```

*Recent* lists the files that were opened last. A right click on a file or a series in the
list on the left sets its alias, as does the field under its name on the right. Aliases are
not kept when the file is closed.

| Mouse | |
|---|---|
| Drag | Move the view |
| Wheel | Zoom in time |
| Right drag | Zoom to a region |
| Double click | Reset the plot |
| Alt + drag | Move the plot itself: its shift and offset |
| Alt + wheel | Change the plot's scale |

Ctrl confines a drag or a zoom to the vertical, Shift to the horizontal; with the wheel,
Shift zooms both. The keys can be changed, and are all listed, under *Options ▸ Controls*.

*Color Map*, in the settings of a plot, draws it in the colours of its values. They go from the
least to the most of the whole series, or between two values that are typed there.

The cursor is on the sample nearest to the pointer, or with *Cursor Snaps to Time*, under
*Options ▸ Controls*, on the one nearest in time.

### The map

The *Geospatial* tab at the top puts a map over the plots. It asks which channels of a file say
where it was, and proposes those that look like it; a coordinate can be the sum of several
channels, such as whole degrees in one and the rest in another. One answer does for all series of
a file, whatever they were sampled at: between two positions they are on the line from one to the
other. It can be changed later, or taken away, under *Position* in the panel on the right. What
your files call a time, a latitude, a longitude, an x or a y can be added under *Options ▸
Advanced*, as regular expressions.

The slider beside the map is how far along the path the plots' window is. It and the timeline
move one another. Pointing at a plot marks the place on the map. Pointing at a path says when it
was there, on the timeline and in its plots, and how far along it that is; where it stood for a
while, from when to when. Of paths from several files or channels each has a colour, which outlines
its plots too; a click on one in the line over the map shows it alone.

A time series dragged onto the map, from the list on the left or from its plot, is drawn beside the
path it was recorded on, to the right of the way it went, in the colours of its values. Where many
of its samples are in one place it has the colour of the one that is the farthest from its mean, so
that nothing out of the ordinary is lost. It has a slider of its own in these colours. The button
below the slider of a path adds and removes such series, sets their colour maps, and gives the path
another colour.

The map is moved and zoomed with the same mouse buttons as a plot, always both ways at once, and
by spreading two fingers on a touchpad. Latitudes and longitudes are on a map as the web has it
(Web Mercator), with a scale in its corner and the coordinates under the pointer. Shift and the
wheel turn it, or the key that *Options ▸ Controls* has for that; a letter of the wind rose is up
once it is clicked, and *Rotate & Fit* turns the map for the paths to be as large as they can be.
Distances along a path are those on the globe. A position is forgotten when its file is closed, and
so are colour maps.

Under the paths there can be a map of yours: [where to get one](#getting-a-map) is said below.
*Options ▸ Maps* adds one from an MBTiles file, and the list at the top right of the map picks
which one is shown. *Add a copy* puts it into the viewer's own folder, *Use in place* leaves a
large one where it is. *Clear all* deletes the copies, and never the files they came from. Nothing
is loaded from the network, and who made a map is named on it, as most of them ask for.

The tiles of a map are PNG, JPEG or WebP pictures, or vector tiles in the
[Shortbread](https://shortbread-tiles.org/) schema, as Geofabrik and VersaTiles have them. Vector
tiles are sharp however near they are, and light or dark: like the viewer, or as it is picked
under *Options ▸ Maps*. The names of places, streets and water are written over them, and the
numbers of roads, but not over a path. A name is as it is written there, and in English or German
where the viewer has no letters for that.

### Getting a map

The viewer comes without a map and downloads none. These are free, and once one of them is on your
disk no network is needed:

**A country or a part of one,** as vector tiles, from
[Geofabrik](https://download.geofabrik.de). Go to the region there and download the *vector tiles
package conforming to Shortbread schema* under *Other Formats and Auxiliary Files*, a file such as
`bremen-shortbread-1.0.mbtiles`. Large countries, such as Germany or France, have only maps of their
parts. Bremen is 27 MB, Switzerland 580 MB and Australia 2.8 GB.

**Any rectangle of the Earth,** from [VersaTiles](https://download.versatiles.org). *Download* on
that page puts a command together for a bounding box and the format `.mbtiles`, which
[their program](https://docs.versatiles.org/guides/install_versatiles) runs. It gets only the tiles
in that box, which is west, south, east and north in degrees:

```sh
versatiles convert --bbox "8.4,53.0,9.0,53.7" \
  https://download.versatiles.org/osm-vector/osm-vector.versatiles bremen.mbtiles
```

`satellite-raster` in place of both `osm-vector` is a map of satellite pictures, which they call
an alpha version.

**Your own,** from [QGIS](https://qgis.org): *Generate XYZ tiles (MBTiles)* in its processing
toolbox writes what a project shows as pictures. Whether you may do that with a map that is not
yours is for its owner to say; OpenStreetMap's own servers do not allow it.

Then *Options ▸ Maps ▸ Add a copy…* takes the file. Others are refused with the reason: `.pmtiles`,
`.versatiles` and `.osm.pbf` files are no MBTiles, and vector tiles in other schemas, such as
OpenMapTiles or Protomaps, cannot be drawn.

The first two are made of [OpenStreetMap](https://www.openstreetmap.org/copyright)'s data, which is
free to use if its contributors are named: leave the line in the corner of the map on a picture that
you pass on. The satellite pictures are of others, and a map that does not say whose it is has no
such line.

## Building

Rust 1.95 or newer and a C++20 compiler, for plotcore.

```sh
cargo run --release -p multi-viewer -- file.mf4
cargo test --workspace
```

`packaging/build-local.sh` builds the files of a release on Linux, the Windows one too; what
that needs is said in `packaging/windows/build-cross.sh`. The test data is described in
[testdata/README.md](testdata/README.md).

| Crate | What it is |
|---|---|
| `mdf` | Reader for ASAM MDF 3.x and 4.x |
| `rpc3` | Reader and writer for MTS RPC III |
| `dbc` | DBC parser, and CAN and CAN FD frame decoder |
| `basemap` | The map of the Earth that paths are drawn on, and the library of maps under them |
| `tsmodel` | The model every format is read into: series, shared time bases, units |
| `tsio` | Opens files of every format as that model |
| `viewer` | The application |

## License

BSD 3-Clause, see [LICENSE](LICENSE). What the executables contain of others is listed with
its licences in [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt). The application shows
both under *Options ▸ About*, and `multi-viewer --licenses` prints them.
