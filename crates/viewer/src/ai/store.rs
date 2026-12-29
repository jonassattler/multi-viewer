//! The folder of the AI: what it is to know, which tools it can use, and the chats.

use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use llm::History;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use super::chat::Entry;
use super::title;
use super::tools::{self, Rule, Rules};
use crate::files::replace;
use crate::{i18n, tr};

const README: &str = include_str!("../../assets/llm/README.md");
const FOLDERS: [&str; 5] = ["knowledge", "tools", "chats", "drafts", "scratch"];

fn said(path: &Path, e: &std::io::Error) -> String {
    format!("{}: {e}", path.display())
}

/// Have the folder there, with what explains it.
pub fn prepare(folder: &Path) -> Result<(), String> {
    for name in FOLDERS {
        let path = folder.join(name);
        std::fs::create_dir_all(&path).map_err(|e| said(&path, &e))?;
    }
    let write = |name: &str, text: &str, anew: bool| {
        let path = folder.join(name);
        let is = std::fs::read_to_string(&path).ok();
        if is.is_none() || (anew && is.as_deref() != Some(text)) {
            replace(&path, text.as_bytes()).map_err(|e| said(&path, &e))?;
        }
        Ok::<(), String>(())
    };
    write("README.md", README, false)?;
    write("TOOLS.md", &i18n::in_english(reference), true)?;
    let all = tools::all().map(|t| (t.name.to_owned(), json!(Rule::Default)));
    let all = serde_json::to_string_pretty(&Value::Object(all.collect())).unwrap_or_default();
    write("tools.json", &format!("{all}\n"), false)
}

/// What the tools are, for the user to read.
fn reference() -> String {
    let mut out = "# The tools of the AI\n\nWritten by multi-viewer whenever it is started with \
                   another version of them. `tools.json` says which of them can be used.\n"
        .to_owned();
    for kind in tools::Kind::ALL {
        let of = tools::all().filter(|t| t.kind == kind).collect::<Vec<_>>();
        if of.is_empty() {
            continue;
        }
        out.push_str(&format!("\n## {}\n", kind.title()));
        for tool in of {
            out.push_str(&format!("\n### {}\n\n{}\n", tool.name, tool.described()));
            if tool.always {
                out.push_str("\nAlways asks, unless `tools.json` allows it.\n");
            }
            let fields = (tool.input)();
            let mut fields = fields.all().peekable();
            if fields.peek().is_some() {
                out.push('\n');
            }
            for (name, schema, needed) in fields {
                let about = schema["description"].as_str().unwrap_or_default();
                let needed = if needed { ", needed" } else { "" };
                let kind = schema["type"].as_str().unwrap_or("any");
                out.push_str(&format!("- `{name}` ({kind}{needed}): {about}\n"));
            }
        }
    }
    out
}

/// What the user says of the tools. One who makes a mistake in the file is told, and until then
/// everything asks.
pub fn rules(folder: &Path) -> Result<Rules, String> {
    let path = folder.join("tools.json");
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Rules::default()),
        Err(e) => return Err(said(&path, &e)),
    };
    let all: Map<String, Value> =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let rule = |(name, v): (String, Value)| match serde_json::from_value(v.clone()) {
        Ok(rule) => Ok((name, rule)),
        Err(_) => Err(tr!("ai-rule-wrong", path = path.display(), name = name, v = v.to_string())),
    };
    all.into_iter().map(rule).collect()
}

// --- what it is to know --------------------------------------------------------------------------

/// A file in the knowledge base.
#[derive(Clone, Debug, PartialEq)]
pub struct Known {
    /// Its place in the folder, with `/` between the parts.
    pub name: String,
    /// Its first line.
    pub about: String,
    /// The headings after that, which say what else is in it.
    pub parts: Vec<String>,
    pub bytes: u64,
}

impl Known {
    /// It in a line, for who has not read it: with its headings, where it may be read unasked.
    fn listed(&self, open: bool) -> String {
        let has = match open && !self.parts.is_empty() {
            true => format!(" (in it: {})", self.parts.join("; ")),
            false => String::new(),
        };
        format!("- {}: {}{has}", self.name, self.about)
    }
}

