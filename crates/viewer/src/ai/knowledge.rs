//! Which files of the knowledge base are about what is open. The model is given those with what the
//! user says, whole: a model that has to look for them itself takes many a question for a simple one,
//! and tells a number without knowing that there is a rule for it.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Bound::{Included, Unbounded};
use std::path::Path;

use super::store::{self, Known};
use crate::app::App;
use crate::names::Named;

/// So many bytes of them are given at once at the most, and less to a model that takes little.
const ROOM: u64 = 24_000;

/// What the files that are open are called, and what is in them.
#[derive(Default)]
pub struct Open {
    files: BTreeSet<String>,
    series: BTreeSet<String>,
}

impl Open {
    pub fn of(app: &App) -> Open {
        let mut out = Open::default();
        for file in &app.files {
            out.files.insert(file.name());
            out.files.extend(app.aliases.of(Named::File(file.id)).map(str::to_owned));
            for s in file.dataset.iter().flat_map(|ds| &ds.series) {
                out.series.insert(s.name.clone());
                let key = crate::files::SeriesKey { file: file.id, series: s.id };
                out.series.extend(app.aliases.of(Named::Series(key)).map(str::to_owned));
            }
        }
        // Nearly every file has one, and it says nothing.
        out.series.retain(|name| !name.eq_ignore_ascii_case("time"));
        out
    }

    /// How much a text has to do with that: how many of the names in it are of something open. That
    /// it names the files themselves counts for more.
    fn named_in(&self, text: &str) -> usize {
        let names = names_in(text);
        let of = |all: &BTreeSet<String>| names.iter().filter(|name| name.is_of(all)).count();
        of(&self.series) + 5 * of(&self.files)
    }
}

/// A name in a text, or how names begin: `DMS` stands for `DMS_3` as well, and `RT_<date>` for
/// whatever begins with `RT_`.
#[derive(Debug, PartialEq, Eq, Hash)]
struct Written<'a> {
    name: &'a str,
    /// Whether something else can follow, whatever it is.
    goes_on: bool,
}

impl Written<'_> {
    fn is_of(&self, all: &BTreeSet<String>) -> bool {
        // The first one from there on begins with it if any does.
        let begins = |with: &str| {
            let from = all.range::<str, _>((Included(with), Unbounded)).next();
            from.is_some_and(|first| first.starts_with(with))
        };
        let ends = |c: char| !c.is_alphanumeric();
        match self.goes_on || self.name.ends_with(ends) {
            true => begins(self.name),
            // Else a part of the name ends there.
            false => {
                let parts = ['_', '.', ' ', '-', '/', ':', '[', '('];
                all.contains(self.name)
                    || parts.iter().any(|part| begins(&format!("{}{part}", self.name)))
            }
        }
    }
}

/// The names in a text: what is between backticks, and what else does not look like a word.
fn names_in(text: &str) -> HashSet<Written<'_>> {
    let mut out = HashSet::new();
    for line in text.lines() {
        for (i, part) in line.split('`').enumerate() {
            if i % 2 == 1 {
                let end = part.find(['<', '*', '…', '{', '[', '(']);
                let name = part[..end.unwrap_or(part.len())].trim();
                let goes_on = end.is_some() && name.chars().count() > 1;
                if name.chars().any(char::is_alphanumeric) {
                    out.insert(Written { name, goes_on });
                }
                continue;
            }
            let apart = |c: char| !(c.is_alphanumeric() || c == '_');
            for word in part.split(apart).filter(|w| w.chars().count() > 2) {
                let has = |is: fn(char) -> bool| word.chars().any(is);
                let small = word.find(char::is_lowercase);
                let is = has(|c| c == '_')
                    || (has(char::is_numeric) && has(char::is_alphabetic))
                    || small.is_none_or(|at| word[at..].contains(char::is_uppercase));
                if is && has(char::is_alphabetic) {
                    out.insert(Written { name: word, goes_on: false });
                }
            }
        }
    }
    out
}

