//! Python that runs for the AI: what it wrote to try something, and the tools that the user wrote for
//! it. Each time it is a process of its own, apart from the one that runs the scripts, which ends with
//! what it was started for or once it takes too long. What is run has the rights of the user: nothing
//! here keeps it from anything.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::post::python;
use crate::tr;

/// What the process runs.
const RUNNER: &str = include_str!("run.py");

/// So much of what it writes is kept: of its beginning, and of its end. Numbers are nearly a token
/// for each digit, and a model on this computer reads a long list of them for minutes.
const FIRST: usize = 9_000;
const LAST: usize = 3_000;
/// The same of what a tool of the user returns, and of the list of those: it is worth nothing in
/// parts, and is cut where the model gets it.
const ANSWER: usize = 4 << 20;

/// What Python is started for: the argument of the runner, and what that is given.
pub struct Job {
    /// The interpreter that is set.
    pub python: String,
    pub does: &'static str,
    pub given: Value,
    /// Where it runs.
    pub folder: PathBuf,
    pub most: Duration,
    /// An environment variable that it does not get, as it has the key of the AI in it.
    pub without: Option<String>,
}

/// How it ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// By itself, with this code if it says one.
    Itself(Option<i32>),
    TookTooLong,
    Stopped,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ran {
    pub end: End,
    /// What it wrote.
    pub out: String,
    pub err: String,
    pub took: Duration,
}

impl Ran {
    pub fn is_well(&self) -> bool {
        self.end == End::Itself(Some(0))
    }
}

/// Stops what runs, from another thread.
#[derive(Clone, Default)]
pub struct Stop(Arc<AtomicBool>);

