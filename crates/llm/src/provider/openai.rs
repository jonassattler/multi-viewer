//! OpenAI's chat completions, as other servers have them too.

use serde_json::{json, Value};

use super::{input_of, Call, Delta, Error, Model, Reply, Stop, Usage};
use crate::history::History;

/// What not every server takes, and what one says of it that does not.
pub const OPTIONAL: &[(&str, &[&str])] = &[
    ("usage", &["stream_options", "include_usage"]),
    ("reasoning", &["reasoning_content", "reasoning"]),
    super::PICTURES,
];

/// Where servers have what a model thinks: there is no one name for it.
const THOUGHTS: [&str; 2] = ["reasoning_content", "reasoning"];

pub fn request(model: &Model, history: &History, sends: &dyn Fn(&'static str) -> bool) -> Value {
    let mut messages = Vec::with_capacity(history.messages().len() + 1);
    if !history.system().is_empty() {
        messages.push(json!({"role": "system", "content": history.system()}));
    }
    messages.extend(history.messages().iter().cloned());
    if !sends("reasoning") {
        for message in messages.iter_mut().filter_map(Value::as_object_mut) {
            THOUGHTS.iter().for_each(|key| drop(message.remove(*key)));
        }
    }
    if !sends(super::PICTURES.0) {
        messages.iter_mut().for_each(super::without_pictures);
    }
    let mut out = json!({"model": model.id, "stream": true, "messages": messages});
    if !history.tools().is_empty() {
        out["tools"] = json!(history.tools());
    }
    if sends("usage") {
        out["stream_options"] = json!({"include_usage": true});
    }
    out
}

#[derive(Default)]
struct Calling {
    id: String,
    name: String,
    input: String,
}

#[derive(Default)]
pub struct Reading {
    text: String,
    refusal: String,
    /// What it thinks, and what the server calls that.
    thinking: String,
    thoughts: Option<&'static str>,
    calls: Vec<(u64, Calling)>,
    stop: Option<Stop>,
    usage: Usage,
}

impl Reading {
    pub fn take(&mut self, said: &Value, on: &mut dyn FnMut(Delta)) {
        if let Some(usage) = said.get("usage").filter(|u| u.is_object()) {
            let of = |at: &str| usage.pointer(at).and_then(Value::as_u64).unwrap_or_default();
            self.usage = Usage {
                read: of("/prompt_tokens"),
                cached: of("/prompt_tokens_details/cached_tokens"),
                written: of("/completion_tokens"),
            };
        }
        // The last event may have only that.
        let choice = &said["choices"][0];
        let delta = &choice["delta"];
        if let Some(piece) = delta["content"].as_str().filter(|p| !p.is_empty()) {
            self.text.push_str(piece);
            on(Delta::Text(piece.to_owned()));
        }
        if let Some(piece) = delta["refusal"].as_str() {
            self.refusal.push_str(piece);
        }
        for key in THOUGHTS {
            if let Some(piece) = delta[key].as_str().filter(|p| !p.is_empty()) {
                // Some say it under both names.
                if *self.thoughts.get_or_insert(key) == key {
                    self.thinking.push_str(piece);
                    on(Delta::Thinking(piece.to_owned()));
                }
            }
        }
        for (i, piece) in delta["tool_calls"].as_array().into_iter().flatten().enumerate() {
            // Without a number each is whole, and one after the other.
            let id = piece["id"].as_str().filter(|id| !id.is_empty());
            let at = piece["index"].as_u64().unwrap_or_else(|| {
                let another = id.is_some_and(|id| self.calls.iter().all(|(_, c)| c.id != id));
                let next = self.calls.len() as u64;
                if another {
                    next
                } else {
                    next.saturating_sub(1).max(i as u64)
                }
            });
            let place = self.calls.iter().position(|(n, _)| *n == at).unwrap_or_else(|| {
                self.calls.push((at, Calling::default()));
                self.calls.len() - 1
            });
            let call = &mut self.calls[place].1;
            if let Some(id) = id {
                id.clone_into(&mut call.id);
            }
            if let Some(name) = piece["function"]["name"].as_str().filter(|n| !n.is_empty()) {
                if call.name.is_empty() {
                    on(Delta::Call(name.to_owned()));
                    name.clone_into(&mut call.name);
                }
            }
            match &piece["function"]["arguments"] {
                Value::String(text) => {
                    call.input.push_str(text);
                    on(Delta::CallInput(text.len()));
                }
                // Some have them as they are, and not as a text.
                whole @ Value::Object(_) => call.input = whole.to_string(),
                _ => {}
            }
        }
        if let Some(why) = choice["finish_reason"].as_str() {
            self.stop = Some(match why {
                "tool_calls" | "function_call" => Stop::Tools,
                "length" => Stop::Length,
                "content_filter" => Stop::Refused(String::new()),
                _ => Stop::Done,
            });
        }
    }

    pub fn done(mut self) -> Result<Reply, Error> {
        let Some(mut stop) = self.stop else {
            return Err(Error::Broken("it ended in the midst of the reply".to_owned()));
        };
        if !self.refusal.is_empty() {
            stop = Stop::Refused(self.refusal.clone());
        }
        self.calls.sort_by_key(|(at, _)| *at);
        let mut message = json!({"role": "assistant", "content": self.text});
        let (mut calls, mut as_said) = (Vec::new(), Vec::new());
        for (n, (_, call)) in self.calls.into_iter().enumerate() {
            // Its result has to name it.
            let id = if call.id.is_empty() { format!("call_{n}") } else { call.id };
            let input = input_of(&call.input);
            // To the letter, as all that a model said. What cannot be read is not sent back as it
            // is: servers read it as well.
            let written = match &input {
                Ok(_) if serde_json::from_str::<Value>(&call.input).is_ok() => call.input,
                Ok(input) => input.to_string(),
                Err(written) => json!({"unreadable": written}).to_string(),
            };
            as_said.push(json!({"id": id, "type": "function", "function": {
                "name": call.name, "arguments": written,
            }}));
            calls.push(Call { id, name: call.name, input });
        }
        if !calls.is_empty() {
            message["tool_calls"] = Value::Array(as_said);
            // Not every server says so when it is that.
            if stop == Stop::Done {
                stop = Stop::Tools;
            }
        }
        if let Some(key) = self.thoughts {
            message[key] = json!(self.thinking);
        }
        let (text, thinking) = (self.text, self.thinking);
        Ok(Reply { message, text, thinking, calls, stop, usage: self.usage })
    }
}