/// The headings among some lines of Markdown: not what begins with # within code.
fn headings<'a>(lines: impl Iterator<Item = &'a str>) -> impl Iterator<Item = &'a str> {
    let mut code = false;
    lines.filter(move |line| {
        let fence = line.trim_start().starts_with("```");
        code ^= fence;
        !code && !fence && line.trim_start_matches('#').starts_with(' ') && line.starts_with('#')
    })
}

/// All of them, by name.
pub fn knowledge(folder: &Path) -> Vec<Known> {
    fn within(root: &Path, folder: &Path, deep: usize, out: &mut Vec<Known>) {
        let Ok(entries) = std::fs::read_dir(folder) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            if path.is_dir() {
                if deep < 8 {
                    within(root, &path, deep + 1, out);
                }
                continue;
            }
            let is = path.extension().is_some_and(|e| e == "md" || e == "txt");
            let Some(place) = path.strip_prefix(root).ok().filter(|_| is) else { continue };
            let parts: Vec<_> =
                place.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
            let text = std::fs::read(&path).unwrap_or_default();
            let text = String::from_utf8_lossy(&text);
            let short = |line: &str, most: usize| -> String {
                line.trim_start_matches('#').trim().chars().take(most).collect()
            };
            let mut lines = text.lines().filter(|l| !short(l, 1).is_empty());
            let about = lines.next().map(|l| short(l, 200)).unwrap_or_default();
            let has = headings(lines).take(20).map(|l| short(l, 80)).collect();
            out.push(Known {
                name: parts.join("/"),
                about,
                parts: has,
                bytes: entry.metadata().map_or(0, |m| m.len()),
            });
        }
    }
    let mut out = Vec::new();
    let root = folder.join("knowledge");
    within(&root, &root, 0, &mut out);
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Whether the model may be told what is in the knowledge base without it asking: not where the user
/// switched the tool off that reads it, or wants to be asked each time.
pub fn knowledge_is_open(folder: &Path) -> bool {
    rules(folder).is_ok_and(|all| {
        matches!(all.get("read_knowledge"), None | Some(Rule::Default | Rule::Allow))
    })
}

/// The knowledge base for the beginning of a chat: what is in short files, as far as that is not much
/// in all, and of the others what they are about. With it those that are in it in full, by their names.
pub fn knowledge_told(folder: &Path) -> (String, Vec<(String, String)>) {
    const EACH: u64 = 2_000;
    const ALL: u64 = 6_000;
    let (mut room, open) = (ALL, knowledge_is_open(folder));
    let (mut whole, mut listed, mut texts) = (Vec::new(), Vec::new(), Vec::new());
    for known in knowledge(folder).into_iter().take(200) {
        let text = (open && known.bytes <= EACH.min(room))
            .then(|| read_knowledge(folder, &known.name).ok())
            .flatten();
        match text {
            Some(text) => {
                room -= known.bytes;
                whole.push(format!("<file name=\"{}\">\n{}\n</file>", known.name, text.trim()));
                texts.push((known.name, text));
            }
            None => listed.push(known.listed(open)),
        }
    }
    if whole.is_empty() && listed.is_empty() {
        return ("It is empty so far.".to_owned(), texts);
    }
    if !listed.is_empty() {
        whole.push(format!(
            "Of these you have only what they are about. read_knowledge has the rest:\n{}",
            listed.join("\n")
        ));
    }
    (whole.join("\n\n"), texts)
}

/// The lines of the knowledge base that a word is in, each after the name of its file.
pub fn known_of(folder: &Path, word: &str) -> Vec<String> {
    const MOST: usize = 8;
    let word = word.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    if word.chars().count() < 2 || !knowledge_is_open(folder) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for known in knowledge(folder) {
        let text = read_knowledge(folder, &known.name).unwrap_or_default();
        let has = text.lines().filter(|line| line.to_lowercase().contains(&word));
        let told = has.map(|line| {
            let line: String = line.trim().chars().take(300).collect();
            format!("{}: {line}", known.name)
        });
        out.extend(told.take(MOST - out.len()));
        if out.len() == MOST {
            break;
        }
    }
    out
}

/// Where a file of the knowledge base is: nowhere else than in its folder.
pub fn knowledge_file(folder: &Path, name: &str) -> Result<PathBuf, String> {
    let name = name.trim().replace('\\', "/");
    let mut path = PathBuf::from(&name);
    let plain = |c: Component| matches!(c, Component::Normal(part) if !part.to_string_lossy().starts_with('.'));
    if name.is_empty() || !path.components().all(plain) || name.contains(':') {
        return Err(format!("\"{name}\" is not the name of a file in the knowledge base"));
    }
    match path.extension().and_then(|e| e.to_str()) {
        Some("md" | "txt") => {}
        _ => path = PathBuf::from(format!("{name}.md")),
    }
    Ok(folder.join("knowledge").join(path))
}

