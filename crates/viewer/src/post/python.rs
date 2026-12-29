//! The Python process that runs the user's scripts. It runs `host.py` and is kept running from
//! one script to the next, since starting Python and importing numpy takes longer than most
//! scripts do.
//!
//! A message, either way, is a line of JSON and then arrays, as its `"arrays"` lists them: of
//! float64, little endian, where that is a length, and what the viewer sends also of others of
//! numpy's types, where it is `["<u8", 12]`. Between a request and its answer the process says what it is at,
//! and asks for what the script wants to know of the file: a [`Viewer`] hears the one and answers
//! the other. What the process writes to stderr -- all that a script prints -- is read as it
//! comes, and its last lines are kept for the errors they explain.
//!
//! Nothing it does may keep the viewer waiting for ever: it has its [`Limits`], and is ended with
//! all that it started once it is over one.

use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};
use tsmodel::F64s;

use crate::text::quoted;
use crate::tr;

/// What the process runs: it reads the scripts and answers the viewer.
const HOST: &str = include_str!("host.py");
/// What it is started with: it takes [`HOST`] from stdin, which is as many bytes as the last
/// argument says. Windows has room for 32 767 characters on a command line, and the host is longer.
const STARTER: &str = "import sys; exec(compile(open(0, 'rb', closefd=False)\
                       .read(int(sys.argv.pop())), '<string>', 'exec'))";

/// Lines of stderr kept.
const STDERR_LINES: usize = 40;
/// So much of a line there: what is longer counts as several.
const STDERR_LINE: u64 = 1 << 14;
/// Values read or written at a time.
const CHUNK: usize = 1 << 16;
/// The longest line of JSON that is taken from the process, in bytes: one of all that ten thousand
/// highlights say is far shorter.
const HEADER_MOST: u64 = 1 << 28;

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

