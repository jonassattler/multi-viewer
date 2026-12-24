//! The tools that the user wrote for the AI: Python files in the folder `tools`. What each is for and
//! what it takes is read from its text, without running it, before a chat begins.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::Duration;

use llm::ToolSpec;
use serde::Deserialize;
use serde_json::{json, Map, Value};

use super::run::{self, Job, Stop};
use super::tools::{Fields, Input};
use crate::app::App;
use crate::i18n;
use crate::post;
use crate::text::quoted;
use crate::tr;

/// Before the names of all of them, so that none is taken for one of the viewer's.
const MINE: &str = "my_";

/// A tool of the user's.
#[derive(Clone, Debug, PartialEq)]
pub struct Own {
    /// As the model calls it: `my_part`.
    pub name: String,
    /// As the user does.
    pub title: String,
    pub file: PathBuf,
    pub about: String,
    pub fields: Fields,
}

impl Own {
    pub fn spec(&self) -> ToolSpec {
        let about = match self.about.trim() {
            "" => format!("A tool that the user wrote, called {}.", self.title),
            about => format!("A tool that the user wrote. {about}"),
        };
        ToolSpec { name: self.name.clone(), description: about, input: self.fields.schema() }
    }

    /// What a call of it does, for the user.
    pub fn says(&self, input: &Input) -> String {
        let given = input.0.as_object().into_iter().flatten();
        let given: Vec<String> = given.map(|(k, v)| format!("{k} = {}", post::shown(v))).collect();
        match given.is_empty() {
            true => tr!("ai-does-own", name = self.title),
            false => {
                tr!("ai-does-own-with", name = self.title, given = given.join(i18n::between()))
            }
        }
    }
}

/// Those there are.
#[derive(Default)]
pub struct Owned {
    pub all: Vec<Own>,
    /// The state of the folder that they were read from.
    seen: Option<u64>,
    /// Which reading of them is waited for.
    reads: Option<u64>,
    stamp: u64,
}

impl Owned {
    pub fn get(&self, name: &str) -> Option<&Own> {
        self.all.iter().find(|t| t.name == name)
    }

    pub fn reading(&self) -> bool {
        self.reads.is_some()
    }

    /// They were read. What is wrong with some, for the user.
    pub(super) fn read(&mut self, stamp: u64, read: Result<Vec<Told>, String>) -> Vec<String> {
        if self.reads != Some(stamp) {
            return Vec::new();
        }
        self.reads = None;
        self.all.clear();
        let told = match read {
            Ok(told) => told,
            Err(why) => return vec![tr!("ai-own-unread", why = why)],
        };
        let mut wrong = Vec::new();
        for tool in told {
            let file = tool.file.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let mut bad = |why: &str| wrong.push(tr!("ai-own-left-out", file = file, why = why));
            if !tool.wrong.is_empty() {
                bad(&quoted(&tool.wrong));
                continue;
            }
            let name = name_of(&tool.name);
            if name == MINE || self.get(&name).is_some() {
                bad(&tr!("ai-own-twice", name = tool.name));
                continue;
            }
            let about = tool.about;
            let fields = Fields::told(tool.fields, tool.needed);
            self.all.push(Own { name, title: quoted(tool.name), file: tool.file, about, fields });
        }
        wrong
    }
}

/// What the runner says of a file.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Told {
    file: PathBuf,
    name: String,
    about: String,
    fields: Map<String, Value>,
    needed: Vec<String>,
    wrong: String,
}

/// A name that both kinds of API take: letters, digits and `_`, and not more than 64 of them.
fn name_of(title: &str) -> String {
    let plain = |c: char| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' };
    let name: String = title.trim().chars().map(plain).collect();
    let name = name.trim_matches('_');
    let mut out = MINE.to_owned();
    // One `_` for each stretch of what cannot be in it.
    for c in name.chars() {
        if c != '_' || !out.ends_with('_') {
            out.push(c);
        }
    }
    out.truncate(64);
    out
}

fn files(folder: &Path) -> Vec<(String, u64, Option<std::time::SystemTime>)> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut all: Vec<_> = entries
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let is = name.to_ascii_lowercase().ends_with(".py") && !name.starts_with(['_', '.']);
            let m = e.metadata().ok().filter(|_| is)?;
            Some((name, m.len(), m.modified().ok()))
        })
        .collect();
    all.sort();
    all
}

impl App {
    fn own_folder(&self) -> PathBuf {
        self.settings.ai.folder().join("tools")
    }

    /// Read the user's own tools, if they are not as they were read last. Whether they are known.
    pub(super) fn want_own(&mut self) -> bool {
        let folder = self.own_folder();
        let there = files(&folder);
        let mut h = DefaultHasher::new();
        (&folder, &there, &self.settings.post.python).hash(&mut h);
        let is = Some(h.finish());
        let own = &mut self.ai.own;
        if own.seen == is {
            return own.reads.is_none();
        }
        own.seen = is;
        own.stamp += 1;
        own.reads = None;
        if there.is_empty() {
            own.all.clear();
            return true;
        }
        let stamp = own.stamp;
        own.reads = Some(stamp);
        let job = Job {
            python: self.settings.post.python.clone(),
            does: "tools",
            given: json!({"folder": folder}),
            folder,
            most: Duration::from_secs(20),
            without: None,
        };
        self.jobs.spawn_quietly(move |send| {
            let read = run::run(&job, &Stop::default()).and_then(|ran| {
                serde_json::from_str(&ran.out).map_err(|_| match ran.err.trim() {
                    "" => tr!("ai-no-answer").to_owned(),
                    err => quoted(err.lines().last().unwrap_or_default()),
                })
            });
            send(crate::files::Msg::Ai(super::Done::Own { stamp, read }));
        });
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tool_gets_a_name_that_every_api_takes() {
        for (title, name) in [
            ("part", "my_part"),
            ("Part no.", "my_part_no"),
            ("Übersicht -- alt", "my_bersicht_alt"),
            ("..", "my_"),
        ] {
            assert_eq!(name_of(title), name);
        }
        assert_eq!(name_of(&"x".repeat(100)).len(), 64);
    }

    #[test]
    fn what_cannot_be_read_is_left_out_and_said() {
        let told = |file: &str, name: &str, wrong: &str| Told {
            file: file.into(),
            name: name.into(),
            wrong: wrong.into(),
            ..Told::default()
        };
        let mut own = Owned { reads: Some(3), ..Owned::default() };
        assert!(own.read(2, Err("late".into())).is_empty() && own.reading());
        let read = vec![
            told("t/a.py", "Part", ""),
            told("t/b.py", "part", ""),
            told("t/c.py", "c", "SyntaxError: no"),
        ];
        let wrong = own.read(3, Ok(read));
        assert_eq!((own.all.len(), wrong.len(), own.reading()), (1, 2, false));
        assert!(
            wrong[0].contains("b.py") && wrong[1].contains("The tool c.py for the AI is left out"),
            "{wrong:?}"
        );
        assert!(wrong[1].contains("SyntaxError"), "{wrong:?}");
        assert_eq!(own.get("my_part").unwrap().spec().input["type"], "object");
    }
}
