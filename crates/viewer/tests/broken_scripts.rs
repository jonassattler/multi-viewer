//! Scripts that never end, end Python, or say what no message can hold: each fails alone, says
//! why, and leaves nothing running.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use multi_viewer::post::python::{Host, Limits, Message, Nobody, Reply, Viewer};
use multi_viewer::post::{self, Config, Failure};
use serde_json::{json, Map, Value};

const GOOD: &str = "NAME = 'Good'\ndef process(series):\n    raise ValueError('it ran')\n";

/// Whether there is a Python with numpy.
fn python() -> Option<String> {
    let python = std::env::var("MULTI_VIEWER_PYTHON").ok().filter(|p| !p.is_empty());
    let python = python.unwrap_or_else(|| post::default_python().to_owned());
    let numpy = std::process::Command::new(&python).args(["-c", "import numpy"]).output();
    let there = numpy.is_ok_and(|o| o.status.success());
    there.then_some(python)
}

struct Rig {
    host: Arc<Host>,
    config: Config,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.host.stop();
        let _ = std::fs::remove_dir_all(&self.config.folder);
    }
}

impl Rig {
    /// A host with these scripts among those of time series; None without Python.
    fn new(name: &str, scripts: &[(&str, &str)]) -> Option<Rig> {
        let python = python()?;
        let folder = format!("multi-viewer broken {name} {}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("timeseries")).unwrap();
        for (name, text) in scripts {
            std::fs::write(folder.join("timeseries").join(name), text).unwrap();
        }
        let second = Duration::from_secs(1);
        let limits = Limits { start: 20 * second, read: second, run: Some(second) };
        let config = Config { python, folder, limits, ..Config::default() };
        Some(Rig { host: Arc::default(), config })
    }

    /// What `ask` comes to, which must not take for ever.
    fn soon<T: Send + 'static>(&self, ask: impl FnOnce(&Host, &Config) -> T + Send + 'static) -> T {
        let (tx, rx) = mpsc::channel();
        let (host, config) = (self.host.clone(), self.config.clone());
        std::thread::spawn(move || tx.send(ask(&host, &config)));
        rx.recv_timeout(Duration::from_secs(40)).expect("an answer")
    }

    /// Every script by its key, with the error it has.
    fn read(&self) -> Vec<(String, Option<String>)> {
        let read = self.soon(|host, config| host.describe(config, host.stops())).unwrap();
        let scripts = read.header["scripts"].as_array().unwrap().iter();
        let text = |s: &Value, key: &str| s.get(key).and_then(Value::as_str).map(str::to_owned);
        scripts.map(|s| (text(s, "key").unwrap(), text(s, "error"))).collect()
    }

    fn run(&self, script: &str) -> Result<Message, Failure> {
        let header = asked(script);
        self.soon(move |host, config| host.call(config, host.stops(), &header, &mut Nobody))
    }

    /// The error of a script, and that the next one runs.
    fn fails(&self, script: &str) -> String {
        let failed = self.run(script).unwrap_err();
        assert_eq!(self.run("good").unwrap_err().text, "ValueError: it ran", "after {script}");
        failed.text
    }
}

/// What a script is asked for on a series.
fn asked(script: &str) -> Map<String, Value> {
    let source = json!({"kind": "series", "token": "t", "is_number": true, "name": "x"});
    let asked = json!({
        "op": "process", "script": format!("timeseries/{script}"), "epoch": 1, "length": 3,
        "settings": {}, "source": source,
    });
    asked.as_object().unwrap().clone()
}

/// How many processes have this in their command line.
fn there_are(what: &str) -> usize {
    let all = std::fs::read_dir("/proc").into_iter().flatten().flatten();
    let lines = all.filter_map(|e| std::fs::read(e.path().join("cmdline")).ok());
    let lines = lines.map(|l| String::from_utf8_lossy(&l).replace('\0', " "));
    lines.filter(|l| l.contains(what)).count()
}