fn folder_of(name: &str) -> Option<&str> {
    name.rsplit_once('/').map(|(folder, _)| folder)
}

/// Those that name something that is open, what has the most to do with it first; and after them
/// the others in the same folders, which are about the same thing.
fn about(open: &Open, all: Vec<(Known, String)>) -> Vec<(Known, String)> {
    let mut all: Vec<_> = all.into_iter().map(|(k, t)| (open.named_in(&t), k, t)).collect();
    let named = all.iter().filter(|(n, ..)| *n > 0);
    let folders: HashSet<String> =
        named.filter_map(|(_, k, _)| folder_of(&k.name).map(str::to_owned)).collect();
    all.retain(|(n, k, _)| *n > 0 || folder_of(&k.name).is_some_and(|f| folders.contains(f)));
    all.sort_by_key(|(n, ..)| std::cmp::Reverse(*n));
    all.into_iter().map(|(_, k, t)| (k, t)).collect()
}

/// What the model has of the knowledge base in a chat.
#[derive(Default)]
pub struct Given {
    /// Each file by its name, as it was, and whether that was when the chat began.
    files: HashMap<String, (u64, bool)>,
}

fn stamp(text: &str) -> u64 {
    let mut h = DefaultHasher::new();
    text.trim().hash(&mut h);
    h.finish()
}

/// What is new for the model.
#[derive(Default)]
pub struct New {
    /// For the model.
    pub text: String,
    /// The names of the files that it is given.
    pub files: Vec<String>,
}

impl Given {
    /// What it was told when the chat began.
    pub fn at_first(whole: &[(String, String)]) -> Given {
        let files = whole.iter().map(|(name, text)| (name.clone(), (stamp(text), true))).collect();
        Given { files }
    }

    /// What was said is summed up: it has only what it was told when the chat began.
    pub fn forget(&mut self) {
        self.files.retain(|_, (_, first)| *first);
    }

