//! Maps made up for the tests.

use std::ops::RangeInclusive;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use egui::Color32;
use image::{ImageFormat, Rgb, RgbImage};
use rusqlite::Connection;

use crate::TileId;

/// A folder of a test's own, and gone with it.
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new() -> Folder {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let n = COUNT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("basemap test {}-{n}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Folder(path)
    }

    pub fn names(&self) -> Vec<String> {
        let there = std::fs::read_dir(&self.0).into_iter().flatten().flatten();
        let mut names: Vec<_> =
            there.map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub struct Sample {
    pub path: PathBuf,
    _folder: Folder,
}

/// The colour a tile is of, by which it is known.
pub fn colour(TileId { zoom, x, y }: TileId) -> Color32 {
    Color32::from_rgb(zoom * 10 + 5, (x % 200) as u8 + 20, (y % 200) as u8 + 20)
}

impl Sample {
    /// A map without a tile.
    pub fn new() -> Sample {
        let folder = Folder::new();
        let path = folder.0.join("a map.mbtiles");
        let sample = Sample { path, _folder: folder };
        sample
            .db()
            .execute_batch(
                "CREATE TABLE metadata (name TEXT, value TEXT);
                 CREATE TABLE tiles (zoom_level INTEGER, tile_column INTEGER, tile_row INTEGER,
                                     tile_data BLOB);
                 CREATE UNIQUE INDEX tile_index ON tiles (zoom_level, tile_column, tile_row);",
            )
            .unwrap();
        sample
    }

    pub fn db(&self) -> Connection {
        Connection::open(&self.path).unwrap()
    }

    pub fn says(&self, name: &str, value: &str) {
        self.db().execute("INSERT INTO metadata VALUES (?1, ?2)", (name, value)).unwrap();
    }

    pub fn tile(&self, id: TileId, bytes: &[u8]) {
        put(&self.db(), id, bytes);
    }

    /// With every tile there is at some zooms.
    pub fn tiles(self, zooms: RangeInclusive<u8>, format: ImageFormat, side: u32) -> Sample {
        let mut db = self.db();
        // All at once: each on its own would be waited for until it is on the disk.
        let all = db.transaction().unwrap();
        for zoom in zooms {
            for (x, y) in (0..1 << zoom).flat_map(|x| (0..1 << zoom).map(move |y| (x, y))) {
                let id = TileId { zoom, x, y };
                put(&all, id, &picture(id, format, side));
            }
        }
        all.commit().unwrap();
        self
    }
}

fn put(db: &Connection, id: TileId, bytes: &[u8]) {
    let row = (1i64 << id.zoom) - 1 - i64::from(id.y);
    let of = (i64::from(id.zoom), i64::from(id.x), row, bytes);
    db.execute("INSERT INTO tiles VALUES (?1, ?2, ?3, ?4)", of).unwrap();
}

pub fn picture(id: TileId, format: ImageFormat, side: u32) -> Vec<u8> {
    let [r, g, b, _] = colour(id).to_array();
    let mut out = std::io::Cursor::new(Vec::new());
    RgbImage::from_pixel(side, side, Rgb([r, g, b])).write_to(&mut out, format).unwrap();
    out.into_inner()
}
