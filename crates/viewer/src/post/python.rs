//! The Python process that runs the user's scripts. It runs `host.py` and is kept running from
//! one script to the next, since starting Python and importing numpy takes longer than most
//! scripts do.
//!
//! A message, either way, is a line of JSON and then arrays of float64, little endian, of the
//! lengths its `"arrays"` lists. What the process writes to stderr -- all that a script
//! prints -- is read as it comes, and its last lines are kept for the errors they explain.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::{Map, Value};

use crate::text::quoted;

/// What the process runs: it reads the scripts and answers the viewer.
const HOST: &str = include_str!("host.py");

/// Lines of stderr kept.
const STDERR_LINES: usize = 40;
/// Values read or written at a time.
const CHUNK: usize = 1 << 16;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // What these guard is whole after a panic too: a process, a list of lines.
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

// --- messages ------------------------------------------------------------------------------

/// A message to or from the host.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub header: Map<String, Value>,
    pub arrays: Vec<Vec<f64>>,
}

/// Write a message: its header, with the lengths of its arrays, and the arrays.
pub fn write_message(
    w: &mut impl Write,
    header: &Map<String, Value>,
    arrays: &[&[f64]],
) -> io::Result<()> {
    let mut header = header.clone();
    header.insert("arrays".into(), arrays.iter().map(|a| a.len()).collect::<Vec<_>>().into());
    let mut line = serde_json::to_vec(&header).map_err(io::Error::other)?;
    line.push(b'\n');
    w.write_all(&line)?;
    let mut bytes = Vec::with_capacity(8 * CHUNK);
    for array in arrays {
        for chunk in array.chunks(CHUNK) {
            bytes.clear();
            bytes.extend(chunk.iter().flat_map(|v| v.to_le_bytes()));
            w.write_all(&bytes)?;
        }
    }
    w.flush()
}

/// Read a message; None at the end of the stream.
pub fn read_message(r: &mut impl BufRead) -> io::Result<Option<Message>> {
    let mut line = String::new();
    if r.read_line(&mut line)? == 0 {
        return Ok(None);
    }
    let header: Map<String, Value> = serde_json::from_str(&line).map_err(|e| {
        io::Error::new(io::ErrorKind::InvalidData, format!("not a message: {e}: {}", line.trim()))
    })?;
    let lengths: Vec<usize> = header
        .get("arrays")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_u64).map(|n| n as usize).collect())
        .unwrap_or_default();
    let mut arrays = Vec::with_capacity(lengths.len());
    let mut bytes = vec![0u8; 8 * CHUNK];
    for n in lengths {
        let mut values = Vec::with_capacity(n);
        while values.len() < n {
            let take = (n - values.len()).min(CHUNK);
            r.read_exact(&mut bytes[..8 * take])?;
            let (numbers, _) = bytes[..8 * take].as_chunks::<8>();
            values.extend(numbers.iter().map(|b| f64::from_le_bytes(*b)));
        }
        arrays.push(values);
    }
    Ok(Some(Message { header, arrays }))
}

/// Why something asked of Python failed: in a line, and the rest there is to say -- where in
/// the script it was raised, what Python wrote last.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Failure {
    pub text: String,
    pub detail: String,
}

impl Failure {
    pub fn new(text: impl Into<String>) -> Failure {
        Failure { text: quoted(text.into()), detail: String::new() }
    }

    /// What is said of a script the user stopped.
    pub fn stopped() -> Failure {
        Failure::new("stopped")
    }

    /// The error an answer is.
    fn of(message: &Message) -> Failure {
        let text = |key: &str| message.header.get(key).and_then(Value::as_str).map(quoted);
        Failure {
            text: text("error").unwrap_or_else(|| "the script failed, and did not say why".into()),
            detail: text("traceback").unwrap_or_default(),
        }
    }
}

// --- the interpreter -----------------------------------------------------------------------

/// What runs the scripts, and where they are.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Config {
    /// An interpreter, the folder of an environment, or the name of one on the PATH; empty for
    /// the platform's usual name.
    pub python: String,
    pub folder: PathBuf,
}

/// What Python is called where the settings name none.
pub const fn default_python() -> &'static str {
    if cfg!(windows) {
        "python"
    } else {
        "python3"
    }
}

/// A Python to start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Interpreter {
    pub exe: PathBuf,
    /// Folders to put before the PATH: those a conda environment on Windows has its libraries
    /// in, which numpy does not import without.
    pub path: Vec<PathBuf>,
}

