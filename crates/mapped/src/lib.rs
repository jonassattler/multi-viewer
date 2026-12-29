//! Files mapped into memory, which another program may shorten while they are open.
//!
//! To read where a file has nothing any more is no error that a program is told of: Linux and macOS
//! end it, with SIGBUS. That is how it is with a program that writes its file anew, which makes it
//! empty first. So where such a signal is about a file that was opened here, there are zeros from
//! there on instead, and [`Mapped::check`] says that what was read is not to be relied on. Readers
//! are used to nonsense in a file and get over that. On Windows a file that is mapped cannot be
//! shortened.

use std::fs::File;
use std::io;
use std::ops::Deref;
use std::path::Path;

use memmap2::Mmap;

/// A file, as the bytes it had when it was opened.
pub struct Mapped {
    /// Before the map, as that is what is dropped first: it is not looked after when it is gone.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    watched: Option<faults::Watched>,
    map: Mmap,
    file: File,
}

impl Mapped {
    pub fn open(path: impl AsRef<Path>) -> io::Result<Mapped> {
        Mapped::new(File::open(path)?)
    }

    pub fn new(file: File) -> io::Result<Mapped> {
        // SAFETY: it is only read. That another program can change what is in it is so with every
        // file that is mapped: the readers check whatever they find, and find other bytes at worst.
        // Where it ends before the map does, `faults` has zeros.
        let map = unsafe { Mmap::map(&file)? };
        Ok(Mapped {
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            watched: faults::Watched::new(&map),
            map,
            file,
        })
    }

    /// Whether what was read until now was there. A file that something was added to is still what it
    /// was, and a shorter one is not.
    pub fn check(&self) -> io::Result<()> {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        let lost = self.watched.as_ref().is_some_and(faults::Watched::lost);
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        let lost = false;
        // What is missing of the last page is no fault, and there are zeros too.
        if lost || self.file.metadata()?.len() < self.map.len() as u64 {
            return Err(io::Error::other("the file was changed while it was open"));
        }
        Ok(())
    }
}

impl Deref for Mapped {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.map
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod faults {
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering::SeqCst};
    use std::sync::{Mutex, Once, OnceLock, PoisonError};

    use libc::{c_int, c_void, siginfo_t};

    /// Where a map is, and whether something was missing there.
    struct Place {
        start: usize,
        end: usize,
        lost: AtomicBool,
    }

    /// So many files are looked after at once; more are open as if there was nothing of this.
    const MOST: usize = 1024;

    /// The maps there are. A signal may come between any two instructions, and must not wait for
    /// anything: so there is no lock around these for it, and what one points at is there for ever.
    /// It would otherwise have to be known when no signal looks at it any more, for a few bytes a
    /// file.
    static PLACES: [AtomicPtr<Place>; MOST] = [const { AtomicPtr::new(null_mut()) }; MOST];

    /// Held where [`PLACES`] is changed, so that a map is in it only while it is there: it is taken
    /// out before that is given back to the system, which may have another one there right after.
    static CHANGES: Mutex<()> = Mutex::new(());

    /// How large the pages of memory are.
    static PAGE: AtomicUsize = AtomicUsize::new(0);

    /// What was done about the signal before.
    static BEFORE: OnceLock<libc::sigaction> = OnceLock::new();

    pub struct Watched {
        place: &'static Place,
        at: usize,
    }

    impl Watched {
        pub fn new(map: &[u8]) -> Option<Watched> {
            static LISTEN: Once = Once::new();
            LISTEN.call_once(listen);
            if map.is_empty() || BEFORE.get().is_none() {
                return None;
            }
            let _changes = CHANGES.lock().unwrap_or_else(PoisonError::into_inner);
            let at = PLACES.iter().position(|place| place.load(SeqCst).is_null())?;
            let start = map.as_ptr() as usize;
            let place = Place { start, end: start + map.len(), lost: AtomicBool::new(false) };
            let place = Box::into_raw(Box::new(place));
            PLACES[at].store(place, SeqCst);
            // SAFETY: just made, and never freed.
            Some(Watched { place: unsafe { &*place }, at })
        }

