//! A server that answers with what it was given to, for tests: it speaks both APIs, and keeps what
//! it was asked.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};

use crate::{Api, Connection};

/// An answer to one request.
#[derive(Clone, Debug)]
pub struct Answer {
    pub status: u16,
    pub kind: &'static str,
    /// Sent one after the other, with `pause` between them.
    pub pieces: Vec<String>,
    pub pause: Duration,
}

impl Answer {
    /// An error, as both APIs say one.
    pub fn error(status: u16, message: &str) -> Answer {
        let body = json!({"type": "error", "error": {"type": "error", "message": message}});
        Answer::whole(status, &body)
    }

    pub fn whole(status: u16, body: &Value) -> Answer {
        let pieces = vec![body.to_string()];
        Answer { status, kind: "application/json", pieces, pause: Duration::ZERO }
    }

    pub fn events(events: impl IntoIterator<Item = Value>) -> Answer {
        let pieces = events.into_iter().map(|e| format!("data: {e}\n\n")).collect();
        Answer { status: 200, kind: "text/event-stream", pieces, pause: Duration::ZERO }
    }

    /// A stream as a server sent it.
    pub fn recorded(text: &str) -> Answer {
        let pieces = text.split_inclusive("\n\n").map(str::to_owned).collect();
        Answer { status: 200, kind: "text/event-stream", pieces, pause: Duration::ZERO }
    }

    #[must_use]
    pub fn slowly(self, pause: Duration) -> Answer {
        Answer { pause, ..self }
    }

    /// A model that says this and calls these tools, each by its name and with this input.
    pub fn reply(api: Api, text: &str, calls: &[(&str, Value)]) -> Answer {
        // Another id each time: they name one call of a chat.
        static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let id = || {
            let n = CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            format!("call_{n}")
        };
        match api {
            Api::OpenAi => {
                let delta = |delta: Value, why: Value| json!({"choices": [{"index": 0, "delta": delta, "finish_reason": why}]});
                let mut events =
                    vec![delta(json!({"role": "assistant", "content": ""}), json!(null))];
                // In two pieces, as it would come.
                let half = text.char_indices().nth(text.chars().count() / 2).map_or(0, |(i, _)| i);
                for piece in [&text[..half], &text[half..]] {
                    events.push(delta(json!({"content": piece}), json!(null)));
                }
                for (i, (name, input)) in calls.iter().enumerate() {
                    let call = json!({"index": i, "id": id(), "type": "function",
                        "function": {"name": name, "arguments": input.to_string()}});
                    events.push(delta(json!({"tool_calls": [call]}), json!(null)));
                }
                let why = if calls.is_empty() { "stop" } else { "tool_calls" };
                events.push(delta(json!({}), json!(why)));
                let usage = json!({"prompt_tokens": 100, "completion_tokens": 10});
                events.push(json!({"choices": [], "usage": usage}));
                Answer::events(events)
            }
            Api::Anthropic => {
                let mut events = vec![json!({"type": "message_start", "message": {
                    "usage": {"input_tokens": 100, "output_tokens": 0}}})];
                let mut blocks = Vec::new();
                if !text.is_empty() {
                    let delta = json!({"type": "text_delta", "text": text});
                    blocks.push((json!({"type": "text", "text": ""}), delta));
                }
                for (name, input) in calls {
                    let begin = json!({"type": "tool_use", "id": id(), "name": name, "input": {}});
                    let input = input.to_string();
                    blocks
                        .push((begin, json!({"type": "input_json_delta", "partial_json": input})));
                }
                for (i, (begin, delta)) in blocks.into_iter().enumerate() {
                    events.push(json!({
                        "type": "content_block_start", "index": i, "content_block": begin,
                    }));
                    events.push(json!({"type": "content_block_delta", "index": i, "delta": delta}));
                    events.push(json!({"type": "content_block_stop", "index": i}));
                }
                let why = if calls.is_empty() { "end_turn" } else { "tool_use" };
                events.push(json!({"type": "message_delta", "delta": {"stop_reason": why},
                    "usage": {"output_tokens": 10}}));
                events.push(json!({"type": "message_stop"}));
                Answer::events(events)
            }
        }
    }
}

/// A request as it came.
#[derive(Clone, Debug)]
pub struct Asked {
    pub method: String,
    pub path: String,
    /// Their names in small letters.
    pub headers: Vec<(String, String)>,
    pub body: Value,
}

impl Asked {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
}