#[test]
fn a_script_that_cannot_be_read_does_not_keep_the_others_from_it() {
    let scripts = [
        // What is not plain text has to be imported.
        ("a_loops.py", "NAME = str(1)\nwhile True: pass\ndef process(series): pass\n"),
        ("b_ends.py", "import os\nNAME = str(1)\nos._exit(3)\ndef process(series): pass\n"),
        ("c_raises.py", "NAME = str(1)\nraise KeyboardInterrupt\ndef process(series): pass\n"),
        ("d_half.py", "NAME = 'half \\ud800'\ndef process(series): pass\n"),
        ("good.py", GOOD),
    ];
    let Some(rig) = Rig::new("read", &scripts) else { return };
    // A name that is no text, and a pipe that nobody writes to.
    use std::os::unix::ffi::OsStrExt;
    let folder = rig.config.folder.join("timeseries");
    std::fs::write(folder.join(std::ffi::OsStr::from_bytes(b"e\xff.py")), GOOD).unwrap();
    let pipe = std::process::Command::new("mkfifo").arg(folder.join("f_pipe.py")).status();
    assert!(pipe.unwrap().success());

    let read = rig.read();
    let error = |key: &str| {
        let found = read.iter().find(|(k, _)| *k == format!("timeseries/{key}"));
        found.unwrap_or_else(|| panic!("no {key} in {read:?}")).1.clone().unwrap_or_default()
    };
    assert_eq!(read.len(), 6, "{read:?}");
    assert!(error("a_loops").starts_with("stopped after 1 s"), "{read:?}");
    assert!(error("b_ends").starts_with("Python ended"), "{read:?}");
    assert_eq!(error("c_raises"), "KeyboardInterrupt");
    assert_eq!(error("d_half"), "");
    assert!(error("f_pipe").starts_with("stopped after 1 s"), "{read:?}");
    assert_eq!(error("good"), "");

    // What is known not to end is not waited for again, until it is another or the user wants it.
    std::fs::remove_file(folder.join("f_pipe.py")).unwrap();
    let again = |changed: bool| {
        let starts = rig.host.counted().starts;
        let read = rig.read();
        let error = read[0].1.clone();
        assert_eq!(error.is_some(), !changed, "{read:?}");
        rig.host.counted().starts - starts
    };
    assert_eq!(again(false), 0);
    rig.host.forget_broken();
    assert_eq!(again(false), 2, "once for each that Python does not come back from");
    std::fs::write(folder.join("a_loops.py"), "NAME = str(1)\ndef process(series): pass\n")
        .unwrap();
    assert_eq!(again(true), 0);
}

