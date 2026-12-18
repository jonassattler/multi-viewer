//! One map: an MBTiles file, which is an SQLite database with a table of tiles and one of what
//! there is to be said about them. It is only ever read.

use std::io::{Cursor, Read};
use std::path::Path;

use egui::ColorImage;
use image::{DynamicImage, ImageFormat, ImageReader, Limits};
use rusqlite::{Connection, OpenFlags, OptionalExtension};

use crate::{Error, TileId};

/// The deepest zoom there can be: a tile there is some centimetres wide.
const DEEPEST: i64 = 30;
/// How many pixels wide a tile is at the most. Every graphics card has room for it.
const WIDEST: u32 = 2048;

/// What the tiles of a map are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpeg,
    WebP,
}

impl Format {
    pub const ALL: [Format; 3] = [Format::Png, Format::Jpeg, Format::WebP];

    pub fn label(self) -> &'static str {
        match self {
            Format::Png => "PNG",
            Format::Jpeg => "JPEG",
            Format::WebP => "WebP",
        }
    }

    /// By how a tile begins: what a file says of itself is not always so.
    fn of(tile: &[u8]) -> Option<Format> {
        match tile {
            [0x89, b'P', b'N', b'G', ..] => Some(Format::Png),
            [0xff, 0xd8, 0xff, ..] => Some(Format::Jpeg),
            [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some(Format::WebP),
            _ => None,
        }
    }

    fn reader(tile: &[u8]) -> Result<ImageReader<Cursor<&[u8]>>, String> {
        let format = match Format::of(tile) {
            Some(Format::Png) => ImageFormat::Png,
            Some(Format::Jpeg) => ImageFormat::Jpeg,
            Some(Format::WebP) => ImageFormat::WebP,
            None => return Err("it is no PNG, JPEG or WebP".to_owned()),
        };
        let mut reader = ImageReader::with_format(Cursor::new(tile), format);
        let mut limits = Limits::default();
        (limits.max_image_width, limits.max_image_height) = (Some(WIDEST), Some(WIDEST));
        reader.limits(limits);
        Ok(reader)
    }
}

/// What a map says of itself, and what its tiles are.
#[derive(Clone, Debug, PartialEq)]
pub struct About {
    pub format: Format,
    /// How many pixels wide a tile is.
    pub side: u32,
    /// The least and the most it can be zoomed to and has tiles for.
    pub zooms: [u8; 2],
    /// What of the Earth it is of, `[west, east, south, north]`, if it says so.
    pub bounds: Option<[f64; 4]>,
    /// Who is to be named wherever it is shown.
    pub credit: String,
    pub license: String,
}

/// What is in a file that might be a map, or why it is none.
pub(crate) fn inspect(path: &Path) -> Result<About, Error> {
    let db = open(path)?;
    let tables: i64 = db.query_row(
        "SELECT count(*) FROM sqlite_master WHERE name = 'tiles' AND type IN ('table', 'view')",
        [],
        |r| r.get(0),
    )?;
    if tables == 0 {
        return Err(Error::NoMap("it is a database, but there are no map tiles in it".into()));
    }
    let end = |order: &str| -> Result<Option<i64>, Error> {
        let of = format!("SELECT zoom_level FROM tiles ORDER BY zoom_level {order} LIMIT 1");
        Ok(db.query_row(&of, [], |r| r.get(0)).optional()?)
    };
    let (Some(least), Some(most)) = (end("ASC")?, end("DESC")?) else {
        return Err(Error::NoMap("there is not one tile in it".into()));
    };
    if least < 0 || most > DEEPEST {
        let why = format!("its tiles are for zoom {least} to {most}, and there is only 0 to 30");
        return Err(Error::NoMap(why));
    }
    let tile: Option<Vec<u8>> = db
        .query_row(
            "SELECT tile_data FROM tiles WHERE zoom_level = ?1 AND length(tile_data) > 0 LIMIT 1",
            [most],
            |r| r.get(0),
        )
        .optional()?;
    let tile = tile.ok_or_else(|| Error::NoMap("its tiles are empty".into()))?;
    let said = Said::of(&db);
    let Some(format) = Format::of(&tile) else {
        let vector = matches!(said.get("format"), "pbf" | "mvt" | "application/x-protobuf")
            || tile.starts_with(&[0x1f, 0x8b]);
        return Err(match (vector, said.get("format")) {
            (true, _) => Error::Vector,
            (false, "") => Error::NoMap("its tiles are no PNG, JPEG or WebP pictures".into()),
            (false, other) => {
                let why = format!("its tiles are \"{other}\", not PNG, JPEG or WebP pictures");
                Error::NoMap(why)
            }
        });
    };
    let size = Format::reader(&tile).and_then(|r| r.into_dimensions().map_err(|e| e.to_string()));
    let side = match size {
        Ok((w, h)) if w == h && (1..=WIDEST).contains(&w) => w,
        Ok((w, h)) => {
            let why =
                format!("its tiles are {w} by {h} pixels: square ones up to 2048 can be read");
            return Err(Error::NoMap(why));
        }
        Err(e) => return Err(Error::NoMap(format!("its tiles cannot be read: {e}"))),
    };
    let credit = match (plain(said.get("attribution")), plain(said.get("author"))) {
        (credit, _) if !credit.is_empty() => credit,
        (_, author) if author.is_empty() || author.contains('©') => author,
        (_, author) => format!("© {author}"),
    };
    Ok(About {
        format,
        side,
        zooms: [least as u8, most as u8],
        bounds: bounds(said.get("bounds")),
        credit,
        license: plain(said.get("license")),
    })
}

