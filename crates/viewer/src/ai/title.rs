//! What a chat is called in the list of them. At first that is how the user's first message begins.
//! Once that is answered the model is asked for a name that says what the chat is about, which the
//! user does not see: [`llm::Agent::aside`]. If none comes, the chat stays called as it was. What the
//! user calls a chat stays, whatever the model finds.

use llm::Reply;

/// What the model is asked. It stays in its history, so that it is short, and says that it is over.
pub const QUESTION: &str = "[This is from the viewer, and not from the user.]

Give this chat a name, by which the user finds it again in a list of chats. For this once reply with \
nothing but the name, and call no tool: one line of three to six words, without quotes and without a \
full stop at its end.

Name what the user asked about, in the words that they would use for it, and not how you answered: \
the signal, the file or the script, called as they are, and what they want with it. A chat that \
begins with \"Where does the oil pressure drop below 2 bar?\" is called Oil pressure below 2 bar, one \
with \"Zeig mir die Bremsungen auf der Karte\" is called Bremsungen auf der Karte, and one with \"hi \
there\" is called Greeting. If they asked for something that you cannot do, it is called by that all \
the same. Leave out words that fit any chat, such as \"question\" or \"analysis\". The name is in the \
language of the user's messages.

After this the chat goes on as before.";

/// How often the model is asked while a chat is open. Where it finds no name, a server at home may
/// have to read the chat again.
pub const TRIES: u32 = 2;

/// What is longer than this, in characters, is no name but an answer.
const MOST: usize = 80;

/// How the user's first message begins: what a chat is called until there is something better.
pub fn first_line(text: &str) -> Option<String> {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty())?;
    Some(line.chars().take(MOST).collect())
}

/// The name in what a model replied, if there is one in it.
pub fn of(reply: &Reply) -> Option<String> {
    if !reply.calls.is_empty() {
        return None;
    }
    // Some servers leave in the text what the model thought.
    let text = reply.text.rsplit("</think>").next()?;
    // Not "Here is a name for it:".
    let line = text.lines().map(str::trim).find(|l| !l.is_empty() && !l.ends_with(':'))?;
    let line = line.trim_start_matches('#').trim_start();
    let mut name = match line.split_once(':') {
        Some((label, name)) if is_label(label) => name.trim_start_matches('*').trim(),
        _ => line,
    };
    let quotes = [("**", "**"), ("\"", "\""), ("“", "”"), ("„", "“"), ("«", "»"), ("`", "`")];
    for (open, close) in quotes {
        let inner = name.strip_prefix(open).and_then(|n| n.strip_suffix(close));
        // Not where only its first and its last word are in quotes.
        if let Some(inner) = inner.filter(|n| !n.contains(open) && !n.contains(close)) {
            name = inner.trim();
        }
    }
    let name = one_line(name.strip_suffix('.').filter(|n| !n.ends_with('.')).unwrap_or(name));
    let is = !name.is_empty() && !name.starts_with('<') && name.chars().count() <= MOST;
    is.then_some(name)
}

/// Whether this is what models write before a name, though they are told not to.
fn is_label(before: &str) -> bool {
    let before = before.trim_matches('*').to_lowercase();
    matches!(before.as_str(), "title" | "titel" | "name" | "chat name" | "chat title")
}

/// A name as it is kept, whoever wrote it: one line, with no room around it.
pub fn one_line(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use llm::{Call, Stop, Usage};
    use serde_json::json;

    fn reply(text: &str) -> Reply {
        Reply {
            message: json!({}),
            text: text.to_owned(),
            thinking: String::new(),
            calls: Vec::new(),
            stop: Stop::Done,
            usage: Usage::default(),
        }
    }

    #[test]
    fn a_name_is_taken_from_whatever_is_around_it() {
        for (text, name) in [
            ("Oil pressure below 2 bar", Some("Oil pressure below 2 bar")),
            ("  \n\"Oil pressure below 2 bar.\"\n", Some("Oil pressure below 2 bar")),
            ("**Title:** Oil pressure", Some("Oil pressure")),
            ("Titel: „Öldruck unter 2 bar“", Some("Öldruck unter 2 bar")),
            ("# Oil pressure\n\nIt drops at 3 s.", Some("Oil pressure")),
            ("Here is a name for it:\n\nOil   pressure", Some("Oil pressure")),
            ("<think>\nIt is about oil.\n</think>\n\nOil pressure", Some("Oil pressure")),
            ("\"AccX\" against \"AccY\"", Some("\"AccX\" against \"AccY\"")),
            ("Speed: where it peaks", Some("Speed: where it peaks")),
            ("What comes after...", Some("What comes after...")),
            ("", None),
            ("\"\"", None),
            ("<tool_call>find_series</tool_call>", None),
        ] {
            assert_eq!(of(&reply(text)).as_deref(), name, "{text}");
        }
        assert_eq!(of(&reply(&"It drops below 2 bar at 3 s. ".repeat(4))), None, "an answer");
        let call = Call { id: "1".into(), name: "find_series".into(), input: Ok(json!({})) };
        assert_eq!(of(&Reply { calls: vec![call], ..reply("Oil pressure") }), None);
    }
}