/// The Python a setting names: an interpreter itself, the one in an environment's folder (as
/// venv, uv and conda lay them out), or a name to look for on the PATH.
pub fn interpreter(setting: &str, windows: bool) -> Result<Interpreter, String> {
    let setting = setting.trim();
    let setting = if setting.is_empty() { default_python() } else { setting };
    let home = setting.strip_prefix("~/").or_else(|| setting.strip_prefix("~\\"));
    let given = match home.zip(std::env::home_dir()) {
        Some((rest, home)) => home.join(rest),
        None => PathBuf::from(setting),
    };
    // A bare name is looked for on the PATH, by the system.
    if given.file_name() == Some(given.as_os_str()) {
        return Ok(Interpreter { exe: given, path: Vec::new() });
    }
    let given = std::path::absolute(&given).unwrap_or(given);
    let exe = if given.is_dir() {
        let places: &[&str] = if windows {
            &["Scripts/python.exe", "python.exe"]
        } else {
            &["bin/python3", "bin/python"]
        };
        places.iter().map(|p| given.join(p)).find(|p| p.is_file()).ok_or_else(|| {
            let places = places.join(" nor ").replace('/', if windows { "\\" } else { "/" });
            format!("{} is no Python environment: it has neither {places}", given.display())
        })?
    } else if given.is_file() {
        given
    } else {
        return Err(format!("there is no {}", given.display()));
    };
    let root = exe.parent().unwrap_or(Path::new("")).to_path_buf();
    let path = if windows && root.join("conda-meta").is_dir() {
        let inside = ["Library/mingw-w64/bin", "Library/usr/bin", "Library/bin", "Scripts"];
        std::iter::once(root.clone()).chain(inside.map(|p| root.join(p))).collect()
    } else {
        Vec::new()
    };
    Ok(Interpreter { exe, path })
}

/// What a Python that started says of itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hello {
    pub python: String,
    pub numpy: String,
    /// The interpreter that runs, wherever it was found.
    pub executable: String,
}

// --- the process ---------------------------------------------------------------------------

/// Stops what Python does, from another thread: kills the process, which the next request
/// starts again, and counts the stop, so that what was asked before it is not run.
#[derive(Debug, Clone, Default)]
pub struct Stopper {
    child: Arc<Mutex<Option<Child>>>,
    stops: Arc<AtomicU64>,
}

impl Stopper {
    pub fn stop(&self) {
        self.stops.fetch_add(1, Ordering::SeqCst);
        if let Some(child) = lock(&self.child).as_mut() {
            let _ = child.kill();
        }
    }

    /// How many times it was stopped.
    pub fn stops(&self) -> u64 {
        self.stops.load(Ordering::SeqCst)
    }
}

struct Running {
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    hello: Hello,
    /// How often scripts had been stopped when it was started: after one more it is dead,
    /// whether it ran a script or not.
    stops: u64,
}

/// The process, started when a request needs it.
pub struct Python {
    config: Config,
    running: Option<Running>,
    stopper: Stopper,
    stderr: Arc<Mutex<VecDeque<String>>>,
}

impl Python {
    pub fn new(config: Config, stopper: Stopper) -> Python {
        Python { config, running: None, stopper, stderr: Arc::default() }
    }

