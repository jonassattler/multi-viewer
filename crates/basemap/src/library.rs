//! The maps somebody has: copies of their files in a folder, and files that stay where they are.
//!
//! The folder has a small database that lists them, `maps.sqlite`, and each copy under the number
//! it has there, `7.mbtiles`. A copy that is taken away is one file that is deleted, whose room is
//! free at once; and one that is broken harms no other. Only files that are named so are ever
//! deleted.

use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, TransactionBehavior};

use crate::mbtiles::{self, About, Format};
use crate::Error;

/// A map of the library.
#[derive(Clone, Debug, PartialEq)]
pub struct Map {
    /// What it is known by: no two maps ever had the same.
    pub id: i64,
    pub name: String,
    /// Where its file is.
    pub path: PathBuf,
    /// Whether that is the library's own.
    pub copied: bool,
    /// How many bytes it has.
    pub size: u64,
    /// Whether the file is there now.
    pub there: bool,
    pub about: About,
}

/// How far the copying of a map is, and what stops it.
#[derive(Debug, Default)]
pub struct Progress {
    done: AtomicU64,
    of: AtomicU64,
    cancelled: AtomicBool,
}

impl Progress {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    /// How many bytes are copied, of how many. Of none, before it has begun.
    pub fn bytes(&self) -> [u64; 2] {
        [self.done.load(Ordering::Relaxed), self.of.load(Ordering::Relaxed)]
    }

    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
}

/// A folder of maps. It is made once there is something to put there.
#[derive(Clone, Debug)]
pub struct Library {
    folder: PathBuf,
}

const INDEX: &str = "maps.sqlite";
/// What a copy is called until it is whole.
const PART: &str = "part";
/// What is in the index, once that is another.
const VERSION: i64 = 1;

impl Library {
    pub fn new(folder: impl Into<PathBuf>) -> Library {
        Library { folder: folder.into() }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// All maps, the one added last at the end.
    pub fn maps(&self) -> Result<Vec<Map>, Error> {
        if !self.folder.join(INDEX).exists() {
            return Ok(Vec::new());
        }
        let db = self.index()?;
        let mut of = db.prepare(
            "SELECT id, name, path, size, format, side, min_zoom, max_zoom, west, east, south,
                    north, credit, license FROM maps ORDER BY id",
        )?;
        let rows = of.query_map([], |r| {
            let id = r.get(0)?;
            let outside: Option<String> = r.get(2)?;
            let copied = outside.is_none();
            let path = outside.map_or_else(|| self.copy(id), PathBuf::from);
            let format: String = r.get(4)?;
            let format = Format::ALL.into_iter().find(|f| f.label() == format);
            let mut bounds = [0.0; 4];
            let mut bounded = true;
            for (i, side) in bounds.iter_mut().enumerate() {
                match r.get::<_, Option<f64>>(8 + i)? {
                    Some(v) => *side = v,
                    None => bounded = false,
                }
            }
            Ok(Map {
                id,
                name: r.get(1)?,
                copied,
                size: r.get::<_, i64>(3)?.max(0) as u64,
                there: path.is_file(),
                path,
                about: About {
                    // One that a later version added is none that this one can draw.
                    format: format.ok_or(rusqlite::Error::InvalidQuery)?,
                    side: r.get(5)?,
                    zooms: [r.get(6)?, r.get(7)?],
                    bounds: bounded.then_some(bounds),
                    credit: r.get(12)?,
                    license: r.get(13)?,
                },
            })
        })?;
        Ok(rows
            .filter(|r| !matches!(r, Err(rusqlite::Error::InvalidQuery)))
            .collect::<Result<_, _>>()?)
    }

    /// Copy a map into the library. Whatever becomes of it, the file it is of stays as it is, and
    /// nothing is left of a copy that did not get done.
    pub fn import(&self, from: &Path, progress: &Progress) -> Result<Map, Error> {
        let about = mbtiles::inspect(from)?;
        // What is in it would be missed.
        if fs::metadata(beside(from, "-wal")).is_ok_and(|m| m.len() > 0) {
            return Err(Error::Unfinished);
        }
        fs::create_dir_all(&self.folder).map_err(|e| Error::file(&self.folder, e))?;
        self.sweep(Duration::from_secs(24 * 3600));
        let part = Part(self.folder.join(format!("{}.{PART}", unique())));
        let size = copy(from, &part.0, progress)?;
        self.add(from, None, &about, size, |id| {
            let to = self.copy(id);
            fs::rename(&part.0, &to).map_err(|e| Error::file(&to, e))
        })
    }

    /// Add a map that stays where it is.
    pub fn link(&self, from: &Path) -> Result<Map, Error> {
        let from = std::path::absolute(from).map_err(|e| Error::file(from, e))?;
        let about = mbtiles::inspect(&from)?;
        // It is kept as a text, which a path need not be everywhere.
        let path = from.to_str().ok_or(Error::Name)?.to_owned();
        if self.maps()?.iter().any(|m| !m.copied && m.path == from) {
            return Err(Error::Already);
        }
        let size = fs::metadata(&from).map_err(|e| Error::file(&from, e))?.len();
        self.add(&from, Some(path), &about, size, |_| Ok(()))
    }

    /// List a map, once `place` has put its file where it belongs.
    fn add(
        &self,
        from: &Path,
        outside: Option<String>,
        about: &About,
        size: u64,
        place: impl FnOnce(i64) -> Result<(), Error>,
    ) -> Result<Map, Error> {
        let mut db = self.index()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let stem = from.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut name = stem.clone();
        let mut n = 2;
        while tx.query_row("SELECT count(*) FROM maps WHERE name = ?1", [&name], |r| {
            r.get::<_, i64>(0)
        })? > 0
        {
            name = format!("{stem} ({n})");
            n += 1;
        }
        let bound = |i: usize| about.bounds.map(|b| b[i]);
        tx.execute(
            "INSERT INTO maps (name, path, size, format, side, min_zoom, max_zoom, west, east,
                               south, north, credit, license)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            rusqlite::params![
                name,
                outside,
                size as i64,
                about.format.label(),
                about.side,
                about.zooms[0],
                about.zooms[1],
                bound(0),
                bound(1),
                bound(2),
                bound(3),
                about.credit,
                about.license,
            ],
        )?;
        let id = tx.last_insert_rowid();
        place(id)?;
        tx.commit()?;
        let copied = outside.is_none();
        let path = outside.map_or_else(|| self.copy(id), PathBuf::from);
        Ok(Map { id, name, path, copied, size, there: true, about: about.clone() })
    }

