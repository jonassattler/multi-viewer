//! Anthropic's Messages.

use serde_json::{json, Value};

use super::{input_of, Call, Delta, Error, Model, Reply, Stop, Usage};
use crate::history::History;

pub const VERSION: &str = "2026-10-21";

/// What not every model or server takes, and what one says of it that does not.
pub const OPTIONAL: &[(&str, &[&str])] = &[
    ("thinking", &["thinking", "adaptive"]),
    ("effort", &["output_config", "effort"]),
    ("cache", &["cache_control"]),
    ("output", &["max_tokens"]),
    super::PICTURES,
];

/// The longest reply: thoughts count as well.
const MOST: u64 = 32_000;
/// The same for a server that says that is too much.
const FEW: u64 = 4_096;

pub fn request(model: &Model, history: &History, sends: &dyn Fn(&'static str) -> bool) -> Value {
    let most = if sends("output") { MOST } else { FEW };
    // A small model may take less than that altogether.
    let most = model.context.map_or(most, |all| most.min((all / 4).max(1_024)));
    let mut out = json!({
        "model": model.id,
        "max_tokens": model.output.map_or(most, |can| most.min(can)),
        "stream": true,
        "messages": history.messages(),
    });
    if !sends(super::PICTURES.0) {
        super::without_pictures(&mut out["messages"]);
    }
    if !history.system().is_empty() {
        out["system"] = json!(history.system());
    }
    if !history.tools().is_empty() {
        out["tools"] = json!(history.tools());
    }
    if sends("cache") {
        out["cache_control"] = json!({"type": "ephemeral"});
    }
    if sends("thinking") {
        out["thinking"] = json!({"type": "adaptive", "display": "summarized"});
    }
    if sends("effort") {
        out["output_config"] = json!({"effort": "high"});
    }
    out
}

/// A block as it was begun, and what of it comes in pieces of JSON.
#[derive(Default)]
struct Block {
    said: Value,
    input: String,
}

#[derive(Default)]
pub struct Reading {
    blocks: Vec<Block>,
    stop: Option<Stop>,
    usage: Usage,
}

impl Reading {
    pub fn take(&mut self, said: &Value, on: &mut dyn FnMut(Delta)) {
        match said["type"].as_str().unwrap_or_default() {
            "message_start" => self.used(&said["message"]["usage"]),
            "content_block_start" => {
                let block = said["content_block"].clone();
                match block["type"].as_str() {
                    Some("tool_use") => {
                        on(Delta::Call(block["name"].as_str().unwrap_or_default().to_owned()));
                    }
                    Some("text") => tell(&block["text"], Delta::Text, on),
                    Some("thinking") => tell(&block["thinking"], Delta::Thinking, on),
                    _ => {}
                }
                let at = said["index"].as_u64().unwrap_or(self.blocks.len() as u64) as usize;
                // One that says a number far off is not believed.
                if at < self.blocks.len() + 64 {
                    self.blocks.resize_with(self.blocks.len().max(at + 1), Block::default);
                    self.blocks[at].said = block;
                }
            }
            "content_block_delta" => {
                let at = said["index"].as_u64().unwrap_or_default() as usize;
                let Some(block) = self.blocks.get_mut(at) else { return };
                let delta = &said["delta"];
                match delta["type"].as_str().unwrap_or_default() {
                    "text_delta" => {
                        append(&mut block.said, "text", &delta["text"]);
                        tell(&delta["text"], Delta::Text, on);
                    }
                    "thinking_delta" => {
                        append(&mut block.said, "thinking", &delta["thinking"]);
                        tell(&delta["thinking"], Delta::Thinking, on);
                    }
                    "signature_delta" => append(&mut block.said, "signature", &delta["signature"]),
                    "input_json_delta" => {
                        let piece = delta["partial_json"].as_str().unwrap_or_default();
                        block.input.push_str(piece);
                        on(Delta::CallInput(piece.len()));
                    }
                    _ => {}
                }
            }
            "message_delta" => {
                self.used(&said["usage"]);
                let delta = &said["delta"];
                self.stop = Some(match delta["stop_reason"].as_str().unwrap_or("end_turn") {
                    "tool_use" => Stop::Tools,
                    "max_tokens" | "model_context_window_exceeded" => Stop::Length,
                    "pause_turn" => Stop::Paused,
                    "schema_enforcement_failed" => Stop::Unfit,
                    "refusal" => {
                        let details = &delta["stop_details"];
                        let why = details["explanation"].as_str().or(details["category"].as_str());
                        Stop::Refused(why.unwrap_or_default().to_owned())
                    }
                    _ => Stop::Done,
                });
            }
            _ => {}
        }
    }

    /// The last that is said of it is what counts, except what the end leaves out.
    fn used(&mut self, usage: &Value) {
        let of = |key: &str| usage[key].as_u64().unwrap_or_default();
        let cached = of("cache_read_input_tokens");
        let new = of("input_tokens").saturating_add(of("cache_creation_input_tokens"));
        let read = new.saturating_add(cached);
        if read > 0 {
            self.usage.read = read;
            self.usage.cached = cached;
        }
        self.usage.written = self.usage.written.max(of("output_tokens"));
    }

    pub fn done(self) -> Result<Reply, Error> {
        let Some(stop) = self.stop else {
            return Err(Error::Broken("it ended in the midst of the reply".to_owned()));
        };
        let (mut text, mut thinking) = (String::new(), String::new());
        let (mut calls, mut content) = (Vec::new(), Vec::new());
        for Block { mut said, input } in self.blocks {
            match said["type"].as_str() {
                Some("text") => {
                    let more = said["text"].as_str().unwrap_or_default();
                    // It must not be sent back empty.
                    if more.is_empty() {
                        continue;
                    }
                    text.push_str(more);
                }
                Some("thinking") => {
                    let more = said["thinking"].as_str().unwrap_or_default();
                    if !thinking.is_empty() && !more.is_empty() {
                        thinking.push_str("\n\n");
                    }
                    thinking.push_str(more);
                }
                Some("tool_use") => {
                    let read = match input.is_empty() && said["input"].is_object() {
                        true => Ok(said["input"].clone()),
                        false => input_of(&input),
                    };
                    said["input"] = match &read {
                        Ok(input) => input.clone(),
                        Err(written) => json!({"unreadable": written}),
                    };
                    let of = |key: &str| said[key].as_str().unwrap_or_default().to_owned();
                    calls.push(Call { id: of("id"), name: of("name"), input: read });
                }
                None => continue,
                _ => {}
            }
            content.push(said);
        }
        let message = json!({"role": "assistant", "content": content});
        Ok(Reply { message, text, thinking, calls, stop, usage: self.usage })
    }
}

fn append(block: &mut Value, key: &str, piece: &Value) {
    let Some(piece) = piece.as_str() else { return };
    match &mut block[key] {
        Value::String(text) => text.push_str(piece),
        other => *other = json!(piece),
    }
}

fn tell(piece: &Value, of: fn(String) -> Delta, on: &mut dyn FnMut(Delta)) {
    if let Some(piece) = piece.as_str().filter(|p| !p.is_empty()) {
        on(of(piece.to_owned()));
    }
}