        pub fn lost(&self) -> bool {
            self.place.lost.load(SeqCst)
        }
    }

    impl Drop for Watched {
        fn drop(&mut self) {
            let _changes = CHANGES.lock().unwrap_or_else(PoisonError::into_inner);
            PLACES[self.at].store(null_mut(), SeqCst);
        }
    }

    fn listen() {
        // SAFETY: plain calls of the system, with structures that are filled in before they are read;
        // all zeros is a valid value of `sigaction`.
        unsafe {
            let Ok(page) = usize::try_from(libc::sysconf(libc::_SC_PAGESIZE)) else { return };
            if !page.is_power_of_two() {
                return;
            }
            PAGE.store(page, SeqCst);
            let mut before: libc::sigaction = std::mem::zeroed();
            if libc::sigaction(libc::SIGBUS, std::ptr::null(), &mut before) != 0 {
                return;
            }
            // Before there is a signal that needs it.
            let _ = BEFORE.set(before);
            let mut now: libc::sigaction = std::mem::zeroed();
            now.sa_sigaction = fault as extern "C" fn(c_int, *mut siginfo_t, *mut c_void) as usize;
            // On a stack of its own where the thread has one, as Rust's threads do.
            now.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK;
            libc::sigemptyset(&mut now.sa_mask);
            libc::sigaction(libc::SIGBUS, &now, null_mut());
        }
    }

    /// Something was read, or written, where there is nothing. Only what is allowed in a signal is
    /// done here: no memory is asked for, and nothing is waited for.
    extern "C" fn fault(signal: c_int, info: *mut siginfo_t, context: *mut c_void) {
        // SAFETY: the system hands over a valid one.
        let (code, at) = unsafe { ((*info).si_code, (*info).si_addr() as usize) };
        // One that another program sent is about no address.
        let place = (code > 0).then(|| place_of(at)).flatten();
        if place.is_some_and(|place| empty_from(place, at)) {
            // What was reading goes on with the same instruction, and finds zeros.
            return;
        }
        let before = BEFORE.get().filter(|before| {
            before.sa_sigaction != libc::SIG_DFL && before.sa_sigaction != libc::SIG_IGN
        });
        let Some(before) = before else {
            // It is what it would have been without this: the end.
            // SAFETY: both may be called in a signal. The one raised comes when this has returned.
            unsafe {
                libc::signal(signal, libc::SIG_DFL);
                libc::raise(signal);
            }
            return;
        };
        // SAFETY: what was given to the system as a function of this kind, by what its flags say.
        unsafe {
            if before.sa_flags & libc::SA_SIGINFO != 0 {
                let handler: extern "C" fn(c_int, *mut siginfo_t, *mut c_void) =
                    std::mem::transmute(before.sa_sigaction);
                handler(signal, info, context);
            } else {
                let handler: extern "C" fn(c_int) = std::mem::transmute(before.sa_sigaction);
                handler(signal);
            }
        }
    }