#[test]
fn a_script_that_never_ends_is_ended_with_all_that_it_started() {
    let mark = format!("{}.5", 1000 + std::process::id());
    let fork =
        "NAME = 'a'\nimport os, time\ndef process(series):\n    if os.fork() == 0:\n        \
                time.sleep(60); os._exit(0)\n    while True: pass\n";
    let starts = format!(
        "NAME = 'a'\nimport subprocess\ndef process(series):\n    subprocess.Popen(['sleep', \
         '{mark}'])\n    while True: pass\n"
    );
    let scripts = [
        ("loops.py", "NAME = 'a'\ndef process(series):\n    while True: pass\n"),
        ("forks.py", fork),
        ("starts.py", starts.as_str()),
        ("good.py", GOOD),
    ];
    let Some(rig) = Rig::new("run", &scripts) else { return };
    for script in ["loops", "forks", "starts"] {
        let failed = rig.fails(script);
        assert!(failed.starts_with("stopped after 1 s, the time limit"), "{script}: {failed}");
    }
    assert_eq!(rig.host.stops(), 0, "what waits for Python goes on");
    // The same if the user stops it, though a copy of it still has the pipes.
    let mut config = rig.config.clone();
    config.limits.run = None;
    let host = rig.host.clone();
    let stop = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(700));
        host.stop();
    });
    let failed = rig.soon(move |host, _| host.call(&config, 0, &asked("forks"), &mut Nobody));
    assert_eq!(failed.unwrap_err(), Failure::stopped());
    stop.join().unwrap();
    if Path::new("/proc/self/cmdline").exists() {
        let since = Instant::now();
        while there_are(&mark) > 0 {
            assert!(since.elapsed() < Duration::from_secs(5), "it is left behind");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

#[test]
fn whatever_a_script_raises_or_says_is_its_own_failure() {
    let scripts = [
        ("interrupt.py", "NAME = 'a'\ndef process(series):\n    raise KeyboardInterrupt\n"),
        ("half.py", "NAME = 'a'\ndef process(series):\n    raise ValueError('x\\ud800')\n"),
        ("deep.py", "NAME = 'a'\ndef process(series):\n    return process(series)\n"),
        ("leaves.py", "NAME = 'a'\nimport os\ndef process(series):\n    os._exit(0)\n"),
        ("exits.py", "NAME = 'a'\nimport sys\ndef process(series):\n    sys.exit(4)\n"),
        ("shuts.py", "NAME = 'a'\nimport os\ndef process(series):\n    os.closerange(3, 99)\n"),
        (
            "mute.py",
            "NAME = 'a'\nclass E(Exception):\n    def __str__(self): raise E\ndef \
             process(series):\n    raise E\n",
        ),
        ("good.py", GOOD),
    ];
    let Some(rig) = Rig::new("raise", &scripts) else { return };
    let starts = |of: &str| {
        let before = rig.host.counted().starts;
        (rig.fails(of), rig.host.counted().starts - before)
    };
    assert_eq!(starts("interrupt"), ("KeyboardInterrupt".into(), 1));
    // Python goes on running after those.
    assert_eq!(starts("half"), ("ValueError: x?".into(), 0));
    assert!(starts("deep").0.starts_with("RecursionError"));
    assert!(starts("mute").0.contains("str() failed"));
    assert_eq!(starts("exits"), ("SystemExit: 4".into(), 0));
    for gone in ["leaves", "shuts"] {
        let (failed, starts) = starts(gone);
        assert!(failed.starts_with("Python ended"), "{gone}: {failed}");
        assert_eq!(starts, 1);
    }
}

/// One that takes its time to answer, or never does.
struct Slow(Duration, bool);

impl Viewer for Slow {
    fn answer(&mut self, _: &str, _: &Map<String, Value>) -> Result<Reply, String> {
        std::thread::sleep(self.0);
        assert!(!self.1, "the viewer fails");
        Err("there is nothing".into())
    }
}

#[test]
fn the_time_and_the_faults_of_the_viewer_are_not_the_scripts() {
    let reads = "NAME = 'a'\ndef process(series):\n    return series.values\n";
    let Some(rig) = Rig::new("viewer", &[("reads.py", reads), ("good.py", GOOD)]) else { return };
    let call = |slow: Slow| {
        let mut slow = slow;
        rig.soon(move |host, config| {
            let call = || host.call(config, 0, &asked("reads"), &mut slow);
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(call)).map_err(|_| ())
        })
    };
    // Longer than a script may take.
    let slow = call(Slow(Duration::from_millis(1500), false)).unwrap().unwrap_err();
    assert_eq!(slow.text, "RuntimeError: there is nothing");
    // A panic is a bug, but the next script must not get what this one asked for.
    assert!(call(Slow(Duration::ZERO, true)).is_err());
    assert_eq!(rig.host.doing(), None);
    assert_eq!(rig.run("good").unwrap_err().text, "ValueError: it ran");
}

#[test]
fn what_never_answers_is_no_python() {
    use std::os::unix::fs::PermissionsExt;
    let Some(mut rig) = Rig::new("silent", &[]) else { return };
    let exe: PathBuf = rig.config.folder.join("python");
    std::fs::write(&exe, "#!/bin/sh\nexec sleep 60\n").unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    rig.config.python = exe.display().to_string();
    rig.config.limits.start = Duration::from_secs(1);
    let failed = rig.soon(|host, config| host.describe(config, 0)).unwrap_err();
    assert!(failed.text.contains("did not answer within 1 s"), "{failed:?}");
}