pub fn read_knowledge(folder: &Path, name: &str) -> Result<String, String> {
    let path = knowledge_file(folder, name)?;
    std::fs::read(&path)
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .map_err(|e| format!("{name}: {e}"))
}

/// Write a file of the knowledge base, or add to it. Its name.
pub fn write_knowledge(
    folder: &Path,
    name: &str,
    text: &str,
    anew: bool,
) -> Result<String, String> {
    let path = knowledge_file(folder, name)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| said(parent, &e))?;
    }
    let was = match std::fs::read(&path) {
        Ok(was) if !anew => String::from_utf8(was)
            .map_err(|_| format!("{} is no UTF-8 text: it stays as it is", path.display()))?,
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(said(&path, &e)),
        _ => String::new(),
    };
    let text = match was.trim_end() {
        "" => format!("{}\n", text.trim()),
        was => format!("{was}\n\n{}\n", text.trim()),
    };
    replace(&path, text.as_bytes()).map_err(|e| said(&path, &e))?;
    let place = path.strip_prefix(folder.join("knowledge")).unwrap_or(&path);
    Ok(place.display().to_string().replace('\\', "/"))
}

// --- chats ---------------------------------------------------------------------------------------

/// What is listed of a chat: the first line of its file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Head {
    pub id: String,
    pub title: String,
    /// When something was said in it last, in seconds since 1970.
    pub changed: u64,
    /// Whether it is only called by how it begins: the model may still find a better name.
    pub provisional: bool,
}

/// Who found a name for a chat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    User,
    Model,
}

impl Head {
    /// Call it something else. What the model finds only takes the place of how it begins. Whether
    /// that is what it is called now.
    pub fn call(&mut self, title: &str, by: By) -> bool {
        let title = title::one_line(title);
        if title.is_empty() || (by == By::Model && !self.provisional) {
            return false;
        }
        (self.title, self.provisional) = (title, false);
        true
    }
}

/// The rest of it: what the user sees, and what the model does.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Kept {
    pub entries: Vec<Entry>,
    pub history: Option<History>,
}

fn chat_file(folder: &Path, id: &str) -> PathBuf {
    folder.join("chats").join(format!("{id}.jsonl"))
}

/// The chats that are to be written, by their files. Jobs do that, in whatever order they come: each
/// has the last there is of a chat, and whoever changes the file of one has this meanwhile.
static TO_WRITE: Mutex<BTreeMap<PathBuf, (Head, Kept)>> = Mutex::new(BTreeMap::new());

fn to_write() -> MutexGuard<'static, BTreeMap<PathBuf, (Head, Kept)>> {
    TO_WRITE.lock().unwrap_or_else(|e| e.into_inner())
}

/// What this viewer knows to be said in the files of the chats that it read or wrote, as a hash: if it
/// is something else, another viewer has gone on with the chat. Taken after [`TO_WRITE`].
static KNOWN: Mutex<BTreeMap<PathBuf, u64>> = Mutex::new(BTreeMap::new());

fn known() -> MutexGuard<'static, BTreeMap<PathBuf, u64>> {
    KNOWN.lock().unwrap_or_else(|e| e.into_inner())
}

/// What is said in the file of a chat, but not what it is called.
fn said_in(text: &str) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    text.split_once('\n').map_or("", |(_, said)| said.trim_end()).hash(&mut h);
    h.finish()
}

/// Have what the AI wrote in a chat in another one as well.
fn copy_made(folder: &Path, from: &str, to: &str) -> std::io::Result<()> {
    fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
        let there = match std::fs::read_dir(from) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            there => there?,
        };
        std::fs::create_dir_all(to)?;
        for entry in there {
            let entry = entry?;
            let (is, to) = (entry.file_type()?, to.join(entry.file_name()));
            // A link may lead anywhere, and back.
            if is.is_dir() {
                copy(&entry.path(), &to)?;
            } else if is.is_file() {
                std::fs::copy(entry.path(), &to)?;
            }
        }
        Ok(())
    }
    let drafts = crate::post::ScriptKind::ALL.map(|kind| folder.join("drafts").join(kind.folder()));
    let mut places = drafts.to_vec();
    places.push(folder.join("scratch"));
    places.iter().try_for_each(|place| copy(&place.join(from), &place.join(to)))
}

