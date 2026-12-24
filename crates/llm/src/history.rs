//! What was said in a chat, in the form its API has for it.
//!
//! Only ever added to. The newest models of Anthropic refuse a history in which something from
//! before was changed, or in which one of their thoughts is missing, and every server has to read
//! again whatever comes after a change. So what a model said is kept as it came, thoughts that are
//! empty among it, and what is new, as what is open in the viewer now, goes to the end.

use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::provider::{Api, Reply};

/// What is told to a model: a text, or a picture.
#[derive(Clone, PartialEq)]
pub enum Part {
    Text(String),
    /// The bytes of a PNG.
    Image(Vec<u8>),
}

impl std::fmt::Debug for Part {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Part::Text(text) => f.debug_tuple("Text").field(text).finish(),
            Part::Image(png) => write!(f, "Image({} bytes)", png.len()),
        }
    }
}

/// A tool a model can call: its name, when to call it, and the JSON schema of what it takes.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub input: Value,
}

/// What a tool returned.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolResult {
    /// The call it answers.
    pub id: String,
    pub parts: Vec<Part>,
    pub failed: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct History {
    api: Api,
    system: String,
    /// As they are sent. With `system` they stay as they are for as long as there is this history.
    tools: Vec<Value>,
    messages: Vec<Value>,
}

impl History {
    pub fn new(api: Api, system: impl Into<String>, tools: &[ToolSpec]) -> History {
        let tool = |t: &ToolSpec| match api {
            Api::Anthropic => json!({
                "name": t.name, "description": t.description, "input_schema": t.input,
            }),
            Api::OpenAi => json!({"type": "function", "function": {
                "name": t.name, "description": t.description, "parameters": t.input,
            }}),
        };
        let tools = tools.iter().map(tool).collect();
        History { api, system: system.into(), tools, messages: Vec::new() }
    }

    pub fn api(&self) -> Api {
        self.api
    }

    pub fn system(&self) -> &str {
        &self.system
    }

    pub fn tools(&self) -> &[Value] {
        &self.tools
    }