/// The table of what is said about a map. It need not be there.
struct Said(Vec<(String, String)>);

impl Said {
    fn of(db: &Connection) -> Said {
        let read = || -> rusqlite::Result<Vec<(String, String)>> {
            let mut of = db.prepare("SELECT name, CAST(value AS TEXT) FROM metadata")?;
            let rows = of.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default()))
            })?;
            Ok(rows.flatten().collect())
        };
        Said(read().unwrap_or_default())
    }

    fn get(&self, name: &str) -> &str {
        self.0.iter().find(|(n, _)| n == name).map_or("", |(_, value)| value.trim())
    }
}

/// `west,south,east,north`, as `[west, east, south, north]`.
fn bounds(text: &str) -> Option<[f64; 4]> {
    let parts: Vec<f64> = text.split(',').map(|v| v.trim().parse().ok()).collect::<Option<_>>()?;
    let [west, south, east, north] = parts[..] else { return None };
    let on_earth = west >= -180.0 && east <= 180.0 && south >= -90.0 && north <= 90.0;
    (on_earth && west < east && south < north).then_some([west, east, south, north])
}

/// A line without the HTML that credits are often written in, and no longer than anybody reads.
fn plain(html: &str) -> String {
    const MOST: usize = 200;
    let mut text = String::new();
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        text.push_str(&rest[..at]);
        let tag = rest[at + 1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/');
        rest = match rest[at..].find('>').filter(|_| tag) {
            Some(end) => &rest[at + end + 1..],
            None => {
                text.push('<');
                &rest[at + 1..]
            }
        };
    }
    text.push_str(rest);
    for (code, is) in [
        ("&copy;", "©"),
        ("&#169;", "©"),
        ("&nbsp;", " "),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&#39;", "'"),
        ("&amp;", "&"),
    ] {
        text = text.replace(code, is);
    }
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(MOST) {
        Some((end, _)) => format!("{}…", line[..end].trim_end()),
        None => line,
    }
}