/// Have a chat written as it is now. [`write`] does it, which takes a while for a long one.
pub fn keep(folder: &Path, head: Head, kept: Kept) {
    to_write().insert(chat_file(folder, &head.id), (head, kept));
}

/// Write the last there is of a chat, unless that was done or it was deleted. If another viewer has
/// gone on with it, both are kept: this one as another chat, whose id is returned.
pub fn write(folder: &Path, id: &str) -> Result<Option<String>, String> {
    let mut path = chat_file(folder, id);
    let mut all = to_write();
    let Some((mut head, kept)) = all.remove(&path) else { return Ok(None) };
    let mut moved = None;
    let there = std::fs::read_to_string(&path).ok();
    if there.is_some_and(|text| known().get(&path) != Some(&said_in(&text))) {
        let mut ids = (2..).map(|n| format!("{id}_{n}"));
        let to = ids.find(|id| !chat_file(folder, id).exists()).unwrap_or_default();
        copy_made(folder, id, &to).map_err(|e| said(folder, &e))?;
        path = chat_file(folder, &to);
        head.id.clone_from(&to);
        moved = Some(to);
    }
    let line = |v: serde_json::Result<String>| v.map_err(|e| format!("{}: {e}", path.display()));
    let text = format!(
        "{}\n{}\n",
        line(serde_json::to_string(&head))?,
        line(serde_json::to_string(&kept))?
    );
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| said(parent, &e))?;
    }
    replace(&path, text.as_bytes()).map_err(|e| said(&path, &e))?;
    known().insert(path, said_in(&text));
    Ok(moved)
}

/// Call a chat something else, as [`Head::call`] does. One that has no file is not kept, or was
/// deleted, and gets none.
pub fn call(folder: &Path, id: &str, title: &str, by: By) -> Result<(), String> {
    if !is_id(id) {
        return Err(format!("{id} is no chat"));
    }
    let path = chat_file(folder, id);
    let mut all = to_write();
    if let Some((head, _)) = all.get_mut(&path) {
        head.call(title, by);
    }
    let text = match std::fs::read_to_string(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        text => text.map_err(|e| said(&path, &e))?,
    };
    let odd = |e: serde_json::Error| format!("{}: {e}", path.display());
    let (head, kept) = text.split_once('\n').unwrap_or((&text, ""));
    let mut head: Head = serde_json::from_str(head).map_err(odd)?;
    if !head.call(title, by) {
        return Ok(());
    }
    let text = format!("{}\n{kept}", serde_json::to_string(&head).map_err(odd)?);
    replace(&path, text.as_bytes()).map_err(|e| said(&path, &e))
}

pub fn load(folder: &Path, id: &str) -> Result<(Head, Kept), String> {
    let path = chat_file(folder, id);
    let text = std::fs::read_to_string(&path).map_err(|e| said(&path, &e))?;
    let (head, kept) = text.split_once('\n').unwrap_or((&text, ""));
    let odd = |e: serde_json::Error| format!("{}: {e}", path.display());
    let read = (serde_json::from_str(head).map_err(odd)?, serde_json::from_str(kept).map_err(odd)?);
    known().insert(path.clone(), said_in(&text));
    Ok(read)
}

/// The chats there are, the last one first.
pub fn chats(folder: &Path) -> Vec<Head> {
    use std::io::{BufRead, BufReader, Read};
    /// The line with what a chat is called is short; something else may have put a file there.
    const LINE_MOST: u64 = 1 << 20;
    let Ok(entries) = std::fs::read_dir(folder.join("chats")) else { return Vec::new() };
    let head = |path: PathBuf| {
        let id = path.file_name()?.to_str()?.strip_suffix(".jsonl")?.to_owned();
        let mut line = String::new();
        std::fs::metadata(&path).ok().filter(std::fs::Metadata::is_file)?;
        let file = std::fs::File::open(&path).ok()?.take(LINE_MOST);
        BufReader::new(file).read_line(&mut line).ok()?;
        // Its file is what it is known by, wherever that was copied from.
        Some(Head { id, ..serde_json::from_str(&line).ok()? })
    };
    let mut all: Vec<Head> = entries.flatten().filter_map(|e| head(e.path())).collect();
    all.sort_by(|a, b| b.changed.cmp(&a.changed).then_with(|| b.id.cmp(&a.id)));
    all
}