    pub fn messages(&self) -> &[Value] {
        &self.messages
    }

    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
    }

    fn part(&self, part: &Part) -> Value {
        let coded = |png: &[u8]| base64::engine::general_purpose::STANDARD.encode(png);
        match (part, self.api) {
            // An empty text is refused.
            (Part::Text(text), _) if text.trim().is_empty() => {
                json!({"type": "text", "text": "(nothing)"})
            }
            (Part::Text(text), _) => json!({"type": "text", "text": text}),
            (Part::Image(png), Api::Anthropic) => json!({"type": "image", "source": {
                "type": "base64", "media_type": "image/png", "data": coded(png),
            }}),
            (Part::Image(png), Api::OpenAi) => json!({"type": "image_url", "image_url": {
                "url": format!("data:image/png;base64,{}", coded(png)),
            }}),
        }
    }

    /// What a person says.
    pub fn say(&mut self, parts: &[Part]) {
        let content = match (parts, self.api) {
            // Some servers know no other content than a text.
            ([Part::Text(text)], Api::OpenAi) if !text.trim().is_empty() => json!(text),
            _ => parts.iter().map(|p| self.part(p)).collect(),
        };
        self.messages.push(json!({"role": "user", "content": content}));
    }

    /// What the model replied, as it came.
    pub fn reply(&mut self, reply: &Reply) {
        self.messages.push(reply.message.clone());
    }

    /// What of a reply had come when it was stopped: only its text. Its thoughts are not whole, and
    /// neither are its calls.
    pub fn cut_short(&mut self, text: &str) {
        let text = text.trim_end();
        if !text.is_empty() {
            let content = match self.api {
                Api::Anthropic => json!([{"type": "text", "text": text}]),
                Api::OpenAi => json!(text),
            };
            self.messages.push(json!({"role": "assistant", "content": content}));
        }
    }

    /// What the tools returned that the last reply called: all of them at once.
    pub fn returned(&mut self, results: &[ToolResult]) {
        match self.api {
            Api::Anthropic => {
                let block = |r: &ToolResult| {
                    let content: Vec<Value> = r.parts.iter().map(|p| self.part(p)).collect();
                    let mut block = json!({
                        "type": "tool_result", "tool_use_id": r.id, "content": content,
                    });
                    if r.failed {
                        block["is_error"] = json!(true);
                    }
                    block
                };
                let blocks: Vec<Value> = results.iter().map(block).collect();
                self.messages.push(json!({"role": "user", "content": blocks}));
            }
            Api::OpenAi => {
                // Only a person can show a picture there: they follow all of the results.
                let mut pictures = Vec::new();
                for r in results {
                    let mut text = String::new();
                    if r.failed {
                        text.push_str("Error: ");
                    }
                    for part in &r.parts {
                        match part {
                            Part::Text(t) => {
                                if !matches!(text.as_str(), "" | "Error: ") {
                                    text.push('\n');
                                }
                                text.push_str(t);
                            }
                            Part::Image(_) => pictures.push(self.part(part)),
                        }
                    }
                    if text.is_empty() {
                        text.push_str("(nothing)");
                    }
                    self.messages
                        .push(json!({"role": "tool", "tool_call_id": r.id, "content": text}));
                }
                if !pictures.is_empty() {
                    let says = "The pictures that the tools returned, in their order:";
                    pictures.insert(0, json!({"type": "text", "text": says}));
                    self.messages.push(json!({"role": "user", "content": pictures}));
                }
            }
        }
    }

    /// The same model instructions and tools, with nothing said yet.
    pub fn afresh(&self) -> History {
        History { messages: Vec::new(), ..self.clone() }
    }

    /// The calls of the last message that nothing was returned for: a chat that ended in the midst
    /// of them cannot go on without.
    pub fn unanswered(&self) -> Vec<String> {
        let Some(last) = self.messages.last().filter(|m| m["role"] == "assistant") else {
            return Vec::new();
        };
        let ids = |list: &Value, of: &dyn Fn(&Value) -> bool| {
            let all = list.as_array().into_iter().flatten().filter(|v| of(v));
            all.filter_map(|v| v["id"].as_str().map(str::to_owned)).collect()
        };
        match self.api {
            Api::Anthropic => ids(&last["content"], &|block| block["type"] == "tool_use"),
            Api::OpenAi => ids(&last["tool_calls"], &|_| true),
        }
    }

    /// All that was said as a text of at most `most` characters, for a summary. What is long is cut
    /// in the middle, and what is oldest is left out first.
    pub fn transcript(&self, most: usize) -> String {
        const EACH: usize = 4_000;
        let cut = |text: &str| {
            let count = text.chars().count();
            if count <= EACH {
                return text.to_owned();
            }
            let head: String = text.chars().take(EACH / 2).collect();
            let tail: String = text.chars().skip(count - EACH / 2).collect();
            format!("{head} […] {tail}")
        };
        let mut lines: Vec<String> = Vec::new();
        for m in &self.messages {
            let who = match m["role"].as_str() {
                Some("assistant") => "Assistant",
                Some("tool") => "Tool returned",
                _ => "User",
            };
            let mut add = |who: &str, text: &str| {
                if !text.trim().is_empty() {
                    lines.push(format!("{who}: {}", cut(text.trim())));
                }
            };
            if let Some(text) = m["content"].as_str() {
                add(who, text);
            }
            for block in m["content"].as_array().into_iter().flatten() {
                match block["type"].as_str() {
                    Some("text") => add(who, block["text"].as_str().unwrap_or_default()),
                    Some("tool_use") => {
                        let name = block["name"].as_str().unwrap_or_default();
                        add("Assistant called", &format!("{name} {}", block["input"]));
                    }
                    Some("tool_result") => {
                        let parts = block["content"].as_array().into_iter().flatten();
                        let texts: Vec<&str> = parts.filter_map(|p| p["text"].as_str()).collect();
                        add("Tool returned", &texts.join("\n"));
                    }
                    Some("image" | "image_url") => add(who, "(a picture)"),
                    _ => {}
                }
            }
            for call in m["tool_calls"].as_array().into_iter().flatten() {
                let of = &call["function"];
                let text = |key: &str| of[key].as_str().unwrap_or_default();
                add("Assistant called", &format!("{} {}", text("name"), text("arguments")));
            }
        }
        let mut room = most;
        let mut kept = Vec::new();
        for line in lines.iter().rev() {
            let long = line.chars().count() + 1;
            if long > room {
                kept.push("[what came before is left out]".to_owned());
                break;
            }
            room -= long;
            kept.push(line.clone());
        }
        kept.reverse();
        kept.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool() -> ToolSpec {
        ToolSpec {
            name: "look".into(),
            description: "Looks".into(),
            input: json!({"type": "object", "properties": {}}),
        }
    }

    fn result(id: &str, parts: Vec<Part>, failed: bool) -> ToolResult {
        ToolResult { id: id.into(), parts, failed }
    }

    #[test]
    fn results_are_one_message_of_anthropic_and_one_each_of_openai() {
        let results = [
            result("a", vec![Part::Text("1".into()), Part::Image(vec![1, 2, 3])], false),
            result("b", vec![Part::Text("no".into())], true),
        ];
        let mut h = History::new(Api::Anthropic, "s", &[tool()]);
        h.returned(&results);
        assert_eq!(h.messages().len(), 1);
        let content = &h.messages()[0]["content"];
        assert_eq!(content[0]["tool_use_id"], "a");
        assert_eq!(content[0]["content"][1]["source"]["data"], "AQID");
        assert!(content[0].get("is_error").is_none());
        assert_eq!(content[1]["is_error"], true);
        assert_eq!(h.tools()[0]["input_schema"]["type"], "object");

        let mut h = History::new(Api::OpenAi, "s", &[tool()]);
        h.returned(&results);
        let roles: Vec<&str> = h.messages().iter().map(|m| m["role"].as_str().unwrap()).collect();
        assert_eq!(roles, ["tool", "tool", "user"]);
        assert_eq!(h.messages()[1]["content"], "Error: no");
        let url = &h.messages()[2]["content"][1]["image_url"]["url"];
        assert_eq!(url, "data:image/png;base64,AQID");
        assert_eq!(h.tools()[0]["function"]["name"], "look");
    }

    #[test]
    fn a_transcript_leaves_out_what_is_oldest() {
        for api in [Api::Anthropic, Api::OpenAi] {
            let mut h = History::new(api, "", &[]);
            h.say(&[Part::Text("first".into())]);
            h.cut_short("second ");
            h.returned(&[result("a", vec![Part::Text("x".repeat(9_000))], false)]);
            let whole = h.transcript(100_000);
            assert!(whole.starts_with("User: first\nAssistant: second\nTool returned: xxx"));
            assert!(whole.contains(" […] ") && whole.len() < 4_200);
            let short = h.transcript(4_030);
            assert!(short.starts_with("[what came before is left out]\nTool"), "{}", &short[..60]);
        }
    }

    #[test]
    fn a_history_is_the_same_after_it_was_saved() {
        let mut h = History::new(Api::Anthropic, "s", &[tool()]);
        h.say(&[Part::Text("a".into()), Part::Image(vec![1])]);
        let text = serde_json::to_string(&h).unwrap();
        assert_eq!(serde_json::from_str::<History>(&text).unwrap(), h);
    }
}