/// Open a map to read it, and leave no trace of that beside it.
fn open(path: &Path) -> Result<Connection, Error> {
    let there = |e| Error::file(path, e);
    let mut head = Vec::new();
    std::fs::File::open(path).map_err(there)?.take(16).read_to_end(&mut head).map_err(there)?;
    if !head.starts_with(b"SQLite format 3\0") {
        let why = if head.starts_with(b"PMTiles") {
            "it is a PMTiles file: only MBTiles files can be used so far"
        } else if head.starts_with(b"versatiles") {
            "it is a VersaTiles file: the versatiles tool converts it to MBTiles"
        } else {
            "it is no MBTiles file"
        };
        return Err(Error::NoMap(why.into()));
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
        | OpenFlags::SQLITE_OPEN_URI
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let db = Connection::open_with_flags(uri(path), flags)?;
    // It comes from anywhere: what is in it may name tables, and do nothing.
    db.pragma_update(None, "trusted_schema", false)?;
    Ok(db)
}

/// The name SQLite opens a file by to read what is in it and nothing else: without locks, which a
/// network drive may not have, and without files of its own beside it.
fn uri(path: &Path) -> String {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    uri_of(path.as_os_str().as_encoded_bytes(), cfg!(windows))
}

fn uri_of(path: &[u8], windows: bool) -> String {
    let mut path = path.to_owned();
    if windows {
        path.iter_mut().filter(|b| **b == b'\\').for_each(|b| *b = b'/');
        // What Windows has before a path that is to be taken as it is, with a drive after it.
        if path.starts_with(b"//?/") && path.get(5) == Some(&b':') {
            path.drain(..4);
        }
        if !path.starts_with(b"/") {
            path.insert(0, b'/');
        }
    }
    let mut uri = "file://".to_owned();
    for b in path {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b':' | b'-' | b'_' | b'.' => {
                uri.push(char::from(b));
            }
            _ => uri.push_str(&format!("%{b:02X}")),
        }
    }
    uri + "?mode=ro&immutable=1"
}

/// A map that is open, for as long as this is kept.
pub(crate) struct Reader(Connection);

impl Reader {
    pub fn open(path: &Path) -> Result<Reader, Error> {
        open(path).map(Reader)
    }

    /// A tile as a picture. None if the map has none there, and an error if it cannot be read.
    pub fn tile(&self, id: TileId) -> Result<Option<ColorImage>, String> {
        // They are numbered from the south, and those of the web from the north.
        let row = (1u64 << id.zoom) - 1 - u64::from(id.y);
        let bytes = self
            .0
            .prepare_cached(
                "SELECT tile_data FROM tiles
                 WHERE zoom_level = ?1 AND tile_column = ?2 AND tile_row = ?3",
            )
            .and_then(|mut of| {
                let at = (i64::from(id.zoom), i64::from(id.x), row as i64);
                of.query_row(at, |r| r.get::<_, Option<Vec<u8>>>(0)).optional()
            })
            .map_err(|e| e.to_string())?;
        bytes.flatten().filter(|b| !b.is_empty()).map(|b| picture(&b)).transpose()
    }
}