/// An array that the viewer sends.
#[derive(Clone, Debug)]
pub enum Sent {
    Numbers(F64s),
    /// Of what numpy calls so, how many, and all their bytes.
    Other(&'static str, usize, Vec<u8>),
}

impl Sent {
    /// How the header of a message lists it.
    fn told(&self) -> Value {
        match self {
            Sent::Numbers(all) => json!(all.len()),
            Sent::Other(kind, n, _) => json!([kind, n]),
        }
    }
}

/// Write a message: its header, with what its arrays are, and the arrays.
pub fn write_message(
    w: &mut impl Write,
    header: &Map<String, Value>,
    arrays: &[Sent],
) -> io::Result<()> {
    let mut header = header.clone();
    header.insert("arrays".into(), arrays.iter().map(Sent::told).collect());
    let mut line = serde_json::to_vec(&header).map_err(io::Error::other)?;
    line.push(b'\n');
    w.write_all(&line)?;
    let mut bytes = Vec::with_capacity(8 * CHUNK);
    for array in arrays {
        let numbers = match array {
            Sent::Numbers(all) => all,
            Sent::Other(_, _, all) => {
                w.write_all(all)?;
                continue;
            }
        };
        for chunk in numbers.chunks(CHUNK) {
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
    if r.by_ref().take(HEADER_MOST).read_line(&mut line)? == 0 {
        return Ok(None);
    }
    let header: Map<String, Value> = serde_json::from_str(&line).map_err(|e| {
        // Of one that is long the beginning tells enough.
        let line: String = line.trim().chars().take(400).collect();
        io::Error::new(io::ErrorKind::InvalidData, format!("not a message: {e}: {line}"))
    })?;
    let lengths: Vec<usize> = header
        .get("arrays")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_u64).map(|n| n as usize).collect())
        .unwrap_or_default();
    let mut arrays = Vec::with_capacity(lengths.len());
    let mut bytes = vec![0u8; 8 * CHUNK];
    for n in lengths {
        // It says how many there are before they are there: room is made for those that come.
        let mut values = Vec::with_capacity(n.min(CHUNK));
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

    /// The same, with more to say.
    pub fn with(text: impl Into<String>, detail: impl Into<String>) -> Failure {
        Failure { text: quoted(text.into()), detail: quoted(detail.into()) }
    }

    /// What is said of a script the user stopped.
    pub fn stopped() -> Failure {
        Failure::new("stopped")
    }

    /// The error an answer is.
    fn of(message: &Message) -> Failure {
        let text = |key: &str| message.header.get(key).and_then(Value::as_str).map(quoted);
        Failure {
            text: text("error").unwrap_or_else(|| tr!("post-failed-silent").into()),
            detail: text("traceback").unwrap_or_default(),
        }
    }
}

// --- while a script runs -------------------------------------------------------------------

/// What Python is at.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Stage {
    /// Nothing was heard of it yet.
    #[default]
    Asked,
    Starting,
    /// Importing a module, which can take seconds.
    Importing(String),
    /// Waiting for the samples of a series.
    Reading(String),
    Running,
    /// How far the script says it is, and what it says it is at.
    Progress(f64, String),
}

/// The same, and since when it is at the request.
#[derive(Debug, Clone, PartialEq)]
pub struct Doing {
    pub stage: Stage,
    pub since: Instant,
}

impl Doing {
    /// In words, but for one that has only just begun and says nothing: `importing scipy · 4 s`.
    pub fn says(&self) -> String {
        let stage = match &self.stage {
            Stage::Asked | Stage::Running => String::new(),
            Stage::Starting => tr!("post-stage-starting").to_owned(),
            Stage::Importing(what) => tr!("post-stage-importing", what = what),
            Stage::Reading(what) => tr!("post-stage-reading", what = what),
            Stage::Progress(part, text) => {
                let part = format!("{:.0} %", part * 100.0);
                if text.is_empty() {
                    part
                } else {
                    format!("{part}, {text}")
                }
            }
        };
        let since = self.since.elapsed();
        let time = match since.as_secs() {
            0 => String::new(),
            s @ 1..60 => format!("{s} s"),
            s => format!("{}:{:02} min", s / 60, s % 60),
        };
        let parts: Vec<String> = [stage, time].into_iter().filter(|p| !p.is_empty()).collect();
        parts.join(" · ")
    }
}

/// What an answer to a question of the process holds.
#[derive(Default)]
pub struct Reply {
    pub header: Map<String, Value>,
    pub arrays: Vec<Sent>,
}

/// Who answers what the process asks while it is at a request.
pub trait Viewer {
    /// Answer `ask`, the rest of the question being in `header`; or say why not, which the script
    /// is told as an exception.
    fn answer(&mut self, ask: &str, header: &Map<String, Value>) -> Result<Reply, String>;

    /// What is said while it reads what this asks for, if that takes long.
    fn reads(&self, _ask: &str, _header: &Map<String, Value>) -> Option<String> {
        None
    }
}

/// Answers nothing: for the requests that run no script.
pub struct Nobody;

impl Viewer for Nobody {
    fn answer(&mut self, ask: &str, _: &Map<String, Value>) -> Result<Reply, String> {
        Err(format!("there is nothing to ask {ask} of"))
    }
}

/// How often things were done that should not be done more often than they must.
#[derive(Debug, Default)]
pub struct Counts {
    starts: AtomicU64,
    scripts: AtomicU64,
    samples: AtomicU64,
}

/// [`Counts`] as they are at one time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counted {
    /// Pythons started.
    pub starts: u64,
    /// Scripts run.
    pub scripts: u64,
    /// Series whose samples were sent.
    pub samples: u64,
}

/// What is heard of the process while it is at a request, by whoever wants to know.
#[derive(Debug, Clone, Default)]
struct Heard {
    doing: Arc<Mutex<Option<Doing>>>,
    counts: Arc<Counts>,
}

impl Heard {
    fn at(&self, stage: Stage) {
        if let Some(doing) = lock(&self.doing).as_mut() {
            doing.stage = stage;
        }
    }

