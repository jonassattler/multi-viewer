//! Post processing: time series made from others by the user's own Python scripts.
//!
//! A script is a Python file in a folder of the user's (`assets/scripts/README.md` says what it
//! holds). The scripts run in the user's own Python, a process of its own ([`python`]): the
//! viewer links no Python, and a script has whatever the user installed for it. What a script
//! makes of a series is a [`Derived`] ([`derived`]): a dataset of one series, in memory, with an
//! id like a file's -- so that all the app does with a series, plotting, transforming,
//! converting, works for it too -- and it can be the source of another. The menus and the
//! dialog of it all are in [`ui`].
//!
//! Python is started when the scripts are first asked for, not before.

pub mod derived;
pub mod python;
pub mod source;
pub mod ui;

use std::collections::hash_map::DefaultHasher;
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::files::FileId;
use crate::text::quoted;
pub use derived::Derived;
pub use python::{default_python, Config, Failure, Hello};

// --- what a script is ----------------------------------------------------------------------

/// What a setting of a script can be set to.
#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Bool,
    Int,
    Float,
    Text,
    /// One of these.
    Choice(Vec<String>),
}

/// A setting a script declares.
#[derive(Debug, Clone, PartialEq)]
pub struct Setting {
    pub name: String,
    pub kind: Kind,
    pub default: Value,
}

impl Setting {
    fn from_json(value: &Value) -> Option<Setting> {
        let kind = match value.get("kind")?.as_str()? {
            "bool" => Kind::Bool,
            "int" => Kind::Int,
            "float" => Kind::Float,
            "text" => Kind::Text,
            "choice" => {
                let choices = value.get("choices")?.as_array()?;
                Kind::Choice(choices.iter().filter_map(Value::as_str).map(str::to_owned).collect())
            }
            _ => return None,
        };
        let name = value.get("name")?.as_str()?.to_owned();
        Some(Setting { name, kind, default: value.get("default")?.clone() })
    }

    /// Whether it can be set to this: what it was set to may not fit it any more once the
    /// script was changed.
    pub fn takes(&self, value: &Value) -> bool {
        match &self.kind {
            Kind::Bool => value.is_boolean(),
            Kind::Int => value.is_i64(),
            Kind::Float => value.is_number(),
            Kind::Text => value.is_string(),
            Kind::Choice(choices) => value.as_str().is_some_and(|v| choices.iter().any(|c| c == v)),
        }
    }

    /// Its name as the menu writes it: `remove_mean` is Remove mean.
    pub fn title(&self) -> String {
        let name = spoken(&self.name);
        let mut c = name.chars();
        c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
    }
}

/// A Python name as words.
fn spoken(name: &str) -> String {
    name.replace('_', " ").trim().to_owned()
}

/// What settings are set to, where that is not their default.
pub type Changed = BTreeMap<String, Value>;

/// A value of a setting as it is read: a text without its quotes.
pub fn said(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        v => v.to_string(),
    }
}

/// A script, as its file declares it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Script {
    /// Its file's name without the `.py`.
    pub key: String,
    pub name: String,
    pub description: String,
    /// In the order the script has them.
    pub settings: Vec<Setting>,
    /// Why it cannot be used.
    pub error: Option<Failure>,
}

impl Script {
    /// A script from what the host says of it.
    fn from_json(value: &Value) -> Option<Script> {
        let text = |k: &str| value.get(k).and_then(Value::as_str).map(str::to_owned);
        let key = text("key")?;
        let settings = value.get("settings").and_then(Value::as_array);
        Some(Script {
            name: text("name").unwrap_or_else(|| key.clone()),
            description: text("description").map(quoted).unwrap_or_default(),
            settings: settings
                .map(|s| s.iter().filter_map(Setting::from_json).collect())
                .unwrap_or_default(),
            error: text("error").map(|error| Failure {
                text: quoted(error),
                detail: text("traceback").map(quoted).unwrap_or_default(),
            }),
            key,
        })
    }
}

/// What is known of the scripts in the folder.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Registry {
    /// Nobody asked yet.
    #[default]
    Unknown,
    Loading,
    Loaded(Vec<Script>),
    /// Python did not start, or could not read them.
    Failed(Failure),
}

// --- what the app keeps of it --------------------------------------------------------------