    /// End the process.
    pub fn end(&mut self) {
        self.running = None;
        let child = lock(&self.stopper.child).take();
        if let Some(mut child) = child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// Start the process unless it runs, and say which Python it is. `stops` is how often
    /// scripts had been stopped when this was asked for: after one more it is not started.
    pub fn hello(&mut self, stops: u64) -> Result<Hello, Failure> {
        if self.running.as_ref().is_none_or(|r| r.stops != stops) {
            let started = self.start(stops);
            if started.is_err() {
                self.end();
            }
            if self.stopper.stops() != stops {
                self.end();
                return Err(Failure::stopped());
            }
            started?;
        }
        Ok(self.running.as_ref().expect("started above").hello.clone())
    }

    /// Send a request and wait for its answer. A process that dies, or is stopped, says so,
    /// and is started again for the next request.
    pub fn call(
        &mut self,
        stops: u64,
        header: &Map<String, Value>,
        arrays: &[&[f64]],
    ) -> Result<Message, Failure> {
        if self.stopper.stops() != stops {
            return Err(Failure::stopped());
        }
        self.hello(stops)?;
        let running = self.running.as_mut().expect("started above");
        let answer = write_message(&mut running.stdin, header, arrays)
            .and_then(|()| read_message(&mut running.stdout));
        let text = match answer {
            Ok(Some(m)) if m.header.get("ok") == Some(&Value::Bool(true)) => return Ok(m),
            Ok(Some(m)) => return Err(Failure::of(&m)),
            // A script that exits without a word, or crashes in a library of C.
            Ok(None) => "Python ended while it ran the script".to_owned(),
            Err(e) if e.kind() == io::ErrorKind::InvalidData => e.to_string(),
            Err(_) => "Python ended while it ran the script".to_owned(),
        };
        self.end();
        if self.stopper.stops() != stops {
            return Err(Failure::stopped());
        }
        Err(self.with_stderr(text))
    }

    fn start(&mut self, stops: u64) -> Result<(), Failure> {
        self.end();
        lock(&self.stderr).clear();
        let Interpreter { exe, path } =
            interpreter(&self.config.python, cfg!(windows)).map_err(Failure::new)?;
        let mut command = Command::new(&exe);
        command
            .arg("-c")
            .arg(HOST)
            .arg(&self.config.folder)
            .env("PYTHONDONTWRITEBYTECODE", "1")
            .env("PYTHONIOENCODING", "utf-8")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if !path.is_empty() {
            let before = std::env::var_os("PATH").unwrap_or_default();
            let all = path.into_iter().chain(std::env::split_paths(&before));
            command.env("PATH", std::env::join_paths(all).unwrap_or_else(|_| OsString::new()));
        }
        if self.config.folder.is_dir() {
            command.current_dir(&self.config.folder);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // No console window for a program started from a windowed one.
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let shown = exe.display();
        let mut child = command.spawn().map_err(|e| {
            Failure::new(match e.kind() {
                io::ErrorKind::NotFound => format!("there is no Python called {shown}"),
                _ => format!("{shown} could not be started: {e}"),
            })
        })?;
        let mut stdin = child.stdin.take().expect("piped");
        let mut stdout = BufReader::new(child.stdout.take().expect("piped"));
        let stderr = child.stderr.take().expect("piped");
        let lines = self.stderr.clone();
        let _ = std::thread::Builder::new()
            .name("python stderr".into())
            .spawn(move || keep_lines(stderr, &lines));
        *lock(&self.stopper.child) = Some(child);
        // Stopped before there was a process to kill.
        if self.stopper.stops() != stops {
            return Err(Failure::stopped());
        }
        // Nothing is asked yet; a program that is no Python is not left waiting for more.
        stdin.flush().map_err(|e| Failure::new(e.to_string()))?;
        match read_message(&mut stdout) {
            Ok(Some(m)) if m.header.get("ok") == Some(&Value::Bool(true)) => {
                let text = |key: &str| {
                    m.header.get(key).and_then(Value::as_str).unwrap_or_default().to_owned()
                };
                let hello = Hello {
                    python: text("python"),
                    numpy: text("numpy"),
                    executable: text("executable"),
                };
                self.running = Some(Running { stdin, stdout, hello, stops });
                Ok(())
            }
            Ok(Some(m)) => Err(Failure::of(&m)),
            Ok(None) => Err(self.with_stderr(format!("{shown} ended at once"))),
            Err(e) => Err(self.with_stderr(format!("{shown} did not answer as Python does: {e}"))),
        }
    }

    /// A failure with what Python wrote to stderr last.
    fn with_stderr(&self, text: String) -> Failure {
        // The thread that reads it may be a moment behind a process that just ended.
        std::thread::sleep(std::time::Duration::from_millis(50));
        let lines: Vec<String> = lock(&self.stderr).iter().cloned().collect();
        Failure { text: quoted(text), detail: quoted(lines.join("\n")) }
    }
}

impl Drop for Python {
    fn drop(&mut self) {
        self.end();
    }
}

/// Keep the last lines of a stream until it ends.
fn keep_lines(stream: impl Read, lines: &Mutex<VecDeque<String>>) {
    let mut reader = BufReader::new(stream);
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let mut lines = lock(lines);
        if lines.len() == STDERR_LINES {
            lines.pop_front();
        }
        lines.push_back(String::from_utf8_lossy(&line).trim_end().to_owned());
    }
}

/// The one process the viewer's jobs share: whoever has it asks, the others wait.
#[derive(Default)]
pub struct Host {
    python: Mutex<Option<Python>>,
    stopper: Stopper,
}

impl Host {
    /// Stop the script that runs and those waiting to.
    pub fn stop(&self) {
        self.stopper.stop();
    }

    pub fn stops(&self) -> u64 {
        self.stopper.stops()
    }

