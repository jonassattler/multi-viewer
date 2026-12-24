//! A connection to where models run, over either API.

mod anthropic;
mod openai;

use std::collections::BTreeSet;
use std::io::BufReader;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ureq::http::Response;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::Body;

use crate::history::History;
use crate::sse;

/// The two kinds of API there are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Api {
    /// Chat completions, as OpenAI has them and most other servers too.
    #[default]
    OpenAi,
    /// Messages, as Anthropic has them.
    Anthropic,
}

impl Api {
    pub const ALL: [Api; 2] = [Api::OpenAi, Api::Anthropic];

    pub fn label(self) -> &'static str {
        match self {
            Api::OpenAi => "OpenAI-compatible",
            Api::Anthropic => "Anthropic",
        }
    }

    /// Where whoever made the API has it.
    pub fn usual_address(self) -> &'static str {
        match self {
            Api::OpenAi => "https://api.openai.com/v1",
            Api::Anthropic => "https://api.anthropic.com",
        }
    }
}

/// Where to connect to, and what with.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Connection {
    pub api: Api,
    /// As a person writes it: with `/v1` at its end or without.
    pub address: String,
    pub key: Option<String>,
}

impl std::fmt::Debug for Connection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // A key is never written anywhere by mistake.
        let key = self.key.as_ref().map(|_| "…");
        let mut out = f.debug_struct("Connection");
        out.field("api", &self.api).field("address", &self.address).field("key", &key).finish()
    }
}

impl Connection {
    /// The address without what stands in for something else in it, or what is wrong with it.
    fn base(&self) -> Result<String, Error> {
        let address = self.address.trim().trim_end_matches('/');
        let wrong = |why: &str| Err(Error::Address(why.to_owned()));
        let Some((scheme, rest)) = address.split_once("://") else {
            return wrong("It has to begin with http:// or https://");
        };
        if !matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https") {
            return wrong("It has to begin with http:// or https://");
        }
        if rest.is_empty() || rest.starts_with('/') || rest.contains(char::is_whitespace) {
            return wrong("It does not name a server");
        }
        if rest.split('/').next().is_some_and(|host| host.contains('@')) {
            return wrong("It must have no user name in it: a key goes into its own field");
        }
        // Whole addresses are copied from guides as well.
        let ends = ["/chat/completions", "/messages", "/models"];
        let base = ends.iter().find_map(|end| address.strip_suffix(end)).unwrap_or(address);
        Ok(match self.api {
            Api::Anthropic => base.strip_suffix("/v1").unwrap_or(base).to_owned(),
            Api::OpenAi if rest.contains('/') => base.to_owned(),
            Api::OpenAi => format!("{base}/v1"),
        })
    }

    /// Whether what is said can be read on its way: it is not encrypted, and goes to another machine.
    pub fn is_open(&self) -> bool {
        let address = self.address.trim().to_ascii_lowercase();
        address.starts_with("http://") && !self.is_here()
    }

    /// Whether the models run on this computer.
    pub fn is_here(&self) -> bool {
        let host = self.host();
        let parsed = host.trim_matches(['[', ']']).parse::<std::net::IpAddr>();
        host == "localhost"
            || host.ends_with(".localhost")
            || parsed.is_ok_and(|ip| ip.is_loopback())
    }

    /// The name of the server.
    pub fn host(&self) -> String {
        let address = self.address.trim();
        let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
        let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
        let bracket = host.rfind(']').unwrap_or(0);
        let end = host[bracket..].find(':').map_or(host.len(), |i| bracket + i);
        host[..end].to_ascii_lowercase()
    }
}

/// A model that a server has.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Model {
    pub id: String,
    /// What it is called, if that is not the same.
    pub name: String,
    /// How many tokens a chat can have, if the server says so.
    pub context: Option<u64>,
    /// How many of those a reply can have.
    pub output: Option<u64>,
    /// Whether it takes pictures, if the server says so.
    pub images: Option<bool>,
}

impl Model {
    pub fn called(id: impl Into<String>) -> Model {
        Model { id: id.into(), ..Model::default() }
    }

    pub fn label(&self) -> &str {
        if self.name.is_empty() {
            &self.id
        } else {
            &self.name
        }
    }
}

/// Why there is no reply.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("the address cannot be used: {0}")]
    Address(String),
    #[error("{0} cannot be reached: {1}")]
    Unreachable(String, String),
    /// The key, or that there is none.
    #[error("the server does not accept the API key{}", with(.0))]
    Key(String),
    #[error("the server answered with {status}{}", with(.message))]
    Refused { status: u16, message: String },
    /// More was said than the model can take.
    #[error("the chat is longer than the model can take{}", with(.0))]
    TooLong(String),
    /// Something came that is not an answer, or it ended in the midst.
    #[error("the answer of the server cannot be read: {0}")]
    Broken(String),
    #[error("it was stopped")]
    Stopped,
}