    /// Call a map something else. Nothing is no name.
    pub fn rename(&self, id: i64, name: &str) -> Result<(), Error> {
        let name = name.trim();
        if !name.is_empty() {
            self.index()?.execute("UPDATE maps SET name = ?2 WHERE id = ?1", (id, name))?;
        }
        Ok(())
    }

    /// Take a map away: its copy is deleted, and a file that is not the library's own is only
    /// forgotten. Nobody may have it open: on Windows it could not be deleted.
    pub fn remove(&self, id: i64) -> Result<(), Error> {
        let db = self.index()?;
        let outside: Option<Option<String>> =
            db.query_row("SELECT path FROM maps WHERE id = ?1", [id], |r| r.get(0)).optional()?;
        if outside == Some(None) {
            delete(&self.copy(id))?;
        }
        db.execute("DELETE FROM maps WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Take all maps away, as [`Library::remove`] does each, and what is left of any other. One
    /// that cannot be deleted stays, and keeps none of the others.
    pub fn clear(&self) -> Result<(), Error> {
        let mut failed = None;
        for map in self.maps()? {
            if let Err(e) = self.remove(map.id) {
                failed.get_or_insert(e);
            }
        }
        // Those of maps that are still listed could not be deleted just now.
        let listed: Vec<PathBuf> = self.maps()?.into_iter().map(|m| m.path).collect();
        for (path, _) in self.own().into_iter().filter(|(path, _)| !listed.contains(path)) {
            if let Err(e) = delete(&path) {
                failed.get_or_insert(e);
            }
        }
        failed.map_or(Ok(()), Err)
    }

    /// How many bytes the library takes.
    pub fn size(&self) -> u64 {
        let index = fs::metadata(self.folder.join(INDEX)).map_or(0, |m| m.len());
        index + self.own().iter().map(|(_, m)| m.len()).sum::<u64>()
    }

    fn copy(&self, id: i64) -> PathBuf {
        self.folder.join(format!("{id}.mbtiles"))
    }

    /// The copies in the folder, whole and not. Anything else there is somebody else's.
    fn own(&self) -> Vec<(PathBuf, fs::Metadata)> {
        let files = fs::read_dir(&self.folder).into_iter().flatten().flatten();
        files
            .filter(|file| {
                let name = file.file_name();
                let Some((stem, end)) = name.to_str().and_then(|n| n.split_once('.')) else {
                    return false;
                };
                let numbered = |by: &[char]| {
                    let digit = |c: char| c.is_ascii_digit() || by.contains(&c);
                    !stem.is_empty() && stem.chars().all(digit)
                };
                (end == "mbtiles" && numbered(&[])) || (end == PART && numbered(&['-']))
            })
            .filter_map(|file| Some((file.path(), file.metadata().ok()?)))
            .filter(|(_, m)| m.is_file())
            .collect()
    }

    /// Delete the copies that were begun so long ago that nobody is at them any more: the
    /// program ended in the middle of it.
    fn sweep(&self, older: Duration) {
        for (path, m) in self.own() {
            let age = m.modified().ok().and_then(|t| t.elapsed().ok());
            if path.extension().is_some_and(|x| x == PART) && age.is_some_and(|age| age > older) {
                let _ = delete(&path);
            }
        }
    }

    fn index(&self) -> Result<Connection, Error> {
        fs::create_dir_all(&self.folder).map_err(|e| Error::file(&self.folder, e))?;
        let mut db = Connection::open(self.folder.join(INDEX))?;
        // Another window of the program may be writing to it.
        db.busy_timeout(Duration::from_secs(5))?;
        let version = |db: &Connection| -> rusqlite::Result<i64> {
            db.query_row("PRAGMA user_version", [], |r| r.get(0))
        };
        if version(&db)? == 0 {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            if version(&tx)? == 0 {
                tx.execute_batch(
                    "CREATE TABLE maps (
                         id INTEGER PRIMARY KEY AUTOINCREMENT,
                         name TEXT NOT NULL,
                         -- Where a map is that stays there. A copy is in <id>.mbtiles.
                         path TEXT,
                         size INTEGER NOT NULL,
                         format TEXT NOT NULL,
                         side INTEGER NOT NULL,
                         min_zoom INTEGER NOT NULL,
                         max_zoom INTEGER NOT NULL,
                         west REAL, east REAL, south REAL, north REAL,
                         credit TEXT NOT NULL,
                         license TEXT NOT NULL
                     );",
                )?;
                tx.pragma_update(None, "user_version", VERSION)?;
            }
            tx.commit()?;
        }
        match version(&db)? {
            VERSION => Ok(db),
            _ => Err(Error::Newer),
        }
    }
}

/// A file that is deleted unless it was given another name.
struct Part(PathBuf);

impl Drop for Part {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// A name nobody else has: that of this process, and the time.
fn unique() -> String {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    format!("{}-{}", std::process::id(), since.map_or(0, |t| t.as_nanos()))
}

fn beside(path: &Path, end: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(end);
    name.into()
}

fn delete(path: &Path) -> Result<(), Error> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        // ERROR_SHARING_VIOLATION.
        Err(e) if cfg!(windows) && e.raw_os_error() == Some(32) => Err(Error::InUse),
        Err(e) => Err(Error::file(path, e)),
    }
}