/// Delete a chat, and what the AI wrote in it that nobody saved.
pub fn delete(folder: &Path, id: &str) -> Result<(), String> {
    // An id is a name of ours; nothing else is ever deleted by it.
    if !is_id(id) {
        return Err(format!("{id} is no chat"));
    }
    let mut gone = vec![folder.join("scratch").join(id)];
    for kind in crate::post::ScriptKind::ALL {
        gone.push(folder.join("drafts").join(kind.folder()).join(id));
    }
    for path in gone {
        match std::fs::remove_dir_all(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(said(&path, &e)),
            _ => {}
        }
    }
    let path = chat_file(folder, id);
    let mut all = to_write();
    all.remove(&path);
    match std::fs::remove_file(&path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(said(&path, &e)),
        _ => Ok(()),
    }
}

/// What was left by chats that are not kept: where Python ran, and drafts that nobody saved, once
/// nothing was written there for a week. Another viewer may be at one that is younger.
pub fn tidy(folder: &Path) {
    const OLD: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 60 * 60);
    let mut places = vec![folder.join("scratch")];
    places
        .extend(crate::post::ScriptKind::ALL.map(|kind| folder.join("drafts").join(kind.folder())));
    let mut left = std::collections::HashSet::new();
    for entry in places.iter().filter_map(|place| std::fs::read_dir(place).ok()).flatten().flatten()
    {
        let Ok(id) = entry.file_name().into_string() else { continue };
        // Only what is named as those of the viewer are.
        let is = id.starts_with(|c: char| c.is_ascii_digit()) && id.len() >= 19 && is_id(&id);
        let changed = entry.metadata().and_then(|m| m.modified()).ok();
        let old = changed.and_then(|at| at.elapsed().ok()).is_some_and(|age| age > OLD);
        if is && old && entry.path().is_dir() && !chat_file(folder, &id).exists() {
            left.insert(id);
        }
    }
    for id in left {
        let _ = delete(folder, &id);
    }
}