fn picture(tile: &[u8]) -> Result<ColorImage, String> {
    let image = Format::reader(tile)?.decode().map_err(|e| e.to_string())?;
    let size = [image.width() as usize, image.height() as usize];
    Ok(match image {
        DynamicImage::ImageRgb8(image) => ColorImage::from_rgb(size, image.as_raw()),
        image => ColorImage::from_rgba_unmultiplied(size, image.into_rgba8().as_raw()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample::{self, Sample};

    fn why(sample: &Sample) -> String {
        inspect(&sample.path).unwrap_err().to_string()
    }

    #[test]
    fn a_map_says_what_it_is() {
        for (format, name) in [
            (ImageFormat::Png, Format::Png),
            (ImageFormat::Jpeg, Format::Jpeg),
            (ImageFormat::WebP, Format::WebP),
        ] {
            let s = Sample::new().tiles(3..=5, format, 256);
            // What it says it is is wrong, and what its tiles are is what counts.
            s.says("format", "png");
            s.says("bounds", "8.48, 53.01,8.99,53.61");
            s.says("attribution", "<a href=\"https://x.org\">&copy; Nobody</a> &amp;\n  others");
            s.says("license", "Any <b>1.0</b>");
            let is = inspect(&s.path).unwrap();
            let about = About {
                format: name,
                side: 256,
                zooms: [3, 5],
                bounds: Some([8.48, 8.99, 53.01, 53.61]),
                credit: "© Nobody & others".into(),
                license: "Any 1.0".into(),
            };
            assert_eq!(is, about);
        }
    }

    #[test]
    fn a_map_need_not_say_anything() {
        let s = Sample::new().tiles(0..=1, ImageFormat::Png, 512);
        s.db().execute_batch("DROP TABLE metadata").unwrap();
        let is = inspect(&s.path).unwrap();
        assert_eq!((is.side, is.zooms, is.bounds), (512, [0, 1], None));
        assert_eq!((is.credit.as_str(), is.license.as_str()), ("", ""));
        // Who made it is who is named, if it does not say whom to name.
        let s = Sample::new().tiles(0..=0, ImageFormat::Png, 256);
        s.says("author", "Somebody");
        assert_eq!(inspect(&s.path).unwrap().credit, "© Somebody");
    }

    #[test]
    fn tiles_can_be_put_together_by_a_view() {
        // As some programs write them, so that the sea is in a file once.
        let s = Sample::new().tiles(0..=2, ImageFormat::Png, 256);
        s.db()
            .execute_batch(
                "CREATE TABLE images (tile_id TEXT, tile_data BLOB);
                 CREATE TABLE map (zoom_level INTEGER, tile_column INTEGER, tile_row INTEGER,
                                   tile_id TEXT);
                 INSERT INTO images SELECT zoom_level||'/'||tile_column||'/'||tile_row, tile_data
                                    FROM tiles;
                 INSERT INTO map SELECT zoom_level, tile_column, tile_row,
                                        zoom_level||'/'||tile_column||'/'||tile_row FROM tiles;
                 DROP TABLE tiles;
                 CREATE VIEW tiles AS SELECT map.zoom_level AS zoom_level,
                     map.tile_column AS tile_column, map.tile_row AS tile_row,
                     images.tile_data AS tile_data
                 FROM map JOIN images ON images.tile_id = map.tile_id;",
            )
            .unwrap();
        assert_eq!(inspect(&s.path).unwrap().zooms, [0, 2]);
        let id = TileId { zoom: 2, x: 3, y: 1 };
        let tile = Reader::open(&s.path).unwrap().tile(id).unwrap().unwrap();
        assert_eq!(tile.pixels[0], sample::colour(id));
    }

    #[test]
    fn what_is_no_map_is_said_to_be_none() {
        let file = |bytes: &[u8]| {
            let s = Sample::new();
            std::fs::write(&s.path, bytes).unwrap();
            why(&s)
        };
        assert!(file(b"").contains("no MBTiles file"));
        assert!(file(b"PMTiles\x03 and so on").contains("PMTiles"));
        assert!(file(b"versatiles_v02 and so on").contains("versatiles tool"));
        assert!(inspect(Path::new("/nowhere/at all.mbtiles")).is_err());

        let s = Sample::new();
        assert!(why(&s).contains("not one tile"), "{}", why(&s));
        s.db().execute_batch("DROP TABLE tiles").unwrap();
        assert!(why(&s).contains("no map tiles"), "{}", why(&s));

        // Vector tiles, packed and not, and something else altogether.
        for (bytes, format) in [(&[0x1f, 0x8b, 8][..], ""), (&[0x1a, 2, 3][..], "pbf")] {
            let s = Sample::new();
            s.tile(TileId { zoom: 0, x: 0, y: 0 }, bytes);
            s.says("format", format);
            assert!(matches!(inspect(&s.path), Err(Error::Vector)), "{}", why(&s));
        }
        let s = Sample::new();
        s.tile(TileId { zoom: 0, x: 0, y: 0 }, b"....ftypavif");
        s.says("format", "avif");
        assert!(why(&s).contains("\"avif\""), "{}", why(&s));
        // Larger than a graphics card may have room for: it is not even unpacked.
        let s = Sample::new().tiles(0..=0, ImageFormat::Png, WIDEST + 1);
        assert!(inspect(&s.path).is_err());
    }

    #[test]
    fn a_tile_is_found_by_where_it_is_and_one_that_is_not_there_is_none() {
        let s = Sample::new().tiles(0..=3, ImageFormat::Png, 256);
        let reader = Reader::open(&s.path).unwrap();
        for id in
            [(0, 0, 0), (1, 1, 0), (3, 5, 2), (3, 0, 7)].map(|(zoom, x, y)| TileId { zoom, x, y })
        {
            let tile = reader.tile(id).unwrap().unwrap();
            assert_eq!((tile.size, tile.pixels[0]), ([256, 256], sample::colour(id)), "{id:?}");
        }
        assert_eq!(reader.tile(TileId { zoom: 4, x: 0, y: 0 }), Ok(None));
        let bad = TileId { zoom: 5, x: 1, y: 1 };
        s.tile(bad, &[0x89, b'P', b'N', b'G', 1, 2, 3]);
        assert!(Reader::open(&s.path).unwrap().tile(bad).is_err());
    }

    #[test]
    fn the_road_of_a_town_is_where_somebody_drove_on_it() {
        // Both are made by scripts of their own (tools/gen_map_fixture.py), and so are the places,
        // from testdata/generated/geo/tracks.json.
        let town = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/generated/geo/made_up.mbtiles");
        let about = inspect(&town).unwrap();
        assert_eq!((about.side, about.zooms), (256, [11, 16]));
        assert_eq!(about.credit, "© Nobody: a made-up town");
        let reader = Reader::open(&town).unwrap();
        for place in [
            [11.575602437131533, 48.13758782048933],
            [11.57591735277423, 48.13816522449532],
            [11.581187743100497, 48.141692517409666],
        ] {
            for zoom in 14..=16 {
                let [x, y] = crate::world(place).map(|v| v * f64::from(1u32 << zoom));
                let tile = reader.tile(TileId { zoom, x: x as u32, y: y as u32 });
                let pixel = [x, y].map(|v| (v.fract() * 256.0) as usize);
                let is = tile.unwrap().unwrap()[(pixel[0], pixel[1])];
                assert_eq!(is, egui::Color32::from_rgb(250, 205, 100), "{place:?} {zoom}");
            }
        }
    }

    #[test]
    fn reading_a_map_leaves_nothing_beside_it() {
        // One that a program left in the mode in which it writes to a file beside it.
        let s = Sample::new().tiles(0..=1, ImageFormat::Png, 256);
        s.db().pragma_update(None, "journal_mode", "wal").unwrap();
        inspect(&s.path).unwrap();
        let reader = Reader::open(&s.path).unwrap();
        assert!(reader.tile(TileId { zoom: 1, x: 0, y: 0 }).unwrap().is_some());
        let beside = std::fs::read_dir(s.path.parent().unwrap()).unwrap().count();
        assert_eq!(beside, 1);
    }

    #[test]
    fn a_file_is_opened_whatever_it_is_called() {
        let of = |path: &str, windows| {
            uri_of(path.as_bytes(), windows).trim_end_matches("?mode=ro&immutable=1").to_owned()
        };
        assert_eq!(of("/a b/50%?#é.mbtiles", false), "file:///a%20b/50%25%3F%23%C3%A9.mbtiles");
        assert_eq!(of(r"C:\My maps\a.mbtiles", true), "file:///C:/My%20maps/a.mbtiles");
        assert_eq!(of(r"\\?\C:\maps\a.mbtiles", true), "file:///C:/maps/a.mbtiles");
        assert_eq!(of(r"\\server\maps\a.mbtiles", true), "file:////server/maps/a.mbtiles");
        let s = Sample::new().tiles(0..=0, ImageFormat::Png, 256);
        // Windows has no ? in a name.
        let odd = s.path.with_file_name(if cfg!(windows) { "50% #é.x" } else { "50%?#é \\.x" });
        std::fs::rename(&s.path, &odd).unwrap();
        assert!(inspect(&odd).is_ok());
    }

    #[test]
    fn bounds_that_cannot_be_are_none() {
        assert_eq!(bounds("-180,-85,180,85"), Some([-180.0, 180.0, -85.0, 85.0]));
        for text in ["", "1,2,3", "1,2,3,4,5", "a,b,c,d", "9,50,8,51", "8,51,9,50", "0,0,nan,1"] {
            assert_eq!(bounds(text), None, "{text}");
        }
    }

    #[test]
    fn credits_are_read_without_their_html() {
        assert_eq!(plain("a < b & c"), "a < b & c");
        assert_eq!(plain("<b>a</b><br/>b"), "ab");
        assert_eq!(plain("&amp;copy; <"), "&copy; <");
        assert_eq!(plain(&"é ".repeat(500)).chars().count(), 200);
    }
}