    fn place_of(at: usize) -> Option<&'static Place> {
        let places = PLACES.iter().map(|place| place.load(SeqCst)).filter(|p| !p.is_null());
        // SAFETY: what is in there was made by a `Box`, and is never freed.
        places.map(|place| unsafe { &*place }).find(|place| (place.start..place.end).contains(&at))
    }

    /// Put zeros in a map, from the page that `at` is in to its end. What a file has no more is its
    /// end, so there is nothing after that page either.
    fn empty_from(place: &Place, at: usize) -> bool {
        let from = at & !(PAGE.load(SeqCst) - 1);
        // SAFETY: all of it is in the map, which is there for as long as somebody reads from it, and
        // that is being done. Nothing in it is ever written.
        let put = unsafe {
            libc::mmap(
                from as *mut c_void,
                place.end - from,
                libc::PROT_READ,
                libc::MAP_PRIVATE | libc::MAP_ANON | libc::MAP_FIXED,
                -1,
                0,
            )
        };
        if put == libc::MAP_FAILED {
            return false;
        }
        place.lost.store(true, SeqCst);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Made(PathBuf);

    impl Made {
        fn new(name: &str, bytes: &[u8]) -> Made {
            let path = std::env::temp_dir().join(format!("mapped {name} {}", std::process::id()));
            std::fs::write(&path, bytes).unwrap();
            Made(path)
        }

        #[cfg(unix)]
        fn cut(&self, len: u64) {
            File::options().write(true).open(&self.0).unwrap().set_len(len).unwrap();
        }
    }

    impl Drop for Made {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    #[cfg(unix)]
    const LEN: usize = 1 << 20;

    #[test]
    fn a_file_is_its_bytes() {
        let made = Made::new("whole", b"abc");
        let map = Mapped::open(&made.0).unwrap();
        assert_eq!(&map[..], b"abc");
        map.check().unwrap();
        // One that is still written to is what it was.
        std::io::Write::write_all(&mut File::options().append(true).open(&made.0).unwrap(), b"de")
            .unwrap();
        map.check().unwrap();
        assert!(Mapped::open(Made::new("empty", b"").0.as_path()).unwrap().is_empty());
        assert!(Mapped::open(made.0.with_extension("none")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn what_is_missing_of_a_file_is_zeros_and_said() {
        for (n, left) in [0, 1, 5000, LEN as u64 / 2, LEN as u64 - 1].into_iter().enumerate() {
            let made = Made::new(&format!("cut {n}"), &vec![7; LEN]);
            let map = Mapped::open(&made.0).unwrap();
            let other = Mapped::open(&made.0).unwrap();
            assert_eq!(map[LEN - 1], 7);
            made.cut(left);
            // From many threads at once, and each from another place.
            std::thread::scope(|s| {
                for thread in 0..8 {
                    let map = &map;
                    s.spawn(move || {
                        for i in (0..LEN).map(|i| (i + thread * LEN / 8) % LEN) {
                            assert_eq!(map[i], if (i as u64) < left { 7 } else { 0 }, "{i}");
                        }
                    });
                }
            });
            assert!(map.check().is_err());
            // Nobody has read from this one, and it is known all the same.
            assert!(other.check().is_err());
        }
    }

    /// Maps come and go in the same places in memory while others are found to be cut short.
    #[cfg(unix)]
    #[test]
    fn a_map_that_is_gone_is_not_looked_after() {
        std::thread::scope(|s| {
            for thread in 0..6 {
                s.spawn(move || {
                    for i in 0..300 {
                        let len = 4096 * (1 + (i * 7 + thread) % 40);
                        let made = Made::new(&format!("gone {thread}"), &vec![7; len]);
                        let map = Mapped::open(&made.0).unwrap();
                        if i % 3 == 0 {
                            made.cut(0);
                            assert!(map.iter().all(|&b| b == 0));
                            assert!(map.check().is_err());
                        } else {
                            assert!(map.iter().all(|&b| b == 7));
                            map.check().unwrap();
                        }
                    }
                });
            }
        });
    }

    /// A signal that is not about a file ends the program, as it did.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn other_faults_are_what_they_were() {
        use std::os::unix::process::ExitStatusExt;
        const ASKED: &str = "MAPPED_TEST_FAULT";
        if std::env::var_os(ASKED).is_some() {
            let made = Made::new("fault", &[7; 100]);
            let _map = Mapped::open(&made.0).unwrap();
            drop(made);
            // SAFETY: a signal to itself, which is to end it.
            unsafe { libc::raise(libc::SIGBUS) };
            unsafe { libc::raise(libc::SIGBUS) };
            std::process::exit(0);
        }
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::other_faults_are_what_they_were"])
            .env(ASKED, "1")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        assert_eq!(status.signal(), Some(libc::SIGBUS));
    }
}