/// The scripts, what they made, and the menus and the dialog that are open.
#[derive(Default)]
pub struct Post {
    pub registry: Registry,
    /// The scripts as they were last read.
    known: Vec<Script>,
    /// What the scripts made, each after what it was made from.
    pub results: Vec<Derived>,
    host: Arc<python::Host>,
    /// Numbers what is asked of Python, so that an answer nobody waits for any more is told
    /// from the one that is waited for.
    stamp: u64,
    /// What the folder held when the scripts were read.
    seen: u64,
    /// The result whose settings are open in a menu.
    pub open: Option<FileId>,
    /// The dialog of Options ▸ Post Processing, while it is open.
    pub draft: Option<ui::Draft>,
    /// The script the right panel shows.
    pub source: source::Source,
    /// Where its widgets were drawn last frame, for the self-test.
    pub last: ui::Last,
}

impl Drop for Post {
    fn drop(&mut self) {
        // A script that never ends would go on without the viewer.
        self.host.stop();
    }
}

impl Post {
    /// Whether the scripts are being read, or a result is being made or will be.
    pub fn busy(&self) -> bool {
        self.registry == Registry::Loading || self.results.iter().any(Derived::busy)
    }

    pub fn scripts(&self) -> &[Script] {
        match &self.registry {
            Registry::Loaded(scripts) => scripts,
            _ => &[],
        }
    }

    /// Have the text of a script to show: as it was when the scripts were last read.
    pub fn read_source(&mut self, path: &Path) {
        self.source.read(path, self.seen);
    }

    /// What a script declares, or while they are read again what it did: what a result's row
    /// and its settings show stays as it is meanwhile.
    pub fn script(&self, key: &str) -> Option<&Script> {
        self.known.iter().find(|s| s.key == key)
    }
}

// --- settings ------------------------------------------------------------------------------

/// Options ▸ Post Processing. Both are empty for the platform's usual ones.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PostSettings {
    /// An interpreter, the folder of an environment, or a name on the PATH.
    pub python: String,
    /// Where the scripts are.
    pub folder: String,
}

impl PostSettings {
    /// The folder of the scripts, the usual one if none is set.
    pub fn folder(&self) -> PathBuf {
        match self.folder.trim() {
            "" => default_folder(),
            folder => std::path::absolute(folder).unwrap_or_else(|_| folder.into()),
        }
    }

    pub fn config(&self) -> Config {
        Config { python: self.python.trim().to_owned(), folder: self.folder() }
    }
}

/// Where the scripts are unless the user says otherwise: `scripts` in the folder the platform
/// has for a program's data, where the viewer's settings are as well.
pub fn default_folder() -> PathBuf {
    let var = |name: &str| {
        std::env::var_os(name).map(PathBuf::from).filter(|p: &PathBuf| p.is_absolute())
    };
    let home = || std::env::home_dir().unwrap_or_default();
    let data = if cfg!(windows) {
        var("APPDATA").unwrap_or_else(|| home().join("AppData").join("Roaming"))
    } else if cfg!(target_os = "macos") {
        home().join("Library").join("Application Support")
    } else {
        var("XDG_DATA_HOME").unwrap_or_else(|| home().join(".local").join("share"))
    };
    data.join("multi-viewer").join("scripts")
}

// --- the folder ----------------------------------------------------------------------------

/// What the folder holds, as far as a change to a script shows in it: its Python files, how
/// large they are and when they were written.
pub fn look(folder: &Path) -> u64 {
    let mut files: Vec<_> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("py")))
        .filter_map(|e| Some((e.file_name(), e.metadata().ok()?)))
        .map(|(name, m)| (name, m.len(), m.modified().ok()))
        .collect();
    files.sort();
    let mut h = DefaultHasher::new();
    files.hash(&mut h);
    h.finish()
}

macro_rules! example {
    ($name:literal) => {
        ($name, include_str!(concat!("../../assets/scripts/", $name)))
    };
}

/// The scripts that come with the viewer, and what is said of writing one.
pub const EXAMPLES: [(&str, &str); 6] = [
    example!("README.md"),
    example!("clip.py"),
    example!("derivative.py"),
    example!("integral.py"),
    example!("moving_average.py"),
    example!("resample.py"),
];

/// What examples were before they were changed, as [`fingerprint`] has them: of a series without
/// a unit they once made a derivative in `1/s` and an integral in `s`.
const FORMER: [(&str, u64); 3] = [
    ("README.md", 0x1d1f_ecb5_facb_c169),
    ("derivative.py", 0x4bc8_7fc6_96e4_1849),
    ("integral.py", 0x9a48_c67c_cb18_2aa0),
];

/// A number that tells one text from another: FNV-1a, which is the same on every machine.
const fn fingerprint(text: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut i = 0;
    while i < text.len() {
        hash = (hash ^ text[i] as u64).wrapping_mul(0x0100_0000_01b3);
        i += 1;
    }
    hash
}