    /// Take in a note of the process.
    fn note(&self, note: &str, header: &Map<String, Value>) {
        let text = |key: &str| header.get(key).and_then(Value::as_str).map(quoted);
        self.at(match note {
            "importing" => Stage::Importing(text("what").unwrap_or_default()),
            "progress" => {
                let part = header.get("fraction").and_then(Value::as_f64).unwrap_or_default();
                Stage::Progress(part, text("text").unwrap_or_default())
            }
            _ => Stage::Running,
        });
    }
}

/// Send a request, and serve what the process says and asks until there is the answer; None where
/// the process ended instead. What it says of the script that it reads is left in `reading`.
fn converse(
    running: &mut Running,
    header: &Map<String, Value>,
    viewer: &mut dyn Viewer,
    heard: &Heard,
    watch: &Watch,
    reading: &mut Option<Reading>,
) -> io::Result<Option<Message>> {
    write_message(&mut running.stdin, header, &[])?;
    loop {
        let Some(m) = read_message(&mut running.stdout)? else { return Ok(None) };
        let text = |key: &str| m.header.get(key).and_then(Value::as_str);
        if let Some(note) = text("note") {
            if note == "reading" {
                let [key, version] = ["what", "version"].map(|k| text(k).map(str::to_owned));
                *reading = key.map(|key| Reading { key, version });
                watch.tell(Tell::Again);
            } else {
                heard.note(note, &m.header);
            }
            continue;
        }
        let Some(ask) = text("ask") else { return Ok(Some(m)) };
        let before = lock(&heard.doing).as_ref().map(|d| d.stage.clone());
        if let Some(what) = viewer.reads(ask, &m.header) {
            heard.at(Stage::Reading(what));
        }
        if ask == "samples" {
            heard.counts.samples.fetch_add(1, Ordering::Relaxed);
        }
        // The time that takes is not the script's.
        watch.tell(Tell::Wait);
        let reply = viewer.answer(ask, &m.header);
        watch.tell(Tell::GoOn);
        if let Some(stage) = before {
            heard.at(stage);
        }
        match reply {
            Ok(Reply { mut header, arrays }) => {
                header.insert("ok".into(), json!(true));
                write_message(&mut running.stdin, &header, &arrays)?;
            }
            Err(why) => {
                let header = [("ok".into(), json!(false)), ("error".into(), json!(why))];
                write_message(&mut running.stdin, &header.into_iter().collect(), &[])?;
            }
        }
    }
}

/// A script while it is read: which one, and once its text was, which version of it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Reading {
    key: String,
    version: Option<String>,
}

// --- how long it may take --------------------------------------------------------------------

/// How long Python may take: what takes longer is taken for something that never ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// To start, and to import numpy.
    pub start: Duration,
    /// To read what one script declares. Most of them are not even imported for that.
    pub read: Duration,
    /// To run a script; None for as long as it likes.
    pub run: Option<Duration>,
}

impl Default for Limits {
    fn default() -> Limits {
        let minute = Duration::from_secs(60);
        Limits { start: minute, read: minute, run: None }
    }
}

impl Limits {
    /// Those with so many seconds for a script, 0 for no limit.
    pub fn of(seconds: u32) -> Limits {
        let run = (seconds > 0).then(|| Duration::from_secs(seconds.into()));
        let all = Limits::default();
        Limits { read: run.map_or(all.read, |run| run.min(all.read)), run, ..all }
    }
}

/// A time as it is said of a limit: `5 min`, `90 s`.
fn in_words(time: Duration) -> String {
    match time.as_secs() {
        s if s >= 60 && s % 60 == 0 => format!("{} min", s / 60),
        s => format!("{s} s"),
    }
}

/// What a [`Watch`] is told.
enum Tell {
    /// Its time stands still, while the process waits for the viewer.
    Wait,
    GoOn,
    /// Its time begins again.
    Again,
}

/// Ends the process once it took too long, on a thread of its own: whoever asked it something
/// waits for the answer, and finds that there is none any more.
struct Watch {
    tell: Option<Sender<Tell>>,
    thread: Option<std::thread::JoinHandle<bool>>,
}