    /// The files about what is open that it does not have, or not as they are now.
    pub fn more(&mut self, folder: &Path, open: &Open, context: Option<u64>) -> New {
        if !store::knowledge_is_open(folder) || (open.files.is_empty() && open.series.is_empty()) {
            return New::default();
        }
        let all = store::knowledge(folder).into_iter().filter_map(|known| {
            let text = store::read_knowledge(folder, &known.name).ok()?;
            Some((known, text))
        });
        // About four bytes are a token: an eighth of what it takes.
        let mut room = context.map_or(ROOM, |tokens| ROOM.min(tokens / 2));
        let (mut out, mut long) = (New::default(), Vec::new());
        for (known, text) in about(open, all.collect()) {
            let is = stamp(&text);
            if self.files.get(&known.name).is_some_and(|(was, _)| *was == is) {
                continue;
            }
            if known.bytes > room {
                long.push(known.name);
                continue;
            }
            room -= known.bytes;
            let text = text.trim();
            out.text.push_str(&format!(
                "<knowledge file=\"{}\">\n{text}\n</knowledge>\n\n",
                known.name
            ));
            self.files.insert(known.name.clone(), (is, false));
            out.files.push(known.name);
        }
        if !long.is_empty() {
            long.truncate(20);
            out.text.push_str(&format!(
                "<knowledge>\nToo long to be given here, and about what is open as well: {}. Read \
                 what matters with read_knowledge before you answer.\n</knowledge>\n\n",
                long.join(", ")
            ));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(files: &[&str], series: &[&str]) -> Open {
        let all = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect();
        Open { files: all(files), series: all(series) }
    }

    #[test]
    fn a_text_names_what_is_open_or_how_that_begins() {
        let run = open(&["RT_2026-03-18_V2.csv"], &["Y_11L", "a_LA11R_z", "DMS_3", "Engine Speed"]);
        for (text, n) in [
            ("The files that begin with `RT_`", 5),
            ("`RT_<date>_<vehicle>` is a run", 5),
            ("RT_ files", 5),
            ("**Forces (`Y`, `Q`)** are filtered", 1),
            ("the strain (DMS) has an offset", 1),
            ("accelerations (`a_LA…`), and Y_11L", 2),
            ("Y_11L and Y_11L again", 1),
            ("`Engine Speed` is in 1/min", 1),
            // Of others, whatever it has in common with these.
            ("`Y_1`, `Y_11`, `DM`, `a_L` and `RTX_`", 0),
            ("Why is it so? The engine, a run, 2026, and the speed", 0),
            ("``` `` ` … `*` `<x>`", 0),
        ] {
            assert_eq!(run.named_in(text), n, "{text}: {:?}", names_in(text));
        }
        assert_eq!(open(&[], &[]).named_in("`Y`"), 0);
    }

    fn known(name: &str, text: &str) -> (Known, String) {
        let known = Known { name: name.into(), about: String::new(), parts: Vec::new(), bytes: 0 };
        (known, text.to_owned())
    }

    #[test]
    fn those_in_the_same_folder_come_after_what_names_it() {
        let all = vec![
            known("bench/pumps.md", "`Q_1` is a flow"),
            known("notes.md", "Nothing of that"),
            known("rail/how.md", "Filter the forces"),
            known("rail/names.md", "`Y` is a force"),
            known("rail/runs.md", "`RT_` files have `Y` and `DMS`"),
        ];
        let run = open(&["RT_5.csv"], &["Y_11L", "DMS_3"]);
        let about = about(&run, all);
        let names: Vec<&str> = about.iter().map(|(k, _)| k.name.as_str()).collect();
        assert_eq!(names, ["rail/runs.md", "rail/names.md", "rail/how.md"]);
    }

    #[test]
    fn each_is_given_once_and_again_when_it_changed() {
        let folder =
            std::env::temp_dir().join(format!("multi-viewer known {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        store::prepare(&folder).unwrap();
        let write = |name: &str, text: &str| {
            std::fs::write(folder.join("knowledge").join(name), text).unwrap();
        };
        write("first.md", "`Y` is a force");
        write("limits.md", "`Y` has a limit of 60");
        write("other.md", "`Q` is a flow");
        write("long.md", &"`Y` again and again\n".repeat(200));
        let run = open(&["RT_5.csv"], &["Y_11L"]);
        let mut given = Given::at_first(&[("first.md".into(), "`Y` is a force\n".into())]);
        let new = given.more(&folder, &run, Some(4_000));
        assert_eq!(new.files, ["limits.md"]);
        assert!(new.text.contains("<knowledge file=\"limits.md\">\n`Y` has a limit of 60\n</know"));
        assert!(new.text.contains("as well: long.md. Read"), "{}", new.text);
        assert!(!new.text.contains("flow"), "{}", new.text);
        assert!(given.more(&folder, &run, Some(4_000)).files.is_empty());
        assert_eq!(given.more(&folder, &run, None).files, ["long.md"]);
        assert!(given.more(&folder, &run, None).text.is_empty());
        // As it is now, and after a summary all but what is told at the beginning anyway.
        write("first.md", "`Y` is the lateral force");
        assert_eq!(given.more(&folder, &run, None).files, ["first.md"]);
        let mut given = Given::at_first(&[("first.md".into(), "`Y` is the lateral force".into())]);
        given.more(&folder, &run, None);
        given.forget();
        assert_eq!(given.more(&folder, &run, None).files, ["limits.md", "long.md"]);
        // Nothing, where the user wants to be asked before it is read, or nothing is open.
        assert!(Given::default().more(&folder, &open(&[], &[]), None).text.is_empty());
        std::fs::write(folder.join("tools.json"), "{\"read_knowledge\": \"ask\"}").unwrap();
        assert!(Given::default().more(&folder, &run, None).text.is_empty());
        let _ = std::fs::remove_dir_all(&folder);
    }
}