fn with(message: &str) -> String {
    if message.is_empty() {
        String::new()
    } else {
        format!(": {message}")
    }
}

impl Error {
    /// Whether it may be different the next time.
    pub fn passes(&self) -> bool {
        match self {
            Error::Unreachable(..) => true,
            Error::Refused { status, .. } => {
                matches!(status, 408 | 409 | 429 | 500 | 502 | 503 | 504 | 529)
            }
            _ => false,
        }
    }
}

/// What a model says, piece by piece.
#[derive(Clone, Debug, PartialEq)]
pub enum Delta {
    Text(String),
    /// What it thinks, or a summary of that.
    Thinking(String),
    /// It begins to write what this tool is to be called with.
    Call(String),
    /// How many more bytes it wrote of that.
    CallInput(usize),
}

/// A tool that the model wants called.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Call {
    pub id: String,
    pub name: String,
    /// What with. Where that is no JSON object: what it wrote instead.
    pub input: Result<Value, String>,
}

/// Why a model stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    /// It said all it wanted to.
    Done,
    /// It waits for the tools it called.
    Tools,
    /// The reply got as long as it may be.
    Length,
    /// It will not answer that, and why if it says so.
    Refused(String),
    /// The server took a break and wants to go on.
    Paused,
    /// What it wrote does not fit what the tools take. None of it counts.
    Unfit,
}

/// Tokens: all that were read, those among them the server had read before, and those written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Usage {
    pub read: u64,
    pub cached: u64,
    pub written: u64,
}

/// A whole reply.
#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    /// As the API has it, to be sent back unchanged.
    pub message: Value,
    pub text: String,
    pub thinking: String,
    pub calls: Vec<Call>,
    pub stop: Stop,
    pub usage: Usage,
}

/// Stops a reply from elsewhere.
#[derive(Clone, Debug, Default)]
pub struct Stopper(Arc<AtomicBool>);