impl Stop {
    pub fn stop(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    fn is(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Run it and wait for it, on a thread that has the time.
pub fn run(job: &Job, stop: &Stop) -> Result<Ran, String> {
    let mut command = python::command(&job.python).map_err(|e| e.text)?;
    command
        .args(["-c", RUNNER, job.does])
        .current_dir(&job.folder)
        // A plot that is shown would wait for somebody to close it.
        .env("MPLBACKEND", "Agg")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(name) = &job.without {
        command.env_remove(name);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // What it starts itself is ended with it.
        command.process_group(0);
    }
    let since = Instant::now();
    let mut child = command.spawn().map_err(|e| {
        tr!("post-python-not-started", shown = command.get_program().to_string_lossy(), e = e)
    })?;
    let mut stdin = child.stdin.take().expect("piped");
    let given = format!("{}\n", job.given);
    // On a thread, as it may not take it; which then holds its stdin open as long as it is there.
    let (done, wait) = std::sync::mpsc::channel::<()>();
    let _ = std::thread::Builder::new().name("ai python stdin".into()).spawn(move || {
        let _ = stdin.write_all(given.as_bytes()).and_then(|()| stdin.flush());
        let _ = wait.recv();
    });
    let first = if job.does == "code" { FIRST } else { ANSWER };
    let out = Kept::of(child.stdout.take().expect("piped"), first);
    let err = Kept::of(child.stderr.take().expect("piped"), FIRST);
    let end = loop {
        match child.try_wait() {
            Ok(Some(status)) => break End::Itself(status.code()),
            Ok(None) => {}
            Err(e) => {
                end_all(&mut child);
                return Err(tr!("ai-python-lost", e = e));
            }
        }
        let ends = match (stop.is(), since.elapsed() > job.most) {
            (true, _) => End::Stopped,
            (_, true) => End::TookTooLong,
            _ => {
                std::thread::sleep(Duration::from_millis(10));
                continue;
            }
        };
        end_all(&mut child);
        break ends;
    };
    let took = since.elapsed();
    drop(done);
    // Something it started may still write there, and is not waited for.
    let late = Instant::now();
    while !(out.is_over() && err.is_over()) {
        if late.elapsed() > Duration::from_secs(1) {
            end_group(child.id());
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(Ran { end, out: out.text(), err: err.text(), took })
}

/// End a process and all that it started, and wait until it is gone.
fn end_all(child: &mut Child) {
    end_group(child.id());
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(unix)]
fn end_group(id: u32) {
    let Ok(id) = i32::try_from(id) else { return };
    // SAFETY: a call with two numbers, of which the first names the group that was made for it.
    unsafe { libc::kill(-id, libc::SIGKILL) };
}

#[cfg(windows)]
fn end_group(id: u32) {
    use std::os::windows::process::CommandExt;
    let mut end = std::process::Command::new("taskkill");
    end.args(["/T", "/F", "/PID", &id.to_string()]).creation_flags(python::CREATE_NO_WINDOW);
    let _ = end.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

/// What a process wrote: how it began and how it ends, however much there is between.
#[derive(Default)]
struct Written {
    first: Vec<u8>,
    /// So much there can be of that.
    room: usize,
    last: std::collections::VecDeque<u8>,
    left_out: usize,
    over: bool,
}

#[derive(Clone)]
struct Kept(Arc<Mutex<Written>>);

impl Kept {
    fn with_room(room: usize) -> Kept {
        Kept(Arc::new(Mutex::new(Written { room, ..Written::default() })))
    }

    /// What comes out of a stream, read on a thread of its own.
    fn of(mut stream: impl Read + Send + 'static, room: usize) -> Kept {
        let kept = Kept::with_room(room);
        let to = kept.clone();
        let read = std::thread::Builder::new().name("ai python output".into()).spawn(move || {
            let mut bytes = [0; 8192];
            while let Ok(n @ 1..) = stream.read(&mut bytes) {
                to.add(&bytes[..n]);
            }
            to.0.lock().unwrap_or_else(PoisonError::into_inner).over = true;
        });
        if read.is_err() {
            kept.0.lock().unwrap_or_else(PoisonError::into_inner).over = true;
        }
        kept
    }

    fn add(&self, bytes: &[u8]) {
        let mut w = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (first, rest) = bytes.split_at(bytes.len().min(w.room - w.first.len()));
        w.first.extend_from_slice(first);
        w.last.extend(rest);
        let much = w.last.len().saturating_sub(LAST);
        w.last.drain(..much);
        w.left_out += much;
    }

    fn is_over(&self) -> bool {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).over
    }

    fn text(&self) -> String {
        let w = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let mut all = w.first.clone();
        if w.left_out > 0 {
            let note = format!(
                "\n[{} bytes left out here: print less, as the largest ten or a count]\n",
                w.left_out
            );
            all.extend_from_slice(note.as_bytes());
        }
        // Where nothing is left out it is whole: a letter of several bytes may be in both parts.
        all.extend(&w.last);
        String::from_utf8_lossy(&all).replace("\r\n", "\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn of_much_that_is_written_the_ends_are_kept() {
        let kept = Kept::with_room(FIRST);
        kept.add("ü".repeat(FIRST / 2 - 1).as_bytes());
        // Over the end of the first part.
        kept.add("€€".as_bytes());
        assert!(kept.text().ends_with("ü€€"));
        kept.add(&vec![b'x'; 2 * LAST]);
        kept.add(b"end");
        let text = kept.text();
        assert!(text.starts_with('ü') && text.ends_with("xxend"), "{}", &text[text.len() - 50..]);
        assert!(
            text.contains(&format!("[{} bytes left out here", LAST + 4 + 3)),
            "{}",
            kept.0.lock().unwrap().left_out
        );
    }

    fn job(name: &str, code: &str) -> Option<Job> {
        let python = std::env::var("MULTI_VIEWER_PYTHON").unwrap_or_default();
        let is = python::command(&python).ok()?.arg("-V").output();
        if !is.is_ok_and(|o| o.status.success()) {
            eprintln!("skipped: there is no Python");
            return None;
        }
        let folder =
            std::env::temp_dir().join(format!("multi-viewer run {name} {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("it.py"), code).unwrap();
        Some(Job {
            python,
            does: "code",
            given: json!({"file": "it.py", "series": []}),
            folder,
            most: Duration::from_secs(30),
            without: Some("PATH_OF_NOTHING".into()),
        })
    }

    #[test]
    fn what_is_written_and_what_goes_wrong_is_told() {
        let Some(job) = job("says", "print('a')\nraise ValueError('b')\n") else { return };
        let ran = run(&job, &Stop::default()).unwrap();
        assert_eq!((ran.end, ran.out.as_str()), (End::Itself(Some(1)), "a\n"));
        // Nothing of the runner is in it.
        assert_eq!(ran.err.matches("File ").count(), 1, "{}", ran.err);
        assert!(ran.err.contains("line 2") && ran.err.contains("ValueError: b"), "{}", ran.err);
        std::fs::remove_dir_all(&job.folder).unwrap();
    }

    #[test]
    fn what_takes_too_long_is_ended_with_what_it_started() {
        let code = "import subprocess, sys, time\n\
                    p = subprocess.Popen([sys.executable, '-c', 'import time; time.sleep(60)'])\n\
                    print(p.pid, flush=True)\ntime.sleep(60)\n";
        let Some(mut job) = job("slow", code) else { return };
        job.most = Duration::from_millis(1500);
        let ran = run(&job, &Stop::default()).unwrap();
        assert_eq!(ran.end, End::TookTooLong);
        assert!(ran.took < Duration::from_secs(10));
        let _started: u32 = ran.out.trim().parse().unwrap_or_else(|_| panic!("{ran:?}"));
        #[cfg(target_os = "linux")]
        {
            // It is gone, or is so but for whoever has to take note of that.
            let state =
                std::fs::read_to_string(format!("/proc/{_started}/stat")).unwrap_or_default();
            let gone = [") Z", ") X"].iter().any(|is| state.contains(is));
            assert!(state.is_empty() || gone, "{state}");
        }
        // And what is not waited for any more.
        job.most = Duration::from_secs(60);
        let stop = Stop::default();
        let other = stop.clone();
        let stops = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            other.stop();
        });
        assert_eq!(run(&job, &stop).unwrap().end, End::Stopped);
        stops.join().unwrap();
        std::fs::remove_dir_all(&job.folder).unwrap();
    }
}