pub fn is_id(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// A name for a chat that begins now, which no other has: `2026-12-23_15-04-05`.
pub fn new_id(folder: &Path) -> String {
    let now = tsmodel::meta::format_utc_ns(super::now().saturating_mul(1_000_000_000) as i64);
    let id: String = now
        .chars()
        .take(19)
        .map(|c| {
            if c.is_ascii_digit() || c == '-' {
                c
            } else if c == ':' {
                '-'
            } else {
                '_'
            }
        })
        .collect();
    let taken =
        |id: &str| chat_file(folder, id).exists() || folder.join("scratch").join(id).exists();
    let next = (2..).map(|n| format!("{id}_{n}"));
    std::iter::once(id.clone()).chain(next).find(|id| !taken(id)).unwrap_or(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let folder =
                std::env::temp_dir().join(format!("multi-viewer {name} {}", std::process::id()));
            let _ = std::fs::remove_dir_all(&folder);
            Folder(folder)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_folder_explains_itself_and_keeps_what_the_user_changed() {
        let folder = Folder::new("llm folder");
        let folder = folder.0.as_path();
        prepare(folder).unwrap();
        let read = |name: &str| std::fs::read_to_string(folder.join(name)).unwrap();
        assert!(read("TOOLS.md").contains("### find_series"));
        assert_eq!(rules(folder).unwrap()["find_series"], Rule::Default);
        std::fs::write(folder.join("tools.json"), "{\"find_series\": \"off\"}").unwrap();
        std::fs::write(folder.join("README.md"), "mine").unwrap();
        std::fs::write(folder.join("TOOLS.md"), "old").unwrap();
        prepare(folder).unwrap();
        assert_eq!((read("README.md").as_str(), read("TOOLS.md").len() > 100), ("mine", true));
        assert_eq!(rules(folder).unwrap()["find_series"], Rule::Off);
        std::fs::write(folder.join("tools.json"), "{\"find_series\": \"never\"}").unwrap();
        assert!(rules(folder).unwrap_err().contains("\"find_series\" has to be"));
    }

    #[test]
    fn knowledge_is_in_its_folder_and_nowhere_else() {
        let folder = Folder::new("llm knowledge");
        let folder = folder.0.as_path();
        prepare(folder).unwrap();
        std::fs::create_dir_all(folder.join("knowledge/bench")).unwrap();
        std::fs::write(folder.join("knowledge/names.md"), "\n# What names mean\n\nn: speed")
            .unwrap();
        std::fs::write(folder.join("knowledge/bench/oil.txt"), "Oil").unwrap();
        std::fs::write(folder.join("knowledge/picture.png"), "no").unwrap();
        let all = knowledge(folder);
        let said: Vec<_> = all.iter().map(|k| (k.name.as_str(), k.about.as_str())).collect();
        assert_eq!(said, [("bench/oil.txt", "Oil"), ("names.md", "What names mean")]);
        assert!(read_knowledge(folder, "names").unwrap().contains("speed"));
        // Short ones are told in full, others by their first line.
        let long = "The rig has a pump.\n".repeat(200);
        let long =
            format!("# Rigs\n\n{long}\n## Limits\n\n```sh\n# a note\n```\n### Of the pipes\n");
        std::fs::write(folder.join("knowledge/rigs.md"), long).unwrap();
        let (told, whole) = knowledge_told(folder);
        let whole: Vec<&str> = whole.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(whole, ["bench/oil.txt", "names.md"]);
        assert!(told.contains("n: speed"), "{told}");
        assert!(told.contains("- rigs.md: Rigs (in it: Limits; Of the pipes)"), "{told}");
        assert!(!told.contains("pump"), "{told}");
        assert_eq!(known_of(folder, "*OIL*"), ["bench/oil.txt: Oil"]);
        assert_eq!((known_of(folder, "pump").len(), known_of(folder, "?").len()), (8, 0));
        // But only what the user lets it read without being asked.
        std::fs::write(folder.join("tools.json"), "{\"read_knowledge\": \"ask\"}").unwrap();
        let (told, whole) = knowledge_told(folder);
        assert!(whole.is_empty());
        assert!(told.contains("Rigs") && known_of(folder, "oil").is_empty(), "{told}");
        assert!(!told.contains("n: speed") && !told.contains("Limits"), "{told}");
        for wrong in ["../README.md", "/etc/passwd", "a/../../b", "", ".hidden.md", "C:\\x.md"] {
            assert!(knowledge_file(folder, wrong).is_err(), "{wrong}");
        }
    }

    /// To open a pipe waits until somebody writes to it, and a file of something else may have no line.
    #[cfg(unix)]
    #[test]
    fn what_is_no_chat_is_passed_over() {
        let folder = Folder::new("llm no chats");
        let folder = folder.0.as_path();
        prepare(folder).unwrap();
        let id = new_id(folder);
        let head = Head { id: id.clone(), title: "First".into(), changed: 5, provisional: true };
        keep(folder, head.clone(), Kept { entries: Vec::new(), history: None });
        write(folder, &id).unwrap();
        let at = |name: &str| folder.join("chats").join(name);
        let made = std::process::Command::new("mkfifo").arg(at("pipe.jsonl")).status();
        assert!(made.unwrap().success());
        std::fs::write(at("long.jsonl"), vec![b'{'; 3 << 20]).unwrap();
        std::fs::write(at("odd.jsonl"), b"\xff\xfe\n").unwrap();
        std::fs::create_dir(at("folder.jsonl")).unwrap();
        let (tell, told) = std::sync::mpsc::channel();
        let there = folder.to_owned();
        std::thread::spawn(move || tell.send(chats(&there)));
        let found = told.recv_timeout(std::time::Duration::from_secs(5)).expect("it waits");
        assert_eq!(found, [head]);
    }

    #[test]
    fn chats_are_listed_read_and_deleted_with_what_was_made_in_them() {
        let folder = Folder::new("llm chats");
        let folder = folder.0.as_path();
        prepare(folder).unwrap();
        let id = new_id(folder);
        assert!(is_id(&id), "{id}");
        let kept = Kept { entries: vec![Entry::note("Hello")], history: None };
        let head = Head { id: id.clone(), title: "First".into(), changed: 5, provisional: true };
        keep(folder, head.clone(), kept.clone());
        write(folder, &id).unwrap();
        assert_ne!(new_id(folder), id);
        let other = Head { id: "other".into(), title: "Second".into(), changed: 9, ..head.clone() };
        keep(folder, other.clone(), kept.clone());
        write(folder, &other.id).unwrap();
        assert_eq!(chats(folder), [other, head.clone()]);
        assert_eq!(load(folder, &id).unwrap().0, head);

        // What the model finds takes the place of how it begins, and of nothing else. What is in it
        // and when something was said in it last stays.
        let called = |title: &str, by| {
            call(folder, &id, title, by).unwrap();
            let (now, in_it) = load(folder, &id).unwrap();
            assert_eq!((now.changed, &in_it.entries), (head.changed, &kept.entries));
            now.title
        };
        assert_eq!(called(" Oil\npressure ", By::Model), "Oil pressure");
        assert_eq!(called("Something else", By::Model), "Oil pressure");
        assert_eq!(called("  ", By::User), "Oil pressure");
        assert_eq!(called("Mine", By::User), "Mine");
        assert_eq!(called("Something else", By::Model), "Mine");
        assert!(call(folder, "../chats", "Mine", By::User).is_err());
        std::fs::create_dir_all(folder.join("scratch").join(&id)).unwrap();
        // The last there is is written, whichever job comes first, and only once.
        keep(folder, Head { title: "Older".into(), ..head.clone() }, kept.clone());
        keep(folder, Head { title: "Newer".into(), ..head.clone() }, kept.clone());
        write(folder, &id).unwrap();
        write(folder, &id).unwrap();
        assert_eq!(load(folder, &id).unwrap().0.title, "Newer");
        // What is still to be written gets the name too, and is gone with the chat.
        keep(folder, head.clone(), kept.clone());
        call(folder, &id, "Mine", By::User).unwrap();
        write(folder, &id).unwrap();
        assert_eq!(load(folder, &id).unwrap().0.title, "Mine");
        keep(folder, head.clone(), kept.clone());
        delete(folder, &id).unwrap();
        write(folder, &id).unwrap();
        assert!(!folder.join("scratch").join(&id).exists() && load(folder, &id).is_err());
        assert!(delete(folder, "../chats").is_err());
        assert_eq!(chats(folder).len(), 1);
        call(folder, &id, "Mine", By::User).unwrap();
        assert_eq!(chats(folder).len(), 1, "a name does not bring back what was deleted");
    }

    #[test]
    fn a_chat_that_two_viewers_go_on_with_is_kept_as_two() {
        let folder = Folder::new("llm chat of two");
        let folder = folder.0.as_path();
        prepare(folder).unwrap();
        let said = |texts: &[&str]| Kept {
            entries: texts.iter().map(|text| Entry::note(*text)).collect(),
            history: None,
        };
        let head = Head { id: "a".into(), title: "Oil".into(), changed: 5, provisional: false };
        keep(folder, head.clone(), said(&["Hello"]));
        assert_eq!(write(folder, "a"), Ok(None));
        let draft = folder.join("drafts/kpi/a/peaks.py");
        std::fs::create_dir_all(draft.parent().unwrap()).unwrap();
        std::fs::write(&draft, "1").unwrap();
        // The other one gives it a name, which is no reason, and then goes on with it.
        let file = folder.join("chats/a.jsonl");
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, text.replace("Oil", "Water")).unwrap();
        keep(folder, head.clone(), said(&["Hello", "mine"]));
        assert_eq!(write(folder, "a"), Ok(None));
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, text.replace("mine", "theirs")).unwrap();
        keep(folder, head.clone(), said(&["Hello", "mine", "more"]));
        assert_eq!(write(folder, "a"), Ok(Some("a_2".into())));
        assert_eq!(load(folder, "a").unwrap().1.entries, said(&["Hello", "theirs"]).entries);
        let (mine, in_it) = load(folder, "a_2").unwrap();
        assert_eq!((mine.id.as_str(), in_it.entries.len()), ("a_2", 3));
        assert!(folder.join("drafts/kpi/a_2/peaks.py").exists() && draft.exists());
        // From then on each has its own.
        keep(folder, mine, said(&["Hello", "mine", "more", "and more"]));
        assert_eq!(write(folder, "a_2"), Ok(None));
    }

    #[test]
    fn a_chat_of_an_older_viewer_keeps_its_name() {
        let mut head: Head =
            serde_json::from_str(r#"{"id":"a","title":"Hello","changed":5}"#).unwrap();
        assert!(!head.call("Greeting", By::Model));
        assert_eq!(head.title, "Hello");
    }
}