impl Asked {
    /// Whether the last that is said has this in it, which is as it would be in JSON.
    fn ends_with(&self, text: &str) -> bool {
        let last = self.body["messages"].as_array().and_then(|all| all.last());
        last.is_some_and(|last| last.to_string().contains(text))
    }
}

/// What is said to requests that end with a message with this in it, and those that came.
struct Aside {
    of: String,
    answer: Answer,
    asked: Vec<Asked>,
}

#[derive(Default)]
struct Told {
    answers: VecDeque<Answer>,
    asked: Vec<Asked>,
    asides: Vec<Aside>,
    models: Option<Answer>,
}

/// The server. It is there until the program ends, on a port of its own.
pub struct Fake {
    port: u16,
    told: Arc<Mutex<Told>>,
}

impl Fake {
    pub fn new() -> std::io::Result<Fake> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let told = Arc::new(Mutex::new(Told::default()));
        let of = told.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let told = of.clone();
                std::thread::spawn(move || drop(serve(stream, &told)));
            }
        });
        Ok(Fake { port, told })
    }

    pub fn connection(&self, api: Api) -> Connection {
        let address = format!("http://127.0.0.1:{}", self.port);
        Connection { api, address, key: Some("key".to_owned()) }
    }

    /// What it says to the next request for a reply, after what it was given before.
    pub fn answers(&self, answers: impl IntoIterator<Item = Answer>) {
        self.told.lock().unwrap().answers.extend(answers);
    }

    /// What it says to every request whose last message has this in it. Such requests come beside
    /// the others, nobody knows when: they take none of the answers that those have, and are not
    /// among them either, but are told by [`Fake::asked_aside`].
    pub fn aside(&self, of: &str, answer: Answer) {
        let mut told = self.told.lock().unwrap();
        match told.asides.iter_mut().find(|aside| aside.of == of) {
            Some(aside) => aside.answer = answer,
            None => told.asides.push(Aside { of: of.to_owned(), answer, asked: Vec::new() }),
        }
    }

    /// The requests since the last time that [`Fake::aside`] has the answers to.
    pub fn asked_aside(&self) -> Vec<Asked> {
        let mut told = self.told.lock().unwrap();
        told.asides.iter_mut().flat_map(|aside| std::mem::take(&mut aside.asked)).collect()
    }

    /// What it says when it is asked for its models. Without this it has one, called `fake`.
    pub fn models(&self, answer: Answer) {
        self.told.lock().unwrap().models = Some(answer);
    }

    /// The requests for a reply since the last time.
    pub fn asked(&self) -> Vec<Asked> {
        std::mem::take(&mut self.told.lock().unwrap().asked)
    }
}

fn serve(stream: TcpStream, told: &Mutex<Told>) -> std::io::Result<()> {
    let mut from = BufReader::new(stream.try_clone()?);
    let mut to = stream;
    let mut line = String::new();
    from.read_line(&mut line)?;
    let mut words = line.split_whitespace().map(str::to_owned);
    let (method, path) = (words.next().unwrap_or_default(), words.next().unwrap_or_default());
    let mut headers = Vec::new();
    loop {
        line.clear();
        if from.read_line(&mut line)? == 0 || line.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
        }
    }
    let length = headers.iter().find(|(name, _)| name == "content-length");
    let length = length.and_then(|(_, n)| n.parse().ok()).unwrap_or(0);
    let mut body = vec![0; length];
    from.read_exact(&mut body)?;
    let body = serde_json::from_slice(&body).unwrap_or_default();
    let answer = {
        let mut told = told.lock().unwrap();
        if method == "GET" {
            let models = json!({"data": [{"id": "fake", "max_model_len": 100_000}]});
            told.models.clone().unwrap_or_else(|| Answer::whole(200, &models))
        } else {
            let asked = Asked { method, path, headers, body };
            let aside = told.asides.iter_mut().find(|a| asked.ends_with(&a.of));
            if let Some(aside) = aside {
                aside.asked.push(asked);
                aside.answer.clone()
            } else {
                told.asked.push(asked);
                let none = || Answer::error(500, "the test has no answer to this");
                told.answers.pop_front().unwrap_or_else(none)
            }
        }
    };
    write!(
        to,
        "HTTP/1.1 {} Answer\r\ncontent-type: {}\r\nconnection: close\r\n\r\n",
        answer.status, answer.kind
    )?;
    for piece in &answer.pieces {
        to.write_all(piece.as_bytes())?;
        to.flush()?;
        std::thread::sleep(answer.pause);
    }
    Ok(())
}