impl Stopper {
    pub fn stop(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_stopped(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// What a request has that not every server takes. One that says so gets it no more.
#[derive(Debug, Default)]
struct Leaves(Mutex<BTreeSet<(String, &'static str)>>);

impl Leaves {
    fn has(&self, model: &str, field: &'static str) -> bool {
        let all = self.0.lock().unwrap_or_else(|e| e.into_inner());
        !all.contains(&(model.to_owned(), field))
    }

    fn leave(&self, model: &str, field: &'static str) {
        let mut all = self.0.lock().unwrap_or_else(|e| e.into_inner());
        all.insert((model.to_owned(), field));
    }
}

/// What is said of pictures by a server whose model only reads.
const PICTURES: (&str, &[&str]) = ("pictures", &["image", "vision", "multimodal", "mmproj"]);

/// What was said without the pictures in it, for a model that takes none: a chat with one could not
/// go on otherwise.
fn without_pictures(said: &mut Value) {
    match said {
        Value::Array(all) => all.iter_mut().for_each(without_pictures),
        Value::Object(of) => match of.get("type").and_then(Value::as_str) {
            Some("image" | "image_url") => {
                let text = "[A picture, which this model cannot be shown]";
                *said = serde_json::json!({"type": "text", "text": text});
            }
            // What a tool was called with is not looked into.
            Some("tool_use") => {}
            _ => {
                if let Some(content) = of.get_mut("content") {
                    without_pictures(content);
                }
            }
        },
        _ => {}
    }
}

/// A connection that is in use.
#[derive(Clone)]
pub struct Provider {
    connection: Connection,
    agent: ureq::Agent,
    leaves: Arc<Leaves>,
}

impl std::fmt::Debug for Provider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.connection.fmt(f)
    }
}

/// Nothing may come for this long: a large model on a small computer reads for minutes before it says
/// the first word, though most servers send something meanwhile.
const SILENCE: Duration = Duration::from_secs(15 * 60);

impl Provider {
    pub fn new(connection: Connection) -> Provider {
        // The other one there is has a licence that is not among those in packaging/about.toml, and
        // needs more to be built for Windows. What it has beyond this one no server insists on.
        #[allow(deprecated)]
        let crypto = Arc::new(rustls::crypto::ring::default_provider());
        let tls = TlsConfig::builder()
            .provider(TlsProvider::Rustls)
            .root_certs(RootCerts::PlatformVerifier)
            .unversioned_rustls_crypto_provider(crypto)
            .build();
        let config = ureq::Agent::config_builder()
            .tls_config(tls)
            .user_agent("multi-viewer")
            .http_status_as_error(false)
            // The key would go wherever it leads to.
            .max_redirects(0)
            .max_redirects_will_error(false)
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_recv_response(Some(SILENCE))
            .timeout_per_read(Some(SILENCE))
            .build();
        Provider { connection, agent: config.new_agent(), leaves: Arc::default() }
    }

    pub fn connection(&self) -> &Connection {
        &self.connection
    }

    pub fn api(&self) -> Api {
        self.connection.api
    }

    /// The models there are, as the server lists them.
    pub fn models(&self) -> Result<Vec<Model>, Error> {
        let base = self.connection.base()?;
        let url = match self.api() {
            Api::OpenAi => format!("{base}/models"),
            Api::Anthropic => format!("{base}/v1/models?limit=1000"),
        };
        let request = self
            .headers()
            .into_iter()
            .fold(self.agent.get(&url), |r, (name, value)| r.header(name, value));
        // Nobody waits for minutes here.
        let quick = Some(Duration::from_secs(30));
        let request = request.config().timeout_global(quick).build();
        let mut response = request.call().map_err(|e| self.unreachable(&e))?;
        if !response.status().is_success() {
            return Err(refusal(&mut response));
        }
        let body = response.body_mut().with_config().limit(32 << 20).read_to_string();
        let body = body.map_err(|e| Error::Broken(e.to_string()))?;
        let said: Value = serde_json::from_str(&body)
            .map_err(|_| Error::Broken("it is no list of models".to_owned()))?;
        // OpenAI's `data`; others have only the list, or call it `models`.
        let list = [&said["data"], &said["models"], &said].into_iter().find_map(Value::as_array);
        let list = list.ok_or_else(|| Error::Broken("it is no list of models".to_owned()))?;
        Ok(list.iter().filter_map(model).collect())
    }

    fn headers(&self) -> Vec<(&'static str, String)> {
        let key = self.connection.key.as_deref().map(str::trim).filter(|key| !key.is_empty());
        match self.api() {
            Api::OpenAi => {
                key.map(|k| ("authorization", format!("Bearer {k}"))).into_iter().collect()
            }
            Api::Anthropic => {
                let version = ("anthropic-version", anthropic::VERSION.to_owned());
                key.map(|k| ("x-api-key", k.to_owned())).into_iter().chain([version]).collect()
            }
        }
    }

    fn unreachable(&self, e: &ureq::Error) -> Error {
        match e {
            ureq::Error::BadUri(why) => Error::Address(why.clone()),
            ureq::Error::HostNotFound => {
                Error::Unreachable(self.connection.host(), "there is no such server".to_owned())
            }
            ureq::Error::ConnectionFailed => {
                Error::Unreachable(self.connection.host(), "nothing answers there".to_owned())
            }
            ureq::Error::Io(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
                Error::Unreachable(self.connection.host(), "nothing answers there".to_owned())
            }
            e => Error::Unreachable(self.connection.host(), e.to_string()),
        }
    }

    /// Have a model answer to what was said. What it says is given to `on` as it comes. This waits
    /// for all of it, unless `stop` is told to: it looks at that whenever something came.
    pub fn reply(
        &self,
        model: &Model,
        history: &History,
        stop: &Stopper,
        on: &mut dyn FnMut(Delta),
    ) -> Result<Reply, Error> {
        assert_eq!(history.api(), self.api(), "a history is of one API");
        let base = self.connection.base()?;
        loop {
            if stop.is_stopped() {
                return Err(Error::Stopped);
            }
            let sends = |field| self.leaves.has(&model.id, field);
            let (url, body, optional) = match self.api() {
                Api::OpenAi => (
                    format!("{base}/chat/completions"),
                    openai::request(model, history, &sends),
                    openai::OPTIONAL,
                ),
                Api::Anthropic => (
                    format!("{base}/v1/messages"),
                    anthropic::request(model, history, &sends),
                    anthropic::OPTIONAL,
                ),
            };
            let request = self.agent.post(&url).header("content-type", "application/json");
            let request = request.header("accept", "text/event-stream");
            let request = self.headers().into_iter().fold(request, |r, (n, v)| r.header(n, v));
            let body = serde_json::to_vec(&body).map_err(|e| Error::Broken(e.to_string()))?;
            let mut response = request.send(&body[..]).map_err(|e| self.unreachable(&e))?;
            if response.status().is_success() {
                return self.read(response, stop, on);
            }
            let error = refusal(&mut response);
            // It may only be something that this server does not know: without that, once more.
            let unknown = match &error {
                Error::Refused { status, message } => optional.iter().find(|(field, says)| {
                    let may = match *field == PICTURES.0 {
                        // Those have many ways to be refused.
                        true => matches!(status, 400 | 404 | 415 | 422 | 500 | 501),
                        false => matches!(status, 400 | 422),
                    };
                    may && sends(field) && says.iter().any(|s| message.contains(s))
                }),
                _ => None,
            };
            match unknown {
                Some((field, _)) => self.leaves.leave(&model.id, field),
                None => return Err(error),
            }
        }
    }

    fn read(
        &self,
        response: Response<Body>,
        stop: &Stopper,
        on: &mut dyn FnMut(Delta),
    ) -> Result<Reply, Error> {
        let mut from = BufReader::new(response.into_body().into_reader());
        let mut openai = openai::Reading::default();
        let mut anthropic = anthropic::Reading::default();
        let mut any = false;
        loop {
            let data = sse::next(&mut from).map_err(|e| Error::Broken(e.to_string()))?;
            if stop.is_stopped() {
                return Err(Error::Stopped);
            }
            let Some(data) = data else { break };
            if data.is_empty() {
                continue;
            }
            if data == "[DONE]" {
                break;
            }
            let said: Value = serde_json::from_str(&data)
                .map_err(|e| Error::Broken(format!("an event is no JSON: {e}")))?;
            any = true;
            // Something went wrong after it had begun.
            if let Some(error) = said.get("error").filter(|e| !e.is_null()) {
                return Err(told(status_of(error), &message_of(&said)));
            }
            match self.api() {
                Api::OpenAi => openai.take(&said, on),
                Api::Anthropic => anthropic.take(&said, on),
            }
        }
        if !any {
            return Err(Error::Broken("it is not a stream of events".to_owned()));
        }
        match self.api() {
            Api::OpenAi => openai.done(),
            Api::Anthropic => anthropic.done(),
        }
    }
}

/// A model of a list, whatever the server says of it.
fn model(said: &Value) -> Option<Model> {
    let text = |key: &str| said[key].as_str().filter(|t| !t.is_empty());
    let id = text("id").or(text("name")).or(said.as_str())?.to_owned();
    // Anthropic, vLLM, OpenRouter and others, llama.cpp.
    let context = ["/max_input_tokens", "/max_model_len", "/context_length", "/limit/context"]
        .into_iter()
        .chain(["/context_window", "/meta/n_ctx", "/meta/n_ctx_train"])
        .find_map(|at| said.pointer(at)?.as_u64())
        .filter(|n| *n > 0);
    let output = ["/max_tokens", "/limit/output", "/top_provider/max_completion_tokens"];
    let output = output.into_iter().find_map(|at| said.pointer(at)?.as_u64()).filter(|n| *n > 0);
    let kinds = said.pointer("/architecture/input_modalities").and_then(Value::as_array);
    let images = match said.pointer("/capabilities/image_input") {
        Some(can) => can.as_bool().or(can["supported"].as_bool()),
        None => kinds.map(|all| all.iter().any(|kind| kind == "image")),
    };
    let name = text("display_name").filter(|name| *name != id).unwrap_or_default().to_owned();
    Some(Model { id, name, context, output, images })
}

/// What a server says is wrong: its own words where there are some.
fn message_of(said: &Value) -> String {
    let error = &said["error"];
    let places = [&error["message"], &said["message"], &said["detail"], error];
    let text = places.into_iter().find_map(Value::as_str).unwrap_or_default();
    let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    text.chars().take(600).collect()
}

/// The status an error in the midst of a stream would have had before it.
fn status_of(error: &Value) -> u16 {
    if let Some(code) = error["code"].as_u64().or(error["status"].as_u64()) {
        return u16::try_from(code).unwrap_or(500);
    }
    match error["type"].as_str() {
        Some("overloaded_error") => 529,
        Some("rate_limit_error") => 429,
        Some("invalid_request_error") => 400,
        Some("authentication_error") => 401,
        _ => 500,
    }
}

fn refusal(response: &mut Response<Body>) -> Error {
    let status = response.status().as_u16();
    if (300..400).contains(&status) {
        let to = response.headers().get("location").and_then(|to| to.to_str().ok());
        let to = to.map_or_else(String::new, |to| format!(", which says it is at {to} now"));
        return Error::Address(format!("the server only leads elsewhere{to}"));
    }
    let body = response.body_mut().with_config().limit(1 << 20).read_to_string();
    let body = body.unwrap_or_default();
    let message = match serde_json::from_str::<Value>(&body) {
        Ok(said) => message_of(&said),
        // A page for a browser says nothing in a line.
        Err(_) if body.trim_start().starts_with('<') => String::new(),
        Err(_) => body.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(300).collect(),
    };
    told(status, &message)
}

fn told(status: u16, message: &str) -> Error {
    let low = message.to_lowercase();
    let says = ["context length", "context window", "maximum context", "too long", "context size"];
    let more = ["too many tokens", "exceeds the available context", "context_length_exceeded"];
    let long = says.iter().chain(&more).any(|says| low.contains(says));
    match status {
        401 | 403 => Error::Key(message.to_owned()),
        413 => Error::TooLong(message.to_owned()),
        400 | 422 | 500 if long => Error::TooLong(message.to_owned()),
        _ => Error::Refused { status, message: message.to_owned() },
    }
}

/// What a tool is to be called with, from what the model wrote.
fn input_of(written: &str) -> Result<Value, String> {
    if written.trim().is_empty() {
        return Ok(Value::Object(Default::default()));
    }
    match serde_json::from_str::<Value>(written) {
        Ok(input) if input.is_object() => Ok(input),
        _ => Err(written.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn at(api: Api, address: &str) -> Connection {
        Connection { api, address: address.to_owned(), key: Some("secret".to_owned()) }
    }

    #[test]
    fn an_address_can_be_written_as_guides_have_it() {
        let base = |api, address| at(api, address).base().unwrap();
        for address in ["http://a:1", "http://a:1/", "http://a:1/v1", "http://a:1/v1/models"] {
            assert_eq!(base(Api::OpenAi, address), "http://a:1/v1", "{address}");
        }
        assert_eq!(base(Api::OpenAi, "https://a/api/paas/v4/"), "https://a/api/paas/v4");
        assert_eq!(base(Api::OpenAi, "https://a/v1/chat/completions"), "https://a/v1");
        for address in ["https://a", "https://a/v1/", "https://a/v1/messages"] {
            assert_eq!(base(Api::Anthropic, address), "https://a", "{address}");
        }
        for wrong in ["", "a:1", "ftp://a", "http://", "http:///x", "http://me:pw@a", "http://a b"]
        {
            assert!(matches!(at(Api::OpenAi, wrong).base(), Err(Error::Address(_))), "{wrong}");
        }
    }

    #[test]
    fn what_goes_over_the_network_in_the_open_is_known() {
        let open = |address| at(Api::OpenAi, address).is_open();
        for here in ["http://localhost:1/v1", "http://127.0.0.1", "http://[::1]:80", "https://a"] {
            assert!(!open(here), "{here}");
        }
        for there in ["http://a", "HTTP://10.0.0.1:80/v1", "http://localhost.a.com"] {
            assert!(open(there), "{there}");
        }
        assert_eq!(at(Api::OpenAi, "http://[::1]:80/v1").host(), "[::1]");
        assert!(!format!("{:?}", at(Api::OpenAi, "http://a")).contains("secret"));
    }

    #[test]
    fn a_model_is_read_from_what_each_server_says() {
        let anthropic = json!({
            "id": "claude-opus-5-6", "display_name": "Claude Opus 5.6", "type": "model",
            "max_input_tokens": 1_000_000, "max_tokens": 128_000,
            "capabilities": {"image_input": {"supported": true}},
        });
        let of = model(&anthropic).unwrap();
        assert_eq!((of.label(), of.context), ("Claude Opus 5.6", Some(1_000_000)));
        assert_eq!((of.output, of.images), (Some(128_000), Some(true)));
        let other = json!({
            "id": "qwen", "max_model_len": 131_072, "architecture": {"input_modalities": ["text"]},
        });
        let of = model(&other).unwrap();
        assert_eq!((of.label(), of.context, of.images), ("qwen", Some(131_072), Some(false)));
        assert_eq!(model(&json!({"id": "gpt"})), Some(Model::called("gpt")));
        assert_eq!(model(&json!({})), None);
    }

    #[test]
    fn an_error_is_told_by_what_the_server_says() {
        let error = json!({"error": {"message": "This model's maximum context length is 5"}});
        assert!(matches!(told(400, &message_of(&error)), Error::TooLong(_)));
        assert!(matches!(told(401, ""), Error::Key(_)));
        assert!(told(529, "").passes() && told(429, "").passes() && !told(400, "").passes());
        assert_eq!(message_of(&json!({"detail": "a\n b"})), "a b");
        assert_eq!(status_of(&json!({"type": "overloaded_error"})), 529);
    }
}
