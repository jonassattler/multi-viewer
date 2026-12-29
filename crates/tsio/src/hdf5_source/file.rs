//! The bytes of an HDF5 file, and the other files its virtual datasets take values from.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use hdf5_pure::{FormatError, MetadataBytes};
use tsmodel::{Error, Result};

use super::err;

/// The file, mapped into memory: the structure of it is read where it lies, from every
/// thread at once.
#[derive(Clone)]
pub struct Mapped(Arc<mapped::Mapped>);

thread_local! {
    /// Where the first read of this thread was since it was last set to None.
    static FIRST_READ: Cell<Option<u64>> = const { Cell::new(None) };
    /// Where every read of this thread was, while somebody asks.
    static READS: RefCell<Option<Vec<u64>>> = const { RefCell::new(None) };
}

impl Mapped {
    fn open(path: &Path) -> Result<Mapped> {
        Ok(Mapped(Arc::new(mapped::Mapped::open(path)?)))
    }

    /// As [`tsmodel::Source::check`].
    pub fn check(&self) -> Result<()> {
        Ok(self.0.check()?)
    }

    pub fn size(&self) -> u64 {
        self.0.len() as u64
    }

    pub fn slice(&self, offset: u64, len: usize) -> std::result::Result<&[u8], FormatError> {
        FIRST_READ.with(|f| f.set(f.get().or(Some(offset))));
        READS.with_borrow_mut(|reads| reads.iter_mut().for_each(|r| r.push(offset)));
        let end = offset
            .checked_add(len as u64)
            .ok_or(FormatError::OffsetOverflow { offset, length: len as u64 })?;
        if end > self.size() {
            return Err(FormatError::UnexpectedSourceEof { expected: end, available: self.size() });
        }
        Ok(&self.0[offset as usize..end as usize])
    }
}

impl hdf5_pure::Source for Mapped {
    fn len(&self) -> u64 {
        self.size()
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> std::result::Result<(), FormatError> {
        buf.copy_from_slice(self.slice(offset, buf.len())?);
        Ok(())
    }

    fn read_metadata(
        &self,
        offset: u64,
        len: usize,
    ) -> std::result::Result<MetadataBytes<'_>, FormatError> {
        MetadataBytes::from_slice(offset, self.slice(offset, len)?)
    }
}

/// What `work` gives, and where in the file it read first. Listing a group begins with the
/// group's own header, so for that this is where the group is -- which tells two names of one
/// group from two groups, and the reader does not say otherwise.
pub fn located<T>(work: impl FnOnce() -> T) -> (T, Option<u64>) {
    FIRST_READ.with(|f| f.set(None));
    let out = work();
    (out, FIRST_READ.with(Cell::get))
}

/// What `work` gives, and every place in the file it read at, in order.
pub fn followed<T>(work: impl FnOnce() -> T) -> (T, Vec<u64>) {
    READS.set(Some(Vec::new()));
    let out = work();
    (out, READS.take().unwrap_or_default())
}

/// An open file, its bytes, and where it is.
#[derive(Clone)]
pub struct Opened {
    pub file: hdf5_pure::File,
    pub bytes: Mapped,
    pub path: PathBuf,
}

impl Opened {
    pub fn open(path: &Path, warnings: &mut Vec<String>) -> Result<Opened> {
        use hdf5_pure::{ChunkCacheConfig, FileAccessProperties, WriteMarkPolicy};
        // Series are read whole and kept by the handle: a cache of their chunks would only be
        // a second copy.
        let options = FileAccessProperties::new().with_chunk_cache(ChunkCacheConfig::disabled());
        let bytes = Mapped::open(path)?;
        let opened = |file| Opened { file, bytes: bytes.clone(), path: path.to_owned() };
        match hdf5_pure::File::from_source_with_options(bytes.clone(), options) {
            Err(hdf5_pure::Error::FileMarkedInUse(_)) => {}
            other => return other.map(opened).map_err(err),
        }
        let options = options.with_write_mark_policy(WriteMarkPolicy::AllowSnapshot);
        let file = hdf5_pure::File::from_source_with_options(bytes.clone(), options).map_err(
            |e| match e {
                hdf5_pure::Error::FileMarkedInUse(_) => Error::Unsupported(
                    "the file is still being written, or its writer stopped without closing it \
                     (\"h5clear -s\" from the HDF5 tools clears that mark)"
                        .into(),
                ),
                e => err(e),
            },
        )?;
        warnings.push(
            "The file is still open for writing or was not closed properly: what was written \
             last may be missing."
                .into(),
        );
        Ok(opened(file))
    }
}

/// The other files that virtual datasets name, each looked for and opened once. Made anew for
/// every series that is read, so that nothing but the file itself stays open.
#[derive(Default)]
pub struct Files {
    /// Where the file of a name is, by the folder of the file that names it.
    places: Mutex<HashMap<(PathBuf, String), Option<PathBuf>>>,
    open: Mutex<HashMap<PathBuf, Option<Opened>>>,
}

impl Files {
    /// Where the file is that `from` calls `name`; None where there is none.
    pub fn place(&self, from: &Opened, name: &str) -> Option<PathBuf> {
        let folder = from.path.parent().unwrap_or(Path::new("")).to_owned();
        let key = (folder, name.to_owned());
        let mut places = self.places.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(known) = places.get(&key) {
            return known.clone();
        }
        // A file that is not a plain one would not be read but waited for.
        let found = candidates(from, name).into_iter().find(|p| p.is_file());
        places.entry(key).or_insert(found).clone()
    }

    /// Whether what was read of any of them was in it.
    pub fn check(&self) -> Result<()> {
        let open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        open.values().flatten().try_for_each(|file| file.bytes.check())
    }

    /// The file that `from` calls `name`, where it is there and is an HDF5 file.
    pub fn get(&self, from: &Opened, name: &str) -> Option<Opened> {
        if name == "." {
            return Some(from.clone());
        }
        let path = self.place(from, name)?;
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        let file = open.entry(path).or_insert_with_key(|p| Opened::open(p, &mut Vec::new()).ok());
        file.clone()
    }
}

/// Where HDF5 looks for a file named in another: at its full path, then beside the file that
/// names it, or that one's target where it is a link. Files are moved together, so one with a
/// full path that leads nowhere is looked for by its name alone.
fn candidates(from: &Opened, name: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let drive = name.as_bytes().get(1) == Some(&b':');
    let mut relative = name.to_owned();
    if drive || name.starts_with(['/', '\\']) {
        out.push(PathBuf::from(name));
        relative = name.rsplit(['/', '\\', ':']).next().unwrap_or(name).to_owned();
    }
    let real = std::fs::canonicalize(&from.path).ok();
    for file in [Some(&from.path), real.as_ref()].into_iter().flatten() {
        let folder = file.parent().unwrap_or(Path::new(""));
        out.push(folder.join(&relative));
        // Written on Windows and read elsewhere.
        if relative.contains('\\') {
            out.push(folder.join(relative.replace('\\', "/")));
        }
    }
    out
}