    /// Ask the Python of `config`, which is started first if another one ran until now.
    pub fn call(
        &self,
        config: &Config,
        stops: u64,
        header: &Map<String, Value>,
        arrays: &[&[f64]],
    ) -> Result<Message, Failure> {
        let mut python = lock(&self.python);
        if python.as_ref().is_none_or(|p| p.config != *config) {
            // The old one ends before the new one takes its place in the stopper.
            *python = None;
            *python = Some(Python::new(config.clone(), self.stopper.clone()));
        }
        python.as_mut().expect("made above").call(stops, header, arrays)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn header(value: Value) -> Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    #[test]
    fn a_message_is_read_as_it_was_written() {
        let mut bytes = Vec::new();
        let values: Vec<f64> = (0..200_000).map(|i| f64::from(i) * 0.5).collect();
        let special = [f64::NAN, f64::INFINITY, -0.0];
        let first = header(json!({"op": "process", "script": "x"}));
        write_message(&mut bytes, &first, &[&values, &special]).unwrap();
        write_message(&mut bytes, &header(json!({"op": "describe"})), &[]).unwrap();
        let mut reader = io::Cursor::new(bytes);
        let first = read_message(&mut reader).unwrap().unwrap();
        assert_eq!(first.header["script"], "x");
        assert_eq!(first.header["arrays"], json!([200_000, 3]));
        assert_eq!(first.arrays[0], values);
        assert!(first.arrays[1][0].is_nan() && first.arrays[1][1] == f64::INFINITY);
        assert!(first.arrays[1][2].is_sign_negative());
        let second = read_message(&mut reader).unwrap().unwrap();
        assert_eq!(second.header["op"], "describe");
        assert!(second.arrays.is_empty());
        assert!(read_message(&mut reader).unwrap().is_none());
    }

    #[test]
    fn a_message_cut_short_is_an_error() {
        let mut bytes = Vec::new();
        write_message(&mut bytes, &Map::new(), &[&[1.0, 2.0]]).unwrap();
        bytes.truncate(bytes.len() - 3);
        assert!(read_message(&mut io::Cursor::new(bytes)).is_err());
        assert!(read_message(&mut io::Cursor::new(b"not json\n".to_vec())).is_err());
    }

    #[test]
    fn a_python_that_is_not_there_says_so() {
        let path = std::env::temp_dir().join("no such folder").join("python");
        for python in ["no-python-is-called-this", path.to_str().unwrap()] {
            let config = Config { python: python.into(), folder: ".".into() };
            let host = Host::default();
            let failed = host.call(&config, 0, &Map::new(), &[]).unwrap_err();
            assert!(failed.text.starts_with("there is no "), "{failed:?}");
            assert!(failed.text.contains(python), "{failed:?}");
        }
    }

    #[test]
    fn what_was_asked_before_a_stop_is_not_run() {
        let host = Host::default();
        let before = host.stops();
        host.stop();
        let config = Config { python: "/no/such/python".into(), folder: ".".into() };
        let failed = host.call(&config, before, &Map::new(), &[]).unwrap_err();
        assert_eq!(failed, Failure::stopped());
    }

    /// An empty folder of its own under the system's temporary one.
    fn folder(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("multi-viewer {name} {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn an_environment_s_interpreter_is_found_in_its_folder() {
        let root = folder("environments");
        let file = |path: &str| {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "").unwrap();
            path
        };
        let find = |env: &str, windows| interpreter(root.join(env).to_str().unwrap(), windows);
        // As venv and uv make them, and conda on Linux, which is laid out alike.
        let unix = file("unix/bin/python3");
        assert_eq!(find("unix", false), Ok(Interpreter { exe: unix.clone(), path: vec![] }));
        assert!(find("unix", true).unwrap_err().contains("neither Scripts\\python.exe"));
        let venv = file("venv/Scripts/python.exe");
        assert_eq!(find("venv", true), Ok(Interpreter { exe: venv, path: vec![] }));
        // conda on Windows: its libraries are on the PATH only once it is activated.
        let conda = file("conda/python.exe");
        std::fs::create_dir_all(root.join("conda/conda-meta")).unwrap();
        let found = find("conda", true).unwrap();
        assert_eq!(found.exe, conda);
        assert!(found.path.contains(&root.join("conda/Library/bin")), "{found:?}");
        // An interpreter itself, and one picked out of a conda environment.
        let itself = interpreter(unix.to_str().unwrap(), false).unwrap();
        assert_eq!(itself, Interpreter { exe: unix, path: vec![] });
        assert_eq!(interpreter(conda.to_str().unwrap(), true), Ok(found));
        assert!(find("nothing here", false).unwrap_err().starts_with("there is no "));
        // Names are left to the PATH, and no name is the usual one.
        assert_eq!(interpreter("python3.12", false).unwrap().exe, Path::new("python3.12"));
        assert_eq!(interpreter("  ", false).unwrap().exe, Path::new(default_python()));
        std::fs::remove_dir_all(root).unwrap();
    }
}
