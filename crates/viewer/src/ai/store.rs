//! The folder of the AI: what it is to know, which tools it can use, and the chats.

use std::path::{Component, Path, PathBuf};

use llm::History;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use super::chat::Entry;
use super::tools::{self, Rule, Rules};
use crate::files::replace;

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
    write("TOOLS.md", &reference(), true)?;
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
            out.push_str(&format!("\n### {}\n\n{}\n", tool.name, tool.about));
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
        Err(_) => Err(format!(
            "{}: \"{name}\" has to be \"default\", \"off\", \"ask\" or \"allow\", and not {v}",
            path.display()
        )),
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
    pub bytes: u64,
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
            let line =
                text.lines().map(|l| l.trim_start_matches('#').trim()).find(|l| !l.is_empty());
            out.push(Known {
                name: parts.join("/"),
                about: line.unwrap_or_default().chars().take(200).collect(),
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
/// in all, and of the others their first lines.
pub fn knowledge_told(folder: &Path) -> String {
    const EACH: u64 = 2_000;
    const ALL: u64 = 6_000;
    let (mut room, open) = (ALL, knowledge_is_open(folder));
    let (mut whole, mut listed) = (Vec::new(), Vec::new());
    for known in knowledge(folder).into_iter().take(200) {
        let text = (open && known.bytes <= EACH.min(room))
            .then(|| read_knowledge(folder, &known.name).ok())
            .flatten();
        match text {
            Some(text) => {
                room -= known.bytes;
                whole.push(format!("<file name=\"{}\">\n{}\n</file>", known.name, text.trim()));
            }
            None => listed.push(format!("- {}: {}", known.name, known.about)),
        }
    }
    if whole.is_empty() && listed.is_empty() {
        return "It is empty so far.".to_owned();
    }
    if !listed.is_empty() {
        whole.push(format!(
            "Only their first lines, read_knowledge has the rest:\n{}",
            listed.join("\n")
        ));
    }
    whole.join("\n\n")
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

pub fn save(folder: &Path, head: &Head, kept: &Kept) -> Result<(), String> {
    let path = chat_file(folder, &head.id);
    let line = |v: serde_json::Result<String>| v.map_err(|e| format!("{}: {e}", path.display()));
    let text =
        format!("{}\n{}\n", line(serde_json::to_string(head))?, line(serde_json::to_string(kept))?);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| said(parent, &e))?;
    }
    replace(&path, text.as_bytes()).map_err(|e| said(&path, &e))
}

pub fn load(folder: &Path, id: &str) -> Result<(Head, Kept), String> {
    let path = chat_file(folder, id);
    let text = std::fs::read_to_string(&path).map_err(|e| said(&path, &e))?;
    let (head, kept) = text.split_once('\n').unwrap_or((&text, ""));
    let odd = |e: serde_json::Error| format!("{}: {e}", path.display());
    Ok((serde_json::from_str(head).map_err(odd)?, serde_json::from_str(kept).map_err(odd)?))
}

/// The chats there are, the last one first.
pub fn chats(folder: &Path) -> Vec<Head> {
    use std::io::{BufRead, BufReader};
    let Ok(entries) = std::fs::read_dir(folder.join("chats")) else { return Vec::new() };
    let head = |path: PathBuf| {
        let id = path.file_name()?.to_str()?.strip_suffix(".jsonl")?.to_owned();
        let mut line = String::new();
        BufReader::new(std::fs::File::open(&path).ok()?).read_line(&mut line).ok()?;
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
        let long = format!("# Rigs\n\n{}", "The rig has a pump.\n".repeat(200));
        std::fs::write(folder.join("knowledge/rigs.md"), long).unwrap();
        let told = knowledge_told(folder);
        assert!(told.contains("n: speed") && told.contains("- rigs.md: Rigs"), "{told}");
        assert!(!told.contains("pump"), "{told}");
        assert_eq!(known_of(folder, "*OIL*"), ["bench/oil.txt: Oil"]);
        assert_eq!((known_of(folder, "pump").len(), known_of(folder, "?").len()), (8, 0));
        // But only what the user lets it read without being asked.
        std::fs::write(folder.join("tools.json"), "{\"read_knowledge\": \"ask\"}").unwrap();
        assert!(!knowledge_told(folder).contains("n: speed") && known_of(folder, "oil").is_empty());
        for wrong in ["../README.md", "/etc/passwd", "a/../../b", "", ".hidden.md", "C:\\x.md"] {
            assert!(knowledge_file(folder, wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn chats_are_listed_read_and_deleted_with_what_was_made_in_them() {
        let folder = Folder::new("llm chats");
        let folder = folder.0.as_path();
        prepare(folder).unwrap();
        let id = new_id(folder);
        assert!(is_id(&id), "{id}");
        let kept = Kept { entries: vec![Entry::note("Hello")], history: None };
        let head = Head { id: id.clone(), title: "First".into(), changed: 5 };
        save(folder, &head, &kept).unwrap();
        assert_ne!(new_id(folder), id);
        let other = Head { id: "other".into(), title: "Second".into(), changed: 9 };
        save(folder, &other, &kept).unwrap();
        assert_eq!(chats(folder), [other, head.clone()]);
        assert_eq!(load(folder, &id).unwrap().0, head);
        std::fs::create_dir_all(folder.join("scratch").join(&id)).unwrap();
        delete(folder, &id).unwrap();
        assert!(!folder.join("scratch").join(&id).exists() && load(folder, &id).is_err());
        assert!(delete(folder, "../chats").is_err());
        assert_eq!(chats(folder).len(), 1);
    }
}