/// Copy a file, part by part, so that it can be seen how far it is, and be stopped.
fn copy(from: &Path, to: &Path, progress: &Progress) -> Result<u64, Error> {
    let reading = |e| Error::file(from, e);
    let writing = |e| Error::file(to, e);
    let mut source = File::open(from).map_err(reading)?;
    let size = source.metadata().map_err(reading)?.len();
    progress.of.store(size, Ordering::Relaxed);
    let mut target = File::create_new(to).map_err(writing)?;
    let mut some = vec![0; 4 << 20];
    let mut done = 0;
    loop {
        if progress.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let n = match source.read(&mut some) {
            Ok(n) => n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(reading(e)),
        };
        if n == 0 {
            break;
        }
        target.write_all(&some[..n]).map_err(writing)?;
        done += n as u64;
        progress.done.store(done, Ordering::Relaxed);
    }
    if done != size {
        return Err(Error::Changed);
    }
    // It is there before it is listed, should the power fail in between.
    target.sync_all().map_err(writing)?;
    if progress.is_cancelled() {
        return Err(Error::Cancelled);
    }
    Ok(size)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample::{Folder, Sample};
    use image::ImageFormat;

    use crate::shortbread::made;

    fn sample() -> Sample {
        Sample::new().tiles(0..=2, ImageFormat::Png, 256)
    }

    fn library(folder: &Folder) -> Library {
        Library::new(folder.0.join("maps"))
    }

    fn there(library: &Library) -> Vec<String> {
        let files = fs::read_dir(library.folder()).into_iter().flatten().flatten();
        let mut names: Vec<_> =
            files.map(|f| f.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    #[test]
    fn a_map_is_copied_and_is_there_the_next_time() {
        let (folder, s) = (Folder::new(), sample());
        s.says("bounds", "1,2,3,4");
        let maps = library(&folder);
        assert_eq!(maps.maps().unwrap(), []);
        assert!(folder.names().is_empty(), "nothing is made to look");
        let progress = Progress::default();
        let map = maps.import(&s.path, &progress).unwrap();
        let size = fs::metadata(&s.path).unwrap().len();
        assert_eq!(progress.bytes(), [size, size]);
        assert_eq!((map.name.as_str(), map.copied, map.size), ("a map", true, size));
        assert_eq!(map.about.bounds, Some([1.0, 3.0, 2.0, 4.0]));
        assert_eq!(fs::read(&map.path).unwrap(), fs::read(&s.path).unwrap());
        assert_eq!(there(&maps), ["1.mbtiles", INDEX]);
        // Another program, or this one once it is started again.
        assert_eq!(library(&folder).maps().unwrap(), [map]);
        assert!(maps.size() > size);
        // It is the library's own: the file it was copied from can go.
        drop(s);
        assert!(maps.maps().unwrap()[0].there);
    }

    #[test]
    fn a_map_can_stay_where_it_is() {
        let (folder, s) = (Folder::new(), sample());
        let maps = library(&folder);
        let map = maps.link(&s.path).unwrap();
        assert_eq!((map.copied, &map.path), (false, &s.path));
        assert_eq!(maps.maps().unwrap(), std::slice::from_ref(&map));
        assert!(matches!(maps.link(&s.path), Err(Error::Already)));
        assert_eq!(there(&maps), [INDEX]);
        let away = s.path.with_extension("away");
        fs::rename(&s.path, &away).unwrap();
        assert!(!maps.maps().unwrap()[0].there);
        fs::rename(&away, &s.path).unwrap();
        maps.remove(map.id).unwrap();
        assert_eq!(maps.maps().unwrap(), []);
        assert!(s.path.is_file(), "it is not the library's to delete");
    }

    #[test]
    fn a_copy_that_is_stopped_or_fails_leaves_nothing() {
        let (folder, s) = (Folder::new(), sample());
        let maps = library(&folder);
        let progress = Progress::default();
        progress.cancel();
        assert!(matches!(maps.import(&s.path, &progress), Err(Error::Cancelled)));
        assert!(there(&maps).is_empty(), "{:?}", there(&maps));

        let vector = Sample::new();
        let other = made::tile(vec![made::Layer::new("transportation")]);
        vector.tile(crate::TileId { zoom: 0, x: 0, y: 0 }, &other);
        assert!(matches!(maps.import(&vector.path, &Progress::default()), Err(Error::Schema(_))));
        // A program is not done with it: some of the map is in a file beside it.
        fs::write(beside(&s.path, "-wal"), b"more tiles").unwrap();
        assert!(matches!(maps.import(&s.path, &Progress::default()), Err(Error::Unfinished)));
        assert!(there(&maps).is_empty(), "{:?}", there(&maps));
        assert_eq!(maps.maps().unwrap(), []);
    }

    #[test]
    fn a_vector_map_is_kept_as_one() {
        let (folder, s) = (Folder::new(), Sample::new());
        let sea = made::packed(&made::tile(vec![made::Layer::new("ocean")]));
        s.tile(crate::TileId { zoom: 0, x: 0, y: 0 }, &sea);
        let maps = library(&folder);
        let map = maps.import(&s.path, &Progress::default()).unwrap();
        assert_eq!(map.about.format, Format::Vector);
        assert_eq!(maps.maps().unwrap(), [map]);
    }

    #[test]
    fn maps_are_renamed_and_a_name_is_not_there_twice_by_itself() {
        let (folder, s) = (Folder::new(), sample());
        let maps = library(&folder);
        let ids: Vec<i64> =
            (0..3).map(|_| maps.import(&s.path, &Progress::default()).unwrap().id).collect();
        let names =
            || -> Vec<String> { maps.maps().unwrap().into_iter().map(|m| m.name).collect() };
        assert_eq!(names(), ["a map", "a map (2)", "a map (3)"]);
        maps.rename(ids[1], "  Bremen ").unwrap();
        maps.rename(ids[2], "   ").unwrap();
        assert_eq!(names(), ["a map", "Bremen", "a map (3)"]);
        // A number is not given again: who remembers a map does not get another.
        maps.remove(ids[2]).unwrap();
        assert!(!there(&maps).contains(&"3.mbtiles".to_owned()));
        assert_eq!(maps.import(&s.path, &Progress::default()).unwrap().id, ids[2] + 1);
    }

    #[test]
    fn clearing_deletes_what_is_the_librarys_and_nothing_else() {
        let (folder, s, other) = (Folder::new(), sample(), sample());
        let maps = library(&folder);
        maps.import(&s.path, &Progress::default()).unwrap();
        maps.import(&s.path, &Progress::default()).unwrap();
        maps.link(&other.path).unwrap();
        let file = |name: &str| fs::write(maps.folder().join(name), b"something").unwrap();
        // A copy that nobody finished, one that is not listed, and files of somebody else.
        let names =
            ["12-345.part", "77.mbtiles", "mine.mbtiles", "notes.txt", "7.mbtiles.bak", ".mbtiles"];
        names.into_iter().for_each(file);
        maps.clear().unwrap();
        assert_eq!(maps.maps().unwrap(), []);
        assert_eq!(there(&maps), [".mbtiles", "7.mbtiles.bak", INDEX, "mine.mbtiles", "notes.txt"]);
        assert!(s.path.is_file() && other.path.is_file());
        // It is as good as new.
        assert!(maps.import(&s.path, &Progress::default()).is_ok());
        assert!(library(&Folder::new()).clear().is_ok());
    }

    #[test]
    fn one_that_is_gone_can_be_taken_away_too() {
        let (folder, s) = (Folder::new(), sample());
        let maps = library(&folder);
        let map = maps.import(&s.path, &Progress::default()).unwrap();
        fs::remove_file(&map.path).unwrap();
        assert!(!maps.maps().unwrap()[0].there);
        maps.remove(map.id).unwrap();
        maps.remove(map.id).unwrap();
        assert_eq!(maps.maps().unwrap(), []);
    }

    #[test]
    fn copies_nobody_is_at_any_more_are_swept_away() {
        let (folder, s) = (Folder::new(), sample());
        let maps = library(&folder);
        maps.import(&s.path, &Progress::default()).unwrap();
        fs::write(maps.folder().join("1-2.part"), b"some").unwrap();
        maps.sweep(Duration::from_secs(3600));
        assert_eq!(there(&maps), ["1-2.part", "1.mbtiles", INDEX], "it may be at it still");
        std::thread::sleep(Duration::from_millis(20));
        maps.sweep(Duration::ZERO);
        assert_eq!(there(&maps), ["1.mbtiles", INDEX]);
    }

    #[test]
    fn a_library_of_a_later_version_is_left_alone() {
        let (folder, s) = (Folder::new(), sample());
        let maps = library(&folder);
        maps.import(&s.path, &Progress::default()).unwrap();
        maps.index().unwrap().pragma_update(None, "user_version", VERSION + 1).unwrap();
        assert!(matches!(maps.maps(), Err(Error::Newer)));
        assert!(matches!(maps.clear(), Err(Error::Newer)));
        assert!(there(&maps).contains(&"1.mbtiles".to_owned()));
    }
}