/// Write the examples into the folder, making it first if it is not there. A file that is there
/// already stays as it is, unless it is an example as it was before: one nobody has changed.
pub fn add_examples(folder: &Path) -> std::io::Result<()> {
    use std::io::Write;
    std::fs::create_dir_all(folder)?;
    for (name, text) in EXAMPLES {
        let path = folder.join(name);
        match std::fs::File::create_new(&path) {
            Ok(mut file) => file.write_all(text.as_bytes())?,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                // One that cannot be read is not one of them, and stays.
                let there = std::fs::read(&path).map(|text| fingerprint(&text));
                if there.is_ok_and(|is| FORMER.contains(&(name, is))) {
                    std::fs::write(&path, text)?;
                }
            }
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Show the folder in the platform's file manager, making it first if it is not there.
pub fn open_folder(folder: &Path) -> Result<(), String> {
    std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let opener = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut child = std::process::Command::new(opener)
        .arg(folder)
        .stdin(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("{opener} could not be started: {e}"))?;
    // Waited for, so that nothing is left of it once it is done.
    let _ = std::thread::Builder::new().name("open folder".into()).spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_example_as_it_was_before_is_made_the_new_one_and_one_that_was_changed_is_kept() {
        let folder = std::env::temp_dir().join(format!("mv former {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (_, now) = EXAMPLES.iter().find(|(name, _)| *name == "derivative.py").unwrap();
        let before = now
            .replace("        # Of values in no unit the derivative is in none either.\n", "")
            .replace(
                "f\"{series.unit}/{per}\" if series.unit else None",
                "(series.unit or \"1\") + \"/\" + per",
            );
        let path = folder.join("derivative.py");
        std::fs::write(&path, &before).unwrap();
        add_examples(&folder).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), *now);
        let changed = before + "# mine\n";
        std::fs::write(&path, &changed).unwrap();
        add_examples(&folder).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), changed);
        // None of the examples is one of those it was before.
        assert!(EXAMPLES.iter().all(|(n, t)| !FORMER.contains(&(n, fingerprint(t.as_bytes())))));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_script_is_read_from_what_the_host_says() {
        let s = Script::from_json(&json!({
            "key": "smooth", "name": "Smooth", "description": "A mean.",
            "settings": [
                {"name": "window", "kind": "int", "default": 21},
                {"name": "ends", "kind": "choice", "default": "cut", "choices": ["cut", "shrink"]},
                {"name": "remove_mean", "kind": "bool", "default": false},
            ],
        }))
        .unwrap();
        assert_eq!((s.key.as_str(), s.name.as_str(), s.error.as_ref()), ("smooth", "Smooth", None));
        let [window, ends, mean] = &s.settings[..] else { panic!("{:?}", s.settings) };
        assert!(
            window.takes(&json!(5)) && !window.takes(&json!(5.5)) && !window.takes(&json!("5"))
        );
        assert!(ends.takes(&json!("shrink")) && !ends.takes(&json!("wrap")));
        assert_eq!((mean.title(), mean.default.clone()), ("Remove mean".into(), json!(false)));

        let broken =
            json!({"key": "b", "name": "b", "error": "SyntaxError", "traceback": "line 1"});
        let broken = Script::from_json(&broken).unwrap();
        let error = Failure { text: "SyntaxError".into(), detail: "line 1".into() };
        assert_eq!((broken.name.as_str(), broken.error), ("b", Some(error)));
    }

    #[test]
    fn the_examples_are_added_and_never_written_over() {
        let name = format!("multi-viewer examples {}", std::process::id());
        let folder = std::env::temp_dir().join(name).join("scripts");
        let empty = look(&folder);
        add_examples(&folder).unwrap();
        let added = look(&folder);
        assert_ne!(empty, added);
        std::fs::write(folder.join("clip.py"), "mine").unwrap();
        assert_ne!(look(&folder), added);
        add_examples(&folder).unwrap();
        assert_eq!(std::fs::read_to_string(folder.join("clip.py")).unwrap(), "mine");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), EXAMPLES.len());
        std::fs::remove_dir_all(folder.parent().unwrap()).unwrap();
    }

    #[test]
    fn the_folder_is_the_platform_s_unless_one_is_set() {
        assert!(PostSettings::default().folder().ends_with("multi-viewer/scripts"));
        assert!(PostSettings::default().folder().is_absolute());
        let set = PostSettings { folder: " scripts ".into(), ..Default::default() };
        assert!(set.folder().is_absolute() && set.folder().ends_with("scripts"));
    }
}
