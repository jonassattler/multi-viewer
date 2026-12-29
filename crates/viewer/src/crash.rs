//! What is left of a panic, which is a bug of the viewer: a file that says what it was, for a report
//! that somebody writes, and a viewer that goes on. Nothing of it is sent anywhere.

use std::io::Write;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};

/// A file longer than this begins anew.
const LOG_MOST: u64 = 1 << 20;
/// So many frames in a row can fail before it is of no use to go on.
const FRAMES_MOST: u32 = 3;

/// The file that says what went wrong inside the viewer.
pub fn log() -> PathBuf {
    crate::files::cache_folder().join("crash.log")
}

/// Have every panic written there from now on, on whichever thread, besides what is printed.
pub fn keep_log() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        let thread = std::thread::current();
        let entry = format!(
            "multi-viewer {} on {}, thread {:?}, {}\n{panic}\n{}\n\n",
            crate::about::VERSION,
            std::env::consts::OS,
            thread.name().unwrap_or("without a name"),
            crate::ai::today(),
            std::backtrace::Backtrace::force_capture(),
        );
        // There is nobody to tell where it cannot be written.
        let _ = write(&log(), &entry);
        before(panic);
    }));
}

fn write(path: &Path, entry: &str) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let long = std::fs::metadata(path).is_ok_and(|m| m.len() > LOG_MOST);
    let mut file = std::fs::OpenOptions::new();
    file.create(true).write(true).append(!long).truncate(long);
    file.open(path)?.write_all(entry.as_bytes())
}

/// Goes on after a frame that panicked, unless they all do.
#[derive(Default)]
pub struct Frames {
    /// How many failed one after the other.
    failed: u32,
}

/// What came of a frame.
#[derive(Debug, PartialEq, Eq)]
pub enum Frame {
    Drawn,
    /// It was left where it panicked.
    Failed,
}

impl Frames {
    /// Draw one. `last` is done when there is no use in going on, and then it panics after all.
    pub fn draw<T>(
        &mut self,
        of: &mut T,
        draw: impl FnOnce(&mut T),
        last: impl FnOnce(&mut T),
    ) -> Frame {
        // What is in the app is made of whole steps: at worst a dialog is closed that was open.
        match catch_unwind(AssertUnwindSafe(|| draw(of))) {
            Ok(()) => {
                self.failed = 0;
                Frame::Drawn
            }
            Err(panic) => {
                self.failed += 1;
                if self.failed >= FRAMES_MOST {
                    last(of);
                    resume_unwind(panic);
                }
                Frame::Failed
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_that_fails_is_not_the_end_but_several_are() {
        let mut frames = Frames::default();
        let mut saved = 0;
        let ctx = egui::Context::default();
        // In the middle of a layout, as it would be.
        let mut frame = |saved: &mut u32, fails: bool| {
            let mut out = Frame::Drawn;
            ctx.run_ui(egui::RawInput::default(), |ui| {
                let draw = |_: &mut u32| {
                    ui.horizontal(|ui| {
                        ui.label("a");
                        assert!(!fails, "a frame that fails");
                    });
                };
                out = frames.draw(saved, draw, |saved| *saved += 1);
            })
            .drop_without_applying_deltas();
            out
        };
        for _ in 0..3 {
            assert_eq!(frame(&mut saved, true), Frame::Failed);
            assert_eq!(frame(&mut saved, true), Frame::Failed);
            assert_eq!(frame(&mut saved, false), Frame::Drawn);
        }
        assert_eq!(frame(&mut saved, true), Frame::Failed);
        assert_eq!(frame(&mut saved, true), Frame::Failed);
        assert_eq!(saved, 0);
        assert!(catch_unwind(AssertUnwindSafe(|| frame(&mut saved, true))).is_err());
        assert_eq!(saved, 1, "what is set is saved before the end");
    }

    #[test]
    fn the_log_says_what_it_was_and_does_not_grow_for_ever() {
        let folder = std::env::temp_dir().join(format!("mv crash {}", std::process::id()));
        let path = folder.join("cache").join("crash.log");
        write(&path, "first\n").unwrap();
        write(&path, "second\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "first\nsecond\n");
        write(&path, &"x".repeat(LOG_MOST as usize)).unwrap();
        write(&path, "third\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "third\n");
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