impl Watch {
    fn new(stopper: &Stopper, most: Option<Duration>) -> Watch {
        let Some(most) = most else { return Watch { tell: None, thread: None } };
        let stopper = stopper.clone();
        let (tell, told) = channel();
        let thread = std::thread::Builder::new().name("python watch".into()).spawn(move || {
            let mut left = most;
            loop {
                let since = Instant::now();
                match told.recv_timeout(left) {
                    Ok(Tell::Wait) => {
                        left = left.saturating_sub(since.elapsed());
                        // Whatever is told next, the time goes on.
                        if told.recv().is_err() {
                            return false;
                        }
                    }
                    Ok(Tell::GoOn) => left = left.saturating_sub(since.elapsed()),
                    Ok(Tell::Again) => left = most,
                    Err(RecvTimeoutError::Disconnected) => return false,
                    Err(RecvTimeoutError::Timeout) => {
                        stopper.end_child();
                        return true;
                    }
                }
            }
        });
        // Without a thread there is no limit.
        Watch { tell: Some(tell), thread: thread.ok() }
    }

    fn tell(&self, tell: Tell) {
        if let Some(to) = &self.tell {
            let _ = to.send(tell);
        }
    }

    /// The process is done with what it was at: whether it had been ended before.
    fn ended_it(mut self) -> bool {
        self.tell = None;
        self.thread.take().is_some_and(|thread| thread.join().unwrap_or(false))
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
    /// Those that the AI wrote and nobody saved yet; empty for none.
    pub drafts: PathBuf,
    pub limits: Limits,
}

impl Config {
    /// Whether both are for the same process: how long it may take is another matter.
    fn is_same(&self, other: &Config) -> bool {
        (&self.python, &self.folder, &self.drafts) == (&other.python, &other.folder, &other.drafts)
    }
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
            let places =
                places.join(tr!("post-path-nor")).replace('/', if windows { "\\" } else { "/" });
            tr!("post-python-no-environment", path = given.display(), places = places)
        })?
    } else if given.is_file() {
        given
    } else {
        return Err(tr!("post-python-no-file", path = given.display()));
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

/// No console window for a program started from a windowed one.
#[cfg(windows)]
pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// What starts the Python that a setting names, whatever it is to do.
pub(crate) fn command(setting: &str) -> Result<Command, Failure> {
    let Interpreter { exe, path } = interpreter(setting, cfg!(windows)).map_err(Failure::new)?;
    let mut command = Command::new(&exe);
    command
        // What is imported is compiled once and kept, or a script that needs scipy would take
        // seconds more after every start; and kept by the viewer, not in folders of the user's,
        // which may not even be written to.
        .env("PYTHONPYCACHEPREFIX", crate::files::cache_folder().join("bytecode"))
        .env_remove("PYTHONDONTWRITEBYTECODE")
        .env("PYTHONIOENCODING", "utf-8");
    if !path.is_empty() {
        let before = std::env::var_os("PATH").unwrap_or_default();
        let all = path.into_iter().chain(std::env::split_paths(&before));
        command.env("PATH", std::env::join_paths(all).unwrap_or_else(|_| OsString::new()));
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    Ok(command)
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

/// What Python is started with, for the scripts in the folders of `config`, which can name the
/// colours of highlights.
fn arguments(config: &Config) -> [OsString; 6] {
    let (folder, drafts) = (config.folder.clone().into(), config.drafts.clone().into());
    let colours = crate::carbon::HIGHLIGHT_NAMES.join(",").into();
    ["-c".into(), STARTER.into(), folder, drafts, colours, HOST.len().to_string().into()]
}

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
        self.end_child();
    }

    /// End the process that runs with all that it started, and count nothing.
    fn end_child(&self) {
        // Nobody has waited for the one that is in here: its number is still its own.
        if let Some(child) = lock(&self.child).as_mut() {
            end_group(child.id());
            let _ = child.kill();
        }
    }

    /// How many times it was stopped.
    pub fn stops(&self) -> u64 {
        self.stops.load(Ordering::SeqCst)
    }
}

/// Have a process started so that [`end_group`] ends what it starts itself with it.
pub(crate) fn in_a_group(command: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    // There it goes by who started whom.
    #[cfg(not(unix))]
    let _ = command;
}

/// End a process that was started [`in_a_group`], and all that it started. It must not have been
/// waited for yet, or its number may be another's.
#[cfg(unix)]
pub(crate) fn end_group(id: u32) {
    let Ok(id) = i32::try_from(id) else { return };
    // SAFETY: a call with two numbers, of which the first names the group that was made for it.
    unsafe { libc::kill(-id, libc::SIGKILL) };
}

#[cfg(windows)]
pub(crate) fn end_group(id: u32) {
    use std::os::windows::process::CommandExt;
    let mut end = Command::new("taskkill");
    end.args(["/T", "/F", "/PID", &id.to_string()]).creation_flags(CREATE_NO_WINDOW);
    let _ = end.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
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
    heard: Heard,
    /// The script that it was reading when it ended.
    reading: Option<Reading>,
}

impl Python {
    pub fn new(config: Config, stopper: Stopper) -> Python {
        let (stderr, heard) = (Arc::default(), Heard::default());
        Python { config, running: None, stopper, stderr, heard, reading: None }
    }

    /// End the process.
    pub fn end(&mut self) {
        self.running = None;
        let child = lock(&self.stopper.child).take();
        if let Some(mut child) = child {
            end_group(child.id());
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// Start the process unless it runs, and say which Python it is. `stops` is how often
    /// scripts had been stopped when this was asked for: after one more it is not started.
    pub fn hello(&mut self, stops: u64) -> Result<Hello, Failure> {
        if self.running.as_ref().is_none_or(|r| r.stops != stops) {
            self.heard.at(Stage::Starting);
            let started = self.start(stops);
            self.heard.at(Stage::Asked);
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

    /// Send a request and wait for its answer, with `viewer` for what is asked meanwhile. A
    /// process that dies, or is stopped, says so, and is started again for the next request.
    pub fn call(
        &mut self,
        stops: u64,
        header: &Map<String, Value>,
        viewer: &mut dyn Viewer,
    ) -> Result<Message, Failure> {
        self.reading = None;
        if self.stopper.stops() != stops {
            return Err(Failure::stopped());
        }
        self.hello(stops)?;
        let reads = header.get("op").is_some_and(|op| op == "describe");
        let limits = self.config.limits;
        let most = if reads { Some(limits.read) } else { limits.run };
        let running = self.running.as_mut().expect("started above");
        let watch = Watch::new(&self.stopper, most);
        let mut reading = None;
        let answer = converse(running, header, viewer, &self.heard, &watch, &mut reading);
        let late = watch.ended_it();
        let text = match answer {
            Ok(Some(m)) => {
                // It was just done when its time was over.
                if late {
                    self.end();
                }
                return match m.header.get("ok") == Some(&Value::Bool(true)) {
                    true => Ok(m),
                    false => Err(Failure::of(&m)),
                };
            }
            _ if late => {
                let most = in_words(most.unwrap_or_default());
                match reads {
                    true => tr!("post-read-too-long", most = most),
                    false => tr!("post-too-long", most = most),
                }
            }
            Err(e) if e.kind() == io::ErrorKind::InvalidData => e.to_string(),
            // A script that exits without a word, or crashes in a library of C.
            Ok(None) | Err(_) => tr!("post-python-ended").to_owned(),
        };
        self.reading = reading;
        self.end();
        if self.stopper.stops() != stops {
            return Err(Failure::stopped());
        }
        Err(self.with_stderr(text))
    }

    fn start(&mut self, stops: u64) -> Result<(), Failure> {
        self.end();
        lock(&self.stderr).clear();
        let mut command = command(&self.config.python)?;
        command
            .args(arguments(&self.config))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if self.config.folder.is_dir() {
            command.current_dir(&self.config.folder);
        }
        in_a_group(&mut command);
        let shown = command.get_program().to_string_lossy().into_owned();
        let mut child = command.spawn().map_err(|e| {
            Failure::new(match e.kind() {
                io::ErrorKind::NotFound => tr!("post-python-missing", shown = shown),
                _ => tr!("post-python-not-started", shown = shown, e = e),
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
        // Nothing is asked before it has answered this. One that ended and takes nothing any more
        // is told by its answer, which is none, and by what it wrote to stderr.
        let most = self.config.limits.start;
        let watch = Watch::new(&self.stopper, Some(most));
        let _ = stdin.write_all(HOST.as_bytes()).and_then(|()| stdin.flush());
        let answer = read_message(&mut stdout);
        if watch.ended_it() {
            let most = in_words(most);
            return Err(self.with_stderr(tr!("post-python-silent", shown = shown, most = most)));
        }
        match answer {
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
                self.heard.counts.starts.fetch_add(1, Ordering::Relaxed);
                Ok(())
            }
            Ok(Some(m)) => Err(Failure::of(&m)),
            Ok(None) => Err(self.with_stderr(tr!("post-python-ended-early", shown = shown))),
            Err(e) => Err(self.with_stderr(tr!("post-python-odd", shown = shown, e = e))),
        }
    }

    /// A failure with what Python wrote to stderr last.
    fn with_stderr(&self, text: String) -> Failure {
        // The thread that reads it may be a moment behind a process that just ended.
        std::thread::sleep(Duration::from_millis(50));
        let lines: Vec<String> = lock(&self.stderr).iter().cloned().collect();
        Failure::with(text, lines.join("\n"))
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
        match reader.by_ref().take(STDERR_LINE).read_until(b'\n', &mut line) {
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
    heard: Heard,
    /// What the one that answered last said of itself.
    hello: Mutex<Option<Hello>>,
    /// The scripts that Python did not come back from when it read them, by their keys, and why.
    broken: Mutex<HashMap<String, Broken>>,
}

/// A script that cannot be read without losing Python.
#[derive(Debug, Clone)]
struct Broken {
    /// Which version of it; None if not even its text could be read.
    version: Option<String>,
    why: Failure,
}

/// Python is at a request until this is dropped, also by a panic.
struct AtRequest<'a>(&'a Heard);

impl Drop for AtRequest<'_> {
    fn drop(&mut self) {
        *lock(&self.0.doing) = None;
    }
}

impl Host {
    /// Which Python runs the scripts, once one did.
    pub fn is(&self) -> Option<Hello> {
        lock(&self.hello).clone()
    }

    /// Stop the script that runs and those waiting to.
    pub fn stop(&self) {
        self.stopper.stop();
    }

    pub fn stops(&self) -> u64 {
        self.stopper.stops()
    }

    /// What Python is at, while it is at a request.
    pub fn doing(&self) -> Option<Doing> {
        lock(&self.heard.doing).clone()
    }

    pub fn counted(&self) -> Counted {
        let c = &self.heard.counts;
        let [starts, scripts, samples] =
            [&c.starts, &c.scripts, &c.samples].map(|n| n.load(Ordering::Relaxed));
        Counted { starts, scripts, samples }
    }

    /// Ask the Python of `config`, which is started first if another one ran until now.
    pub fn call(
        &self,
        config: &Config,
        stops: u64,
        header: &Map<String, Value>,
        viewer: &mut dyn Viewer,
    ) -> Result<Message, Failure> {
        self.ask(config, stops, header, viewer).0
    }

    /// Read what the scripts declare. One that never ends, or that Python does not survive, is
    /// listed with that as its error, and the others are read without it.
    pub fn describe(&self, config: &Config, stops: u64) -> Result<Message, Failure> {
        // Of those that failed before, the ones that are still the same need not be tried again.
        let mut broken = lock(&self.broken).clone();
        broken.retain(|_, b| b.version.is_some());
        loop {
            let without: Map<String, Value> = broken
                .iter()
                .map(|(key, b)| {
                    let (error, detail) = (&b.why.text, &b.why.detail);
                    let told = json!({"version": b.version, "error": error, "traceback": detail});
                    (key.clone(), told)
                })
                .collect();
            let header = [("op".into(), json!("describe")), ("without".into(), without.into())];
            let header = header.into_iter().collect();
            let (answer, reading) = self.ask(config, stops, &header, &mut Nobody);
            match (answer, reading) {
                // Each script once: with more to say of it there is another.
                (Err(why), Some(at))
                    if broken.get(&at.key).is_none_or(|b| b.version != at.version) =>
                {
                    broken.insert(at.key, Broken { version: at.version, why });
                    self.broken.lock().unwrap_or_else(PoisonError::into_inner).clone_from(&broken);
                }
                (answer, _) => return answer,
            }
        }
    }

    /// Try the scripts again that Python did not come back from.
    pub fn forget_broken(&self) {
        lock(&self.broken).clear();
    }

    /// The answer; and where Python was lost instead, the script it was reading.
    fn ask(
        &self,
        config: &Config,
        stops: u64,
        header: &Map<String, Value>,
        viewer: &mut dyn Viewer,
    ) -> (Result<Message, Failure>, Option<Reading>) {
        let mut place = lock(&self.python);
        *lock(&self.heard.doing) = Some(Doing { stage: Stage::Asked, since: Instant::now() });
        let _at = AtRequest(&self.heard);
        if header.get("op").is_some_and(|op| op == "process") {
            self.heard.counts.scripts.fetch_add(1, Ordering::Relaxed);
        }
        // The old one ends before the new one takes its place in the stopper. It is not in its
        // place while it is at something: after a panic it would be in the middle of that.
        let same = place.take().filter(|p| p.config.is_same(config));
        let mut python = same.unwrap_or_else(|| {
            let mut new = Python::new(config.clone(), self.stopper.clone());
            new.heard = self.heard.clone();
            new
        });
        python.config.limits = config.limits;
        let answer = python.call(stops, header, viewer);
        *lock(&self.hello) = python.running.as_ref().map(|r| r.hello.clone());
        let reading = python.reading.take();
        *place = Some(python);
        // One that was stopped has no fault.
        let reading = reading.filter(|_| self.stopper.stops() == stops);
        (answer, reading)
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
        let sent = [&values[..], &special].map(|v| Sent::Numbers(v.to_vec().into()));
        write_message(&mut bytes, &first, &sent).unwrap();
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
        write_message(&mut bytes, &Map::new(), &[Sent::Numbers(vec![1.0, 2.0].into())]).unwrap();
        bytes.truncate(bytes.len() - 3);
        assert!(read_message(&mut io::Cursor::new(bytes)).is_err());
        assert!(read_message(&mut io::Cursor::new(b"not json\n".to_vec())).is_err());
    }

    #[test]
    fn a_length_that_is_only_said_takes_no_room() {
        for n in ["1152921504606846976", "18446744073709551615", "99999999999"] {
            let bytes = format!("{{\"arrays\": [{n}]}}\n12345678").into_bytes();
            assert!(read_message(&mut io::Cursor::new(bytes)).is_err(), "{n}");
        }
    }

    #[test]
    fn of_a_line_without_an_end_only_so_much_is_kept() {
        let lines = Mutex::new(VecDeque::new());
        let much = 4 * STDERR_LINES as u64 * STDERR_LINE;
        keep_lines(io::repeat(b'x').take(much).chain(&b"\nthe last one\n"[..]), &lines);
        let lines = lines.into_inner().unwrap();
        assert_eq!(lines.len(), STDERR_LINES);
        assert!(lines.iter().all(|line| line.len() as u64 <= STDERR_LINE));
        assert_eq!(lines.back().unwrap(), "the last one");
    }

    /// The viewer killed while a script loops: Python must not go on without it.
    #[cfg(target_os = "linux")]
    #[test]
    fn python_does_not_outlive_the_viewer() {
        let numpy = Command::new(default_python()).args(["-c", "import numpy"]).output();
        if !numpy.is_ok_and(|o| o.status.success()) {
            return;
        }
        let folder = std::env::temp_dir().join(format!("mv outlive {}", std::process::id()));
        std::fs::create_dir_all(folder.join("kpi")).unwrap();
        let text = "NAME = 'a'\ndef process(series):\n    while True: pass\n";
        std::fs::write(folder.join("kpi/a.py"), text).unwrap();
        // The shell stands for the viewer.
        let mut viewer = Command::new("sh")
            .args(["-c", "\"$@\" <&0 & echo $!; wait", "sh", default_python()])
            .args(arguments(&Config { folder: folder.clone(), ..Config::default() }))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut stdin = viewer.stdin.take().unwrap();
        let mut stdout = BufReader::new(viewer.stdout.take().unwrap());
        let mut id = String::new();
        stdout.read_line(&mut id).unwrap();
        let there = PathBuf::from(format!("/proc/{}/cmdline", id.trim()));
        stdin.write_all(HOST.as_bytes()).unwrap();
        stdin.flush().unwrap();
        assert!(read_message(&mut stdout).unwrap().is_some());
        let source = json!({"kind": "series", "token": "t", "is_number": true, "name": "x"});
        let asked = json!({"op": "process", "script": "kpi/a", "epoch": 1, "source": source});
        write_message(&mut stdin, &header(asked), &[]).unwrap();
        assert_eq!(read_message(&mut stdout).unwrap().unwrap().header["note"], "running");
        assert!(there.exists());
        viewer.kill().unwrap();
        viewer.wait().unwrap();
        let since = Instant::now();
        while std::fs::read(&there).is_ok_and(|line| !line.is_empty()) {
            assert!(since.elapsed() < Duration::from_secs(10), "it runs on");
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_python_that_is_not_there_says_so() {
        let path = std::env::temp_dir().join("no such folder").join("python");
        for python in ["no-python-is-called-this", path.to_str().unwrap()] {
            let config = Config { python: python.into(), ..Config::default() };
            let host = Host::default();
            let failed = host.call(&config, 0, &Map::new(), &mut Nobody).unwrap_err();
            assert!(failed.text.starts_with("there is no "), "{failed:?}");
            assert!(failed.text.contains(python), "{failed:?}");
        }
    }

    #[test]
    fn python_is_started_with_a_line_that_windows_has_room_for() {
        // Of the 32 767 characters most are left to the folders and to the path of Python.
        let config =
            Config { folder: "scripts".into(), drafts: "drafts".into(), ..Config::default() };
        let long: usize = arguments(&config).iter().map(|a| a.len() + 3).sum();
        assert!(long < 1000, "{long} characters");
    }

    #[test]
    fn what_python_is_at_is_said_in_words() {
        let ago = |stage: Stage, seconds: u64| {
            let since = Instant::now().checked_sub(Duration::from_secs(seconds)).unwrap();
            Doing { stage, since }.says()
        };
        assert_eq!(ago(Stage::Asked, 0), "");
        assert_eq!(ago(Stage::Running, 4), "4 s");
        assert_eq!(ago(Stage::Importing("scipy.signal".into()), 0), "importing scipy.signal");
        assert_eq!(ago(Stage::Importing("scipy".into()), 75), "importing scipy · 1:15 min");
        assert_eq!(ago(Stage::Progress(0.4, "octaves".into()), 2), "40 %, octaves · 2 s");
        assert_eq!(ago(Stage::Progress(0.4, String::new()), 0), "40 %");
    }

    #[test]
    fn what_was_asked_before_a_stop_is_not_run() {
        let host = Host::default();
        let before = host.stops();
        host.stop();
        let config = Config { python: "/no/such/python".into(), ..Config::default() };
        let failed = host.call(&config, before, &Map::new(), &mut Nobody).unwrap_err();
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
